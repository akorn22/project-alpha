//! Saving and restoring a campaign (save format 8, DECISIONS 0035, 0037, 0038 and 0040).
//!
//! Every star system and interstellar space are pure functions of their seeds
//! and the content, so a snapshot holds only what has changed since a fresh
//! start: the clock, the player, and per place the stations' stock and people,
//! the fleets and the contract boards. Restoring regenerates every place and
//! lays that state over it.

use crate::campaign::{Campaign, Fleet, TimeSpeed};
use crate::contracts::Contract;
use crate::dock::Player;
use crate::economy::{Economy, EconomyError, Item};
use crate::encounter::Rebuild;
use crate::fleets::{NpcFleet, Plan};
use crate::galaxy::{interstellar, name_apart};
use crate::generate::{GenError, generate};
use crate::state::SystemState;
use crate::system::{Location, StationId, System, SystemId};
use alpha_content::prelude::{ContentDb, FactionId, GoodId, ShipSpawn};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The changing state of one station.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StationSnapshot {
    pub owner: FactionId,
    pub population: f64,
    pub abandoned: bool,
    pub efficiency: f64,
    /// Units on hand of every good the station deals in.
    pub stock: BTreeMap<GoodId, f64>,
    /// A shipyard's shelf.
    pub items: BTreeMap<Item, u32>,
}

/// The changing state of one place of the galaxy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemSnapshot {
    pub location: Location,
    /// A star system is generated again from this.
    pub seed: u64,
    /// Game hours its economy has simulated.
    pub hours: u64,
    pub stations: Vec<StationSnapshot>,
    pub fleets: Vec<NpcFleet>,
    pub rebuilds: Vec<Rebuild>,
    pub offers: Vec<Contract>,
}

/// Everything a save needs to bring a campaign back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Interstellar space is generated again from this.
    pub galaxy_seed: u64,
    /// The place the fleet is in, then every other one.
    pub here: SystemSnapshot,
    pub away: Vec<SystemSnapshot>,
    pub next_fleet: u16,
    pub day: f64,
    pub speed: TimeSpeed,
    /// The speed to go back to when undocking.
    pub resume: TimeSpeed,
    pub docked: Option<StationId>,
    pub fleet: Fleet,
    pub player: Player,
    pub ships: Vec<ShipSpawn>,
    pub next_contract: u32,
    pub contracts_day: u64,
    /// What happened, and how much of it the player has been told about.
    #[serde(default)]
    pub log: Vec<crate::log::LogEntry>,
    #[serde(default)]
    pub toasted: usize,
    /// Wreckage the player has not picked through yet.
    #[serde(default)]
    pub wreckage: Option<crate::salvage::Wreckage>,
}

