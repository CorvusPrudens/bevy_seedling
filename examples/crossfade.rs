//! This example demonstrates how to set up a
//! crossfade between two samples.

use bevy::{app::ScheduleRunnerPlugin, log::LogPlugin, prelude::*};
use bevy_seedling::prelude::*;
use bevy_time::common_conditions::once_after_delay;
use std::time::Duration;
use bevy_scene::ScenePlugin;
use rand::seq::index::sample;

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
            crossfade.run_if(once_after_delay(Duration::from_secs(1))),
        )
        .run();
}

#[derive(Component, Clone, Default)]
struct MusicA;

#[derive(Component, Clone, Default)]
struct MusicB;

fn startup(mut commands: Commands) {
    commands.spawn_scene(bsn! {
        MusicPool // spawned in the default configuration
        MusicA
        SamplePlayer {
            sample: "selfless_courage.ogg"
        }
    });

    commands.spawn_scene(bsn! {
        MusicPool
        MusicB
        SamplePlayer {
            sample: "midir-chip.ogg",
            volume: Volume::Decibels(-6.0)
        }
        SampleEffects [
            VolumeNode {
                volume: Volume::SILENT
            }
        ]
    });
}

fn crossfade(
    music_a: Single<&SampleEffects, With<MusicA>>,
    music_b: Single<&SampleEffects, With<MusicB>>,
    mut volume_nodes: Query<(&VolumeNode, &mut AudioEvents)>,
) -> Result {
    let fade_duration = DurationSeconds(5.0);

    // fade out A
    let (volume, mut events) = volume_nodes.get_effect_mut(&music_a)?;
    volume.fade_to(Volume::SILENT, fade_duration, &mut events);

    // fade in B
    let (volume, mut events) = volume_nodes.get_effect_mut(&music_b)?;
    volume.fade_to(Volume::UNITY_GAIN, fade_duration, &mut events);

    Ok(())
}
