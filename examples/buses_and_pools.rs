//! This example demonstrates how to set up a
//! custom sample pool, a custom bus, and the routing in-between.

use bevy::{app::ScheduleRunnerPlugin, log::LogPlugin, prelude::*};
use bevy_seedling::prelude::*;
use std::time::Duration;
use bevy_scene::ScenePlugin;

#[derive(NodeLabel, PartialEq, Eq, Debug, Hash, Clone, Default)]
struct EffectsBus;

#[derive(PoolLabel, PartialEq, Eq, Debug, Hash, Clone, Default)]
struct EffectsPool;

fn main() {
    App::new()
        .add_plugins((
            // Without a window, the event loop tends to run quite fast.
            // We'll slow it down so we don't drop any audio events.
            MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(Duration::from_millis(16))),
            LogPlugin::default(),
            AssetPlugin::default(),
            ScenePlugin::default(),
            SeedlingPlugins,
        ))
        .add_systems(Startup, startup)
        .add_systems(
            Update,
            (
                // Here we apply some modulation to the frequency of the low-pass filter.
                modulate_frequency,
                // And here, we control some modulation to the amplitude of the signal.
                modulate_amplitude,
            ),
        )
        .run();
}

fn startup(mut commands: Commands) {
    // Here we create a volume node that acts as the entry to
    // our effects bus.
    //
    // When we spawn it with the `EffectsBus` label, any node
    // can use this type to connect to this node anywhere in
    // the code.
    commands
        .spawn_scene(bsn! {
            VolumeNode
            EffectsBus
        })
        // Any arbitrary effects chain can go here, but
        // let's just insert a reverb, a low-pass filter, and finally a limiter.
        .chain_node(FastLowpassNode::<2>::default())
        .chain_node(FreeverbNode::default());

    // Let's create a new sample player pool and route it to our effects bus.
    commands.spawn_scene(bsn! {
        ~SamplerPool<EffectsPool>
    }).connect(EffectsBus);

    // Finally, let's play a sample through the chain.
    commands.spawn_scene(bsn! {
        SamplePlayer {
            sample: "caw.ogg",
            repeat_mode: RepeatMode::RepeatEndlessly
        }
        EffectsPool
    });

    // Once these connections are synchronized with the audio graph,
    // it will look like:
    //
    // ┌───────────┐
    // │EffectsPool│
    // └┬──────────┘
    // ┌▽─────────┐
    // │EffectsBus│
    // └┬─────────┘
    // ┌▽──────────────┐
    // │FastLowpassNode│
    // └┬──────────────┘
    // ┌▽───────────┐
    // │FreeverbNode│
    // └┬───────────┘
    // ┌▽──────┐
    // │MainBus│
    // └───────┘
    //
    // By default, sampler pools will route all their sampler nodes to a single `VolumeNode`.
    // In this case, we then route that node to our effects bus, passing
    // through the effects to the main bus, which finally reaches the output.
}

fn modulate_frequency(
    mut node: Single<&mut FastLowpassNode>,
    mut angle: Local<f32>,
    time: Res<Time>,
) {
    let period = 10.0;
    *angle += time.delta_secs() * core::f32::consts::TAU / period;

    let sin = angle.sin() * 0.5 + 0.5;
    node.cutoff_hz = 200.0 + sin * sin * 3500.0;
}

fn modulate_amplitude(
    mut node: Single<&mut VolumeNode, With<EffectsBus>>,
    mut angle: Local<f32>,
    time: Res<Time>,
) {
    let period = 7.0;
    *angle += time.delta_secs() * core::f32::consts::TAU / period;

    let sin = angle.sin() * 0.5 + 0.5;
    node.volume = Volume::UNITY_GAIN + Volume::Linear(sin.powi(2)) * Volume::Decibels(10.);
}
