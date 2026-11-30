//! This example demonstrates precise audio event scheduling.

use bevy::{log::LogPlugin, prelude::*};
use bevy_seedling::{
    node::{
        DiffTimestamp,
        events::{AudioEvents, VolumeFade},
    },
    prelude::*,
};
use bevy_time::common_conditions::once_after_delay;
use std::time::Duration;
use bevy_scene::ScenePlugin;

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
            PostStartup,
            // Running after stream initialization will give us access to the
            // correct `Time<Audio>` value.
            startup.after(SeedlingStartupSystems::StreamInitialization),
        )
        .add_systems(
            Update,
            fade_out.run_if(once_after_delay(Duration::from_secs_f32(72.0))),
        )
        .add_observer(on_complete)
        .run();
}

fn startup(time: Res<Time<Audio>>, mut commands: Commands) {
    let mut events = AudioEvents::new(&time);

    let settings = PlaybackSettings::default();
    // Depending on how long it takes your system to load the asset,
    // some of the beginning may get cut off. This ensures any simultaneously
    // scheduled events, like the loop point, still occur at exactly the
    // right time.
    settings.play_at(None, time.now(), &mut events);

    // This music has an 11 second intro and lasts about 60 seconds.
    // With precise scheduling, we can make it loop seamlessly while
    // skipping the intro.
    settings.play_at(
        Some(PlayFrom::Seconds(time.delay(DurationSeconds(11.443)).0)),
        time.delay(DurationSeconds(70.125)),
        &mut events,
    );

    let sample_effects = sample_effects![fade_in(2.5, &time)];
    let diff_timestamp = DiffTimestamp::new(&time);

    commands.spawn_scene(bsn! {
        ~settings
        SamplePlayer {
            sample: "midir-chip.ogg",
            volume: Volume::Decibels(-8.0)
        }
        ~diff_timestamp
    }).insert((events, sample_effects));
}

// Here's how you might build a composable fade in function.
fn fade_in(seconds: f32, time: &Time<Audio>) -> impl Bundle {
    let mut events = AudioEvents::new(time);
    let volume = VolumeNode {
        volume: Volume::SILENT,
        ..Default::default()
    };

    volume.fade_to(
        Volume::UNITY_GAIN,
        DurationSeconds(seconds as f64),
        &mut events,
    );

    (volume, events)
}

fn fade_out(
    player: Single<(&SampleEffects, &PlaybackSettings, &mut AudioEvents)>,
    mut volume: Query<(&VolumeNode, &mut AudioEvents), Without<SampleEffects>>,
    time: Res<Time<Audio>>,
) -> Result {
    let (effects, settings, mut settings_events) = player.into_inner();
    let (volume, mut volume_events) = volume.get_effect_mut(effects)?;

    // Fade out with a little pitch falloff, then stop the music.
    let fade_duration = DurationSeconds(5.0);
    volume.fade_to(Volume::SILENT, fade_duration, &mut volume_events);
    settings.speed_to(0.95, fade_duration, &mut settings_events);
    settings.pause_at(time.delay(fade_duration), &mut settings_events);

    Ok(())
}

fn on_complete(_: On<PlaybackCompletion>) {
    info!("Playback complete!");
}
