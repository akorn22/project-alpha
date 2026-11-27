//! The screens after a fight: ship destroyed, area clear.

use alpha_content::ContentDb;
use alpha_content::id::ScenarioId;
use bevy::prelude::*;

use super::{
    MenuClick, MenuCursor, SelectedScenario, confirmed, navigate, spawn_hint, spawn_root, spawn_row,
};
use crate::campaign::CampaignBattle;
use crate::content::GameContent;
use crate::render::style;
use crate::ship::arena::RunStats;
use crate::ship::{Health, PlayerShip, ShipSystems};
use crate::state::AppState;
use crate::ui::kit::{self, GOOD};

pub(super) struct ResultPlugin;

impl Plugin for ResultPlugin {
    fn build(&self, app: &mut App) {
        // A fight that began on the campaign map is resolved there instead.
        app.add_systems(
            OnEnter(AppState::Dead),
            setup.run_if(not(resource_exists::<CampaignBattle>)),
        )
        .add_systems(
            OnEnter(AppState::Victory),
            setup.run_if(not(resource_exists::<CampaignBattle>)),
        )
        .add_systems(Update, update.run_if(in_result))
        .add_systems(Update, update_run_stats.run_if(in_state(AppState::Combat)));
    }
}

const ITEMS: [&str; 5] = [
    "Retry",
    "Refit fleet",
    "Next scenario",
    "Scenario select",
    "Main menu",
];

fn in_result(state: Res<State<AppState>>) -> bool {
    matches!(state.get(), AppState::Dead | AppState::Victory)
}

fn setup(
    mut commands: Commands,
    state: Res<State<AppState>>,
    mut cursor: ResMut<MenuCursor>,
    run: Option<Res<RunStats>>,
) {
    cursor.0 = 0;
    let dead = *state.get() == AppState::Dead;
    let run = run.as_deref();
    let structure = if dead {
        0.0
    } else {
        run.map_or(0.0, |info| info.structure)
    };
    let structure_max = run.map_or(0.0, |info| info.structure_max);
    let offline = run.map(|info| info.offline.join(", ")).unwrap_or_default();
    let rows = [
        (
            "Time",
            format!("{:.1} s", run.map_or(0.0, |info| info.elapsed)),
        ),
        ("Structure", format!("{structure:.0} / {structure_max:.0}")),
        (
            "Hostiles at start",
            run.map_or(0, |info| info.hostiles_start).to_string(),
        ),
        (
            "Systems offline",
            if offline.is_empty() {
                "none".to_owned()
            } else {
                offline
            },
        ),
    ];
    let root = spawn_root(&mut commands, *state.get());
    commands.entity(root).with_children(|root| {
        let (heading, color) = if dead {
            ("SHIP DESTROYED", style::DANGER)
        } else {
            ("AREA CLEAR", GOOD)
        };
        root.spawn(kit::label(heading, kit::size::WORDMARK - 8.0, color));
        let (mut node, background, outline) = kit::panel();
        node.width = px(420.0);
        node.max_width = percent(100.0);
        root.spawn((node, background, outline))
            .with_children(|panel| {
                kit::card(panel, "DEBRIEF", |card| {
                    for (name, value) in rows {
                        kit::fact_row(card, name, value);
                    }
                });
                for (index, item) in ITEMS.iter().enumerate() {
                    spawn_row(panel, index, item);
                }
            });
        spawn_hint(
            root,
            "Up/Down or mouse to choose  |  Enter or click to confirm  |  Esc menu",
        );
    });
}

fn update(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut click: ResMut<MenuClick>,
    mut next: ResMut<NextState<AppState>>,
    content: Option<Res<GameContent>>,
    mut selected: ResMut<SelectedScenario>,
) {
    navigate(&keys, &mut cursor, ITEMS.len());
    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
        return;
    }
    if !confirmed(&keys, &mut cursor, &mut click) {
        return;
    }
    match cursor.0 {
        0 => next.set(AppState::Restart),
        1 => next.set(AppState::Hangar),
        2 => {
            if let Some(content) = &content
                && let Some(next_id) = next_scenario(content.db(), selected.0.as_ref())
            {
                selected.0 = Some(next_id);
            }
            next.set(AppState::Hangar);
        }
        3 => next.set(AppState::ScenarioSelect),
        4 => next.set(AppState::MainMenu),
        _ => {}
    }
}

fn next_scenario(db: &ContentDb, current: Option<&ScenarioId>) -> Option<ScenarioId> {
    let ids: Vec<ScenarioId> = db.scenarios().map(|scenario| scenario.id.clone()).collect();
    next_scenario_id(&ids, current)
}

fn next_scenario_id(ids: &[ScenarioId], current: Option<&ScenarioId>) -> Option<ScenarioId> {
    if ids.is_empty() {
        return None;
    }
    let index = current
        .and_then(|current| ids.iter().position(|id| id == current))
        .map_or(0, |index| (index + 1) % ids.len());
    ids.get(index).cloned()
}

fn update_run_stats(
    time: Res<Time<Real>>,
    mut stats: ResMut<RunStats>,
    player: Query<(&Health, &ShipSystems), With<PlayerShip>>,
) {
    stats.elapsed += time.delta_secs();
    if let Ok((health, systems)) = player.single() {
        stats.structure = health.structure.current;
        stats.structure_max = health.structure.max;
        stats.offline = systems
            .offline_names()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> Vec<ScenarioId> {
        ["base.scenario.a", "base.scenario.b", "example.scenario.c"]
            .iter()
            .map(|id| ScenarioId::new(*id).unwrap())
            .collect()
    }

    #[test]
    fn next_scenario_wraps_and_handles_missing_current() {
        let ids = ids();
        assert_eq!(
            next_scenario_id(&ids, Some(&ids[0])).as_ref(),
            Some(&ids[1])
        );
        assert_eq!(
            next_scenario_id(&ids, Some(&ids[2])).as_ref(),
            Some(&ids[0])
        );
        assert_eq!(next_scenario_id(&ids, None).as_ref(), Some(&ids[0]));
        assert!(next_scenario_id(&[], None).is_none());
    }
}
