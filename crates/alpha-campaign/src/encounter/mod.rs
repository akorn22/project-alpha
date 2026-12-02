//! Fights between the player's fleet and hostile NPC fleets, and what they leave
//! behind. The combat itself runs in the arena (DECISIONS 0034): this module
//! decides when a fight starts, what the arena is made of, and how the survivors
//! change the system afterwards.

mod flow;

pub use flow::{
    Encounter, EncounterState, EngageError, Fate, FightStart, Hail, HailOption, PreBattle, Round,
    RoundResult, Side, Status,
};

use crate::campaign::Campaign;
use crate::economy::Item;
use crate::fleets::{FleetId, NpcFleet};
use alpha_content::prelude::{
    AiOrder, ContentDb, Difficulty, FactionId, ModuleKind, ScenarioDef, ScenarioId, ShipSpawn,
};
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Days the survivors of a fight leave the player alone.
const RESPITE_DAYS: f64 = 3.0;
/// Days a faction takes to rebuild a destroyed fleet, and between attempts when
/// its yard lacks the goods.
const REBUILD_DAYS: f64 = 12.0;
pub(crate) const REBUILD_RETRY_DAYS: f64 = 4.0;

/// Arena size and where the sides start, in arena units.
const ARENA: Vec2 = Vec2::new(4400.0, 2800.0);
const SIDE_X: f32 = 900.0;
const LANE: f32 = 350.0;
/// How far inside the arena's side edge reinforcements appear.
const EDGE_INSET: f32 = 250.0;

/// A destroyed fleet, waiting to be built again from goods.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rebuild {
    /// The fleet as it was first built.
    pub fleet: NpcFleet,
    /// Game day it can be built.
    pub ready: f64,
}

/// Who was still alive when the fight ended, by index into the player's ships and
/// the enemy fleet's ships as the fight began.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BattleResult {
    pub player_alive: Vec<bool>,
    pub enemy_alive: Vec<bool>,
}

/// What a fight changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Aftermath {
    /// Every one of the player's ships is gone: the campaign is over.
    pub fleet_lost: bool,
    pub ships_lost: usize,
    pub enemy_ships_destroyed: usize,
    /// The whole enemy fleet is gone.
    pub enemy_destroyed: bool,
    /// A won fight left wreckage to pick through (`Campaign::wreckage`).
    pub wreckage: bool,
    /// The player's ships that were lost, as they were.
    pub lost: Vec<ShipSpawn>,
    /// The enemy ships that were destroyed, as they were.
    pub destroyed: Vec<ShipSpawn>,
    /// The player's ships still afloat, with the damage they carry.
    pub survivors: Vec<ShipSpawn>,
    /// Bounties paid for the enemy fleet: what for, and the credits.
    pub bounties: Vec<(String, i64)>,
    /// How standing with each faction changed.
    pub standing: Vec<(FactionId, f64)>,
}

/// The lane the ship at `index` starts in: alternating either side of the middle.
fn lane(index: usize) -> f32 {
    let step = i32::try_from(index).unwrap_or(0);
    let slot = (step + 1) / 2;
    let sign = if step % 2 == 1 { 1.0 } else { -1.0 };
    #[allow(clippy::cast_precision_loss)]
    let offset = slot as f32 * LANE * sign;
    offset
}

fn placed(mut spawn: ShipSpawn, x: f32, y: f32, heading: f32, ai: Option<AiOrder>) -> ShipSpawn {
    spawn.position = Vec2::new(x, y);
    spawn.heading = heading;
    spawn.ai = ai;
    spawn
}

