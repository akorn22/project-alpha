//! Fleet refit: the screen between choosing a scenario and flying it.
//!
//! The scenario fixes every player-side hull. What the player can change here is
//! the modules fitted to each hull — player and AI wingmen alike. The screen is
//! deliberately hybrid: the fleet list and the module browser are keyboard
//! driven, while ships and mounts are picked with the mouse from the hull
//! diagram. That keeps the list interaction consistent with the rest of the
//! shell and still gives fitting a spatial, readable layout.
//!
//! Data flow:
//!
//! ```text
//! SelectedScenario ──▶ FleetRefit::from_scenario
//!                           │  edits (fit/clear/reset)
//!                           ▼
//!                      arena::spawn_arena
//!                           │  replaces only the loadout of player + allies
//!                           ▼
//!                        Combat
//! ```
//!
//! A refit is kept for retries and for re-entering the screen with the same
//! scenario. Choosing another scenario builds a fresh refit from that
//! scenario's defaults. There is no preset save/load yet: named refits are a
//! meta-layer feature (see docs/ROADMAP.md, M7).

mod refit;
mod ui;

use bevy::prelude::*;

pub use refit::FleetRefit;

pub struct HangarPlugin;

impl Plugin for HangarPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FleetRefit>()
            .add_plugins(ui::HangarUiPlugin);
    }
}
