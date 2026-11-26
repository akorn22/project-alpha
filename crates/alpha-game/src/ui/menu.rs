//! Title screen, scenario picker, settings, mods list and result screens.
//!
//! These screens are intentionally keyboard-driven for now: up/down/W/S to
//! choose, Enter to confirm, Esc to go back. That keeps the loop usable without
//! an art/UI pass and avoids coupling menu interaction to combat input.

use alpha_content::ContentDb;
use alpha_content::id::ScenarioId;
use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::text::FontSize;
use bevy::window::{MonitorSelection, PrimaryWindow, WindowMode};
use std::fmt::Write as _;

use crate::content::GameContent;
use crate::render::camera::ShakeSetting;
use crate::render::fx::FxQuality;
use crate::ship::arena::RunStats;
use crate::ship::{Health, PlayerShip, ShipSystems};
use crate::state::AppState;

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SelectedScenario>()
            .init_resource::<GameSettings>()
            .init_resource::<MenuCursor>()
            .add_systems(OnEnter(AppState::MainMenu), setup_main_menu)
            .add_systems(OnEnter(AppState::ScenarioSelect), setup_scenario_select)
            .add_systems(OnEnter(AppState::Settings), setup_settings)
            .add_systems(OnEnter(AppState::ModsInfo), setup_mods)
            .add_systems(OnEnter(AppState::Dead), setup_result_dead)
            .add_systems(OnEnter(AppState::Victory), setup_result_victory)
            .add_systems(Update, main_menu.run_if(in_state(AppState::MainMenu)))
            .add_systems(
                Update,
                scenario_select.run_if(in_state(AppState::ScenarioSelect)),
            )
            .add_systems(Update, settings.run_if(in_state(AppState::Settings)))
            .add_systems(Update, mods.run_if(in_state(AppState::ModsInfo)))
            .add_systems(Update, result_screen.run_if(in_result))
            .add_systems(Update, update_run_stats.run_if(in_state(AppState::Combat)));
    }
}

/// The scenario launched by the next `Combat` state.
#[derive(Resource, Debug, Clone, Default)]
pub struct SelectedScenario(pub Option<ScenarioId>);

/// Placeholder settings. Master volume has no audio consumer yet; fullscreen is
/// applied immediately.
#[derive(Resource, Debug, Clone)]
pub struct GameSettings {
    pub fullscreen: bool,
    pub master_volume: f32,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            fullscreen: false,
            master_volume: 0.8,
        }
    }
}

#[derive(Resource, Debug, Default)]
struct MenuCursor(usize);

#[derive(Component)]
struct MenuText;

fn spawn_screen(commands: &mut Commands, state: AppState) {
    commands
        .spawn((
            Name::new("menu screen"),
            Node {
                width: percent(100.0),
                height: percent(100.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                padding: UiRect::all(px(24.0)),
                ..default()
            },
            DespawnOnExit(state),
        ))
        .with_children(|root| {
            root.spawn((
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(18.0),
                    ..default()
                },
                TextColor(Color::srgb(0.8, 0.9, 1.0)),
                TextLayout::justify(Justify::Center),
                MenuText,
            ));
        });
}

fn set_screen(text: &mut Text, title: &str, items: &[String], selected: usize, footer: &str) {
    let mut out = String::new();
    let _ = writeln!(out, "{title}\n");
    for (index, item) in items.iter().enumerate() {
        let marker = if index == selected { ">" } else { " " };
        let _ = writeln!(out, "{marker} {item}");
    }
    if !footer.is_empty() {
        let _ = writeln!(out, "\n{footer}");
    }
    text.0 = out;
}

fn navigate(keys: &ButtonInput<KeyCode>, cursor: &mut MenuCursor, len: usize) {
    if len == 0 {
        cursor.0 = 0;
        return;
    }
    if keys.just_pressed(KeyCode::ArrowUp) || keys.just_pressed(KeyCode::KeyW) {
        cursor.0 = (cursor.0 + len - 1) % len;
    }
    if keys.just_pressed(KeyCode::ArrowDown) || keys.just_pressed(KeyCode::KeyS) {
        cursor.0 = (cursor.0 + 1) % len;
    }
    cursor.0 = cursor.0.min(len - 1);
}

fn confirm(keys: &ButtonInput<KeyCode>) -> bool {
    keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter)
}

fn setup_main_menu(mut commands: Commands, mut cursor: ResMut<MenuCursor>) {
    cursor.0 = 0;
    spawn_screen(&mut commands, AppState::MainMenu);
}

