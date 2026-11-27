//! The title screen.

use bevy::app::AppExit;
use bevy::prelude::*;

use super::{
    MenuClick, MenuCursor, confirmed, navigate, spawn_heading, spawn_hint, spawn_root, spawn_row,
};
use crate::content::GameContent;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, label};

pub(super) struct MainMenuPlugin;

impl Plugin for MainMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::MainMenu), setup)
            .add_systems(Update, update.run_if(in_state(AppState::MainMenu)));
    }
}

const ITEMS: [&str; 5] = [
    "New game",
    "Campaign (prototype)",
    "Mods",
    "Settings",
    "Quit",
];

fn setup(
    mut commands: Commands,
    mut cursor: ResMut<MenuCursor>,
    content: Option<Res<GameContent>>,
) {
    cursor.0 = 0;
    let summary = content.as_ref().map_or_else(
        || "No content loaded. F5 to retry.".to_owned(),
        |content| {
            let stats = content.db().stats();
            format!(
                "{} mod(s)  |  {} ship(s)  |  {} scenario(s)",
                stats.mods, stats.ships, stats.scenarios
            )
        },
    );
    let root = spawn_root(&mut commands, AppState::MainMenu);
    commands.entity(root).with_children(|root| {
        spawn_heading(root, "PROJECT ALPHA", kit::size::WORDMARK);
        root.spawn(label("ship-to-ship combat in the dark", 13.0, DIM));
        let (mut node, background, outline) = kit::panel();
        node.width = px(340.0);
        node.max_width = percent(100.0);
        node.row_gap = px(6.0);
        node.margin = UiRect::top(px(12.0));
        root.spawn((node, background, outline))
            .with_children(|panel| {
                for (index, item) in ITEMS.iter().enumerate() {
                    spawn_row(panel, index, item);
                }
            });
        root.spawn(label(summary, kit::size::SMALL, DIM));
        spawn_hint(
            root,
            "Up/Down or mouse to choose  |  Enter or click to confirm  |  F5 reload",
        );
    });
}

fn update(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut click: ResMut<MenuClick>,
    mut next: ResMut<NextState<AppState>>,
    mut commands: Commands,
) {
    navigate(&keys, &mut cursor, ITEMS.len());
    if !confirmed(&keys, &mut cursor, &mut click) {
        return;
    }
    match cursor.0 {
        0 => next.set(AppState::ScenarioSelect),
        1 => next.set(AppState::Campaign),
        2 => next.set(AppState::ModsInfo),
        3 => next.set(AppState::Settings),
        4 => {
            commands.write_message(AppExit::Success);
        }
        _ => {}
    }
}
