//! Spawning and tearing down the combat arena.
//!
//! Everything spawned here carries `DespawnOnExit(AppState::Combat)`, so
//! leaving combat (death overlay, restart, mod reload) is automatic. A restart
//! only re-enters `Combat`; a reload goes through `Reload` first so data
//! changes are picked up.

use alpha_content::defs::ScenarioDef;
use alpha_sim::arena::ArenaBounds;
use alpha_sim::rng::Rng;
use bevy::prelude::*;

use crate::combat::SimRng;
use crate::content::GameContent;
use crate::menu::SelectedScenario;
use crate::ship::{ShipAssets, Team, spawn_ship};
use crate::state::{AppState, Paused};

pub struct ArenaPlugin;

impl Plugin for ArenaPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::Combat), spawn_arena);
    }
}

/// Rectangular combat area with a soft border. The same bounds drive ship
/// push-back, projectile cleanup, camera framing and the drawn border.
#[derive(Resource, Debug, Clone, Copy)]
pub struct Arena(pub ArenaBounds);

/// How many hostiles the current scenario started with. Used to avoid
/// declaring victory immediately in a free-flight or test scenario with none.
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct Encounter {
    pub hostiles: usize,
}

/// Snapshot of the current run, used by the result screen. It keeps the last
/// values seen before the player ship is despawned.
#[derive(Resource, Debug, Clone, Default)]
pub struct RunStats {
    pub elapsed: f32,
    pub hull: f32,
    pub hull_max: f32,
    pub lost: Vec<String>,
    pub hostiles_start: usize,
}

/// FNV-1a, so a scenario always gets the same random seed.
fn seed_from(id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[allow(clippy::too_many_arguments)]
fn spawn_arena(
    mut commands: Commands,
    content: Res<GameContent>,
    assets: Res<ShipAssets>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut rng: ResMut<SimRng>,
    mut paused: ResMut<Paused>,
    mut virtual_time: ResMut<Time<Virtual>>,
    selected: Res<SelectedScenario>,
) {
    paused.0 = false;
    virtual_time.unpause();
    let db = content.db();
    let scenario = selected
        .0
        .as_ref()
        .and_then(|id| db.scenario(id))
        .or_else(|| db.default_scenario());
    let Some(scenario) = scenario else {
        error!("no scenario to start");
        return;
    };

    let size = scenario.arena.unwrap_or(Vec2::new(3200.0, 2000.0));
    commands.insert_resource(Arena(ArenaBounds {
        half_extents: size * 0.5,
        margin: 180.0,
        // Gradual: about 0.1 g at the very edge, squared towards it.
        push: 90.0,
    }));
    commands.insert_resource(Encounter {
        hostiles: scenario.hostiles.len(),
    });
    commands.insert_resource(RunStats {
        hostiles_start: scenario.hostiles.len(),
        ..Default::default()
    });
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
