//! Window, effects and audio settings.

use bevy::prelude::*;
use bevy::window::{MonitorSelection, PrimaryWindow, WindowMode};

use super::{
    MenuClick, MenuCursor, confirmed, navigate, spawn_heading, spawn_hint, spawn_root,
    spawn_row_with,
};
use crate::render::camera::ShakeSetting;
use crate::render::fx::FxQuality;
use crate::state::AppState;
use crate::ui::kit::{self, ACCENT, DIM, label};
use crate::ui_scale::UiSize;

/// Placeholder settings. Master volume has no audio consumer yet; fullscreen is
/// applied immediately.
#[derive(Resource, Debug, Clone)]
pub struct GameSettings {
    pub fullscreen: bool,
    pub master_volume: f32,
    pub ui_size: UiSize,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            fullscreen: false,
            master_volume: 0.8,
            ui_size: UiSize::default(),
        }
    }
}

/// Where Esc and "Back" lead from the settings screen: the title screen, or the
/// campaign when it was opened from the escape menu.
#[derive(Resource)]
pub(super) struct SettingsReturn(pub AppState);

impl Default for SettingsReturn {
    fn default() -> Self {
        Self(AppState::MainMenu)
    }
}

pub(super) struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SettingsReturn>()
            .add_systems(OnEnter(AppState::Settings), setup)
            .add_systems(
                Update,
                (update, show_values.after(update)).run_if(in_state(AppState::Settings)),
            );
    }
}

const NAMES: [&str; 7] = [
    "Fullscreen",
    "Master volume",
    "UI size",
    "Effects quality",
    "Camera shake",
    "Input rebinding",
    "Back",
];

/// The value text of a settings row.
#[derive(Component)]
struct Value(usize);

fn on_off(on: bool) -> &'static str {
    if on { "ON" } else { "OFF" }
}

fn setup(mut commands: Commands, mut cursor: ResMut<MenuCursor>) {
    cursor.0 = 0;
    let root = spawn_root(&mut commands, AppState::Settings);
    commands.entity(root).with_children(|root| {
        spawn_heading(root, "SETTINGS", kit::size::TITLE);
        let (mut node, background, outline) = kit::panel();
        node.width = px(440.0);
        node.max_width = percent(100.0);
        node.row_gap = px(5.0);
        root.spawn((node, background, outline)).with_children(|panel| {
            for (index, name) in NAMES.iter().enumerate() {
                spawn_row_with(panel, index, name, |row| {
                    row.spawn((label("", kit::size::BODY + 1.0, ACCENT), Value(index)));
                });
            }
        });
        spawn_hint(
            root,
            "Up/Down or mouse to choose  |  Left/Right volume or size  |  Enter or click to change  |  Esc back",
        );
        root.spawn(label(
            "Audio is not wired up yet. Effects quality low turns bloom off and thins sparks.",
            kit::size::SMALL,
            DIM,
        ));
    });
}

#[allow(clippy::too_many_arguments)]
fn update(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut click: ResMut<MenuClick>,
    mut settings: ResMut<GameSettings>,
    mut quality: ResMut<FxQuality>,
    mut shake: ResMut<ShakeSetting>,
    mut next: ResMut<NextState<AppState>>,
    mut back: ResMut<SettingsReturn>,
    mut window: Query<&mut Window, With<PrimaryWindow>>,
) {
    navigate(&keys, &mut cursor, NAMES.len());

    let left = keys.just_pressed(KeyCode::ArrowLeft) || keys.just_pressed(KeyCode::KeyA);
    let right = keys.just_pressed(KeyCode::ArrowRight) || keys.just_pressed(KeyCode::KeyD);
    if cursor.0 == 1 {
        if left {
            settings.master_volume = (settings.master_volume - 0.1).max(0.0);
        }
        if right {
            settings.master_volume = (settings.master_volume + 0.1).min(1.0);
        }
    }
    if cursor.0 == 2 {
        if left {
            settings.ui_size = settings.ui_size.previous();
        }
        if right {
            settings.ui_size = settings.ui_size.next();
        }
    }

    if keys.just_pressed(KeyCode::Escape) {
        next.set(leave(&mut back));
        return;
    }

    if !confirmed(&keys, &mut cursor, &mut click) {
        return;
    }
    match cursor.0 {
        0 => {
            settings.fullscreen = !settings.fullscreen;
            if let Ok(mut window) = window.single_mut() {
                window.mode = if settings.fullscreen {
                    WindowMode::BorderlessFullscreen(MonitorSelection::Primary)
                } else {
                    WindowMode::Windowed
                };
            }
        }
        1 => {
            settings.master_volume += 0.1;
            if settings.master_volume > 1.0 {
                settings.master_volume = 0.0;
            }
        }
        2 => settings.ui_size = settings.ui_size.next(),
        3 => {
            *quality = match *quality {
                FxQuality::High => FxQuality::Low,
                FxQuality::Low => FxQuality::High,
            };
        }
        4 => shake.0 = !shake.0,
        6 => next.set(leave(&mut back)),
        _ => {}
    }
}

/// The state to go back to, which is the title screen again afterwards.
fn leave(back: &mut SettingsReturn) -> AppState {
    std::mem::replace(&mut back.0, AppState::MainMenu)
}

fn show_values(
    settings: Res<GameSettings>,
    quality: Res<FxQuality>,
    shake: Res<ShakeSetting>,
    mut values: Query<(&Value, &mut Text)>,
) {
    for (value, mut text) in &mut values {
        text.0 = match value.0 {
            0 => on_off(settings.fullscreen).to_owned(),
            1 => format!("{:.0}%", settings.master_volume * 100.0),
            2 => settings.ui_size.label().to_owned(),
            3 => match *quality {
                FxQuality::High => "HIGH",
                FxQuality::Low => "LOW",
            }
            .to_owned(),
            4 => on_off(shake.0).to_owned(),
            5 => "coming later".to_owned(),
            _ => String::new(),
        };
    }
}