fn main_menu(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut next: ResMut<NextState<AppState>>,
    mut commands: Commands,
    content: Option<Res<GameContent>>,
    mut text: Query<&mut Text, With<MenuText>>,
) {
    let items = ["New game", "Mods", "Settings", "Quit"]
        .map(String::from)
        .to_vec();
    navigate(&keys, &mut cursor, items.len());

    let footer = content.as_ref().map_or_else(
        || "No content loaded. F5 to retry.".to_owned(),
        |content| {
            let stats = content.db().stats();
            format!(
                "{} mod(s) | {} ship(s) | {} scenario(s)\nUp/Down select | Enter confirm | F5 reload",
                stats.mods, stats.ships, stats.scenarios
            )
        },
    );
    if let Ok(mut text) = text.single_mut() {
        set_screen(&mut text, "PROJECT ALPHA", &items, cursor.0, &footer);
    }

    if !confirm(&keys) {
        return;
    }
    match cursor.0 {
        0 => next.set(AppState::ScenarioSelect),
        1 => next.set(AppState::ModsInfo),
        2 => next.set(AppState::Settings),
        3 => {
            commands.write_message(AppExit::Success);
        }
        _ => {}
    }
}

fn setup_scenario_select(mut commands: Commands, mut cursor: ResMut<MenuCursor>) {
    cursor.0 = 0;
    spawn_screen(&mut commands, AppState::ScenarioSelect);
}

fn scenario_select(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut selected: ResMut<SelectedScenario>,
    content: Res<GameContent>,
    mut next: ResMut<NextState<AppState>>,
    mut text: Query<&mut Text, With<MenuText>>,
) {
    let db = content.db();
    let scenarios: Vec<_> = db.scenarios().collect();
    navigate(&keys, &mut cursor, scenarios.len());

    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
        return;
    }

    let items: Vec<String> = scenarios
        .iter()
        .map(|scenario| {
            format!(
                "{}  [{}]  ({})",
                scenario.name,
                scenario.id,
                scenario.difficulty.label()
            )
        })
        .collect();

    let footer = scenarios.get(cursor.0).map_or_else(
        || "No scenarios loaded. F5 to reload mods.".to_owned(),
        |scenario| {
            let arena = scenario.arena.unwrap_or(Vec2::new(3200.0, 2000.0));
            let ship = db
                .ship(&scenario.player.ship)
                .map_or_else(|| "unknown hull".to_owned(), |ship| ship.name.clone());
            format!(
                "{}\n\nArena: {:.0} x {:.0}\nPlayer: {} with {} fitted module(s)\nAllies: {} | Hostiles: {}\n\nEnter refit fleet | Esc back",
                scenario.description,
                arena.x,
                arena.y,
                ship,
                scenario.player.loadout.len(),
                scenario.allies.len(),
                scenario.hostiles.len()
            )
        },
    );

    if let Ok(mut text) = text.single_mut() {
        set_screen(&mut text, "SELECT SCENARIO", &items, cursor.0, &footer);
    }

    if confirm(&keys)
        && let Some(scenario) = scenarios.get(cursor.0)
    {
        selected.0 = Some(scenario.id.clone());
        next.set(AppState::Hangar);
    }
}

fn setup_settings(mut commands: Commands, mut cursor: ResMut<MenuCursor>) {
    cursor.0 = 0;
    spawn_screen(&mut commands, AppState::Settings);
}

#[allow(clippy::too_many_arguments)]
fn settings(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut settings: ResMut<GameSettings>,
    mut quality: ResMut<FxQuality>,
    mut shake: ResMut<ShakeSetting>,
    mut next: ResMut<NextState<AppState>>,
    mut window: Query<&mut Window, With<PrimaryWindow>>,
    mut text: Query<&mut Text, With<MenuText>>,
) {
    let items = vec![
        format!(
            "Fullscreen: {}",
            if settings.fullscreen { "ON" } else { "OFF" }
        ),
        format!("Master volume: {:.0}%", settings.master_volume * 100.0),
        format!(
            "Effects quality: {}",
            match *quality {
                FxQuality::High => "HIGH",
                FxQuality::Low => "LOW",
            }
        ),
        format!("Camera shake: {}", if shake.0 { "ON" } else { "OFF" }),
        "Input rebinding: coming later".to_owned(),
        "Back".to_owned(),
    ];
    navigate(&keys, &mut cursor, items.len());

    if cursor.0 == 1 {
        if keys.just_pressed(KeyCode::ArrowLeft) || keys.just_pressed(KeyCode::KeyA) {
            settings.master_volume = (settings.master_volume - 0.1).max(0.0);
        }
        if keys.just_pressed(KeyCode::ArrowRight) || keys.just_pressed(KeyCode::KeyD) {
            settings.master_volume = (settings.master_volume + 0.1).min(1.0);
        }
    }

    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
        return;
    }

    if confirm(&keys) {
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
            2 => {
                *quality = match *quality {
                    FxQuality::High => FxQuality::Low,
                    FxQuality::Low => FxQuality::High,
                };
            }
            3 => shake.0 = !shake.0,
            5 => next.set(AppState::MainMenu),
            _ => {}
        }
    }

    if let Ok(mut text) = text.single_mut() {
        set_screen(
            &mut text,
            "SETTINGS",
            &items,
            cursor.0,
            "Up/Down select | Left/Right volume | Enter toggle | Esc back\nAudio is not wired up yet. Effects quality low turns bloom off and thins sparks.",
        );
    }
}

