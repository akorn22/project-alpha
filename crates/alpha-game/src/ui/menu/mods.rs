//! The read-only list of loaded mods.

use bevy::prelude::*;

use super::{MenuClick, MenuCursor, confirmed, spawn_heading, spawn_hint, spawn_root, spawn_row};
use crate::content::GameContent;
use crate::state::AppState;
use crate::ui::kit::{self, BAD, DIM, GOOD, VALUE, label};

pub(super) struct ModsPlugin;

impl Plugin for ModsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::ModsInfo), setup)
            .add_systems(Update, update.run_if(in_state(AppState::ModsInfo)));
    }
}

fn setup(mut commands: Commands, mut cursor: ResMut<MenuCursor>, content: Res<GameContent>) {
    cursor.0 = 0;
    let root = spawn_root(&mut commands, AppState::ModsInfo);
    commands.entity(root).with_children(|root| {
        spawn_heading(root, "LOADED MODS", kit::size::TITLE);
        let (mut node, background, outline) = kit::panel();
        node.width = px(560.0);
        node.max_width = percent(100.0);
        root.spawn((node, background, outline))
            .with_children(|panel| {
                for info in content.db().mods() {
                    kit::card(
                        panel,
                        &format!("{}  v{}", info.manifest.name, info.manifest.version),
                        |card| {
                            card.spawn(label(info.manifest.id.to_string(), kit::size::SMALL, DIM));
                            if !info.manifest.description.is_empty() {
                                card.spawn(label(
                                    info.manifest.description.clone(),
                                    kit::size::BODY,
                                    VALUE,
                                ));
                            }
                        },
                    );
                }
                if content.report.has_errors() {
                    panel.spawn(label(
                        format!(
                            "{} content error(s); see the log.",
                            content.report.errors.len()
                        ),
                        kit::size::BODY,
                        BAD,
                    ));
                } else {
                    panel.spawn(label(
                        "Content loaded without errors.",
                        kit::size::BODY,
                        GOOD,
                    ));
                }
                spawn_row(panel, 0, "Back");
            });
        spawn_hint(root, "Enter, click or Esc to go back");
    });
}

fn update(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut click: ResMut<MenuClick>,
    mut next: ResMut<NextState<AppState>>,
) {
    if keys.just_pressed(KeyCode::Escape) || confirmed(&keys, &mut cursor, &mut click) {
        next.set(AppState::MainMenu);
    }
}
