//! Audio node registration and management.

use crate::error::{SeedlingError, render_errors};
use crate::platform::ProcessorActive;
use crate::pool::sample_effects::EffectOf;
use crate::time::{Audio, AudioTime};
use crate::{
    SeedlingSystems,
    edge::{ChannelMapping, NodeMap},
    prelude::AudioContext,
};
use bevy_app::prelude::*;
use bevy_ecs::{
    change_detection::{DetectChanges, Tick},
    component::{ComponentId, Components, Mutable},
    lifecycle::HookContext,
    prelude::*,
    system::SystemChangeTick,
    world::DeferredWorld,
};
use bevy_log::prelude::*;
use bevy_platform::collections::HashSet;
use bevy_time::Time;
use bevy_utils::prelude::DebugName;
use core::{any::TypeId, time::Duration};
use firewheel::channel_config::ChannelConfig;
use firewheel::clock::{DurationSeconds, EventInstant, InstantSeconds};
use firewheel::graph::NodeEntry;
use firewheel::{
    diff::{Diff, Patch},
    event::{NodeEvent, NodeEventType},
    node::{AudioNode, NodeID},
};

pub mod events;
pub mod follower;
pub mod label;

use events::AudioEvents;
use label::NodeLabels;

pub(super) struct NodePlugin;

impl Plugin for NodePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(events::EventsPlugin)
            .init_resource::<ScheduleDiffing>()
            .init_resource::<AudioScheduleLookahead>()
            .init_resource::<PendingRemovals>()
            .init_resource::<DiffRate>()
            .init_resource::<DiffStopwatch>()
            .add_systems(
                Last,
                (
                    DiffStopwatch::pre_diff.in_set(SeedlingSystems::Acquire),
                    DiffStopwatch::post_diff.in_set(SeedlingSystems::PollStream),
                ),
            )
            .add_systems(Last, flush_events.in_set(SeedlingSystems::Flush))
            .add_systems(
                Last,
                AudioBypass::update_bypassed.in_set(SeedlingSystems::Queue),
            )
            .add_observer(label::NodeLabels::on_add_observer)
            .add_observer(label::NodeLabels::on_discard_observer)
            .add_observer(AudioBypass::remove_bypass);
    }
}

/// Bypass an audio node.
#[derive(Component, Default, Clone, Debug)]
pub struct AudioBypass;

impl AudioBypass {
    fn remove_bypass(
        trigger: On<Remove<AudioBypass>>,
        mut node: Query<&mut AudioEvents>,
    ) -> Result {
        let mut events = node.get_mut(trigger.entity)?;
        events.queue.push(NodeEventType::SetBypassed(false));

        Ok(())
    }

    fn update_bypassed(bypassed: Query<&mut AudioEvents, Changed<AudioBypass>>) {
        for mut events in bypassed {
            events.queue.push(NodeEventType::SetBypassed(true));
        }
    }
}

/// Sets the maximum rate at which parameters will be
/// diffed and flushed to the audio graph.
///
/// This rate does not attempt to compensate for accumulated
/// error. Consequently, while diffing is guaranteed to be no
/// faster than this rate, it may be slower depending on the ECS
/// tick rate.
///
/// The default rate is 10ms.
#[derive(Resource, Debug)]
pub struct DiffRate(pub Duration);

impl core::default::Default for DiffRate {
    fn default() -> Self {
        Self(Duration::from_millis(10))
    }
}

/// Tracks the duration (in audio time) from the
/// previous diffing event.
#[derive(Resource, Debug)]
struct DiffStopwatch {
    stopwatch: bevy_time::Stopwatch,
    last_run: Tick,
}

impl FromWorld for DiffStopwatch {
    fn from_world(world: &mut World) -> Self {
        Self {
            stopwatch: Default::default(),
            last_run: world.change_tick(),
        }
    }
}

impl DiffStopwatch {
    fn pre_diff(time: Res<Time<Audio>>, mut watch: ResMut<Self>) {
        watch.stopwatch.tick(time.delta());
    }

