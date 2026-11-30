//! This example demonstrates a simple master, music, and sfx setup.
//!
//! With the default [`GraphConfiguration`], we have everything we need
//! to create the typical audio settings menu.
//!
//! The `Music` pool, `Sfx` pool, and `DefaultPool` are all routed to the `MainBus` node.
//! Since each pool has a `VolumeNode`, we can control them all individually. And,
//! since they're all routed to the `MainBus`, we can also set the volume of all three
//! at once.
//!
//! You can see this in action in the knob observers: to set the master volume,
//! we adjust the `MainBus` node, and to set the individual volumes, we adjust the
//! pool nodes.

#![allow(clippy::type_complexity)]
use bevy::{
    app::App,
    ecs::{spawn::SpawnWith, system::IntoObserverSystem},
    picking::hover::Hovered,
    prelude::*,
    ui::Pressed,
    ui_widgets::{Activate, Button},
};
use bevy_seedling::prelude::*;

fn main() {
    let mut app = App::new();
    app.add_plugins((DefaultPlugins, SeedlingPlugins))
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (
                update_music_volume_label,
                update_master_volume_label,
                update_sfx_volume_label,
                button_hover,
            ),
        )
        .run();
}

fn setup(mut master: Single<&mut VolumeNode, With<MainBus>>, mut commands: Commands) {
    // Let's reduce the master volume a bit.
    master.volume = CONVERTER.perceptual_to_volume(0.7);

    commands.spawn(Camera2d);

    commands.spawn_scene(bsn! {
        BackgroundColor(Color::srgb(0.23, 0.23, 0.23))
        Node {
            width: percent(80.0),
            height: percent(80.0),
            position_type: PositionType::Absolute,
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            row_gap: vh(8.0),
            margin: UiRect::AUTO,
            padding: UiRect::axes(px(50.0), px(50.0)),
            border: UiRect::axes(px(2.0), px(2.0)),
            border_radius: BorderRadius::all(px(25.0)),
        }
        BorderColor::all(Color::srgb(0.9, 0.9, 0.9))
        Children [
            Text::new("Sound Settings")
            TextFont {
                font_size: FontSize::Px(32.0),
            }
            --
            @core_grid()
            --
            @play_buttons()
        ]
    });
}

fn play_music(
    _: On<Activate>,
    playing: Query<(), (With<MusicPool>, With<SamplePlayer>)>,
    mut commands: Commands,
) {
    // We'll only play music if it's not already playing.
    if playing.iter().len() > 0 {
        return;
    }

    commands.spawn_scene(bsn! {
        MusicPool
        SamplePlayer {
            sample: "selfless_courage.ogg",
            volume: Volume::Decibels(-6.0)
        }
    });
}

fn play_sfx(_: On<Activate>, mut commands: Commands) {
    // The default pool is routed to the `SoundEffectsBus`, so we don't
    // need to include any special markers for sound effects.
    commands.spawn_scene(bsn! {
        SamplePlayer {
            sample: "caw.ogg",
        }
    });
}

//  ============================ Control Knob Observers ============================ //

const CONVERTER: PerceptualVolume = PerceptualVolume::new();

const MIN_VOLUME: f32 = 0.0;
const MAX_VOLUME: f32 = 2.0;
const STEP: f32 = 0.1;

fn increment_volume(volume: Volume) -> Volume {
    let perceptual = CONVERTER.volume_to_perceptual(volume);
    let new_perceptual = (perceptual + STEP).min(MAX_VOLUME);
    CONVERTER.perceptual_to_volume(new_perceptual)
}

fn decrement_volume(volume: Volume) -> Volume {
    let perceptual = CONVERTER.volume_to_perceptual(volume);
    let new_perceptual = (perceptual - STEP).max(MIN_VOLUME);
    CONVERTER.perceptual_to_volume(new_perceptual)
}

// Master
fn lower_master(_: On<Activate>, mut master: Single<&mut VolumeNode, With<MainBus>>) {
    master.volume = decrement_volume(master.volume);
}

fn raise_master(_: On<Activate>, mut master: Single<&mut VolumeNode, With<MainBus>>) {
    master.volume = increment_volume(master.volume);
}

fn update_master_volume_label(
    mut label: Single<&mut Text, With<MasterVolumeLabel>>,
    master: Single<&VolumeNode, (With<MainBus>, Changed<VolumeNode>)>,
) {
    let percent = CONVERTER.volume_to_perceptual(master.volume) * 100.0;
    let text = format!("{}%", percent.round());
    label.0 = text;
}

// Music
fn lower_music(_: On<Activate>, mut music: Single<&mut VolumeNode, With<SamplerPool<MusicPool>>>) {
    music.volume = decrement_volume(music.volume);
}

fn raise_music(_: On<Activate>, mut music: Single<&mut VolumeNode, With<SamplerPool<MusicPool>>>) {
    music.volume = increment_volume(music.volume);
}

fn update_music_volume_label(
    mut label: Single<&mut Text, With<MusicVolumeLabel>>,
    music: Single<&VolumeNode, (With<SamplerPool<MusicPool>>, Changed<VolumeNode>)>,
) {
    let percent = CONVERTER.volume_to_perceptual(music.volume) * 100.0;
    let text = format!("{}%", percent.round());
    label.0 = text;
}

