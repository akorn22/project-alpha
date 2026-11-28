//! Fights between the player's fleet and hostile NPC fleets, and what they leave
//! behind. The combat itself runs in the arena (DECISIONS 0034): this module
//! decides when a fight starts, what the arena is made of, and how the survivors
//! change the system afterwards.

use crate::campaign::Campaign;
use crate::economy::{Buyer, Item};
use crate::fleets::{FleetId, NpcFleet, Plan};
use alpha_content::prelude::{
    AiOrder, Difficulty, GoodId, Ingredient, ScenarioDef, ScenarioId, ShipCondition, ShipSpawn,
};
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// A hostile fleet this close to the player starts a fight, in system units.
pub const CONTACT_RADIUS: f64 = 40.0;
/// Days the survivors of a fight leave the player alone.
const RESPITE_DAYS: f64 = 3.0;
/// Share of a destroyed ship's ingredient value the player salvages. A
/// placeholder: a corvette's wreck comes to about one good trade trip.
const SALVAGE_SHARE: f64 = 0.04;
/// Days a faction takes to rebuild a destroyed fleet, and between attempts when
/// its yard lacks the goods.
const REBUILD_DAYS: f64 = 12.0;
const REBUILD_RETRY_DAYS: f64 = 4.0;

/// Arena size and where the sides start, in arena units.
const ARENA: Vec2 = Vec2::new(4400.0, 2800.0);
const SIDE_X: f32 = 900.0;
const LANE: f32 = 350.0;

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
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BattleResult {
    pub player_alive: Vec<bool>,
    pub enemy_alive: Vec<bool>,
    /// The damage each ship carries out of the fight, by the same index; empty
    /// leaves every ship's condition as it was.
    pub player_condition: Vec<Option<ShipCondition>>,
    pub enemy_condition: Vec<Option<ShipCondition>>,
}

/// Give each ship the condition it came out of the fight in.
fn carry_damage(ships: &mut [ShipSpawn], conditions: &[Option<ShipCondition>]) {
    if conditions.is_empty() {
        return;
    }
    assert_eq!(conditions.len(), ships.len(), "conditions");
    for (ship, condition) in ships.iter_mut().zip(conditions) {
        ship.condition.clone_from(condition);
    }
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
    /// Credits the wrecks were worth.
    pub salvage: i64,
    /// Goods taken from the enemy hold.
    pub loot: Vec<(GoodId, u32)>,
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

/// The arena scenario for the player's ships against `enemy`.
///
/// # Panics
/// If `player_ships` is empty, or the generated id is not a valid id.
#[must_use]
pub fn scenario(id: &str, player_ships: &[ShipSpawn], enemy: &NpcFleet) -> ScenarioDef {
    let mut ships = player_ships
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, ship)| {
            let ai = (index > 0).then_some(AiOrder::Chase);
            placed(
                ship,
                -SIDE_X - 200.0 * f32::from(u8::from(index > 0)),
                lane(index),
                0.0,
                ai,
            )
        });
    let player = ships.next().expect("a campaign always has a ship");
    let allies: Vec<ShipSpawn> = ships.collect();
    let hostiles = enemy
        .ships
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, ship)| {
            placed(
                ship,
                SIDE_X + 150.0 * f32::from(u8::from(index > 0)),
                lane(index),
                std::f32::consts::PI,
                Some(AiOrder::Chase),
            )
        })
        .collect();
    ScenarioDef {
        id: ScenarioId::new(id).expect("a valid encounter id"),
        name: format!("Encounter with {}", enemy.name),
        description: String::new(),
        difficulty: Difficulty::Normal,
        player,
        allies,
        hostiles,
        arena: Some(ARENA),
    }
}

impl Campaign {
    /// A fleet that has caught the player, if one has. Taking it clears it.
    pub fn take_contact(&mut self) -> Option<FleetId> {
        self.pending_contact.take()
    }

