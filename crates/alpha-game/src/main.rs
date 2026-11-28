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

mod campaign;
mod combat;
mod content;
mod hangar;
mod render;
mod ship;
mod state;
mod ui;
mod ui_scale;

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
    .insert_resource(ClearColor(render::style::BACKGROUND))
    .init_state::<AppState>()
    .init_resource::<Paused>()
    .add_plugins((
        content::ContentPlugin,
        ship::ShipPlugin,
        ship::flight::FlightPlugin,
        hangar::HangarPlugin,
        ship::fleet::FleetPlugin,
        combat::CombatPlugin,
        campaign::CampaignPlugin,
        ship::arena::ArenaPlugin,
        render::camera::CameraPlugin,
        ui::hud::HudPlugin,
        ui::menu::MenuPlugin,
        render::visuals::VisualsPlugin,
        state::StatePlugin,
        ui_scale::UiScalePlugin,
        ui::hover::HoverCardPlugin,
    ))
    .add_plugins((
        render::backdrop::BackdropPlugin,
        render::fx::FxPlugin,
        render::hull_visuals::HullVisualsPlugin,
        render::projectile_fx::ProjectileFxPlugin,
        render::shield_fx::ShieldFxPlugin,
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
