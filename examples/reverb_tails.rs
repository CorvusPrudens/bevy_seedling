//! This example demonstrates how to correctly pause reverbs.

use bevy::prelude::*;
use bevy_seedling::prelude::*;

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, SeedlingPlugins))
        .add_systems(Startup, (set_up_ui, startup).chain())
        .add_systems(
            Update,
            (
                (toggle_playback, adjust_room_size),
                (set_playback, set_room_size),
            )
                .chain(),
        )
        .run();
}

fn startup(
    pool: Single<Entity, With<SamplerPool<DefaultPool>>>,
    mut commands: Commands,
) {
    // set up the reverb
    let reverb = commands
        .spawn_scene(bsn! {
            FreeverbNode {
            room_size: 0.8,
            damping: 0.5,
            width: 0.8,
        }
        })
        .id();

    // Connect the default pool to the reverb
    commands
        .entity(*pool)
        .chain_node(VolumeNode {
            volume: Volume::Decibels(-6.0),
            ..Default::default()
        })
        .connect(reverb);

    // play some sound!
    commands.spawn_scene(
        bsn! {
            SamplePlayer {
                sample: "divine_comedy.ogg",
                repeat_mode: RepeatMode::RepeatEndlessly,
                volume: Volume::Decibels(-6.0),
            }
        }
    );
}

fn toggle_playback(
    keys: Res<ButtonInput<KeyCode>>,
    mut player: Single<&mut PlaybackSettings>,
    mut reverb: Single<&mut FreeverbNode>,
) {
    if keys.just_pressed(KeyCode::Space) {
        if *player.play {
            player.pause();
            // This is the key -- when you pause sample playback, make sure
            // you also pause any active reverbs!
            reverb.pause = true;
        } else {
            player.play();
            reverb.pause = false;
        }
    }
}

fn adjust_room_size(keys: Res<ButtonInput<KeyCode>>, mut reverb: Single<&mut FreeverbNode>) {
    if keys.just_pressed(KeyCode::ArrowRight) {
        reverb.room_size = (reverb.room_size + 0.1).min(0.9);
    } else if keys.just_pressed(KeyCode::ArrowLeft) {
        reverb.room_size = (reverb.room_size - 0.1).max(0.0);
    }
}

// UI code //
#[derive(Component, Default, Clone)]
struct PlaybackItem;

#[derive(Component, Default, Clone)]
struct RoomSizeItem;

fn set_up_ui(mut commands: Commands) {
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
            Text::new("Reverb Tails")
            TextFont {
                font_size: FontSize::Px(32.0),
            }
            --
            Text::new(
                "Use the arrow keys to adjust the room size.\nUse the spacebar to toggle playback.\
                \nNotice how the reverb doesn't ring out when the playback is paused."
            )
            TextLayout {
                justify: Justify::Center,
            }
            --
            Node {
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: vh(2.0),
            }
            Children [
                Text::new("Playback:")
                PlaybackItem
                --
                Text::new("Room Size:")
                RoomSizeItem
            ]
        ]
    });
}

fn set_playback(
    player: Single<&PlaybackSettings, Changed<PlaybackSettings>>,
    mut item: Single<&mut Text, With<PlaybackItem>>,
) {
    let state = if *player.play { "Playing" } else { "Paused" };
    item.0 = format!("Playback: {state}");
}

fn set_room_size(
    reverb: Single<&FreeverbNode, Changed<FreeverbNode>>,
    mut item: Single<&mut Text, With<RoomSizeItem>>,
) {
    item.0 = format!("Room Size: {:.2}", reverb.room_size);
}