    /// The arena scenario for the fight with `fleet`.
    #[must_use]
    pub fn battle_scenario(&self, fleet: FleetId) -> Option<ScenarioDef> {
        let enemy = self.fleets.iter().find(|f| f.id == fleet)?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let day = self.day.max(0.0) as u64;
        let id = format!("campaign.encounter.{}.{day}", fleet.0);
        Some(scenario(&id, &self.ships, enemy))
    }

    /// Notice a hostile fleet within reach of the player and stop the clock.
    pub(crate) fn detect_contact(&mut self) {
        if self.pending_contact.is_some() || self.is_docked() {
            return;
        }
        let caught = self.fleets.iter().find(|fleet| {
            self.economy.is_hostile(&fleet.faction)
                && self.day >= fleet.engaged_until
                && fleet.position.distance(self.fleet.position) <= CONTACT_RADIUS
        });
        if let Some(fleet) = caught {
            self.pending_contact = Some(fleet.id);
            self.speed = crate::campaign::TimeSpeed::Paused;
        }
    }

    /// Credits the wreck of `ship` is worth: a share of its ingredients at their
    /// base value.
    fn salvage_value(&self, ship: &ShipSpawn) -> f64 {
        let Some(info) = self.economy.items.get(&Item::Hull(ship.ship.clone())) else {
            return 0.0;
        };
        let cheapest = |family: &str, min_grade: u8| {
            self.economy
                .goods
                .values()
                .filter(|good| good.family.as_deref() == Some(family) && good.grade >= min_grade)
                .map(|good| good.base_value)
                .fold(f64::INFINITY, f64::min)
        };
        let total: f64 = info
            .recipe
            .iter()
            .map(|ingredient| match ingredient {
                Ingredient::Good { good, qty } => {
                    self.economy.goods.get(good).map_or(0.0, |g| g.base_value) * f64::from(*qty)
                }
                Ingredient::Family {
                    family,
                    min_grade,
                    qty,
                } => {
                    let value = cheapest(family, *min_grade);
                    if value.is_finite() {
                        value * f64::from(*qty)
                    } else {
                        0.0
                    }
                }
            })
            .sum();
        total * SALVAGE_SHARE
    }

    /// Apply the result of the fight with `fleet`: remove the dead on both
    /// sides, pay salvage, take loot, and give the survivors a breather. The
    /// caller recomputes the hold with [`Campaign::refresh_capacity`] afterwards.
    ///
    /// # Panics
    /// If `result` does not match the ships on either side.
    pub fn resolve_battle(&mut self, fleet: FleetId, result: &BattleResult) -> Aftermath {
        assert_eq!(result.player_alive.len(), self.ships.len(), "player ships");
        let ships_lost = result.player_alive.iter().filter(|alive| !**alive).count();
        carry_damage(&mut self.ships, &result.player_condition);
        let mut alive = result.player_alive.iter();
        self.ships.retain(|_| *alive.next().unwrap_or(&true));

        let mut after = Aftermath {
            fleet_lost: self.ships.is_empty(),
            ships_lost,
            enemy_ships_destroyed: 0,
            enemy_destroyed: false,
            salvage: 0,
            loot: Vec::new(),
        };
        let Some(index) = self.fleets.iter().position(|f| f.id == fleet) else {
            return after;
        };
        assert_eq!(
            result.enemy_alive.len(),
            self.fleets[index].ships.len(),
            "enemy ships"
        );

        let dead: Vec<ShipSpawn> = self.fleets[index]
            .ships
            .iter()
            .zip(&result.enemy_alive)
            .filter(|(_, alive)| !**alive)
            .map(|(ship, _)| ship.clone())
            .collect();
        after.enemy_ships_destroyed = dead.len();
        #[allow(clippy::cast_possible_truncation)]
        let salvage = dead
            .iter()
            .map(|ship| self.salvage_value(ship))
            .sum::<f64>()
            .round() as i64;
        after.salvage = salvage;
        self.player.credits += salvage;
        self.player.earned += salvage;

        carry_damage(&mut self.fleets[index].ships, &result.enemy_condition);
        let mut alive = result.enemy_alive.iter();
        self.fleets[index]
            .ships
            .retain(|_| *alive.next().unwrap_or(&true));
        if self.fleets[index].ships.is_empty() {
            let mut gone = self.fleets.remove(index);
            after.enemy_destroyed = true;
            after.loot = self.take_loot(&mut gone);
            let mut again = gone.clone();
            again.ships.clone_from(&again.original);
            again.cargo.clear();
            again.trips = 0;
            again.delivered = 0.0;
            self.rebuilds.push(Rebuild {
                fleet: again,
                ready: self.day + REBUILD_DAYS,
            });
        } else {
            self.fleets[index].engaged_until = self.day + RESPITE_DAYS;
        }
        after
    }

