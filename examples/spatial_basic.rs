//! This example demonstrates how to use the basic spatial node.

use bevy::{log::LogPlugin, prelude::*};
use bevy_scene::ScenePlugin;
use bevy_seedling::prelude::*;

fn main() {
    App::new()
        .add_plugins((
            MinimalPlugins,
            LogPlugin::default(),
            AssetPlugin::default(),
            ScenePlugin,
            TransformPlugin,
            SeedlingPlugins,
        ))
        .add_systems(Startup, startup)
        .add_systems(Update, spinner)
        .run();
}

fn startup(mut commands: Commands) {
    // Here we spawn a sample player with a spatial effect,
    // making sure our sample player entity has a transform.
    //
    // This emitter will slowly circle the listener clockwise.
    commands.spawn_scene(bsn! {
        Spinner(0.0)
        SamplePlayer {
            sample: "divine_comedy.ogg",
            repeat_mode: RepeatMode::RepeatEndlessly
        }
        Transform
        SampleEffects [
            SpatialBasicNode
        ]
    });

    // Then, we'll spawn a simple listener.
    //
    // `Transform` is a required component of `SpatialListener2D`, so we
    // don't have to explicitly insert one.
    commands.spawn(SpatialListener2D);
}

#[derive(Component, Default, Clone)]
struct Spinner(f32);

fn spinner(mut spinners: Query<(&mut Spinner, &mut Transform), With<Spinner>>, time: Res<Time>) {
    for (mut spinner, mut transform) in spinners.iter_mut() {
        let spin_radius = 2.0;
        let spin_seconds = 15.0;

        let position =
            Vec2::new(spinner.0.cos() * spin_radius, spinner.0.sin() * spin_radius).extend(0.0);

        transform.translation = position;

        spinner.0 += core::f32::consts::TAU * time.delta().as_secs_f32() / spin_seconds;
    }
}