    fn post_diff(
        mut watch: ResMut<Self>,
        rate: Res<DiffRate>,
        active: Res<ProcessorActive>,
        ticks: SystemChangeTick,
    ) {
        if watch.stopwatch.elapsed() > rate.0 {
            watch.stopwatch.reset();

            // only advance the diffing if we know the processor is active
            if active.0 {
                watch.last_run = ticks.this_run();
            }
        }
    }
}

/// A system param that indicates when diffing should occur.
#[derive(bevy_ecs::system::SystemParam, Debug)]
pub struct DiffTimer<'w> {
    stopwatch: Res<'w, DiffStopwatch>,
    rate: Res<'w, DiffRate>,
    active: Res<'w, ProcessorActive>,
    tick: SystemChangeTick,
}

impl DiffTimer<'_> {
    /// Returns whether diffing should occur on this tick.
    fn diff_tick(&self) -> bool {
        // only advance the diffing if we know the processor is active
        self.active.0
            && (self.stopwatch.stopwatch.elapsed() >= self.rate.0 || self.stopwatch.is_added())
    }

    /// Returns whether diffing should occur on this tick.
    ///
    /// This accounts for changes since the last event.
    pub fn should_diff<T: DetectChanges>(&self, params: &T) -> bool {
        self.diff_tick()
            && params
                .last_changed()
                .is_newer_than(self.stopwatch.last_run, self.tick.this_run())
    }
}

/// Immediately diff a set of parameters, regardless
/// of the diff timer.
///
/// This helps ensure that freshly-queued sounds receive
/// immediate updates.
#[derive(Component, Default)]
pub(crate) struct IgnoreDiffTimer;

/// A node's baseline instance.
///
/// This is used as the baseline for diffing.
#[derive(Component)]
pub(crate) struct Baseline<T>(pub(crate) T);

/// A timestamp to apply to automatically generated events.
///
/// This can help correctly correlate manually scheduled events with
/// generated events when the diffing may be deferred, such as when loading
/// sample assets.
#[derive(Debug, Component, Clone)]
pub struct DiffTimestamp(pub(crate) InstantSeconds);

impl DiffTimestamp {
    /// Create a new timestamp at the current instant.
    pub fn new(time: &bevy_time::Time<Audio>) -> Self {
        Self(time.context().instant())
    }
}

/// A resource that enables scheduling for automatic, diff-based events.
///
/// Always scheduling these events can improve the correctness and
/// stability of generated events with respect to manually scheduled ones.
/// This can also increase the pressure on the audio thread, which may
/// lead to worse performance.
///
/// This defaults to `false`.
#[derive(Resource, Debug, Default)]
#[cfg_attr(feature = "reflect", derive(bevy_reflect::Reflect))]
pub struct ScheduleDiffing(pub bool);

/// Provides information about a node's audio processor.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[component(immutable)]
pub struct FirewheelNodeInfo {
    /// The I/O count of this processor.
    pub channel_config: ChannelConfig,

    /// The number of audio frames of latency.
    ///
    /// This can be used to calculate latency compensation
    /// for the graph.
    pub latency_frames: u32,
}

impl FirewheelNodeInfo {
    pub(crate) fn new(entry: &NodeEntry) -> Self {
        Self {
            channel_config: entry.info.channel_config,
            latency_frames: entry.info.latency_frames,
        }
    }
}

/// A resource that determines how soon scheduled events are sent to the
/// audio thread.
///
/// `bevy_seedling` does not eagerly send all scheduled events to the audio thread.
/// This could easily overwhelm the audio thread's event queue, especially when
/// frequently scheduling animations.
///
/// Instead, scheduled events are sent when the audio clock is "close enough"
/// to the target time. To account for potential hitches or framerate-to-audio-processing-rate
/// mismatches, "close enough" should generally be at least a few frames in advance.
///
/// [`AudioScheduleLookahead`] determines this buffer period. That is for each frame, any remaining
/// events scheduled between the start of the app and `now` + [`AudioScheduleLookahead`]
/// are sent.
///
/// Defaults to `DurationSeconds(0.1)` (100ms).
#[derive(Resource, Debug)]
#[cfg_attr(feature = "reflect", derive(bevy_reflect::Reflect))]
pub struct AudioScheduleLookahead(pub DurationSeconds);

