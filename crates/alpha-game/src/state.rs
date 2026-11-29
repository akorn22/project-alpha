//! App states and the orthogonal pause flag.
//!
//! `Paused` is not a state on purpose: pausing must not tear down the arena or
//! re-run its `OnEnter`, it only stops the gameplay systems. States are used
//! for things that really change what is on screen.
//!
//! Flow:
//!
//! ```text
//! Boot ──▶ Reload ──▶ MainMenu ──▶ ScenarioSelect ──▶ Hangar ──▶ Combat
//!            ▲                                         ▲            │
//!            │                                         │        Dead/Victory
//!            └── F5 ───────────────────────────────────┴── Refit ──┘
//!                                                         R ──▶ Restart ──▶ Combat
//!
//! MainMenu ──▶ Campaign (flying a generated system; Esc returns)
//! ```

use bevy::prelude::*;

use crate::ship::fleet::Tactical;
use crate::ship::flight::AutoStabilize;

#[derive(States, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AppState {
    /// Shown when content failed to load. F5 retries.
    #[default]
    Boot,
    /// Loads (or reloads) mods, then goes to the main menu or back to `Boot`.
    Reload,
    /// Title screen: new game, mods, settings, quit.
    MainMenu,
    /// Pick a scenario from all loaded mods.
    ScenarioSelect,
    /// Fleet refit: edit the loadout of every player-side ship in the scenario.
    /// Hulls are fixed by the scenario; modules are not.
    Hangar,
    /// Window/audio/input placeholders.
    Settings,
    /// The saved campaigns, to load one.
    LoadGame,
    /// Read-only list of loaded mods.
    ModsInfo,
    Combat,
    /// The campaign: flying around a generated star system.
    Campaign,
    /// Player died; overlay, R restarts.
    Dead,
    /// All hostiles destroyed; overlay, R restarts.
    Victory,
    /// Re-enters `Combat` to restart the scenario; content is not reloaded.
    Restart,
}

/// Gameplay is paused while this is `true`. Lives only in [`AppState::Combat`].
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paused(pub bool);

/// Run condition: in combat, not paused, not planning in the tactical view.
pub fn playing(state: Res<State<AppState>>, paused: Res<Paused>, tactical: Res<Tactical>) -> bool {
    *state.get() == AppState::Combat && !paused.0 && !tactical.active
}

pub struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::Boot), maybe_reload)
            .add_systems(OnEnter(AppState::Restart), restart)
            .add_systems(Update, global_keys);
    }
}

/// First boot: ask for a content load. Returning to `Boot` after a failed
/// reload must *not* retry automatically, or errors would loop forever.
fn maybe_reload(
    content: Option<Res<crate::content::GameContent>>,
    mut next: ResMut<NextState<AppState>>,
) {
    if content.is_none() {
        next.set(AppState::Reload);
    }
}

fn restart(mut next: ResMut<NextState<AppState>>) {
    next.set(AppState::Combat);
}

#[allow(clippy::too_many_arguments)]
fn global_keys(
    keys: Res<ButtonInput<KeyCode>>,
    state: Res<State<AppState>>,
    mut paused: ResMut<Paused>,
    mut tactical: ResMut<Tactical>,
    mut assist: ResMut<AutoStabilize>,
    mut virtual_time: ResMut<Time<Virtual>>,
    mut next: ResMut<NextState<AppState>>,
    battle: Option<Res<crate::campaign::CampaignBattle>>,
) {
    let combat = *state.get() == AppState::Combat;

    if combat && keys.just_pressed(KeyCode::KeyZ) {
        assist.0 = !assist.0;
        info!(assist = assist.0, "linear stabilization toggled");
    }

    // Tab opens the tactical view, which freezes the sim for planning.
    if combat && !paused.0 && keys.just_pressed(KeyCode::Tab) {
        tactical.active = !tactical.active;
        if tactical.active {
            virtual_time.pause();
        } else {
            virtual_time.unpause();
        }
        info!(tactical = tactical.active, "tactical view toggled");
    }

    if tactical.active {
        if keys.just_pressed(KeyCode::Escape) {
            tactical.active = false;
            virtual_time.unpause();
            info!("tactical view closed");
        }
    } else if combat && keys.just_pressed(KeyCode::Escape) {
        paused.0 = !paused.0;
        if paused.0 {
            // Stop virtual time so the fixed clock does not accumulate hundreds
            // of ticks while the game sits paused.
            virtual_time.pause();
        } else {
            virtual_time.unpause();
        }
        info!(paused = paused.0, "pause toggled");
    }

    let restarts = matches!(
        state.get(),
        AppState::Combat | AppState::Dead | AppState::Victory
    );
    // No retrying a fight from the campaign map.
    if restarts && battle.is_none() && !tactical.active && keys.just_pressed(KeyCode::KeyR) {
        next.set(AppState::Restart);
    }

    if keys.just_pressed(KeyCode::F5) {
        next.set(AppState::Reload);
    }
}