#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    #[error("a system could not be generated again: {0}")]
    Generate(#[from] GenError),
    #[error("{0}")]
    Economy(#[from] EconomyError),
    /// The save does not fit the content it is being loaded into.
    #[error("the save does not match the content: {0}")]
    Mismatch(String),
}

fn mismatch<T>(message: impl Into<String>) -> Result<T, RestoreError> {
    Err(RestoreError::Mismatch(message.into()))
}

fn snapshot_of(state: &SystemState) -> SystemSnapshot {
    SystemSnapshot {
        location: state.location,
        seed: state.system.seed,
        hours: state.economy.hours,
        stations: state
            .economy
            .stations
            .iter()
            .map(|station| StationSnapshot {
                owner: station.owner.clone(),
                population: station.population,
                abandoned: station.abandoned,
                efficiency: station.efficiency,
                stock: station
                    .stock
                    .iter()
                    .map(|(good, stock)| (good.clone(), stock.amount))
                    .collect(),
                items: station.items.clone(),
            })
            .collect(),
        fleets: state.fleets.clone(),
        rebuilds: state.rebuilds.clone(),
        offers: state.offers.clone(),
    }
}

/// Lay `saved` over a freshly generated `system`, checking that it fits.
fn restore_state(
    db: &ContentDb,
    system: System,
    saved: SystemSnapshot,
) -> Result<SystemState, RestoreError> {
    let mut economy = Economy::new(db, &system)?;
    let name = &system.name;
    if saved.stations.len() != economy.stations.len() {
        return mismatch(format!(
            "{name}: {} stations saved, {} generated",
            saved.stations.len(),
            economy.stations.len()
        ));
    }
    for (index, (state, station)) in economy.stations.iter_mut().zip(&saved.stations).enumerate() {
        if !state.stock.keys().eq(station.stock.keys()) {
            return mismatch(format!("{name}: station #{index} deals in other goods"));
        }
        state.owner = station.owner.clone();
        state.population = station.population;
        state.abandoned = station.abandoned;
        state.efficiency = station.efficiency;
        if let Some(item) = station
            .items
            .keys()
            .find(|item| !economy.items.contains_key(item))
        {
            return mismatch(format!(
                "{name}: station #{index} holds an unknown {item:?}"
            ));
        }
        state.items.clone_from(&station.items);
        for (good, amount) in &station.stock {
            if let Some(stock) = state.stock.get_mut(good) {
                stock.amount = *amount;
            }
        }
    }
    economy.hours = saved.hours;

    let stations = economy.stations.len();
    let bodies = system.bodies.len();
    let station_ok = |id: StationId| usize::from(id.0) < stations;
    for fleet in saved
        .fleets
        .iter()
        .chain(saved.rebuilds.iter().map(|rebuild| &rebuild.fleet))
    {
        let plan_ok = match &fleet.plan {
            Plan::Docked { station, .. } | Plan::Deliver { station } => station_ok(*station),
            // A destination in another system is checked with the others below.
            Plan::Pickup {
                station,
                dest,
                abroad,
                ..
            } => station_ok(*station) && (abroad.is_some() || station_ok(*dest)),
            Plan::Leave { .. } | Plan::Transit { .. } => true,
            Plan::Patrol { to } => station_ok(*to),
            Plan::Lurk { body } | Plan::Intercept { home: body } => usize::from(body.0) < bodies,
        };
        if !plan_ok || fleet.home.is_some_and(|body| usize::from(body.0) >= bodies) {
            return mismatch(format!(
                "{name}: fleet {} refers to something that is not there",
                fleet.id.0
            ));
        }
    }
    Ok(SystemState {
        location: saved.location,
        system,
        economy,
        fleets: saved.fleets,
        rebuilds: saved.rebuilds,
        offers: saved.offers,
    })
}

/// Check that the traders bound for another system name a station that is
/// there.
fn check_destinations(states: &[SystemState]) -> Result<(), RestoreError> {
    let stations = |id: SystemId| {
        states
            .iter()
            .find(|state| state.location == Location::System(id))
            .map(|state| state.economy.stations.len())
    };
    for fleet in states.iter().flat_map(|state| &state.fleets) {
        let (to, dest) = match &fleet.plan {
            Plan::Leave { to, dest }
            | Plan::Transit { to, dest }
            | Plan::Pickup {
                abroad: Some(to),
                dest,
                ..
            } => (*to, *dest),
            _ => continue,
        };
        if stations(to).is_none_or(|count| usize::from(dest.0) >= count) {
            return mismatch(format!(
                "fleet {} is bound for a station that is not there",
                fleet.id.0
            ));
        }
    }
    Ok(())
}

impl Campaign {
    /// The state worth saving.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            galaxy_seed: self.galaxy_seed,
            here: snapshot_of(&self.here),
            away: self.away.iter().map(snapshot_of).collect(),
            next_fleet: self.next_fleet,
            day: self.day,
            speed: self.speed,
            resume: self.resume,
            docked: self.docked,
            fleet: self.fleet.clone(),
            player: self.player.clone(),
            ships: self.ships.clone(),
            next_contract: self.next_contract,
            contracts_day: self.contracts_day,
            log: self.log.clone(),
            toasted: self.toasted,
            wreckage: self.wreckage.clone(),
        }
    }

    /// Bring a campaign back from a snapshot, against the content it was saved
    /// with.
    ///
    /// # Errors
    /// When a system cannot be generated again, or the snapshot names systems,
    /// stations, goods or ships the content does not have.
    pub fn restore(db: &ContentDb, snapshot: Snapshot) -> Result<Self, RestoreError> {
        // Star systems in id order, generated again, then told apart by name
        // exactly as the galaxy did.
        let mut saved: Vec<SystemSnapshot> = std::iter::once(snapshot.here)
            .chain(snapshot.away)
            .collect();
        let mut stars: Vec<(SystemId, u64)> = saved
            .iter()
            .filter_map(|place| match place.location {
                Location::System(id) => Some((id, place.seed)),
                Location::Interstellar => None,
            })
            .collect();
        stars.sort_unstable();
        if stars
            .iter()
            .enumerate()
            .any(|(index, (id, _))| usize::from(id.0) != index)
        {
            return mismatch("the saved systems are not numbered in order");
        }
        let mut systems = stars
            .iter()
            .map(|(_, seed)| generate(db, *seed))
            .collect::<Result<Vec<_>, _>>()?;
        name_apart(&mut systems);
        let mut space = Some(interstellar(db, snapshot.galaxy_seed, &systems)?);
        let mut systems: Vec<Option<System>> = systems.into_iter().map(Some).collect();

        let mut states = Vec::new();
        for place in saved.drain(..) {
            let system = match place.location {
                Location::System(id) => systems[usize::from(id.0)].take(),
                Location::Interstellar => space.take(),
            };
            let Some(system) = system else {
                return mismatch("a place is saved twice");
            };
            states.push(restore_state(db, system, place)?);
        }
        check_destinations(&states)?;
        let mut states = states.into_iter();
        let Some(here) = states.next() else {
            return mismatch("the save has no place for the fleet");
        };
        if snapshot
            .docked
            .is_some_and(|id| usize::from(id.0) >= here.economy.stations.len())
        {
            return mismatch("the fleet is docked at a station that does not exist");
        }
        if let Some(wreckage) = &snapshot.wreckage {
            for lot in wreckage.lots.keys() {
                let known = match lot {
                    crate::salvage::Lot::Good(good) => here.economy.goods.contains_key(good),
                    crate::salvage::Lot::Module(module) => db.module(module).is_some(),
                };
                if !known {
                    return mismatch("the wreckage holds something the content does not have");
                }
            }
        }
        let mut campaign = Self {
            galaxy_seed: snapshot.galaxy_seed,
            here,
            away: states.collect(),
            next_fleet: snapshot.next_fleet,
            day: snapshot.day,
            speed: snapshot.speed,
            fleet: snapshot.fleet,
            player: snapshot.player,
            ships: snapshot.ships,
            encounter: None,
            wreckage: snapshot.wreckage,
            rules: crate::campaign::encounter_rules(db),
            galaxy: crate::campaign::galaxy_rules(db),
            next_contract: snapshot.next_contract,
            contracts_day: snapshot.contracts_day,
            log: snapshot.log,
            toasted: snapshot.toasted,
            docked: snapshot.docked,
            resume: snapshot.resume,
            mining: None,
            protection: Vec::new(),
        };
        // Standing is saved; this only applies its bands to the economies.
        campaign.seed_standing(db);
        campaign.refresh_capacity(db)?;
        Ok(campaign)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::BattleResult;
    use crate::system::StationId;

    use glam::DVec2;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    /// A campaign with some history: trades, bought items, fleets that moved, a
    /// destroyed fleet waiting to be rebuilt.
    fn played(db: &ContentDb) -> Campaign {
        let mut campaign = Campaign::new(db, generate(db, 3).unwrap(), None).unwrap();
        campaign.player.credits = 100_000;
        {
            let mut dock = campaign.dock(StationId(0)).unwrap();
            let good = dock
                .rows()
                .into_iter()
                .find(|row| row.stock > 20.0)
                .unwrap()
                .good;
            dock.buy(&good, 5).unwrap();
            let item = dock
                .items()
                .into_iter()
                .find(|row| row.price.is_ok())
                .unwrap()
                .item;
            dock.buy_item(&item).unwrap();
            dock.undock();
        }
        campaign.log(
            crate::log::LogKind::World,
            "A note for the log.",
            Some(crate::log::Subject::Station {
                system: campaign.location(),
                id: StationId(1),
            }),
        );
        campaign.speed = TimeSpeed::X100;
        campaign.fleet.position = DVec2::new(1.0e7, 0.0);
        for _ in 0..6000 {
            campaign.step(DVec2::ZERO);
        }
        let victim = campaign.here.fleets[0].id;
        let ships = campaign.here.fleets[0].ships.len();
        campaign.resolve_battle(
            db,
            victim,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![false; ships],
            },
        );
        // Keep the wreck waiting, so the save holds a rebuild.
        campaign.here.rebuilds[0].ready = campaign.day + 1000.0;
        for _ in 0..500 {
            campaign.step(DVec2::ZERO);
        }
        campaign
    }

    #[test]
    fn a_played_campaign_comes_back_exactly() {
        let db = db();
        let campaign = played(&db);
        assert!(campaign.day > 20.0 && !campaign.here.rebuilds.is_empty());
        let restored = Campaign::restore(&db, campaign.snapshot()).unwrap();
        assert_eq!(restored, campaign);

        // And keeps behaving identically from there.
        let (mut a, mut b) = (campaign, restored);
        for _ in 0..2000 {
            a.step(DVec2::ZERO);
            b.step(DVec2::ZERO);
        }
        assert_eq!(a, b);
    }

    #[test]
    fn a_docked_fleet_is_still_docked() {
        let db = db();
        let mut campaign = Campaign::new(&db, generate(&db, 4).unwrap(), None).unwrap();
        campaign.dock(StationId(0)).unwrap();
        let restored = Campaign::restore(&db, campaign.snapshot()).unwrap();
        assert!(restored.is_docked());
        assert_eq!(restored, campaign);
    }

    #[test]
    fn a_save_that_does_not_fit_is_refused() {
        let db = db();
        let campaign = played(&db);

        let mut snapshot = campaign.snapshot();
        snapshot.here.stations.pop();
        assert!(matches!(
            Campaign::restore(&db, snapshot),
            Err(RestoreError::Mismatch(_))
        ));

        let mut snapshot = campaign.snapshot();
        snapshot.docked = Some(StationId(500));
        assert!(matches!(
            Campaign::restore(&db, snapshot),
            Err(RestoreError::Mismatch(_))
        ));

        let mut snapshot = campaign.snapshot();
        snapshot.here.fleets[0].plan = Plan::Patrol { to: StationId(500) };
        assert!(matches!(
            Campaign::restore(&db, snapshot),
            Err(RestoreError::Mismatch(_))
        ));

        let mut snapshot = campaign.snapshot();
        snapshot.here.stations[0].stock.clear();
        assert!(matches!(
            Campaign::restore(&db, snapshot),
            Err(RestoreError::Mismatch(_))
        ));
    }

    /// FNV-1a: the same on every platform and Rust version, unlike the
    /// standard library's hasher.
    fn fnv(text: &str) -> u64 {
        text.bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3)
        })
    }

    /// A save keeps only what changed and generates the rest again, so any
    /// change to the generators silently moves old saves onto a different
    /// galaxy.
    #[test]
    fn generation_has_not_changed_since_the_save_version() {
        const HASH: u64 = 0x45F2_3364_C3A0_CC09;
        let db = db();
        let galaxy = crate::generate_galaxy(&db, 1).unwrap();
        let fresh = Campaign::new_galaxy(&db, 1).unwrap().snapshot();
        let hash = fnv(&format!("{galaxy:?}\n{fresh:?}"));
        assert_eq!(
            hash, HASH,
            "generation changed ({hash:#018x}): bump alpha_save::VERSION and put this hash in HASH"
        );
    }
}
