//! This example demonstrates how to
//! create and remove a custom pool.

use bevy::{log::LogPlugin, prelude::*, time::common_conditions::on_timer};
use bevy_seedling::prelude::*;
use std::time::Duration;
use bevy_scene::ScenePlugin;
use bevy_seedling::prelude::RepeatMode;

fn main() {
    App::new()
        .add_plugins((
            MinimalPlugins,
            LogPlugin::default(),
            AssetPlugin::default(),
            ScenePlugin::default(),
            SeedlingPlugins,
        ))
        .add_systems(Startup, startup)
        .add_systems(Update, remove_pool.run_if(on_timer(Duration::from_secs(5))))
        .run();
}

#[derive(PoolLabel, PartialEq, Eq, Debug, Hash, Clone, Default)]
struct AmbiencePool;

fn startup(mut commands: Commands) {
    // Here we spawn our custom ambience pool.
    commands.spawn_scene(bsn! {
        SamplerPool::<AmbiencePool>
    });

    // And we start playing our sample in the pool.
    commands.spawn_scene(bsn! {
        AmbiencePool
        SamplePlayer {
            sample: "crow_ambience.ogg",
            repeat_mode: RepeatMode::RepeatEndlessly
        }
    });
}

fn remove_pool(mut commands: Commands) {
    info_once!("Cleaning up pool...");

    // This will remove the sampler and volume nodes
    // associated with this pool in both the ECS
    // and audio graph.
    commands.despawn_pool(AmbiencePool);
}