/// How fast `ship` can go, in arena units per second: the forward thrust of
/// its working engines against its mass and drag, as the refit screen
/// computes top speed. Engines the ship's condition marks offline do not
/// count. 0 for a ship that does not build.
#[must_use]
pub fn top_speed(db: &ContentDb, ship: &ShipSpawn) -> f32 {
    let Ok(build) = db.build_ship(ship) else {
        return 0.0;
    };
    let thrust: f32 = build
        .fitted
        .iter()
        .filter(|fitted| fitted.mount.angle.cos() >= 0.7)
        .filter(|fitted| {
            ship.condition.as_ref().is_none_or(|condition| {
                condition
                    .module(&fitted.mount.id, &fitted.module.id)
                    .is_none_or(|module| !module.offline)
            })
        })
        .filter_map(|fitted| match fitted.module.effect {
            ModuleKind::Thruster { thrust, .. } => Some(thrust),
            _ => None,
        })
        .sum();
    let drag = build.mass * build.handling.linear_drag;
    if drag > 0.0 { thrust / drag } else { 0.0 }
}

/// A reserve ship of `side` joining a round as arena slot `slot`: at the side's
/// own edge of the arena, facing the other side.
fn reinforcement(ship: ShipSpawn, side: Side, slot: usize) -> ShipSpawn {
    let edge = ARENA.x * 0.5 - EDGE_INSET;
    let (x, heading) = match side {
        Side::Player => (-edge, 0.0),
        Side::Enemy => (edge, std::f32::consts::PI),
    };
    placed(ship, x, lane(slot), heading, Some(AiOrder::Chase))
}

/// The arena scenario for the player's ships against `enemy_ships` of the
/// fleet called `enemy_name`.
///
/// # Panics
/// If `player_ships` is empty, or the generated id is not a valid id.
#[must_use]
pub fn scenario(
    id: &str,
    player_ships: &[ShipSpawn],
    enemy_ships: &[ShipSpawn],
    enemy_name: &str,
    breakaway: Option<Side>,
) -> ScenarioDef {
    // Normally each side starts on its own half, facing the other. In a
    // breakaway round the fleeing side starts on the pursuer's half facing its
    // own edge, and the pursuer starts at its own edge behind it (the game
    // flies it in from there), so the chase runs across the whole arena.
    let edge = ARENA.x * 0.5 - EDGE_INSET;
    let start_x = |side: Side, index: usize| -> f32 {
        let stagger = if index > 0 { 150.0 } else { 0.0 };
        let x = match breakaway {
            None => SIDE_X + stagger,
            Some(fleer) if fleer == side => -(SIDE_X + stagger),
            Some(_) => edge,
        };
        match side {
            Side::Player => -x,
            Side::Enemy => x,
        }
    };
    let heading = |side: Side| -> f32 {
        let towards_enemy = match side {
            Side::Player => 0.0,
            Side::Enemy => std::f32::consts::PI,
        };
        if breakaway == Some(side) {
            towards_enemy + std::f32::consts::PI
        } else {
            towards_enemy
        }
    };
    let mut ships = player_ships
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, ship)| {
            let ai = (index > 0).then_some(AiOrder::Chase);
            placed(
                ship,
                start_x(Side::Player, index),
                lane(index),
                heading(Side::Player),
                ai,
            )
        });
    let player = ships.next().expect("a campaign always has a ship");
    let allies: Vec<ShipSpawn> = ships.collect();
    let hostiles = enemy_ships
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, ship)| {
            let ai = if breakaway == Some(Side::Enemy) {
                AiOrder::Retreat
            } else {
                AiOrder::Chase
            };
            placed(
                ship,
                start_x(Side::Enemy, index),
                lane(index),
                heading(Side::Enemy),
                Some(ai),
            )
        })
        .collect();
    ScenarioDef {
        id: ScenarioId::new(id).expect("a valid encounter id"),
        name: format!("Encounter with {enemy_name}"),
        description: String::new(),
        difficulty: Difficulty::Normal,
        player,
        allies,
        hostiles,
        arena: Some(ARENA),
        asteroids: None,
    }
}

impl Campaign {
    /// A hostile fleet that is after the player (it is intercepting) and
    /// touches the fleet attacks, and the encounter opens. Fleets that merely
    /// drift past do nothing.
    pub(crate) fn detect_contact(&mut self) {
        if self.encounter.is_some() || self.is_docked() || self.mining.is_some() {
            return;
        }
        let caught = self.here.fleets.iter().find(|fleet| {
            self.here.economy.is_hostile(&fleet.faction)
                && self.day >= fleet.engaged_until
                && matches!(fleet.plan, crate::fleets::Plan::Intercept { .. })
                && fleet.position.distance(self.fleet.position)
                    <= fleet.radius() + self.fleet_radius()
        });
        if let Some(fleet) = caught {
            let (id, ships) = (fleet.id, fleet.ships.len());
            self.open_encounter(id, Side::Enemy, ships);
        }
    }