impl Default for AudioScheduleLookahead {
    fn default() -> Self {
        Self(DurationSeconds(0.1))
    }
}

/// A component that communicates an effect is present on an entity.
///
/// This is used for sample pool bookkeeping.
#[derive(Component, Clone, Copy)]
pub(crate) struct EffectId(pub(crate) ComponentId);

fn apply_patch<T: Patch>(value: &mut T, event: &NodeEventType) -> Result {
    let NodeEventType::Param { data, path } = event else {
        return Ok(());
    };

    let patch = T::patch(data, path).map_err(|e| SeedlingError::Patch {
        ty: DebugName::type_name::<T>(),
        error: e,
    })?;

    value.apply(patch);

    Ok(())
}

fn generate_param_events<T: Diff + Patch + Component<Mutability = Mutable> + Clone>(
    mut nodes: Query<(
        Entity,
        Mut<T>,
        &mut Baseline<T>,
        &mut AudioEvents,
        Has<EffectOf>,
        Has<IgnoreDiffTimer>,
    )>,
    time: Res<bevy_time::Time<Audio>>,
    diff_timer: DiffTimer,
    mut commands: Commands,
) -> Result {
    let render_range = time.render_range();

    for (entity, mut params, mut baseline, mut events, effect, ignore_timer) in nodes.iter_mut() {
        if (ignore_timer || params.is_added() || diff_timer.should_diff(&params)) && !effect {
            // This ensures we only apply patches that were generated here.
            // I'm not sure this is correct in all cases, though.
            let starting_len = events.queue.len();

            params.diff(&baseline.0, Default::default(), &mut *events);

            // Patch the baseline.
            for event in &events.queue[starting_len..] {
                apply_patch(&mut baseline.0, event)?;
            }

            if ignore_timer {
                commands.entity(entity).remove::<IgnoreDiffTimer>();
            }
        }

        // Finally, render any scheduled change, removing any
        // expired events.
        events.clear_elapsed_events(render_range.start);
        // TODO: this change-detection guarding is still more coarse than it needs to be.
        // Often, no events within an active range will occur on a given frame.
        if events.active_within(render_range.start, render_range.end) {
            // TODO: consider collecting these errors
            events.value_at(render_range.start, render_range.end, params.as_mut())?;
            events.value_at(render_range.start, render_range.end, &mut baseline.0)?;
        }
    }

    Ok(())
}

fn handle_configuration_changes<
    T: AudioNode<Configuration: Component + PartialEq + Clone> + Component + Clone,
>(
    mut configs: Query<
        (
            Entity,
            &T,
            &FirewheelNode,
            &T::Configuration,
            &mut Baseline<T::Configuration>,
        ),
        Changed<T::Configuration>,
    >,
    mut context: ResMut<AudioContext>,
    mut commands: Commands,
) -> Result {
    let changes: Vec<_> = configs.iter_mut().filter(|(.., c, b)| *c != &b.0).collect();
    if changes.is_empty() {
        return Ok(());
    }

    let mut errors = Vec::new();

    context.with(|context| {
        for (entity, node, node_id, config, mut baseline) in changes {
            // we have to get them every time, which is kind of annoying
            let existing_inputs = context
                .edges()
                .filter(|e| e.dst_node == node_id.0)
                .map(firewheel::graph::Edge::clone)
                .collect::<Vec<_>>();
            let existing_outputs = context
                .edges()
                .filter(|e| e.src_node == node_id.0)
                .map(firewheel::graph::Edge::clone)
                .collect::<Vec<_>>();

            let new_node = context.add_node(node.clone(), Some(config.clone()));
            let new_node = match new_node {
                Ok(id) => id,
                Err(e) => {
                    errors.push(e.to_string());
                    continue;
                }
            };

            let info = FirewheelNodeInfo::new(context.node_info(new_node).unwrap());

            commands
                .entity(entity)
                .insert((FirewheelNode(new_node), info));

            // TODO: consider handling channel mappings here
            for edge in existing_inputs
                .into_iter()
                // This ensures a channel-modifying reinsertion won't produce
                // an error.
                .take(info.channel_config.num_inputs.get() as usize)
            {
                if let Err(e) = context.connect(
                    edge.src_node,
                    new_node,
                    &[(edge.src_port, edge.dst_port)],
                    true,
                ) {
                    errors.push(e.to_string());
                    continue;
                }
            }

            for edge in existing_outputs
                .into_iter()
                .take(info.channel_config.num_outputs.get() as usize)
            {
                if let Err(e) = context.connect(
                    new_node,
                    edge.dst_node,
                    &[(edge.src_port, edge.dst_port)],
                    true,
                ) {
                    errors.push(e.to_string());
                    continue;
                }
            }

            baseline.0 = config.clone();
        }
    });

    render_errors(
        "Failed to initialize one or more nodes after configuration change",
        errors,
    )
}

