//! Project Alpha — a 2D ship combat prototype.
//!
//! Run with `cargo run -p alpha-game` (or `cargo run --bin alpha`). The game
//! starts at the main menu; the scenario picker selects a scenario, the fleet
//! refit screen edits the player-side loadouts, then combat starts. The
//! lowest-ID scenario is only the fallback. Mods live in
//! `crates/alpha-game/assets/mods`, or wherever `ALPHA_MODS` points.
//!
//! Crate layout:
//!
//! * `alpha-content` — RON data model, mod loader, registry, validation.
//! * `alpha-sim` — deterministic flight/combat math, no Bevy.
//! * this crate — Bevy glue: input, fixed-step schedule, rendering, HUD and
//!   the fleet refit screen.
//!
//! Controls are printed in the HUD; see also `docs/DESIGN.md`.

// Bevy systems take `Res`, `Query` and friends by value; that is the API.
#![allow(clippy::needless_pass_by_value)]

#[cfg(feature = "dev-bridge")]
mod bridge;

mod arena;
mod backdrop;
mod camera;
mod collisions;
mod combat;
mod content;
mod fleet;
mod flight;
mod fx;
mod hangar;
mod hud;
mod hull_visuals;
mod menu;
mod projectile_fx;
mod shield_fx;
mod ship;
mod state;
mod style;
mod ui_scale;
mod visuals;

use bevy::asset::AssetMetaCheck;
use bevy::prelude::*;
use state::{AppState, Paused};

fn main() -> AppExit {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            // No asset needs a .meta sidecar; asking for one can get a
            // server's 404 page instead.
            .set(AssetPlugin {
                meta_check: AssetMetaCheck::Never,
                ..default()
            })
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Project Alpha".into(),
                    resolution: (1280, 720).into(),
                    // Bridge builds measure performance, so they must not be
                    // capped at the display's refresh rate.
                    present_mode: if cfg!(feature = "dev-bridge") {
                        bevy::window::PresentMode::AutoNoVsync
                    } else {
                        bevy::window::PresentMode::AutoVsync
                    },
                    ..default()
                }),
                ..default()
            }),
    )
    .insert_resource(ClearColor(style::BACKGROUND))
    .init_state::<AppState>()
    .init_resource::<Paused>()
    .add_plugins((
        content::ContentPlugin,
        ship::ShipPlugin,
        flight::FlightPlugin,
        hangar::HangarPlugin,
        fleet::FleetPlugin,
        combat::CombatPlugin,
        arena::ArenaPlugin,
        camera::CameraPlugin,
        hud::HudPlugin,
        menu::MenuPlugin,
        visuals::VisualsPlugin,
        state::StatePlugin,
        ui_scale::UiScalePlugin,
    ))
    .add_plugins((
        backdrop::BackdropPlugin,
        fx::FxPlugin,
        hull_visuals::HullVisualsPlugin,
        projectile_fx::ProjectileFxPlugin,
        shield_fx::ShieldFxPlugin,
    ));

    #[cfg(feature = "dev-bridge")]
    app.add_plugins((
        bridge::DevBridgePlugin,
        // Frame time and entity counts, logged once a second, for performance
        // checks while the bridge drives a fight.
        bevy::diagnostic::FrameTimeDiagnosticsPlugin::default(),
        bevy::diagnostic::EntityCountDiagnosticsPlugin::default(),
        bevy::diagnostic::LogDiagnosticsPlugin::default(),
    ));

    app.run()
}
