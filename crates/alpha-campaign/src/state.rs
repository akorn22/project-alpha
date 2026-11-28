//! One place of the galaxy and everything in it that changes: a star system,
//! or interstellar space (DECISIONS 0037). The campaign holds the one the
//! player's fleet is in and all the others, and simulates every one of them.

use crate::contracts::Contract;
use crate::economy::{Buyer, Economy, EconomyError, Item};
use crate::encounter::{REBUILD_RETRY_DAYS, Rebuild};
use crate::fleets::{self, FleetId, NpcFleet, Plan, Presence};
use crate::system::{Location, System};
use alpha_content::prelude::ContentDb;

#[derive(Debug, Clone, PartialEq)]
pub struct SystemState {
    pub location: Location,
    pub system: System,
    pub economy: Economy,
    /// Traders, patrols and pirates here.
    pub fleets: Vec<NpcFleet>,
    /// Fleets that were destroyed and are being built again.
    pub rebuilds: Vec<Rebuild>,
    /// Contracts the stations here offer.
    pub offers: Vec<Contract>,
}

impl SystemState {
    /// A fresh place: markets at their targets and the starting fleets, whose
    /// ids continue from `next_fleet` (fleet ids are unique in the galaxy).
    ///
    /// # Errors
    /// When the content has no economy tuning.
    pub fn new(
        db: &ContentDb,
        location: Location,
        system: System,
        next_fleet: &mut u16,
    ) -> Result<Self, EconomyError> {
        let economy = Economy::new(db, &system)?;
        let mut fleets = match location {
            Location::System(_) => fleets::spawn(db, &system, &economy),
            Location::Interstellar => Vec::new(),
        };
        for fleet in &mut fleets {
            fleet.id = FleetId(*next_fleet);
            *next_fleet += 1;
        }
        Ok(Self {
            location,
            system,
            economy,
            fleets,
            rebuilds: Vec::new(),
            offers: Vec::new(),
        })
    }

    /// Run the economy up to `day`, one tick per game hour, and move the fleets
    /// by `dt` days. `presence` is the player as the fleets here see it, and
    /// `interstellar_speed` the speed factor of fleets between the systems.
    pub(crate) fn advance(
        &mut self,
        day: f64,
        dt: f64,
        presence: Presence,
        interstellar_speed: f64,
    ) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let due = (day * 24.0).floor() as u64;
        while self.economy.hours < due {
            self.economy.tick();
        }
        fleets::advance(
            &mut self.fleets,
            &self.system,
            &mut self.economy,
            day,
            dt,
            presence,
            match self.location {
                Location::Interstellar => interstellar_speed,
                Location::System(_) => 1.0,
            },
        );
    }

    /// Build fleets again whose time has come, paying in goods from a yard of
    /// their faction. A faction with no yard cannot replace its losses.
    pub(crate) fn process_rebuilds(&mut self, day: f64) {
        if self.rebuilds.iter().all(|rebuild| rebuild.ready > day) {
            return;
        }
        let mut waiting = Vec::new();
        for mut rebuild in std::mem::take(&mut self.rebuilds) {
            if rebuild.ready > day {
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
                fleet.position = self.system.station_position(station, day);
                fleet.plan = match fleet.home {
                    Some(body) => Plan::Lurk { body },
                    None => Plan::Docked {
                        station,
                        until: day,
                    },
                };
                self.fleets.push(fleet);
            } else {
                rebuild.ready = day + REBUILD_RETRY_DAYS;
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
    use crate::campaign::{Campaign, TimeSpeed};
    use crate::system::Location;
    use alpha_content::load_mods;
    use alpha_content::prelude::ContentDb;
    use glam::DVec2;
    use std::collections::BTreeSet;
    use std::path::Path;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
    }

    #[test]
    fn a_galaxy_campaign_simulates_every_place() {
        let db = db();
        let mut campaign = Campaign::new_galaxy(&db, 11).unwrap();
        assert_eq!(
            campaign.location(),
            Location::System(crate::system::SystemId(0))
        );
        let places = 1 + campaign.away.len();
        let systems = campaign
            .place(Location::Interstellar)
            .unwrap()
            .system
            .bodies
            .len();
        assert_eq!(places, systems + 1, "every system and interstellar space");

        let ids: Vec<_> = std::iter::once(&campaign.here)
            .chain(&campaign.away)
            .flat_map(|state| state.fleets.iter().map(|fleet| fleet.id))
            .collect();
        let unique: BTreeSet<_> = ids.iter().collect();
        assert_eq!(
            unique.len(),
            ids.len(),
            "fleet ids are unique in the galaxy"
        );

        campaign.speed = TimeSpeed::X100;
        for _ in 0..600 {
            campaign.step(DVec2::ZERO);
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let due = (campaign.day * 24.0).floor() as u64;
        for state in std::iter::once(&campaign.here).chain(&campaign.away) {
            assert_eq!(state.economy.hours, due, "{} keeps up", state.system.name);
        }
    }

    #[test]
    fn a_galaxy_comes_back_from_its_save() {
        let db = db();
        let mut campaign = Campaign::new_galaxy(&db, 11).unwrap();
        // Encounters are not saved; keep everyone away from the player.
        for state in std::iter::once(&mut campaign.here).chain(&mut campaign.away) {
            for fleet in &mut state.fleets {
                fleet.engaged_until = f64::MAX;
            }
        }
        campaign.speed = TimeSpeed::X100;
        for _ in 0..300 {
            campaign.step(DVec2::ZERO);
        }
        let restored = Campaign::restore(&db, campaign.snapshot()).unwrap();
        assert_eq!(restored, campaign);
    }
}
