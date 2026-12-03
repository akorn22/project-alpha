//! What the player knows: the jobs held and the offers seen on station boards,
//! and the pins that keep chosen stations and fleets in view (the intel screen
//! and the tracked list of the HUD, `docs/CAMPAIGN_UX.md` U9).

use crate::campaign::Campaign;
use crate::contracts::{Contract, ContractId, Task};
use crate::fleets::{FleetId, NpcFleet};
use crate::log::Subject;
use crate::system::{Location, StationId};
use glam::DVec2;

/// Most things the player can have pinned at once.
pub const MAX_PINS: usize = 8;

impl Campaign {
    /// The fleet `id` and the place it is in, wherever it is.
    #[must_use]
    pub fn find_fleet(&self, id: FleetId) -> Option<(Location, &NpcFleet)> {
        std::iter::once(&self.here)
            .chain(&self.away)
            .find_map(|state| {
                state
                    .fleets
                    .iter()
                    .find(|fleet| fleet.id == id)
                    .map(|fleet| (state.location, fleet))
            })
    }

    #[must_use]
    pub fn is_pinned(&self, job: ContractId) -> bool {
        self.player.pinned.contains(&job)
    }

    /// Pin the job `id` (held, or an offer seen), or unpin it if it is pinned.
    /// Returns whether it is pinned now; a full list refuses a new pin.
    pub fn toggle_pin(&mut self, id: ContractId) -> bool {
        if let Some(index) = self.player.pinned.iter().position(|pin| *pin == id) {
            self.player.pinned.remove(index);
            return false;
        }
        self.prune_pins();
        if self.player.pinned.len() >= MAX_PINS || self.job(id).is_none() {
            return false;
        }
        self.player.pinned.push(id);
        true
    }

    /// The job `id`, if the player holds it or has seen it offered.
    #[must_use]
    pub fn job(&self, id: ContractId) -> Option<&Contract> {
        self.player
            .contracts
            .iter()
            .find(|held| held.id == id)
            .or_else(|| self.offers_seen().into_iter().find(|offer| offer.id == id))
    }

    /// The pinned jobs that still exist, in the order they were pinned.
    #[must_use]
    pub fn pinned_jobs(&self) -> Vec<&Contract> {
        self.player
            .pinned
            .iter()
            .filter_map(|id| self.job(*id))
            .collect()
    }

    /// Forget the pins of jobs that are done, run out or gone.
    pub(crate) fn prune_pins(&mut self) {
        let alive: Vec<ContractId> = self
            .player
            .pinned
            .iter()
            .copied()
            .filter(|id| self.job(*id).is_some())
            .collect();
        self.player.pinned = alive;
    }

    /// The name of what `subject` is, if it still exists.
    #[must_use]
    pub fn subject_name(&self, subject: Subject) -> Option<String> {
        match subject {
            Subject::Station { system, id } => self
                .place(system)?
                .system
                .stations
                .get(usize::from(id.0))
                .map(|station| station.name.clone()),
            Subject::Fleet(id) => self.find_fleet(id).map(|(_, fleet)| fleet.name.clone()),
            Subject::System(id) => self
                .place(Location::System(id))
                .map(|state| state.system.name.clone()),
        }
    }

    /// The place `subject` is in.
    #[must_use]
    pub fn subject_place(&self, subject: Subject) -> Option<Location> {
        match subject {
            Subject::Station { system, .. } => Some(system),
            Subject::Fleet(id) => self.find_fleet(id).map(|(place, _)| place),
            Subject::System(id) => Some(Location::System(id)),
        }
    }

    /// Where `subject` is, if it is in the place the fleet is in.
    #[must_use]
    pub fn subject_position(&self, subject: Subject) -> Option<DVec2> {
        if self.subject_place(subject)? != self.here.location {
            return None;
        }
        match subject {
            Subject::Station { id, .. } => Some(self.here.system.station_position(id, self.day)),
            Subject::Fleet(id) => self.find_fleet(id).map(|(_, fleet)| fleet.position),
            Subject::System(_) => None,
        }
    }

    /// The player looked at the board of the station it docked at: remember its
    /// offers, in place of what was remembered of that board before.
    pub(crate) fn note_offers(&mut self, station: StationId) {
        let owner = self.here.economy.station(station).owner.clone();
        let place = self.here.location;
        self.player
            .seen
            .retain(|seen| !(seen.system == place && seen.faction == owner));
        let board: Vec<Contract> = self
            .here
            .offers
            .iter()
            .filter(|offer| offer.faction == owner)
            .cloned()
            .collect();
        self.player.seen.extend(board);
    }

