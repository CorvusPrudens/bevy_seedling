//! This example demonstrates how to play a one-shot sample.

use bevy::{log::LogPlugin, prelude::*};
use bevy_scene::ScenePlugin;
use bevy_seedling::prelude::*;

fn main() {
    App::new()
        .add_plugins((
            MinimalPlugins,
            LogPlugin::default(),
            AssetPlugin::default(),
            ScenePlugin::default(),
            SeedlingPlugins,
        ))
        .add_systems(
            Startup,
            |mut commands: Commands| {
                // Spawning a `SamplePlayer` component will play a sample
                // once as soon as it's loaded. If no pool is specified
                // and no effects are applied, the sample will be played in
                // the `DefaultPool`.
                commands.spawn_scene(bsn! {
                    SamplePlayer {
                        sample: "caw.ogg"
                    }
                });
            },
        )
        .run();
}
