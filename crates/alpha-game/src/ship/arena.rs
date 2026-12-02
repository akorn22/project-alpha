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

use crate::campaign::CampaignBattle;
use crate::combat::SimRng;
use crate::content::GameContent;
use crate::hangar::FleetRefit;
use crate::ship::{Team, spawn_ship};
use crate::state::{AppState, Paused};
use crate::ui::menu::SelectedScenario;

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

/// Depth of the band along a side's own edge where its ships can leave a
/// campaign fight (the edge behind where the side started).
const RETREAT_BAND: f32 = 200.0;

impl Arena {
    /// The x coordinate the ships of `team` fly to when they retreat: inside the
    /// band at their own edge (the player's side starts on the left).
    pub fn retreat_x(&self, team: Team) -> f32 {
        let x = self.0.half_extents.x - RETREAT_BAND * 0.5;
        match team {
            Team::Player => -x,
            Team::Hostile => x,
        }
    }

    /// Whether `position` is in the retreat band of `team`.
    pub fn at_retreat_edge(&self, team: Team, position: Vec2) -> bool {
        let inside = self.0.half_extents.x - RETREAT_BAND;
        match team {
            Team::Player => position.x <= -inside,
            Team::Hostile => position.x >= inside,
        }
    }
}

/// Which slot of the scenario a ship was spawned from: its side and its index in
/// that side's list (the player is the first of its side, allies follow).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnSlot {
    pub team: Team,
    pub index: usize,
}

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
    pub structure: f32,
    pub structure_max: f32,
    pub offline: Vec<String>,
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
pub(crate) fn spawn_arena(
    mut commands: Commands,
    content: Res<GameContent>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut rng: ResMut<SimRng>,
    mut paused: ResMut<Paused>,
    mut virtual_time: ResMut<Time<Virtual>>,
    selected: Res<SelectedScenario>,
    refit: Option<Res<FleetRefit>>,
    battle: Option<Res<CampaignBattle>>,
    mining: Option<Res<crate::campaign::CampaignMining>>,
    combat: Res<crate::content::CombatRules>,
) {
    paused.0 = false;
    virtual_time.unpause();
    let db = content.db();
    // A fight that began on the campaign map brings its own scenario.
    let scenario = battle
        .as_deref()
        .map(|battle| &battle.scenario)
        .or_else(|| mining.as_deref().map(|mining| &mining.scenario))
        .or_else(|| {
            selected
                .0
                .as_ref()
                .and_then(|id| db.scenario(id))
                .or_else(|| db.default_scenario())
                .map(|scenario| &**scenario)
        });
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
    // Only use a refit that was built for this scenario. A stale refit (for
    // example after changing the selected scenario) falls back to the data.
    let refit = refit.as_deref().filter(|refit| refit.covers(scenario));
    spawn_scenario(
        &mut commands,
        db,
        &mut meshes,
        &mut materials,
        scenario,
        refit,
    );
    commands.insert_resource(crate::combat::mining::OreHaul::default());
    if let Some(field) = &scenario.asteroids {
        crate::combat::mining::spawn_field(
            &mut commands,
            &mut meshes,
            &mut materials,
            &mut rng.0,
            size,
            field,
            &crate::combat::mining::asteroid_rules(&combat.mining),
        );
    }
}

/// The refit overrides a scenario spawn only when it covers the same slot and
/// hull. Everything else (position, heading, faction, AI order) stays scenario
/// data: the refit screen only edits the loadout.
fn effective_spawn<'a>(
    base: &'a alpha_content::defs::ShipSpawn,
    refit: Option<&'a FleetRefit>,
    index: usize,
) -> &'a alpha_content::defs::ShipSpawn {
    refit
        .and_then(|refit| refit.ship_at(index))
        .filter(|ship| ship.spawn.ship == base.ship)
        .map_or(base, |ship| &ship.spawn)
}

fn spawn_scenario(
    commands: &mut Commands,
    db: &alpha_content::ContentDb,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    scenario: &ScenarioDef,
    refit: Option<&FleetRefit>,
) {
    let player_spawn = effective_spawn(&scenario.player, refit, 0);
    if let Some(player) = spawn_ship(
        commands,
        db,
        meshes,
        materials,
        player_spawn,
        Team::Player,
        true,
        scenario.id.as_str(),
    ) {
        commands.entity(player).insert(SpawnSlot {
            team: Team::Player,
            index: 0,
        });
        debug!(?player, "player spawned");
    }

    for (index, spawn) in scenario.allies.iter().enumerate() {
        let spawn = effective_spawn(spawn, refit, index + 1);
        if let Some(ally) = spawn_ship(
            commands,
            db,
            meshes,
            materials,
            spawn,
            Team::Player,
            false,
            scenario.id.as_str(),
        ) {
            commands.entity(ally).insert(SpawnSlot {
                team: Team::Player,
                index: index + 1,
            });
        } else {
            warn!("ally #{index} in `{}` could not be spawned", scenario.id);
        }
    }

    for (index, spawn) in scenario.hostiles.iter().enumerate() {
        if let Some(hostile) = spawn_ship(
            commands,
            db,
            meshes,
            materials,
            spawn,
            Team::Hostile,
            false,
            scenario.id.as_str(),
        ) {
            commands.entity(hostile).insert(SpawnSlot {
                team: Team::Hostile,
                index,
            });
        } else {
            warn!("hostile #{index} in `{}` could not be spawned", scenario.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refit_overrides_the_matching_slot_only() {
        let report = alpha_content::fixtures::load();
        let scenario = report
            .db
            .scenario(&"base.scenario.skirmish".parse().unwrap())
            .expect("the base skirmish ships with the game");

        let mut refit = FleetRefit::from_scenario(&report.db, scenario);
        refit.clear(&report.db, "nose").unwrap();

        let player = effective_spawn(&scenario.player, Some(&refit), 0);
        assert!(
            player.loadout.iter().all(|fitting| fitting.mount != "nose"),
            "the refit loadout should replace the scenario player loadout"
        );

        // The ally slot keeps its own hull and loadout; a refit only carries
        // the same slot/hull pair.
        let ally = effective_spawn(&scenario.allies[0], Some(&refit), 1);
        assert_eq!(ally.ship, scenario.allies[0].ship);
        assert_eq!(ally.loadout, scenario.allies[0].loadout);
    }

    #[test]
    fn a_stale_refit_is_not_used_for_another_scenario() {
        let report = alpha_content::fixtures::load();
        let base = report
            .db
            .scenario(&"base.scenario.skirmish".parse().unwrap())
            .unwrap();
        let other = report
            .db
            .scenario(&"example.scenario.raiders".parse().unwrap())
            .unwrap();
        let refit = FleetRefit::from_scenario(&report.db, base);
        assert!(!refit.covers(other));
    }
}
