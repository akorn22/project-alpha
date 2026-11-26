//! The scenario picker: the list on the left, the selected scenario's card on
//! the right.

use alpha_content::ContentDb;
use alpha_content::defs::{Difficulty, ScenarioDef};
use bevy::prelude::*;

use super::{
    MenuClick, MenuCursor, SelectedScenario, confirmed, navigate, spawn_heading, spawn_hint,
    spawn_root, spawn_row_with,
};
use crate::content::GameContent;
use crate::render::style;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, VALUE, label};

pub(super) struct ScenarioPlugin;

impl Plugin for ScenarioPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::ScenarioSelect), setup)
            .add_systems(Update, update.run_if(in_state(AppState::ScenarioSelect)));
    }
}

/// The card that shows the selected scenario; rebuilt when the cursor moves.
#[derive(Component)]
struct DetailCard {
    shown: Option<usize>,
}

fn difficulty_color(difficulty: Difficulty) -> Color {
    match difficulty {
        Difficulty::Easy => kit::GOOD,
        Difficulty::Normal => style::ACCENT,
        Difficulty::Hard => style::WARNING,
    }
}

/// The facts on a scenario's card, as name and value.
fn facts(db: &ContentDb, scenario: &ScenarioDef) -> Vec<(&'static str, String)> {
    let arena = scenario.arena.unwrap_or(Vec2::new(3200.0, 2000.0));
    let hull_name = |id: &alpha_content::id::ShipId| {
        db.ship(id)
            .map_or_else(|| "unknown hull".to_owned(), |ship| ship.name.clone())
    };
    vec![
        ("Your ship", hull_name(&scenario.player.ship)),
        ("Fitted modules", scenario.player.loadout.len().to_string()),
        (
            "Allies",
            fleet_text(scenario.allies.iter().map(|spawn| hull_name(&spawn.ship))),
        ),
        (
            "Hostiles",
            fleet_text(scenario.hostiles.iter().map(|spawn| hull_name(&spawn.ship))),
        ),
        ("Arena", format!("{:.0} x {:.0}", arena.x, arena.y)),
    ]
}

fn fleet_text(names: impl Iterator<Item = String>) -> String {
    let text = kit::counted_list(names);
    if text.is_empty() {
        "none".to_owned()
    } else {
        text
    }
}

fn setup(mut commands: Commands, mut cursor: ResMut<MenuCursor>, content: Res<GameContent>) {
    cursor.0 = 0;
    let db = content.db();
    let root = spawn_root(&mut commands, AppState::ScenarioSelect);
    commands.entity(root).with_children(|root| {
        spawn_heading(root, "SELECT SCENARIO", kit::size::TITLE);
        root.spawn(Node {
            flex_direction: FlexDirection::Row,
            column_gap: px(16.0),
            align_items: AlignItems::FlexStart,
            justify_content: JustifyContent::Center,
            // On a narrow window the card wraps below the list.
            flex_wrap: FlexWrap::Wrap,
            row_gap: px(16.0),
            width: percent(100.0),
            ..default()
        })
        .with_children(|columns| {
            let (mut node, background, outline) = kit::panel();
            node.width = px(380.0);
            node.max_width = percent(100.0);
            node.row_gap = px(5.0);
            columns
                .spawn((node, background, outline))
                .with_children(|list| {
                    if db.scenarios().next().is_none() {
                        list.spawn(label(
                            "No scenarios loaded. F5 to reload mods.",
                            kit::size::BODY,
                            DIM,
                        ));
                    }
                    for (index, scenario) in db.scenarios().enumerate() {
                        let color = difficulty_color(scenario.difficulty);
                        spawn_row_with(list, index, &scenario.name, |row| {
                            row.spawn(kit::badge(scenario.difficulty.label(), color));
                        });
                    }
                });
            let (mut node, background, outline) = kit::panel();
            node.width = px(440.0);
            node.max_width = percent(100.0);
            node.min_width = px(0.0);
            node.min_height = px(300.0);
            columns.spawn((node, background, outline, DetailCard { shown: None }));
        });
        spawn_hint(
            root,
            "Up/Down or mouse to choose  |  Enter or click to refit  |  Esc back",
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn update(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut click: ResMut<MenuClick>,
    mut selected: ResMut<SelectedScenario>,
    content: Res<GameContent>,
    mut next: ResMut<NextState<AppState>>,
    mut commands: Commands,
    mut card: Query<(Entity, &mut DetailCard)>,
    mut images: ResMut<Assets<Image>>,
    mut icons: Local<std::collections::HashMap<String, Handle<Image>>>,
) {
    let db = content.db();
    let scenarios: Vec<_> = db.scenarios().collect();
    navigate(&keys, &mut cursor, scenarios.len());

    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
        return;
    }

    if let Ok((entity, mut card)) = card.single_mut()
        && card.shown != Some(cursor.0)
        && let Some(scenario) = scenarios.get(cursor.0)
    {
        card.shown = Some(cursor.0);
        let rows = facts(db, scenario);
        let color = difficulty_color(scenario.difficulty);
        // The silhouette of the ship you will fly, in its faction colour.
        let icon = db.ship(&scenario.player.ship).map(|hull| {
            icons
                .entry(format!(
                    "{}/{:?}",
                    hull.id,
                    scenario.player.faction.as_ref().map(ToString::to_string)
                ))
                .or_insert_with(|| {
                    let faction = db.faction_color(scenario.player.faction.as_ref());
                    let tint = Color::srgb_u8(faction[0], faction[1], faction[2]);
                    images.add(crate::render::hull_icon::hull_icon(hull, tint, 112))
                })
                .clone()
        });
        commands
            .entity(entity)
            .despawn_children()
            .with_children(|card| {
                card.spawn(Node {
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    ..default()
                })
                .with_children(|head| {
                    head.spawn(label(scenario.name.clone(), kit::size::TITLE, VALUE));
                    head.spawn(kit::badge(scenario.difficulty.label(), color));
                });
                card.spawn(Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(14.0),
                    ..default()
                })
                .with_children(|about| {
                    if let Some(icon) = icon {
                        about.spawn((
                            Node {
                                width: px(84.0),
                                height: px(84.0),
                                flex_shrink: 0.0,
                                ..default()
                            },
                            ImageNode::new(icon),
                        ));
                    }
                    about.spawn((
                        label(scenario.description.clone(), kit::size::BODY, DIM),
                        Node {
                            flex_grow: 1.0,
                            flex_basis: px(0.0),
                            ..default()
                        },
                    ));
                });
                card.spawn(kit::divider());
                for (name, value) in rows {
                    kit::fact_row(card, name, value);
                }
            });
    }

    if confirmed(&keys, &mut cursor, &mut click)
        && let Some(scenario) = scenarios.get(cursor.0)
    {
        selected.0 = Some(scenario.id.clone());
        next.set(AppState::Hangar);
    }
}
