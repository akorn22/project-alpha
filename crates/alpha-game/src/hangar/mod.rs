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
//! scenario's defaults. There is no preset save/load yet: named refits are a
//! meta-layer feature (see docs/ROADMAP.md, M7).

mod autogroup;
mod refit;
mod scene;
mod ui;

use bevy::prelude::*;

pub use refit::FleetRefit;

pub struct HangarPlugin;

impl Plugin for HangarPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FleetRefit>()
            .add_plugins((scene::HangarScenePlugin, ui::HangarUiPlugin));
    }
}