fn acquire_id<T>(
    q: Query<
        (Entity, &T, Option<&T::Configuration>, Option<&NodeLabels>),
        (Without<FirewheelNode>, Without<EffectOf>),
    >,
    mut context: ResMut<AudioContext>,
    mut node_map: ResMut<NodeMap>,
    mut commands: Commands,
) -> Result
where
    T: AudioNode<Configuration: Component + Clone> + Component + Clone,
{
    if q.iter().len() == 0 {
        return Ok(());
    }

    let mut errors = Vec::new();

    context.with(|context| {
        for (entity, container, config, labels) in q.iter() {
            let node = context.add_node(container.clone(), config.cloned());
            let node = match node {
                Ok(id) => id,
                Err(e) => {
                    errors.push(e.to_string());
                    continue;
                }
            };

            let info = FirewheelNodeInfo::new(context.node_info(node).unwrap());

            for label in labels.iter().flat_map(|l| l.iter()) {
                node_map.insert(*label, entity);
            }

            commands.entity(entity).insert((FirewheelNode(node), info));
        }
    });

    render_errors("Failed to initialize one or more nodes", errors)
}

fn insert_baseline<T: Component + Clone>(
    trigger: On<Insert<T>>,
    q: Query<&T>,
    mut commands: Commands,
) -> Result {
    let value = q.get(trigger.event_target())?;
    commands
        .entity(trigger.event_target())
        .insert(Baseline(value.clone()));

    Ok(())
}

/// A container for an audio node's state type.
#[derive(Debug, Component)]
// TODO: manage reflect
// #[cfg_attr(feature = "reflect", derive(bevy_reflect::Reflect))]
pub struct AudioState<T>(pub T);

fn fetch_state<T, S>(
    q: Query<(Entity, &FirewheelNode), (Changed<FirewheelNode>, With<T>)>,
    mut context: ResMut<AudioContext>,
    mut commands: Commands,
) -> Result
where
    T: AudioNode + Component,
    S: Clone + Send + Sync + 'static,
{
    // likely not expensive enough to matter, relative to context switching
    if q.iter().count() == 0 {
        return Ok(());
    }

    let mut errors = Vec::new();

    context.with(|context| {
        for (entity, node) in q.iter() {
            match context.node_state::<S>(node.0) {
                Some(state) => {
                    commands.entity(entity).insert(AudioState(state.clone()));
                }
                None => errors.push(SeedlingError::MissingState {
                    node: DebugName::type_name::<T>(),
                    state: DebugName::type_name::<S>(),
                }),
            }
        }
    });

    render_errors("Failed to fetch one or more state types", errors)
}

#[derive(Resource, Default)]
struct RegisteredNodes(HashSet<TypeId>);

impl RegisteredNodes {
    /// Insert the `TypeId` of `T`.
    ///
    /// Returns `true` if the ID wasn't already present.
    fn insert<T: core::any::Any>(&mut self) -> bool {
        self.0.insert(TypeId::of::<T>())
    }
}

#[derive(Resource, Default)]
struct RegisteredConfigs(HashSet<TypeId>);