// SFX
fn lower_sfx(_: On<Activate>, mut sfx: Single<&mut VolumeNode, With<SoundEffectsBus>>) {
    sfx.volume = decrement_volume(sfx.volume);
}

fn raise_sfx(_: On<Activate>, mut sfx: Single<&mut VolumeNode, With<SoundEffectsBus>>) {
    sfx.volume = increment_volume(sfx.volume);
}

fn update_sfx_volume_label(
    mut label: Single<&mut Text, With<SfxVolumeLabel>>,
    sfx: Single<&VolumeNode, (With<SoundEffectsBus>, Changed<VolumeNode>)>,
) {
    let percent = CONVERTER.volume_to_perceptual(sfx.volume) * 100.0;
    let text = format!("{}%", percent.round());
    label.0 = text;
}

//  ============================ UI Code ============================ //

fn core_grid() -> impl Scene {
    bsn! {
        Name::new("Sound Grid")
        Node {
            row_gap: Val::Px(10.0),
            column_gap: Val::Px(30.0),
            display: Display::Grid,
            width: Val::Percent(100.0),
            grid_template_columns: RepeatedGridTrack::percent::<RepeatedGridTrack>(2, 50.0)
        }
        Children [
            @text()
            Children [
                Text::new("Master")
                TextColor(Color::srgb(0.1, 0.1, 0.1))
            ]
            --
            @master_volume()
            --
            @text()
            Children [
                Text::new("Music")
                TextColor(Color::srgb(0.1, 0.1, 0.1))
            ]
            --
            @music_volume()
            --
            @text()
            Children [
                Text::new("Sfx")
                TextColor(Color::srgb(0.1, 0.1, 0.1))
            ]
            --
            @sfx_volume()
        ]
    }
}

fn play_buttons() -> impl Scene {
    bsn! {
        Node {
            justify_content: JustifyContent::SpaceAround,
            width: Val::Percent(100.0),
        }
        Children [
            @btn("Play Music")
            on(play_music)
            --
            @btn("Play Sfx")
            on(play_sfx)
        ]
    }
}

fn master_volume() -> impl Scene {
    bsn! {
        @knobs_container()
        Children [
            @btn("-")
            on(lower_master)
            --
            @knob_label::<MasterVolumeLabel>()
            --
            @btn("+")
            on(raise_master)
        ]
    }
}

#[derive(Component, Reflect, Default, Clone)]
#[reflect(Component)]
struct MasterVolumeLabel;

fn music_volume() -> impl Scene {
    bsn! {
        @knobs_container()
        Children [
            @btn("-")
            on(lower_music)
            --
            @knob_label::<MusicVolumeLabel>()
            --
            @btn("+")
            on(raise_music)
        ]
    }
}

#[derive(Component, Reflect, Default, Clone)]
#[reflect(Component)]
struct MusicVolumeLabel;

fn sfx_volume() -> impl Scene {
    bsn! {
        @knobs_container()
        Children [
            @btn("-")
            on(lower_sfx)
            --
            @knob_label::<SfxVolumeLabel>()
            --
            @btn("+")
            on(raise_sfx)
        ]
    }
}

#[derive(Component, Reflect, Default, Clone)]
#[reflect(Component)]
struct SfxVolumeLabel;

pub fn btn(t: impl Into<String>) -> impl Scene

{
    bsn! {
        Name::new("Button")
        Button
        Hovered
        BorderColor::all(Color::WHITE)
        @text()
        Children [
            Text(t)
            TextColor(Color::srgb(0.1, 0.1, 0.1))
        ]
    }
}

pub fn text() -> impl Scene {
    bsn! {
        Node {
            padding: UiRect::axes(Val::Px(10.0), Val::Px(10.0)),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border_radius: BorderRadius::all(Val::Percent(10.0)),
        }
        BackgroundColor(Color::srgb(0.9, 0.9, 0.9))
    }
}

fn knobs_container() -> impl Scene {
    bsn! {
        Node {
            justify_self: JustifySelf::Center,
            align_content: AlignContent::SpaceEvenly,
            min_width: Val::Px(100.0),
        }
    }
}

fn knob_label<T: Component + Clone + Default + Unpin>() -> impl Scene {
    bsn! {
        Node {
            padding: UiRect::horizontal(Val::Px(10.0)),
            justify_content: JustifyContent::Center,
        }
        Children [
            @text()
            Children [
                Text::new("")
                Node {
                    min_width: Val::Px(75.0),
                }
                TextLayout {
                    justify: Justify::Center,
                }
                T
                TextColor(Color::srgb(0.1, 0.1, 0.1))
            ]
        ]
    }
}

const NORMAL_BUTTON: Color = Color::srgb(0.9, 0.9, 0.9);
const HOVERED_BUTTON: Color = Color::srgb(0.7, 0.7, 0.7);

fn button_hover(
    mut interaction_query: Query<
        (Has<Pressed>, &Hovered, &mut BackgroundColor),
        (Or<(Changed<Pressed>, Changed<Hovered>)>, With<Button>),
    >,
) {
    for (pressed, hovered, mut color) in interaction_query.iter_mut() {
        match (hovered.get(), pressed) {
            (_, true) => {
                *color = NORMAL_BUTTON.into();
            }
            (true, false) => {
                *color = HOVERED_BUTTON.into();
            }
            (false, false) => {
                *color = NORMAL_BUTTON.into();
            }
        }
    }
}