    /// Move what fits of a wrecked fleet's cargo into the player's hold.
    fn take_loot(&mut self, wreck: &mut NpcFleet) -> Vec<(GoodId, u32)> {
        let mut taken = Vec::new();
        for (good, units) in std::mem::take(&mut wreck.cargo) {
            let volume = self.economy.goods[&good].volume;
            let free = (self.player.capacity - self.cargo_volume()).max(0.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let fits = ((free / volume).floor().max(0.0) as u32).min(units);
            if fits > 0 {
                *self.player.cargo.entry(good.clone()).or_insert(0) += fits;
                taken.push((good, fits));
            }
        }
        taken
    }

    /// Build fleets again whose time has come, paying in goods from a yard of
    /// their faction. A faction with no yard cannot replace its losses.
    pub(crate) fn process_rebuilds(&mut self) {
        if self.rebuilds.iter().all(|rebuild| rebuild.ready > self.day) {
            return;
        }
        let mut waiting = Vec::new();
        for mut rebuild in std::mem::take(&mut self.rebuilds) {
            if rebuild.ready > self.day {
                waiting.push(rebuild);
                continue;
            }
            let yard = self.economy.stations.iter().position(|station| {
                station.shipyard && !station.abandoned && station.owner == rebuild.fleet.faction
            });
            let Some(yard) = yard else {
                continue; // nowhere to build it: the fleet is gone for good
            };
            let station = crate::system::StationId(u16::try_from(yard).unwrap_or(0));
            if let Some(economy) = self.build_at(station, &rebuild.fleet) {
                self.economy = economy;
                let mut fleet = rebuild.fleet;
                fleet.position = self.system.station_position(station, self.day);
                fleet.plan = match fleet.home {
                    Some(body) => Plan::Lurk { body },
                    None => Plan::Docked {
                        station,
                        until: self.day,
                    },
                };
                self.fleets.push(fleet);
            } else {
                rebuild.ready = self.day + REBUILD_RETRY_DAYS;
                waiting.push(rebuild);
            }
        }
        self.rebuilds = waiting;
    }

    /// The economy after `station` has built every hull of `fleet`, or `None`
    /// when its stock cannot cover them all.
    fn build_at(
        &self,
        station: crate::system::StationId,
        fleet: &NpcFleet,
    ) -> Option<crate::economy::Economy> {
        let mut trial = self.economy.clone();
        for ship in &fleet.ships {
            let quote = trial
                .item_quote_as(station, &Item::Hull(ship.ship.clone()), Buyer::Npc)
                .ok()?;
            trial.take_goods(station, &quote.goods);
        }
        Some(trial)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::TimeSpeed;
    use crate::fleets::Presence;
    use crate::generate;
    use alpha_content::load_mods;
    use alpha_content::prelude::{ContentDb, FleetRole};
    use glam::DVec2;
    use std::path::Path;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
    }

    /// A campaign (seed with at least one pirate) and the id of a pirate.
    fn with_pirate(db: &ContentDb) -> (Campaign, FleetId) {
        for seed in 0..60 {
            let campaign = Campaign::new(db, generate(db, seed).unwrap(), None).unwrap();
            if let Some(pirate) = campaign.fleets.iter().find(|f| f.role == FleetRole::Pirate) {
                let id = pirate.id;
                return (campaign, id);
            }
        }
        panic!("no seed has a pirate");
    }

    fn fleet_mut(campaign: &mut Campaign, id: FleetId) -> &mut NpcFleet {
        campaign.fleets.iter_mut().find(|f| f.id == id).unwrap()
    }

    #[test]
    fn the_scenario_has_both_sides_and_every_ship_builds() {
        let db = db();
        let (campaign, pirate) = with_pirate(&db);
        let scenario = campaign.battle_scenario(pirate).unwrap();
        assert_eq!(1 + scenario.allies.len(), campaign.ships.len());
        let enemy = campaign.fleets.iter().find(|f| f.id == pirate).unwrap();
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
        assert_eq!(campaign.take_contact(), Some(pirate));
        assert_eq!(campaign.take_contact(), None, "taking it clears it");
    }

    #[test]
    fn nobody_attacks_a_docked_fleet_or_one_that_just_fought() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        campaign.speed = TimeSpeed::X1;
        let spot = fleet_mut(&mut campaign, pirate).position;
        campaign.fleet.position = spot;
        // Other fleets may sit nearby too: all of them are resting.
        for fleet in &mut campaign.fleets {
            fleet.engaged_until = 10.0;
        }
        campaign.step(DVec2::ZERO);
        assert_eq!(campaign.take_contact(), None, "still catching its breath");
        // Rested at last. The belt has moved on, so go to where it is now.
        campaign.day = 11.0;
        campaign.step(DVec2::ZERO);
        campaign.fleet.position = fleet_mut(&mut campaign, pirate).position;
        campaign.step(DVec2::ZERO);
        assert_eq!(campaign.take_contact(), Some(pirate));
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
                &mut campaign.fleets,
                &campaign.system,
                &mut campaign.economy,
                day,
                0.01,
                Presence {
                    position: near,
                    targetable: true,
                },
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
            &mut campaign.fleets,
            &campaign.system,
            &mut campaign.economy,
            day + 0.01,
            0.01,
            Presence {
                position: far,
                targetable: true,
            },
        );
        assert!(matches!(
            fleet_mut(&mut campaign, pirate).plan,
            Plan::Lurk { .. }
        ));
        // A docked player is never a target.
        let here = fleet_mut(&mut campaign, pirate).position;
        crate::fleets::advance(
            &mut campaign.fleets,
            &campaign.system,
            &mut campaign.economy,
            day + 0.02,
            0.01,
            Presence {
                position: here,
                targetable: false,
            },
        );
        assert!(matches!(
            fleet_mut(&mut campaign, pirate).plan,
            Plan::Lurk { .. }
        ));
    }

    #[test]
    fn survivors_keep_the_damage_they_came_out_with() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        let enemy_ships = fleet_mut(&mut campaign, pirate).ships.len();
        let hurt = Some(ShipCondition {
            structure: 0.4,
            armor: Vec::new(),
            modules: Vec::new(),
        });
        campaign.resolve_battle(
            pirate,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![true; enemy_ships],
                player_condition: vec![hurt.clone(); campaign.ships.len()],
                enemy_condition: vec![hurt.clone(); enemy_ships],
            },
        );
        assert!(campaign.ships.iter().all(|ship| ship.condition == hurt));
        assert!(
            fleet_mut(&mut campaign, pirate)
                .ships
                .iter()
                .all(|ship| ship.condition == hurt)
        );

        // No conditions reported: nothing changes.
        campaign.resolve_battle(
            pirate,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![true; enemy_ships],
                ..BattleResult::default()
            },
        );
        assert!(campaign.ships.iter().all(|ship| ship.condition == hurt));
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
            pirate,
            &BattleResult {
                player_alive: vec![true, false],
                enemy_alive: vec![true; enemy_ships],
                ..BattleResult::default()
            },
        );
        assert_eq!(campaign.ships.len(), 1);
        assert_eq!(
            (after.ships_lost, after.fleet_lost, after.enemy_destroyed),
            (1, false, false)
        );
        assert!(fleet_mut(&mut campaign, pirate).engaged_until > campaign.day);

        let after = campaign.resolve_battle(
            pirate,
            &BattleResult {
                player_alive: vec![false],
                enemy_alive: vec![true; enemy_ships],
                ..BattleResult::default()
            },
        );
        assert!(after.fleet_lost && campaign.ships.is_empty());
    }

    #[test]
    fn destroying_a_fleet_pays_salvage_and_loot_and_removes_it() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        let ore: GoodId = "base.good.ore".parse().unwrap();
        fleet_mut(&mut campaign, pirate)
            .cargo
            .insert(ore.clone(), 7);
        let credits = campaign.player.credits;
        let enemy_ships = fleet_mut(&mut campaign, pirate).ships.len();
        let after = campaign.resolve_battle(
            pirate,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![false; enemy_ships],
                ..BattleResult::default()
            },
        );
        assert!(after.enemy_destroyed && after.enemy_ships_destroyed == enemy_ships);
        assert!(after.salvage > 0, "a corsair hull is worth something");
        assert_eq!(campaign.player.credits, credits + after.salvage);
        assert_eq!(campaign.player.earned, after.salvage);
        assert_eq!(campaign.player.cargo.get(&ore), Some(&7));
        assert_eq!(after.loot, vec![(ore, 7)]);
        assert!(campaign.fleets.iter().all(|f| f.id != pirate));
        assert_eq!(campaign.rebuilds.len(), 1);
    }

    #[test]
    fn loot_is_limited_by_the_hold() {
        let db = db();
        let (mut campaign, pirate) = with_pirate(&db);
        let ore: GoodId = "base.good.ore".parse().unwrap();
        campaign.player.capacity = 10.0; // ore takes 2 volume a unit
        fleet_mut(&mut campaign, pirate)
            .cargo
            .insert(ore.clone(), 50);
        let enemy_ships = fleet_mut(&mut campaign, pirate).ships.len();
        campaign.resolve_battle(
            pirate,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![false; enemy_ships],
                ..BattleResult::default()
            },
        );
        assert_eq!(campaign.player.cargo.get(&ore), Some(&5));
    }

    #[test]
    fn a_destroyed_fleet_is_rebuilt_from_its_factions_goods_or_not_at_all() {
        let db = db();
        // A trader belongs to the player's own faction, which has a yard.
        let mut campaign = Campaign::new(&db, generate(&db, 3).unwrap(), None).unwrap();
        let trader = campaign
            .fleets
            .iter()
            .find(|f| f.role == FleetRole::Trader)
            .unwrap()
            .id;
        let ships = fleet_mut(&mut campaign, trader).ships.len();
        campaign.resolve_battle(
            trader,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![false; ships],
                ..BattleResult::default()
            },
        );
        let fleets = campaign.fleets.len();
        // Give the yards the goods a Tender hull takes.
        for station in &mut campaign.economy.stations {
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
            c.economy
                .stations
                .iter()
                .flat_map(|s| s.stock.values())
                .map(|s| s.amount)
                .sum()
        };
        let before = stock(&campaign);

        // Too soon.
        campaign.day += 1.0;
        campaign.process_rebuilds();
        assert_eq!(campaign.fleets.len(), fleets);

        campaign.day += 20.0;
        campaign.process_rebuilds();
        assert_eq!(campaign.fleets.len(), fleets + 1, "rebuilt");
        assert_eq!(campaign.rebuilds.len(), 0);
        assert!(stock(&campaign) < before, "the yard paid in goods");
        let new = campaign.fleets.iter().find(|f| f.id == trader).unwrap();
        assert_eq!(new.ships, new.original);

        // A faction with no yard cannot replace its losses.
        let (mut campaign, pirate) = with_pirate(&db);
        for station in &mut campaign.economy.stations {
            station.shipyard &= station.owner
                != campaign
                    .fleets
                    .iter()
                    .find(|f| f.id == pirate)
                    .unwrap()
                    .faction;
        }
        let ships = fleet_mut(&mut campaign, pirate).ships.len();
        campaign.resolve_battle(
            pirate,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![false; ships],
                ..BattleResult::default()
            },
        );
        campaign.day += 100.0;
        campaign.process_rebuilds();
        assert_eq!(campaign.rebuilds.len(), 0);
        assert!(
            campaign.fleets.iter().all(|f| f.id != pirate),
            "gone for good"
        );
    }
}