    /// What the ingredients of `ship`'s hull are worth at their base value.
    pub(crate) fn hull_value(&self, ship: &ShipSpawn) -> f64 {
        let economy = &self.here.economy;
        economy
            .recipe_value(&Item::Hull(ship.ship.clone()), |good| {
                economy.base_value(good)
            })
            .unwrap_or(0.0)
    }

    /// Apply the result of the fight with `fleet`: remove the dead on both
    /// sides, recompute the hold, and give the survivors a breather. Winning
    /// leaves wreckage to pick through ([`Campaign::wreckage`]).
    ///
    /// # Panics
    /// If `result` does not match the ships on either side.
    pub fn resolve_battle(
        &mut self,
        db: &ContentDb,
        fleet: FleetId,
        result: &BattleResult,
    ) -> Aftermath {
        assert_eq!(result.player_alive.len(), self.ships.len(), "player ships");
        let ships_lost = result.player_alive.iter().filter(|alive| !**alive).count();
        let lost: Vec<ShipSpawn> = self
            .ships
            .iter()
            .zip(&result.player_alive)
            .filter(|(_, alive)| !**alive)
            .map(|(ship, _)| ship.clone())
            .collect();
        let mut alive = result.player_alive.iter();
        self.ships.retain(|_| *alive.next().unwrap_or(&true));
        if !self.ships.is_empty()
            && let Err(error) = self.refresh_capacity(db)
        {
            self.log(
                crate::log::LogKind::Combat,
                format!("The hold could not be recomputed after the fight: {error}"),
                None,
            );
        }

        let mut after = Aftermath {
            fleet_lost: self.ships.is_empty(),
            ships_lost,
            enemy_ships_destroyed: 0,
            enemy_destroyed: false,
            wreckage: false,
            lost,
            destroyed: Vec::new(),
            survivors: self.ships.clone(),
            bounties: Vec::new(),
            standing: Vec::new(),
        };
        let Some(index) = self.here.fleets.iter().position(|f| f.id == fleet) else {
            return after;
        };
        assert_eq!(
            result.enemy_alive.len(),
            self.here.fleets[index].ships.len(),
            "enemy ships"
        );

        let dead: Vec<ShipSpawn> = self.here.fleets[index]
            .ships
            .iter()
            .zip(&result.enemy_alive)
            .filter(|(_, alive)| !**alive)
            .map(|(ship, _)| ship.clone())
            .collect();
        after.enemy_ships_destroyed = dead.len();
        after.destroyed.clone_from(&dead);

        let mut alive = result.enemy_alive.iter();
        self.here.fleets[index]
            .ships
            .retain(|_| *alive.next().unwrap_or(&true));
        if self.here.fleets[index].ships.is_empty() {
            let mut gone = self.here.fleets.remove(index);
            after.enemy_destroyed = true;
            if !after.fleet_lost {
                let wrecks = after.destroyed.iter().chain(&after.lost);
                let wreckage = self.make_wreckage(fleet, std::mem::take(&mut gone.cargo), wrecks);
                after.wreckage = !wreckage.is_empty();
                self.wreckage = Some(wreckage).filter(|wreckage| !wreckage.is_empty());
            }
            let mut again = gone.clone();
            again.ships.clone_from(&again.original);
            again.cargo.clear();
            again.trips = 0;
            again.delivered = 0.0;
            again.fatigue = 0.0;
            again.stunned_until = 0.0;
            self.here.rebuilds.push(Rebuild {
                fleet: again,
                ready: self.day + REBUILD_DAYS,
            });
        } else {
            self.here.fleets[index].engaged_until = self.day + RESPITE_DAYS;
        }
        after
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::TimeSpeed;
    use crate::encounter::flow::tests::round_started;
    use crate::fleets::Plan;
    use crate::fleets::Presence;
    use crate::generate;

    use crate::salvage::Lot;
    use alpha_content::prelude::{ContentDb, FleetRole, GoodId};
    use glam::DVec2;
    use std::collections::BTreeMap;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    /// A campaign (seed with at least one pirate) and the id of a pirate.
    fn with_pirate(db: &ContentDb) -> (Campaign, FleetId) {
        for seed in 0..60 {
            let campaign = Campaign::new(db, generate(db, seed).unwrap(), None).unwrap();
            if let Some(pirate) = campaign
                .here
                .fleets
                .iter()
                .find(|f| f.role == FleetRole::Pirate)
            {
                let id = pirate.id;
                return (campaign, id);
            }
        }
        panic!("no seed has a pirate");
    }

    /// The fleet that attacked the player, if one has.
    fn contact(campaign: &Campaign) -> Option<FleetId> {
        match campaign.encounter()? {
            EncounterState::Hail(hail) if hail.initiator() == Side::Enemy => Some(hail.fleet()),
            _ => None,
        }
    }

    fn fleet_mut(campaign: &mut Campaign, id: FleetId) -> &mut NpcFleet {
        campaign
            .here
            .fleets
            .iter_mut()
            .find(|f| f.id == id)
            .unwrap()
    }

    #[test]
    fn the_scenario_has_both_sides_and_every_ship_builds() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        campaign.fleet.position = fleet_mut(&mut campaign, pirate).position;
        campaign.attack_for_test(&db, pirate);
        let scenario = round_started(campaign.fight(&db));
        assert_eq!(1 + scenario.allies.len(), campaign.ships.len());
        let enemy = campaign
            .here
            .fleets
            .iter()
            .find(|f| f.id == pirate)
            .unwrap();
        assert_eq!(scenario.hostiles.len(), enemy.ships.len());
        for ship in std::iter::once(&scenario.player)
            .chain(&scenario.allies)
            .chain(&scenario.hostiles)
        {
            db.build_ship(ship).expect("every encounter ship builds");
        }
        assert!(scenario.player.position.x < 0.0 && scenario.hostiles[0].position.x > 0.0);
        assert!(scenario.id.as_str().starts_with("campaign.encounter."));
    }