fn setup_mods(mut commands: Commands) {
    spawn_screen(&mut commands, AppState::ModsInfo);
}

fn mods(
    keys: Res<ButtonInput<KeyCode>>,
    content: Res<GameContent>,
    mut next: ResMut<NextState<AppState>>,
    mut text: Query<&mut Text, With<MenuText>>,
) {
    let mut body = String::new();
    for info in content.db().mods() {
        let _ = writeln!(
            body,
            "{}  v{}  [{}]",
            info.manifest.name, info.manifest.version, info.manifest.id
        );
        if !info.manifest.description.is_empty() {
            let _ = writeln!(body, "  {}", info.manifest.description);
        }
    }
    if content.report.has_errors() {
        let _ = writeln!(
            body,
            "\n{} content error(s); see the log.",
            content.report.errors.len()
        );
    } else {
        body.push_str("\nContent loaded without errors.");
    }

    if let Ok(mut text) = text.single_mut() {
        set_screen(
            &mut text,
            "LOADED MODS",
            &[],
            usize::MAX,
            &format!("{body}\n\nEnter/Esc back"),
        );
    }

    if keys.just_pressed(KeyCode::Escape)
        || keys.just_pressed(KeyCode::Enter)
        || keys.just_pressed(KeyCode::NumpadEnter)
    {
        next.set(AppState::MainMenu);
    }
}

fn setup_result_dead(mut commands: Commands, mut cursor: ResMut<MenuCursor>) {
    cursor.0 = 0;
    spawn_screen(&mut commands, AppState::Dead);
}

fn setup_result_victory(mut commands: Commands, mut cursor: ResMut<MenuCursor>) {
    cursor.0 = 0;
    spawn_screen(&mut commands, AppState::Victory);
}

#[allow(clippy::too_many_arguments)]
fn result_screen(
    state: Res<State<AppState>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut next: ResMut<NextState<AppState>>,
    content: Option<Res<GameContent>>,
    run: Option<Res<RunStats>>,
    mut selected: ResMut<SelectedScenario>,
    mut text: Query<&mut Text, With<MenuText>>,
) {
    let items = [
        "Retry",
        "Refit fleet",
        "Next scenario",
        "Scenario select",
        "Main menu",
    ]
    .map(String::from)
    .to_vec();
    navigate(&keys, &mut cursor, items.len());

    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
        return;
    }

    let dead = *state.get() == AppState::Dead;
    let title = if dead { "SHIP DESTROYED" } else { "AREA CLEAR" };
    let run_info = run.as_ref();
    let structure = if dead {
        0.0
    } else {
        run_info.map_or(0.0, |info| info.structure)
    };
    let structure_max = run_info.map_or(0.0, |info| info.structure_max);
    let elapsed = run_info.map_or(0.0, |info| info.elapsed);
    let offline = run_info.map_or_else(String::new, |info| info.offline.join(", "));
    let hostiles = run_info.map_or(0, |info| info.hostiles_start);
    let offline = if offline.is_empty() {
        "none".to_owned()
    } else {
        offline
    };
    let footer = format!(
        "Time: {elapsed:.1}s\nStructure: {structure:.0} / {structure_max:.0}\nHostiles at start: {hostiles}\nSystems offline: {offline}\n\nEnter confirm | Esc menu"
    );

    if let Ok(mut text) = text.single_mut() {
        set_screen(&mut text, title, &items, cursor.0, &footer);
    }

    if !confirm(&keys) {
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

fn in_result(state: Res<State<AppState>>) -> bool {
    matches!(state.get(), AppState::Dead | AppState::Victory)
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