impl RegisteredConfigs {
    /// Insert the `TypeId` of `T`.
    ///
    /// Returns `true` if the ID wasn't already present.
    fn insert<T: core::any::Any>(&mut self) -> bool {
        self.0.insert(TypeId::of::<T>())
    }
}

#[derive(Resource, Default)]
struct RegisteredState(HashSet<(TypeId, TypeId)>);

impl RegisteredState {
    /// Insert the `TypeId` of `T` and `U`.
    ///
    /// Returns `true` if the tuple wasn't already present.
    fn insert<T: core::any::Any, U: core::any::Any>(&mut self) -> bool {
        self.0.insert((TypeId::of::<T>(), TypeId::of::<U>()))
    }
}

/// Register audio nodes in the ECS.
///
/// ## Creating and registering nodes
///
/// A Firewheel *node* is the smallest unit of audio processing.
/// It can receive inputs, produce outputs, or both, meaning nodes
/// can be used as sources, sinks, or effects.
///
/// The core trait for nodes is Firewheel's [`AudioNode`]. For examples
/// on how to create nodes, see
/// [`bevy_seedling`'s custom node example](https://github.com/CorvusPrudens/bevy_seedling/blob/master/examples/custom_node.rs),
/// as well as [Firewheel's examples](https://github.com/BillyDM/Firewheel/tree/main/examples/custom_nodes).
/// Note that you'll need to depend on Firewheel separately to get access
/// to all its node traits and types.
///
/// Once you've implemented [`AudioNode`] on a type, there are two ways to register it:
/// - [`RegisterNode::register_node`] for nodes that also implement [`Diff`] and [`Patch`]
/// - [`RegisterNode::register_simple_node`] for nodes that do not implement [`Diff`] and [`Patch`]
///
/// ```ignore
/// use bevy::prelude::*;
/// use bevy_seedling::prelude::*;
///
/// // Let's assume the relevant traits are implemented.
/// struct CustomNode;
///
/// fn main() {
///     App::new()
///         .add_plugins((DefaultPlugins, SeedlingPlugin::default()))
///         .register_simple_node::<CustomNode>();
/// }
/// ```
///
/// Once registered, you can use your nodes like any other
/// built-in Firewheel or `bevy_seedling` node.
///
/// ## Synchronizing ECS and audio types
///
/// For nodes with parameters, you'll probably want to implement Firewheel's [`Diff`]
/// and [`Patch`] traits. These are `bevy_seedling`'s primary mechanism for synchronizing
/// data.
///
/// ```
/// use firewheel::diff::{Diff, Patch};
///
/// #[derive(Diff, Patch)]
/// struct FilterNode {
///     pub frequency: f32,
///     pub q: f32,
/// }
/// ```
///
/// When you register a node like `FilterNode`, `bevy_seedling` will register a
/// special *baseline* component. A node's baseline is compared with the real
/// value once per frame, and any differences are sent as patches directly to the
/// corresponding node in the audio graph. In other words, any changes
/// you make to a node in Bevy systems will be automatically
/// synchronized with the audio graph.
///
/// This *diffing* isn't just useful for ECS-to-Audio communications; `bevy_seedling`
/// also uses it to power the [`SampleEffects`][crate::prelude::SampleEffects] abstraction,
/// which makes it easy to modify parameters directly adjacent to sample players.
///
/// Diffing occurs in the [`SeedlingSystems::Queue`] system set during
/// the [`Last`] schedule. Diffing will only be applied to nodes that have
/// been mutated according to Bevy's [`Changed`] filter.
///
/// ## Audio node configuration
///
/// All Firewheel nodes have a configuration struct: the [`AudioNode::Configuration`]
/// associated type. When you register a node, its configuration
/// is added as a required component. Following the initial insertion
/// of the processor, any changes to the configuration component will
/// trigger automatic recreation and reinsertion.
pub trait RegisterNode {
    /// Register an audio node with automatic diffing.
    ///
    /// This will allow audio entities to automatically
    /// acquire IDs from the audio graph and perform
    /// parameter diffing.
    fn register_node<T>(&mut self) -> &mut Self
    where
        T: AudioNode<Configuration: Component + Clone + PartialEq>
            + Diff
            + Patch
            + Component<Mutability = Mutable>
            + Clone;

