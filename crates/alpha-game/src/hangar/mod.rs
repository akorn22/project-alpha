//! Fleet refit: the screen between choosing a scenario and flying it.
//!
//! The scenario fixes every player-side hull. What the player can change here is
//! the modules fitted to each hull — player and AI wingmen alike. The selected
//! ship sits in the background and can be zoomed and panned; the fleet list and
//! the ship statistics float above it. Clicking a mount socket opens a picker
//! with the components that fit, compared side by side with the equipped one.
//!
//! Data flow:
//!
//! ```text
//! SelectedScenario ──▶ FleetRefit::from_scenario
//!                           │  edits (fit/clear/reset)
//!                           ▼
//!                      ship::arena::spawn_arena
//!                           │  replaces only the loadout of player + allies
//!                           ▼
//!                        Combat
//! ```
//!
//! A refit is kept for retries and for re-entering the screen with the same
//! scenario. Choosing another scenario builds a fresh refit from that
//! scenario's defaults. Saved fits (named loadouts per hull, kept by the player
//! across campaigns, see `alpha_save::fits`) are applied from the FITS panel.

mod autogroup;
mod refit;
mod scene;
mod ui;
pub(crate) use refit::module_category;
pub(crate) use ui::module_summary;

use alpha_content::ContentDb;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::campaign::ActiveCampaign;
use crate::state::AppState;

pub use refit::FleetRefit;

/// What the refit screen is editing and where it goes back to.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RefitMode {
    /// A scenario's fleet, with every module on offer; Finish launches combat.
    #[default]
    Scenario,
    /// The campaign fleet, with the modules the player owns; Finish applies the
    /// changes and goes back to the station, Back discards them.
    Campaign,
}

pub struct HangarPlugin;

impl Plugin for HangarPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FleetRefit>()
            .init_resource::<RefitMode>()
            .add_systems(
                OnEnter(AppState::ScenarioSelect),
                |mut mode: ResMut<RefitMode>| {
                    *mode = RefitMode::Scenario;
                },
            )
            .add_plugins((scene::HangarScenePlugin, ui::HangarUiPlugin));
    }
}

/// Leaving the refit screen, whichever refit it was.
#[derive(SystemParam)]
pub(crate) struct HangarExit<'w> {
    mode: Res<'w, RefitMode>,
    campaign: Option<ResMut<'w, ActiveCampaign>>,
    next: ResMut<'w, NextState<AppState>>,
}

impl HangarExit<'_> {
    /// The player is done: launch the scenario, or put the new loadouts into
    /// the campaign and return to the station.
    pub(crate) fn finish(&mut self, refit: &FleetRefit, db: Option<&ContentDb>) {
        match *self.mode {
            RefitMode::Scenario => self.next.set(AppState::Combat),
            RefitMode::Campaign => {
                if let (Some(campaign), Some(db)) = (self.campaign.as_deref_mut(), db) {
                    apply_to_campaign(refit, campaign, db);
                }
                self.next.set(AppState::Campaign);
            }
        }
    }

    /// Leave without applying anything.
    pub(crate) fn back(&mut self) {
        match *self.mode {
            RefitMode::Scenario => self.next.set(AppState::ScenarioSelect),
            RefitMode::Campaign => self.next.set(AppState::Campaign),
        }
    }
}

/// Write a campaign refit back: the ships, the spare modules and the hold.
fn apply_to_campaign(refit: &FleetRefit, campaign: &mut ActiveCampaign, db: &ContentDb) {
    let campaign = &mut campaign.0;
    campaign.ships = refit.ships.iter().map(|ship| ship.spawn.clone()).collect();
    campaign.player.modules = refit.spares();
    if let Err(error) = campaign.refresh_capacity(db) {
        warn!(%error, "the refitted fleet does not build; the hold was not recomputed");
    }
}