    /// The offers the player has seen that can still be taken as far as it
    /// knows: not run out, not taken, and a bounty's fleet not gone. In the
    /// place the fleet is in, the live boards are the truth.
    #[must_use]
    pub fn offers_seen(&self) -> Vec<&Contract> {
        self.player
            .seen
            .iter()
            .filter(|offer| offer.expires > self.day)
            .filter(|offer| !self.player.contracts.iter().any(|held| held.id == offer.id))
            .filter(|offer| {
                offer.system != self.here.location
                    || self.here.offers.iter().any(|live| live.id == offer.id)
            })
            .filter(|offer| match &offer.task {
                Task::Bounty { fleet, .. } => self.find_fleet(*fleet).is_some(),
                Task::Delivery { .. } => true,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate;
    use alpha_content::prelude::ContentDb;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    fn campaign(db: &ContentDb) -> Campaign {
        Campaign::new(db, generate(db, 3).unwrap(), None).unwrap()
    }

    /// A campaign docked at a station whose board has offers.
    fn with_offers(db: &ContentDb) -> Campaign {
        let mut campaign = campaign(db);
        // Let the boards post until there are offers to see.
        campaign.speed = crate::TimeSpeed::X100;
        for _ in 0..3000 {
            campaign.step(DVec2::ZERO);
            if campaign.here.offers.len() >= 4 {
                break;
            }
        }
        for station in campaign
            .here
            .system
            .stations
            .iter()
            .map(|s| s.id)
            .collect::<Vec<_>>()
        {
            campaign.fleet.position = campaign.here.system.station_position(station, campaign.day);
            campaign.dock(station).unwrap();
            if campaign.offers_seen().len() >= 2 {
                break;
            }
            campaign.undock();
        }
        campaign
    }

    #[test]
    fn a_job_is_pinned_when_offered_stays_when_taken_and_goes_when_gone() {
        let db = db();
        let mut campaign = with_offers(&db);
        let ids: Vec<ContractId> = campaign.offers_seen().iter().map(|o| o.id).collect();
        assert!(ids.len() >= 2, "the board has offers");
        assert!(campaign.toggle_pin(ids[0]));
        assert!(campaign.is_pinned(ids[0]));
        assert_eq!(campaign.pinned_jobs().len(), 1);
        assert!(!campaign.toggle_pin(ContractId(999_999)), "no such job");

        campaign.docked().unwrap().take_contract(ids[0]).unwrap();
        assert_eq!(campaign.pinned_jobs()[0].id, ids[0], "pinned, now held");

        campaign.day = campaign.contracts()[0].deadline.unwrap() + 1.0;
        campaign.refresh_contracts();
        assert_eq!(campaign.pinned_jobs().len(), 0);
        assert!(!campaign.is_pinned(ids[0]), "the pin went with the job");
    }

    #[test]
    fn pins_are_capped() {
        let db = db();
        let mut campaign = with_offers(&db);
        let ids: Vec<ContractId> = campaign.offers_seen().iter().map(|o| o.id).collect();
        let pinned = ids.iter().filter(|id| campaign.toggle_pin(**id)).count();
        assert_eq!(pinned, ids.len().min(MAX_PINS));
        assert_eq!(campaign.pinned_jobs().len(), pinned);
    }

    #[test]
    fn a_description_names_its_stations_and_fleets_as_links() {
        let db = db();
        let campaign = with_offers(&db);
        for offer in campaign.offers_seen() {
            let parts = campaign.describe_parts(offer);
            let links = parts
                .iter()
                .filter(|part| matches!(part, crate::contracts::Part::Link(..)))
                .count();
            let wanted = if matches!(offer.task, Task::Bounty { .. }) {
                2
            } else {
                1
            };
            assert_eq!(links, wanted);
            let joined: String = parts
                .iter()
                .map(|part| match part {
                    crate::contracts::Part::Text(t) | crate::contracts::Part::Link(_, t) => {
                        t.as_str()
                    }
                })
                .collect();
            assert_eq!(joined, campaign.describe(offer));
        }
    }

    #[test]
    fn a_fleet_and_a_station_are_found_with_their_names_and_places() {
        let db = db();
        let campaign = campaign(&db);
        let fleet = &campaign.here.fleets[0];
        let (place, found) = campaign.find_fleet(fleet.id).unwrap();
        assert_eq!((place, found.id), (campaign.here.location, fleet.id));
        let subject = Subject::Fleet(fleet.id);
        assert_eq!(campaign.subject_name(subject), Some(fleet.name.clone()));
        assert_eq!(campaign.subject_position(subject), Some(fleet.position));
        assert!(campaign.find_fleet(FleetId(60_000)).is_none());
        let station = Subject::Station {
            system: campaign.here.location,
            id: StationId(0),
        };
        assert_eq!(
            campaign.subject_name(station).as_deref(),
            Some(campaign.here.system.stations[0].name.as_str())
        );
        assert!(campaign.subject_position(station).is_some());
    }

    #[test]
    fn docking_remembers_the_board_and_taking_an_offer_drops_it_from_the_list() {
        let db = db();
        let mut campaign = campaign(&db);
        // A day of posting, so the boards have offers.
        campaign.speed = crate::TimeSpeed::X100;
        for _ in 0..3000 {
            campaign.step(DVec2::ZERO);
        }
        assert!(campaign.offers_seen().is_empty(), "nothing seen yet");
        let station = campaign.here.system.stations[0].id;
        campaign.fleet.position = campaign.here.system.station_position(station, campaign.day);
        campaign.dock(station).unwrap();
        let seen = campaign.offers_seen();
        let Some(first) = seen.first().map(|offer| offer.id) else {
            panic!("the board had offers");
        };
        campaign.docked().unwrap().take_contract(first).unwrap();
        assert!(campaign.offers_seen().iter().all(|offer| offer.id != first));
        assert_eq!(campaign.contracts().len(), 1);
    }
}