    /// Register an audio node without automatic diffing.
    ///
    /// This will allow audio entities to automatically
    /// acquire IDs from the audio graph and perform
    /// parameter diffing.
    fn register_simple_node<T>(&mut self) -> &mut Self
    where
        T: AudioNode<Configuration: Component + Clone + PartialEq> + Component + Clone;

    /// Register a state type for an audio node.
    ///
    /// After a node is inserted into the audio graph, its state is fetched and
    /// inserted on the node component in a [`AudioState`] wrapper.
    ///
    /// A node's state is constructed in Firewheel's [AudioNode::construct_processor]
    /// trait method, and subsequently inserted into the audio context. Nodes like
    /// [`SamplerNode`] and [`LoudnessNode`] use their state as a container for
    /// atomics that communicate their current state in the audio graph.
    ///
    /// [`SamplerNode`]: crate::prelude::SamplerNode
    /// [`LoudnessNode`]: crate::prelude::LoudnessNode
    fn register_node_state<T, S>(&mut self) -> &mut Self
    where
        T: AudioNode + Component,
        S: Clone + Send + Sync + 'static;
}

impl RegisterNode for App {
    #[cfg_attr(feature = "track_location", track_caller)]
    fn register_node<T>(&mut self) -> &mut Self
    where
        T: AudioNode<Configuration: Component + Clone + PartialEq>
            + Diff
            + Patch
            + Component<Mutability = Mutable>
            + Clone,
    {
        let world = self.world_mut();
        let mut nodes = world.get_resource_or_init::<RegisteredNodes>();

        if nodes.insert::<T>() {
            world.add_observer(observe_node_insertion::<T>);
            world.register_required_components::<T, T::Configuration>();
        } else {
            // TODO: we'll need to be more careful about getting type names
            // for upstreaming.
            #[cfg(feature = "track_location")]
            {
                bevy_log::warn!(
                    "Audio node `{}` was registered more than once at {}",
                    core::any::type_name::<T>(),
                    std::panic::Location::caller(),
                );
            }

            #[cfg(not(feature = "track_location"))]
            bevy_log::warn!(
                "Audio node `{}` was registered more than once",
                core::any::type_name::<T>(),
            );

            return self;
        }

        // Different nodes may share configuration structs, so we need
        // to make sure this isn't registered more than once.
        let mut configs = world.get_resource_or_init::<RegisteredConfigs>();
        if configs.insert::<T::Configuration>() {
            world.add_observer(insert_baseline::<T::Configuration>);
        }

        self.add_systems(
            Last,
            (
                (acquire_id::<T>, handle_configuration_changes::<T>)
                    .chain()
                    .in_set(SeedlingSystems::Acquire),
                (follower::param_follower::<T>, generate_param_events::<T>)
                    .chain()
                    .in_set(SeedlingSystems::Queue),
            ),
        )
    }

    #[cfg_attr(feature = "track_location", track_caller)]
    fn register_simple_node<T>(&mut self) -> &mut Self
    where
        T: AudioNode<Configuration: Component + Clone + PartialEq> + Component + Clone,
    {
        let world = self.world_mut();
        let mut nodes = world.get_resource_or_init::<RegisteredNodes>();

        if nodes.insert::<T>() {
            world.add_observer(observe_simple_node_insertion::<T>);
            world.register_required_components::<T, T::Configuration>();
        } else {
            #[cfg(feature = "track_location")]
            {
                bevy_log::warn!(
                    "Audio node `{}` was registered more than once at {}",
                    core::any::type_name::<T>(),
                    std::panic::Location::caller(),
                );
            }

            #[cfg(not(feature = "track_location"))]
            bevy_log::warn!(
                "Audio node `{}` was registered more than once",
                core::any::type_name::<T>(),
            );

            return self;
        }

        // Different nodes may share configuration structs, so we need
        // to make sure this isn't registered more than once.
        let mut configs = world.get_resource_or_init::<RegisteredConfigs>();
        if configs.insert::<T::Configuration>() {
            world.add_observer(insert_baseline::<T::Configuration>);
        }

        self.add_systems(
            Last,
            (acquire_id::<T>, handle_configuration_changes::<T>)
                .chain()
                .in_set(SeedlingSystems::Acquire),
        )
    }

