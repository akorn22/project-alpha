//! Spawning and tearing down the combat arena.
//!
//! Everything spawned here carries `DespawnOnExit(AppState::Combat)`, so
//! leaving combat (death overlay, restart, mod reload) is automatic. A restart
//! only re-enters `Combat`; a reload goes through `Reload` first so data
//! changes are picked up.

use alpha_content::defs::ScenarioDef;
use alpha_sim::rng::Rng;
use bevy::prelude::*;

use crate::combat::SimRng;
use crate::content::GameContent;
use crate::ship::{ShipAssets, Team, spawn_ship};
use crate::state::{AppState, Paused};

pub struct ArenaPlugin;

impl Plugin for ArenaPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::Combat), spawn_arena);
    }
}

/// Circular combat area. The same value is used by the wall collision and the
/// ring drawn in `visuals`.
#[derive(Resource, Debug, Clone, Copy)]
pub struct Arena {
    pub radius: f32,
}

/// FNV-1a, so a scenario always gets the same random seed.
fn seed_from(id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn spawn_arena(
    mut commands: Commands,
    content: Res<GameContent>,
    assets: Res<ShipAssets>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut rng: ResMut<SimRng>,
    mut paused: ResMut<Paused>,
    mut virtual_time: ResMut<Time<Virtual>>,
) {
    paused.0 = false;
    virtual_time.unpause();
    let db = content.db();
    let Some(scenario) = db.default_scenario() else {
        error!("no scenario to start");
        return;
    };

    let radius = scenario.arena_radius.unwrap_or(1400.0);
    commands.insert_resource(Arena { radius });
    *rng = SimRng(Rng::new(seed_from(scenario.id.as_str())));

    info!(
        "scenario `{}`: {} (player, {} ally, {} hostile)",
        scenario.id,
        scenario.name,
        scenario.allies.len(),
        scenario.hostiles.len()
    );
    spawn_scenario(&mut commands, db, &assets, &mut materials, scenario);
}

fn spawn_scenario(
    commands: &mut Commands,
    db: &alpha_content::ContentDb,
    assets: &ShipAssets,
    materials: &mut Assets<ColorMaterial>,
    scenario: &ScenarioDef,
) {
    if let Some(player) = spawn_ship(
        commands,
        db,
        assets,
        materials,
        &scenario.player,
        Team::Player,
        true,
        scenario.id.as_str(),
    ) {
        debug!(?player, "player spawned");
    }

    for (index, spawn) in scenario.allies.iter().enumerate() {
        if spawn_ship(
            commands,
            db,
            assets,
            materials,
            spawn,
            Team::Player,
            false,
            scenario.id.as_str(),
        )
        .is_none()
        {
            warn!("ally #{index} in `{}` could not be spawned", scenario.id);
        }
    }

    for (index, spawn) in scenario.hostiles.iter().enumerate() {
        if spawn_ship(
            commands,
            db,
            assets,
            materials,
            spawn,
            Team::Hostile,
            false,
            scenario.id.as_str(),
        )
        .is_none()
        {
            warn!("hostile #{index} in `{}` could not be spawned", scenario.id);
        }
    }
}
