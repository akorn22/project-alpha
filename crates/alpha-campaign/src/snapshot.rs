//! Saving and restoring a campaign.
//!
//! The system is a pure function of its seed and the content, so a snapshot
//! holds only what has changed since a fresh start: the clock, the player, the
//! stations' stock and people, and the fleets. Restoring regenerates the system
//! and lays that state over it.

use crate::campaign::{Campaign, Fleet, TimeSpeed};
use crate::dock::Player;
use crate::economy::{Economy, EconomyError};
use crate::encounter::Rebuild;
use crate::fleets::{NpcFleet, Plan};
use crate::generate::{GenError, generate};
use crate::system::StationId;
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
}

/// Everything a save needs to bring a campaign back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The system is generated again from this.
    pub seed: u64,
    pub day: f64,
    pub speed: TimeSpeed,
    /// The speed to go back to when undocking.
    pub resume: TimeSpeed,
    pub docked: Option<StationId>,
    pub fleet: Fleet,
    /// Game hours the economy has simulated.
    pub hours: u64,
    pub stations: Vec<StationSnapshot>,
    pub player: Player,
    pub ships: Vec<ShipSpawn>,
    pub fleets: Vec<NpcFleet>,
    pub rebuilds: Vec<Rebuild>,
    #[serde(default)]
    pub offers: Vec<crate::contracts::Contract>,
    #[serde(default)]
    pub next_contract: u32,
    #[serde(default)]
    pub contracts_day: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    #[error("the system could not be generated again: {0}")]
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

impl Campaign {
    /// The state worth saving.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            seed: self.system.seed,
            day: self.day,
            speed: self.speed,
            resume: self.resume,
            docked: self.docked,
            fleet: self.fleet.clone(),
            hours: self.economy.hours,
            stations: self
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
                })
                .collect(),
            player: self.player.clone(),
            ships: self.ships.clone(),
            fleets: self.fleets.clone(),
            rebuilds: self.rebuilds.clone(),
            offers: self.offers.clone(),
            next_contract: self.next_contract,
            contracts_day: self.contracts_day,
        }
    }

    /// Bring a campaign back from a snapshot, against the content it was saved
    /// with.
    ///
    /// # Errors
    /// When the system cannot be generated again, or the snapshot names
    /// stations, goods or ships the content does not have.
    pub fn restore(db: &ContentDb, snapshot: Snapshot) -> Result<Self, RestoreError> {
        let system = generate(db, snapshot.seed)?;
        let mut economy = Economy::new(db, &system)?;
        if snapshot.stations.len() != economy.stations.len() {
            return mismatch(format!(
                "{} stations saved, {} generated",
                snapshot.stations.len(),
                economy.stations.len()
            ));
        }
        for (index, (state, saved)) in economy
            .stations
            .iter_mut()
            .zip(&snapshot.stations)
            .enumerate()
        {
            if !state.stock.keys().eq(saved.stock.keys()) {
                return mismatch(format!("station #{index} deals in other goods"));
            }
            state.owner = saved.owner.clone();
            state.population = saved.population;
            state.abandoned = saved.abandoned;
            state.efficiency = saved.efficiency;
            for (good, amount) in &saved.stock {
                if let Some(stock) = state.stock.get_mut(good) {
                    stock.amount = *amount;
                }
            }
        }
        economy.hours = snapshot.hours;

        let stations = economy.stations.len();
        let bodies = system.bodies.len();
        let station_ok = |id: StationId| usize::from(id.0) < stations;
        if snapshot.docked.is_some_and(|id| !station_ok(id)) {
            return mismatch("the fleet is docked at a station that does not exist");
        }
        for fleet in snapshot
            .fleets
            .iter()
            .chain(snapshot.rebuilds.iter().map(|rebuild| &rebuild.fleet))
        {
            let plan_ok = match &fleet.plan {
                Plan::Docked { station, .. } | Plan::Deliver { station } => station_ok(*station),
                Plan::Pickup { station, dest, .. } => station_ok(*station) && station_ok(*dest),
                Plan::Patrol { to } => station_ok(*to),
                Plan::Lurk { body } | Plan::Intercept { home: body } => {
                    usize::from(body.0) < bodies
                }
            };
            if !plan_ok || fleet.home.is_some_and(|body| usize::from(body.0) >= bodies) {
                return mismatch(format!(
                    "fleet {} refers to something that is not there",
                    fleet.id.0
                ));
            }
        }

        let mut campaign = Self {
            system,
            day: snapshot.day,
            speed: snapshot.speed,
            fleet: snapshot.fleet,
            economy,
            player: snapshot.player,
            ships: snapshot.ships,
            fleets: snapshot.fleets,
            rebuilds: snapshot.rebuilds,
            encounter: None,
            rules: crate::campaign::encounter_rules(db),
            offers: snapshot.offers,
            next_contract: snapshot.next_contract,
            contracts_day: snapshot.contracts_day,
            news: Vec::new(),
            docked: snapshot.docked,
            resume: snapshot.resume,
        };
        // Older saves have no standing yet; they start from the relations.
        campaign.seed_standing(db);
        // Nor any contracts: fill the boards.
        if campaign.next_contract == 0 {
            campaign.refresh_contracts();
        }
        campaign.refresh_capacity(db)?;
        Ok(campaign)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::BattleResult;
    use crate::system::StationId;
    use alpha_content::load_mods;
    use glam::DVec2;
    use std::path::Path;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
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
            dock.buy_item(&crate::economy::Item::Module(
                "base.module.cargo_hold_small".parse().unwrap(),
            ))
            .unwrap();
            dock.undock();
        }
        campaign.speed = TimeSpeed::X100;
        campaign.fleet.position = DVec2::new(1.0e7, 0.0);
        for _ in 0..6000 {
            campaign.step(DVec2::ZERO);
        }
        let victim = campaign.fleets[0].id;
        let ships = campaign.fleets[0].ships.len();
        campaign.resolve_battle(
            victim,
            &BattleResult {
                player_alive: vec![true; campaign.ships.len()],
                enemy_alive: vec![false; ships],
            },
        );
        for _ in 0..500 {
            campaign.step(DVec2::ZERO);
        }
        campaign
    }

    #[test]
    fn a_played_campaign_comes_back_exactly() {
        let db = db();
        let campaign = played(&db);
        assert!(campaign.day > 20.0 && !campaign.rebuilds.is_empty());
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
        snapshot.stations.pop();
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
        snapshot.fleets[0].plan = Plan::Patrol { to: StationId(500) };
        assert!(matches!(
            Campaign::restore(&db, snapshot),
            Err(RestoreError::Mismatch(_))
        ));

        let mut snapshot = campaign.snapshot();
        snapshot.stations[0].stock.clear();
        assert!(matches!(
            Campaign::restore(&db, snapshot),
            Err(RestoreError::Mismatch(_))
        ));
    }
}