    #[cfg_attr(feature = "track_location", track_caller)]
    fn register_node_state<T, S>(&mut self) -> &mut Self
    where
        T: AudioNode + Component,
        S: Clone + Send + Sync + 'static,
    {
        let world = self.world_mut();
        let mut nodes = world.get_resource_or_init::<RegisteredState>();

        if !nodes.insert::<T, S>() {
            #[cfg(feature = "track_location")]
            {
                bevy_log::warn!(
                    "State `{}` was registered for node `{}` at {}",
                    core::any::type_name::<S>(),
                    core::any::type_name::<T>(),
                    std::panic::Location::caller(),
                );
            }

            #[cfg(not(feature = "track_location"))]
            bevy_log::warn!(
                "State `{}` registered more than once for node `{}`",
                core::any::type_name::<S>(),
                core::any::type_name::<T>(),
            );

            return self;
        }

        self.add_systems(
            Last,
            fetch_state::<T, S>
                .after(SeedlingSystems::Acquire)
                .before(SeedlingSystems::Connect),
        )
    }
}

fn observe_node_insertion<T: Component + Clone>(
    trigger: On<Insert<T>>,
    node: Query<&T>,
    components: &Components,
    time: Res<Time<Audio>>,
    mut commands: Commands,
) -> Result {
    let value = node.get(trigger.event_target())?.clone();
    commands
        .entity(trigger.event_target())
        .insert(EffectId(
            components
                .component_id::<T>()
                .expect("`ComponentId` must be available"),
        ))
        .insert_if_new((
            // Replacing the baseline could lose information.
            Baseline(value),
            AudioEvents::new(&time),
            #[cfg(feature = "entity_names")]
            Name::new(core::any::type_name::<T>()),
        ));

    Ok(())
}

fn observe_simple_node_insertion<T: Component>(
    trigger: On<Insert<T>>,
    components: &Components,
    time: Res<Time<Audio>>,
    mut commands: Commands,
) -> Result {
    commands
        .entity(trigger.event_target())
        .insert(EffectId(
            components
                .component_id::<T>()
                .expect("`ComponentId` must be available"),
        ))
        .insert_if_new((
            AudioEvents::new(&time),
            #[cfg(feature = "entity_names")]
            Name::new(core::any::type_name::<T>()),
        ));

    Ok(())
}

/// An ECS handle for an audio node.
///
/// Firewheel nodes [registered with `bevy_seedling`][crate::prelude::RegisterNode]
/// will automatically acquire a [`FirewheelNode`] during the [`SeedlingSystems::Acquire`] set
/// in the [`Last`] schedule.
///
/// When this component is removed, the underlying
/// audio node is removed from the graph.
#[derive(Debug, Clone, Copy, Component)]
#[component(on_discard = Self::on_discard_hook, immutable)]
#[require(ChannelMapping)]
#[cfg_attr(feature = "reflect", derive(bevy_reflect::Reflect))]
pub struct FirewheelNode(pub NodeID);

impl FirewheelNode {
    fn on_discard_hook(mut world: DeferredWorld, context: HookContext) {
        let Some(node) = world.get::<FirewheelNode>(context.entity).copied() else {
            return;
        };

        let mut removals = world.resource_mut::<PendingRemovals>();
        removals.push(node.0);
    }
}

/// Queued audio node removals.
///
/// This resource allows us to defer audio node removals
/// until the audio graph is ready.
#[derive(Debug, Default, Resource)]
struct PendingRemovals(Vec<NodeID>);

impl PendingRemovals {
    pub fn push(&mut self, node: NodeID) {
        self.0.push(node);
    }
}