    #[test]
    fn a_hostile_fleet_that_catches_the_player_stops_the_clock() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        campaign.speed = TimeSpeed::X1;
        campaign.fleet.position = fleet_mut(&mut campaign, pirate).position + DVec2::new(10.0, 0.0);
        campaign.step(DVec2::ZERO);
        assert_eq!(campaign.speed, TimeSpeed::Paused);
        assert_eq!(contact(&campaign), Some(pirate));
    }

    #[test]
    fn nobody_attacks_a_docked_fleet_or_one_that_just_fought() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        campaign.speed = TimeSpeed::X1;
        let spot = fleet_mut(&mut campaign, pirate).position;
        campaign.fleet.position = spot;
        // Other fleets may sit nearby too: all of them are resting.
        for fleet in &mut campaign.here.fleets {
            fleet.engaged_until = 10.0;
        }
        campaign.step(DVec2::ZERO);
        assert_eq!(contact(&campaign), None, "still catching its breath");
        // Rested at last. The belt has moved on, so go to where it is now.
        campaign.day = 11.0;
        campaign.step(DVec2::ZERO);
        campaign.fleet.position = fleet_mut(&mut campaign, pirate).position;
        campaign.step(DVec2::ZERO);
        assert_eq!(contact(&campaign), Some(pirate));
    }

    #[test]
    fn a_pirate_closes_in_on_a_player_it_can_see_and_gives_up_on_a_far_one() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        let start = fleet_mut(&mut campaign, pirate).position;
        let near = start + DVec2::new(400.0, 0.0);
        let mut distance = f64::MAX;
        let mut day = 0.0;
        for _ in 0..40 {
            day += 0.01;
            crate::fleets::advance(
                &mut campaign.here.fleets,
                &campaign.here.system,
                &mut campaign.here.economy,
                day,
                0.01,
                Presence {
                    position: near,
                    targetable: true,
                },
                1.0,
            );
            distance = fleet_mut(&mut campaign, pirate).position.distance(near);
        }
        assert!(matches!(
            fleet_mut(&mut campaign, pirate).plan,
            Plan::Intercept { .. }
        ));
        assert!(distance < 300.0, "it should have closed in, {distance}");

        // The player slips away: back to the belt.
        let far = near + DVec2::new(5000.0, 0.0);
        crate::fleets::advance(
            &mut campaign.here.fleets,
            &campaign.here.system,
            &mut campaign.here.economy,
            day + 0.01,
            0.01,
            Presence {
                position: far,
                targetable: true,
            },
            1.0,
        );
        assert!(matches!(
            fleet_mut(&mut campaign, pirate).plan,
            Plan::Lurk { .. }
        ));
        // A docked player is never a target.
        let here = fleet_mut(&mut campaign, pirate).position;
        crate::fleets::advance(
            &mut campaign.here.fleets,
            &campaign.here.system,
            &mut campaign.here.economy,
            day + 0.02,
            0.01,
            Presence {
                position: here,
                targetable: false,
            },
            1.0,
        );
        assert!(matches!(
            fleet_mut(&mut campaign, pirate).plan,
            Plan::Lurk { .. }
        ));
    }

    #[test]
    fn a_pirate_that_lost_its_prey_flies_back_to_its_belt_instead_of_jumping() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        let home = {
            let fleet = fleet_mut(&mut campaign, pirate);
            let home = fleet.home.expect("a pirate lurks at a belt");
            fleet.plan = Plan::Lurk { body: home };
            fleet.position += DVec2::new(3000.0, 0.0);
            home
        };
        let away = fleet_mut(&mut campaign, pirate).position;
        crate::fleets::advance(
            &mut campaign.here.fleets,
            &campaign.here.system,
            &mut campaign.here.economy,
            0.01,
            0.01,
            Presence::absent(),
            1.0,
        );
        let after = fleet_mut(&mut campaign, pirate).position;
        let anchor = campaign.here.system.body_position(home, 0.01);
        assert!(
            after.distance(away) < 100.0,
            "it moved a step, not all the way"
        );
        assert!(after.distance(anchor) > 1000.0, "still on its way back");
        let mut day = 0.01;
        for _ in 0..2000 {
            day += 0.01;
            crate::fleets::advance(
                &mut campaign.here.fleets,
                &campaign.here.system,
                &mut campaign.here.economy,
                day,
                0.01,
                Presence::absent(),
                1.0,
            );
        }
        let back = fleet_mut(&mut campaign, pirate).position;
        let belt_at = campaign.here.system.body_position(home, day);
        assert!(back.distance(belt_at) <= crate::fleets::LURK_RADIUS + 1e-6);
    }

    #[test]
    fn losing_ships_removes_them_and_losing_them_all_ends_the_campaign() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        // Two ships for the player so one can be lost.
        let extra = campaign.ships[0].clone();
        campaign.ships.push(extra);
        let enemy_ships = fleet_mut(&mut campaign, pirate).ships.len();
        let after = campaign.resolve_battle(
            &db,
            pirate,
            &BattleResult {
                player_alive: vec![true, false],
                enemy_alive: vec![true; enemy_ships],
            },
        );
        assert_eq!(campaign.ships.len(), 1);
        assert_eq!(
            (after.ships_lost, after.fleet_lost, after.enemy_destroyed),
            (1, false, false)
        );
        assert!(fleet_mut(&mut campaign, pirate).engaged_until > campaign.day);

        let after = campaign.resolve_battle(
            &db,
            pirate,
            &BattleResult {
                player_alive: vec![false],
                enemy_alive: vec![true; enemy_ships],
            },
        );
        assert!(after.fleet_lost && campaign.ships.is_empty());
    }

    /// A won fight against `pirate` carrying `ore` units of ore.
    fn win(campaign: &mut Campaign, db: &ContentDb, pirate: FleetId, ore: u32) -> Aftermath {
        let ore_id: GoodId = "base.good.ore".parse().unwrap();
        fleet_mut(campaign, pirate).cargo.insert(ore_id, ore);
        let enemy_ships = fleet_mut(campaign, pirate).ships.len();
        campaign.resolve_battle(
            db,
            pirate,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![false; enemy_ships],
            },
        )
    }

    #[test]
    fn destroying_a_fleet_leaves_wreckage_instead_of_credits_and_removes_it() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        let credits = campaign.player.credits;
        let ore: GoodId = "base.good.ore".parse().unwrap();
        let after = win(&mut campaign, &db, pirate, 200);
        assert!(after.enemy_destroyed && after.wreckage);
        assert_eq!(campaign.player.credits, credits);
        assert!(
            campaign.player.cargo.is_empty(),
            "nothing is loaded for free"
        );
        let wreckage = campaign.wreckage().expect("wreckage is waiting");
        let kept = wreckage.lots.get(&Lot::Good(ore)).copied().unwrap_or(0);
        assert!(
            (80..=160).contains(&kept),
            "about 60% of 200 ore survives, got {kept}"
        );
        assert!(
            wreckage.lots.keys().any(|lot| matches!(lot, Lot::Good(_))
                && *lot != Lot::Good("base.good.ore".parse().unwrap())),
            "hulls give scrap goods"
        );
        assert!(campaign.here.fleets.iter().all(|f| f.id != pirate));
        assert_eq!(campaign.here.rebuilds.len(), 1);
    }

    #[test]
    fn the_clock_stands_still_until_the_wreckage_is_dealt_with() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        win(&mut campaign, &db, pirate, 10);
        campaign.speed = TimeSpeed::X1;
        let day = campaign.day;
        campaign.step(DVec2::ZERO);
        assert_eq!(campaign.day, day);
        campaign.leave_wreckage();
        campaign.step(DVec2::ZERO);
        assert!(campaign.day > day);
    }

    #[test]
    fn taking_wreckage_may_overfill_the_hold_and_leaves_the_rest() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        win(&mut campaign, &db, pirate, 200);
        let ore: GoodId = "base.good.ore".parse().unwrap();
        let available = campaign.wreckage().unwrap().lots[&Lot::Good(ore.clone())];
        campaign.player.capacity = 10.0;
        let picks = BTreeMap::from([(Lot::Good(ore.clone()), available + 50)]);
        campaign.take_wreckage(&picks);
        assert_eq!(
            campaign.player.cargo.get(&ore),
            Some(&available),
            "clamped to what is there"
        );
        assert!(campaign.cargo_volume() > campaign.player.capacity);
        assert!(campaign.wreckage().is_none());
        assert_eq!(
            campaign.player.cargo.len(),
            1,
            "unpicked lots are left behind"
        );
    }

    #[test]
    fn dead_ships_of_both_sides_give_modules_and_the_hold_shrinks_first() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        // Many ships so some fitted modules survive the roll.
        for _ in 0..30 {
            let extra = campaign.ships[0].clone();
            campaign.ships.push(extra);
        }
        campaign.refresh_capacity(&db).unwrap();
        let before = campaign.player.capacity;
        let enemy_ships = fleet_mut(&mut campaign, pirate).ships.len();
        let mut player_alive = vec![true; campaign.ships.len()];
        for alive in player_alive.iter_mut().skip(1) {
            *alive = false;
        }
        let after = campaign.resolve_battle(
            &db,
            pirate,
            &BattleResult {
                player_alive,
                enemy_alive: vec![false; enemy_ships],
            },
        );
        assert_eq!(after.ships_lost, 30);
        assert!(
            campaign.player.capacity < before,
            "capacity follows the losses"
        );
        let modules: u32 = campaign
            .wreckage()
            .unwrap()
            .lots
            .iter()
            .filter(|(lot, _)| matches!(lot, Lot::Module(_)))
            .map(|(_, units)| units)
            .sum();
        assert!(modules > 0, "some modules of the dead survive");
        let picks = campaign.wreckage().unwrap().lots.clone();
        campaign.take_wreckage(&picks);
        assert!(campaign.player.modules.values().sum::<u32>() >= modules);
    }

    #[test]
    fn running_leaves_no_wreckage_and_the_roll_is_the_same_after_a_reload() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        let enemy_ships = fleet_mut(&mut campaign, pirate).ships.len();
        let mut survivors = vec![false; enemy_ships];
        survivors[0] = true;
        let after = campaign.resolve_battle(
            &db,
            pirate,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: survivors,
            },
        );
        assert!(after.enemy_ships_destroyed > 0 || enemy_ships == 1);
        assert!(!after.wreckage && campaign.wreckage().is_none());

        let (mut campaign, pirate) = with_pirate(&db);
        win(&mut campaign, &db, pirate, 200);
        let restored = Campaign::restore(&db, campaign.snapshot()).unwrap();
        assert_eq!(restored.wreckage(), campaign.wreckage());
    }

    #[test]
    fn a_destroyed_fleet_is_rebuilt_from_its_factions_goods_or_not_at_all() {
        let db = db();
        // A trader whose faction has a yard in the system.
        let mut campaign = (0..60)
            .map(|seed| Campaign::new(&db, generate(&db, seed).unwrap(), None).unwrap())
            .find(|campaign| {
                campaign.here.fleets.iter().any(|fleet| {
                    fleet.role == FleetRole::Trader
                        && campaign
                            .here
                            .economy
                            .stations
                            .iter()
                            .any(|station| station.shipyard && station.owner == fleet.faction)
                })
            })
            .expect("some seed has a trader with a yard");
        let trader = campaign
            .here
            .fleets
            .iter()
            .find(|f| f.role == FleetRole::Trader)
            .unwrap()
            .id;
        let ships = fleet_mut(&mut campaign, trader).ships.len();
        campaign.resolve_battle(
            &db,
            trader,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![false; ships],
            },
        );
        let fleets = campaign.here.fleets.len();
        // Give the yards the goods a Tender hull takes.
        for station in &mut campaign.here.economy.stations {
            if station.shipyard {
                let goods: Vec<GoodId> = station.stock.keys().cloned().collect();
                for good in goods {
                    let target = station.target(&good).unwrap();
                    let stock = station.stock.get_mut(&good).unwrap();
                    stock.amount = stock.amount.max(target * 2.5);
                }
            }
        }
        let stock = |c: &Campaign| -> f64 {
            c.here
                .economy
                .stations
                .iter()
                .flat_map(|s| s.stock.values())
                .map(|s| s.amount)
                .sum()
        };
        let before = stock(&campaign);

        // Too soon.
        campaign.day += 1.0;
        campaign.here.process_rebuilds(campaign.day);
        assert_eq!(campaign.here.fleets.len(), fleets);

        campaign.day += 20.0;
        campaign.here.process_rebuilds(campaign.day);
        assert_eq!(campaign.here.fleets.len(), fleets + 1, "rebuilt");
        assert_eq!(campaign.here.rebuilds.len(), 0);
        assert!(stock(&campaign) < before, "the yard paid in goods");
        let new = campaign
            .here
            .fleets
            .iter()
            .find(|f| f.id == trader)
            .unwrap();
        assert_eq!(new.ships, new.original);

        // A faction with no yard cannot replace its losses.
        let (mut campaign, pirate) = with_pirate(&db);
        for station in &mut campaign.here.economy.stations {
            station.shipyard &= station.owner
                != campaign
                    .here
                    .fleets
                    .iter()
                    .find(|f| f.id == pirate)
                    .unwrap()
                    .faction;
        }
        let ships = fleet_mut(&mut campaign, pirate).ships.len();
        campaign.resolve_battle(
            &db,
            pirate,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![false; ships],
            },
        );
        campaign.day += 100.0;
        campaign.here.process_rebuilds(campaign.day);
        assert_eq!(campaign.here.rebuilds.len(), 0);
        assert!(
            campaign.here.fleets.iter().all(|f| f.id != pirate),
            "gone for good"
        );
    }
}