fn flush_events(
    mut nodes: Query<(
        Entity,
        &FirewheelNode,
        &mut AudioEvents,
        Option<&DiffTimestamp>,
    )>,
    mut removals: ResMut<PendingRemovals>,
    mut context: ResMut<AudioContext>,
    time: Res<bevy_time::Time<Audio>>,
    should_schedule: Res<ScheduleDiffing>,
    lookahead: Res<AudioScheduleLookahead>,
    mut commands: Commands,
) -> Result {
    let mut errors = Vec::new();

    context.with(|context| {
        for node in removals.0.drain(..) {
            if let Err(e) = context.remove_node(node) {
                error!("{e}");
            }
        }

        // We use the start-of-frame time here to ensure these events
        // line up with the overall frame, even if it has already fallen
        // behind the audio thread at this point in the frame.
        let now = time.now();
        let range_to_render = InstantSeconds(0.0)..now + lookahead.0;
        for (node_entity, node, mut events, timestamp) in nodes.iter_mut() {
            for event in events.queue.drain(..) {
                let time = match timestamp {
                    Some(t) => {
                        commands.entity(node_entity).remove::<DiffTimestamp>();
                        Some(EventInstant::AtClockSeconds(t.0))
                    }
                    None if should_schedule.0 => Some(EventInstant::AtClockSeconds(now)),
                    _ => None,
                };

                context.queue_event(NodeEvent {
                    node_id: node.0,
                    event,
                    time,
                });
            }

            for event in &mut events.timeline {
                if let Err(e) =
                    event.render(range_to_render.start, range_to_render.end, |event, time| {
                        context.queue_event(NodeEvent {
                            node_id: node.0,
                            event,
                            time: Some(EventInstant::AtClockSeconds(time)),
                        })
                    })
                {
                    errors.push(e);
                }
            }
        }

        match context.update() {
            Ok(_) => {}
            // we treat this as a warning because the worst symptom would
            // be (unlikely) audio glitching
            Err(e @ firewheel::error::UpdateError::MsgChannelFull) => {
                bevy_log::warn!("{e}");
            }
            Err(e) => {
                errors.push(SeedlingError::Update(e));
            }
        }
    });

    render_errors("Failed to flush all events", errors)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::{
        prelude::*,
        test::{prepare_app, run},
    };

    #[derive(Component)]
    struct TestMarker;

    #[test]
    fn test_config_reinsertion() {
        let mut app = prepare_app(|mut commands: Commands| {
            commands
                .spawn(VolumeNode::default())
                .chain_node((VolumeNode::default(), TestMarker))
                .chain_node(VolumeNode::default());
        });

        let initial_id = run(
            &mut app,
            |q: Query<&FirewheelNode, With<TestMarker>>, mut context: ResMut<AudioContext>| {
                let node = q.single().unwrap().0;

                let total_nodes = context.with(|context| {
                    let inputs = context.edges().filter(|e| e.src_node == node).count();
                    let outputs = context.edges().filter(|e| e.dst_node == node).count();

                    assert_eq!(inputs, 2);
                    assert_eq!(outputs, 2);
                    context.nodes().count()
                });

                // 3 + input and output
                assert_eq!(total_nodes, 5);

                node
            },
        );

        // now, we modify the configuration
        run(
            &mut app,
            |mut q: Query<&mut VolumeNodeConfig, With<TestMarker>>| {
                let mut config = q.single_mut().unwrap();
                config.channels = NonZeroChannelCount::new(3).unwrap();
            },
        );

        app.update();

        // finally, if the ID is different but still has the appropriate connections, our
        // splicing has succeeded
        run(
            &mut app,
            move |q: Query<&FirewheelNode, With<TestMarker>>, mut context: ResMut<AudioContext>| {
                let node = q.single().unwrap().0;

                assert_ne!(initial_id, node);

                let total_nodes = context.with(|context| {
                    let inputs = context.edges().filter(|e| e.src_node == node).count();
                    let outputs = context.edges().filter(|e| e.dst_node == node).count();

                    assert_eq!(inputs, 2);
                    assert_eq!(outputs, 2);

                    context.nodes().count()
                });

                // 3 + input and output
                assert_eq!(total_nodes, 5);

                node.0
            },
        );
    }
}
