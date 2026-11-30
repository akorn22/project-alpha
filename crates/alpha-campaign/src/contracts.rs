//! Contracts stations post for the player (C9). They come from the state of the
//! system, not from authored content: a station short of a good it consumes
//! asks for a delivery (the goods may be in another system, and the time
//! allowed, counted from taking the job, covers the flight from where the
//! player took it to the goods and on to the station), and a station with a fleet hostile to the player
//! nearby posts a bounty on it. Boards are refreshed once a game day: offers
//! and taken contracts past their deadline go, and stations fill their boards
//! again. A completed contract pays credits and standing with the issuer's
//! faction; one that runs out costs standing.

use crate::campaign::{CRUISE_SPEED, Campaign};
use crate::dock::Dock;
use crate::fleets::FleetId;
use crate::jump::crossing_days;
use crate::log::{LogKind, Subject};
use crate::system::{Location, StationId, SystemId};
use alpha_content::prelude::{FactionId, GoodId};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ContractId(pub u32);

/// What a contract asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Task {
    /// Bring `qty` of `good` to the issuing station.
    Delivery { good: GoodId, qty: u32 },
    /// Destroy the fleet `fleet` (called `name`).
    Bounty { fleet: FleetId, name: String },
}

/// A piece of a contract's description.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    /// A station or fleet, with the words that name it.
    Link(Subject, String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contract {
    pub id: ContractId,
    /// The station that posted it, the system it is in, and its owner at the
    /// time.
    pub issuer: StationId,
    pub system: Location,
    pub faction: FactionId,
    pub task: Task,
    pub reward: i64,
    pub standing: f64,
    /// The game day the offer leaves the board if nobody takes it.
    pub expires: f64,
    /// Game days the player has once the job is taken. For a delivery the
    /// posted figure is only a start: taking it works the time out again from
    /// where the player is.
    pub allowed: f64,
    /// The game day a held job fails; set when it is taken.
    pub deadline: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContractError {
    #[error("this station does not offer that contract")]
    NotOffered,
    #[error("you already hold {0} contracts")]
    TooMany(u32),
    #[error("you hold no such contract")]
    NotHeld,
    #[error("deliver it at the station that asked for it")]
    WrongStation,
    #[error("you carry only {0}")]
    NotCarrying(u32),
}

impl Campaign {
    /// Contracts the player holds.
    #[must_use]
    pub fn contracts(&self) -> &[Contract] {
        &self.player.contracts
    }

    /// Drop what ran out, fail the player's late contracts, and let every
    /// station fill its board.
    pub(crate) fn refresh_contracts(&mut self) {
        let day = self.day;
        self.here.offers.retain(|offer| offer.expires > day);
        let (late, kept): (Vec<Contract>, Vec<Contract>) =
            std::mem::take(&mut self.player.contracts)
                .into_iter()
                .partition(|contract| contract.deadline.is_some_and(|deadline| deadline <= day));
        self.player.contracts = kept;
        let penalty = f64::from(self.here.economy.rules.contracts.fail_penalty);
        for contract in late {
            self.change_standing(&contract.faction, -penalty);
            let text = format!("Contract failed: {}.", self.describe(&contract));
            self.log(LogKind::Contract, text, Some(subject_of(&contract)));
        }
        // Bounties on fleets that are gone cannot be done any more.
        let fleets: Vec<FleetId> = self.here.fleets.iter().map(|fleet| fleet.id).collect();
        self.here.offers.retain(|offer| match &offer.task {
            Task::Bounty { fleet, .. } => fleets.contains(fleet),
            Task::Delivery { .. } => true,
        });
        for index in 0..self.here.system.stations.len() {
            let station = StationId(u16::try_from(index).unwrap_or(u16::MAX));
            self.post_offers(station);
        }
        self.prune_pins();
    }

    /// Post `station`'s jobs on its faction's board, up to the board's limit:
    /// deliveries first, then bounties.
    fn post_offers(&mut self, station: StationId) {
        let rules = self.here.economy.rules.contracts;
        let state = self.here.economy.station(station);
        if state.abandoned {
            return;
        }
        let owner = state.owner.clone();
        let here = self.here.system.station_position(station, self.day);
        let mut room = (rules.offers_per_board as usize).saturating_sub(
            self.here
                .offers
                .iter()
                .filter(|o| o.faction == owner)
                .count(),
        );

        let short: Vec<(GoodId, u32)> = state
            .consumed()
            .filter_map(|good| {
                let ratio = state.ratio(good)?;
                let missing = state.target(good)? - state.stock.get(good)?.amount;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let qty =
                    (missing.max(0.0) as u32).clamp(rules.delivery_qty[0], rules.delivery_qty[1]);
                (ratio < f64::from(rules.short_ratio)).then(|| (good.clone(), qty))
            })
            .collect();
        for (good, qty) in short {
            if room == 0 {
                return;
            }
            if self.is_posted(
                |task| matches!(task, Task::Delivery { good: g, .. } if *g == good),
                station,
            ) {
                continue;
            }
            let Some(days) = self.nearest_source(station, &good, qty) else {
                continue;
            };
            let distance = days * CRUISE_SPEED;
            let value = self
                .here
                .economy
                .goods
                .get(&good)
                .map_or(0.0, |info| info.base_value);
            let premium = f64::from(rules.delivery_premium)
                + f64::from(rules.premium_per_1000) * distance / 1000.0;
            #[allow(clippy::cast_possible_truncation)]
            let reward = (f64::from(qty) * value * (1.0 + premium)).round() as i64;
            self.post(
                station,
                &owner,
                Task::Delivery { good, qty },
                reward,
                f64::from(rules.delivery_days) + f64::from(rules.delivery_slack) * 2.0 * days,
            );
            room -= 1;
        }

        // shortcut: "hostile to the player" stands in for "an enemy of the
        // station's owner" until factions have relations to each other.
        let targets: Vec<(FleetId, String, f64)> = self
            .here
            .fleets
            .iter()
            .filter(|fleet| {
                fleet.faction != owner
                    && self.here.economy.is_hostile(&fleet.faction)
                    && fleet.position.distance(here) <= f64::from(rules.bounty_radius)
            })
            .map(|fleet| {
                let value: f64 = fleet.ships.iter().map(|ship| self.hull_value(ship)).sum();
                (fleet.id, fleet.name.clone(), value)
            })
            .collect();
        for (fleet, name, value) in targets {
            if room == 0 {
                return;
            }
            // One bounty per fleet in the whole system.
            if self
                .here
                .offers
                .iter()
                .chain(&self.player.contracts)
                .any(|c| matches!(&c.task, Task::Bounty { fleet: f, .. } if *f == fleet))
            {
                continue;
            }
            #[allow(clippy::cast_possible_truncation)]
            let reward = (value * f64::from(rules.bounty_share)).round() as i64;
            self.post(
                station,
                &owner,
                Task::Bounty { fleet, name },
                reward,
                f64::from(rules.bounty_days),
            );
            room -= 1;
        }
    }

    /// Whether a contract with a task matching `same` is already offered by or
    /// taken from `station`.
    fn is_posted(&self, same: impl Fn(&Task) -> bool, station: StationId) -> bool {
        self.here
            .offers
            .iter()
            .chain(&self.player.contracts)
            .any(|c| c.issuer == station && c.system == self.here.location && same(&c.task))
    }

    /// Days the player's fleet needs to fly from `from` (a point in this
    /// system) to each open station of the galaxy, other than `asking`, that
    /// holds at least `qty` of `good`.
    fn source_days(
        &self,
        asking: StationId,
        good: &GoodId,
        qty: u32,
        from: DVec2,
    ) -> BTreeMap<(SystemId, StationId), f64> {
        let Location::System(home) = self.here.location else {
            return BTreeMap::new();
        };
        let Some(space) = self
            .place(Location::Interstellar)
            .map(|state| &state.system)
        else {
            return BTreeMap::new();
        };
        let pace = f64::from(self.galaxy.interstellar_speed);
        std::iter::once(&self.here)
            .chain(&self.away)
            .filter_map(|state| match state.location {
                Location::System(id) => Some((id, state)),
                Location::Interstellar => None,
            })
            .flat_map(|(id, state)| {
                state
                    .system
                    .stations
                    .iter()
                    .filter(move |other| id != home || other.id != asking)
                    .filter(|other| {
                        let economy = state.economy.station(other.id);
                        !economy.abandoned
                            && economy
                                .stock
                                .get(good)
                                .is_some_and(|stock| stock.amount >= f64::from(qty))
                    })
                    .map(move |other| {
                        let days = if id == home {
                            let there = state.system.station_position(other.id, self.day);
                            there.distance(from) / CRUISE_SPEED
                        } else {
                            crossing_days(
                                space,
                                (home, &self.here.system),
                                from,
                                (id, &state.system),
                                self.day,
                                (CRUISE_SPEED, pace),
                            )
                        };
                        ((id, other.id), days)
                    })
            })
            .collect()
    }

    /// Days the player's fleet needs to fly from `station` to the nearest
    /// other open station of the galaxy holding at least `qty` of `good`.
    fn nearest_source(&self, station: StationId, good: &GoodId, qty: u32) -> Option<f64> {
        let here = self.here.system.station_position(station, self.day);
        self.source_days(station, good, qty, here)
            .into_values()
            .min_by(f64::total_cmp)
    }

    /// Game days to allow for the job `offer` taken at `taking`: the fixed
    /// allowance plus slack times the shortest trip from `taking` to a station
    /// with the goods and on to the asking station. Without any such station
    /// the posted allowance stands. The source is not tracked afterwards: if
    /// its stock is gone by the time the player arrives, the time does not
    /// grow.
    fn allowance(&self, taking: StationId, offer: &Contract) -> f64 {
        let Task::Delivery { good, qty } = &offer.task else {
            return offer.allowed;
        };
        let rules = self.here.economy.rules.contracts;
        let at = |station| self.here.system.station_position(station, self.day);
        let to_source = self.source_days(offer.issuer, good, *qty, at(taking));
        let onward = self.source_days(offer.issuer, good, *qty, at(offer.issuer));
        to_source
            .iter()
            .filter_map(|(source, there)| onward.get(source).map(|back| there + back))
            .min_by(f64::total_cmp)
            .map_or(offer.allowed, |trip| {
                f64::from(rules.delivery_days) + f64::from(rules.delivery_slack) * trip
            })
    }

    fn post(&mut self, issuer: StationId, faction: &FactionId, task: Task, reward: i64, days: f64) {
        let id = ContractId(self.next_contract);
        self.next_contract += 1;
        self.here.offers.push(Contract {
            id,
            issuer,
            system: self.here.location,
            faction: faction.clone(),
            task,
            reward: reward.max(1),
            standing: f64::from(self.here.economy.rules.contracts.standing_reward),
            expires: self.day + days,
            allowed: days,
            deadline: None,
        });
    }

    /// Pay for a finished contract.
    fn complete(&mut self, contract: &Contract) {
        self.player.credits += contract.reward;
        self.player.earned += contract.reward;
        self.change_standing(&contract.faction, contract.standing);
        let text = format!(
            "Contract done: {}. Paid {} credits.",
            self.describe(contract),
            contract.reward
        );
        self.log(LogKind::Contract, text, Some(subject_of(contract)));
    }

    /// The fleet `fleet` was destroyed: bounties on it are paid, and offers of
    /// it go.
    /// Returns what each was for and what it paid.
    pub(crate) fn complete_bounties(&mut self, fleet: FleetId) -> Vec<(String, i64)> {
        let on = |c: &Contract| matches!(&c.task, Task::Bounty { fleet: f, .. } if *f == fleet);
        self.here.offers.retain(|c| !on(c));
        let (done, kept): (Vec<Contract>, Vec<Contract>) =
            std::mem::take(&mut self.player.contracts)
                .into_iter()
                .partition(on);
        self.player.contracts = kept;
        done.into_iter()
            .map(|contract| {
                let what = self.describe(&contract);
                self.complete(&contract);
                (what, contract.reward)
            })
            .collect()
    }

    /// The issuing station's name, with its system's when that is elsewhere.
    #[must_use]
    pub fn issuer_name(&self, contract: &Contract) -> String {
        let Some(place) = self.place(contract.system) else {
            return "an unknown station".to_owned();
        };
        let station = &place.system.station(contract.issuer).name;
        if contract.system == self.here.location {
            station.clone()
        } else {
            format!("{station} ({})", place.system.name)
        }
    }

    /// A short description, e.g. `deliver 40 Food to Marrow II by day 23`.
    #[must_use]
    pub fn describe(&self, contract: &Contract) -> String {
        self.describe_parts(contract)
            .into_iter()
            .map(|part| match part {
                Part::Text(text) | Part::Link(_, text) => text,
            })
            .collect()
    }

    /// The description in pieces: plain text, and the stations and fleets it
    /// names, which a screen can make selectable.
    #[must_use]
    pub fn describe_parts(&self, contract: &Contract) -> Vec<Part> {
        let station = Part::Link(subject_of(contract), self.issuer_name(contract));
        let by = Part::Text(self.time_limit(contract));
        match &contract.task {
            Task::Delivery { good, qty } => vec![
                Part::Text(format!("deliver {qty} {} to ", short_name(good))),
                station,
                by,
            ],
            Task::Bounty { fleet, name } => vec![
                Part::Text("destroy ".to_owned()),
                Part::Link(Subject::Fleet(*fleet), name.clone()),
                Part::Text(" for ".to_owned()),
                station,
                by,
            ],
        }
    }

    /// When the job must be done, in words: ` by day 23` once taken, ` within
    /// 12 days` while it is only offered.
    #[must_use]
    pub fn time_limit(&self, contract: &Contract) -> String {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        match contract.deadline {
            Some(deadline) => format!(" by day {}", deadline.max(0.0).floor() as u64),
            None => format!(" within {} days", contract.allowed.max(0.0).floor() as u64),
        }
    }
}

/// The station that posted `contract`, as the subject of a log entry.
fn subject_of(contract: &Contract) -> Subject {
    Subject::Station {
        system: contract.system,
        id: contract.issuer,
    }
}

/// The last part of an id, e.g. `food` for `base.good.food`.
fn short_name(good: &GoodId) -> &str {
    good.as_str().rsplit('.').next().unwrap_or(good.as_str())
}

impl Dock<'_> {
    /// The contracts on this station's board: every offer of its faction in
    /// this system.
    #[must_use]
    pub fn offers(&self) -> Vec<Contract> {
        let owner = self.owner();
        self.campaign()
            .here
            .offers
            .iter()
            .filter(|offer| offer.faction == *owner)
            .cloned()
            .collect()
    }

    fn owner(&self) -> &FactionId {
        &self.campaign().here.economy.station(self.station()).owner
    }

    /// Take the offer `id` from this station's board (its faction's).
    ///
    /// # Errors
    /// When this station does not offer it or the player holds too many.
    pub fn take_contract(&mut self, id: ContractId) -> Result<(), ContractError> {
        let owner = self.owner().clone();
        let station = self.station();
        let campaign = self.campaign_mut();
        let max = campaign.here.economy.rules.contracts.max_active;
        if campaign.player.contracts.len() >= max as usize {
            return Err(ContractError::TooMany(max));
        }
        let index = campaign
            .here
            .offers
            .iter()
            .position(|offer| offer.id == id && offer.faction == owner)
            .ok_or(ContractError::NotOffered)?;
        let mut contract = campaign.here.offers.remove(index);
        contract.allowed = campaign.allowance(station, &contract);
        contract.deadline = Some(campaign.day + contract.allowed);
        campaign.player.contracts.push(contract);
        Ok(())
    }

    /// Hand over the goods for the delivery `id` here, returning the reward.
    /// The goods go into the station's stock.
    ///
    /// # Errors
    /// When the player holds no such delivery, this is not the station that
    /// asked for it, or the hold is short. Nothing changes then.
    pub fn deliver(&mut self, id: ContractId) -> Result<i64, ContractError> {
        let station = self.station();
        let campaign = self.campaign_mut();
        let index = campaign
            .player
            .contracts
            .iter()
            .position(|c| c.id == id)
            .ok_or(ContractError::NotHeld)?;
        let contract = campaign.player.contracts[index].clone();
        let Task::Delivery { good, qty } = &contract.task else {
            return Err(ContractError::NotHeld);
        };
        if contract.issuer != station || contract.system != campaign.here.location {
            return Err(ContractError::WrongStation);
        }
        let carrying = campaign.player.cargo.get(good).copied().unwrap_or(0);
        if carrying < *qty {
            return Err(ContractError::NotCarrying(carrying));
        }
        if carrying == *qty {
            campaign.player.cargo.remove(good);
        } else {
            campaign.player.cargo.insert(good.clone(), carrying - qty);
        }
        campaign.here.economy.add_stock(station, good, *qty);
        campaign.player.contracts.remove(index);
        campaign.complete(&contract);
        Ok(contract.reward)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::TimeSpeed;
    use crate::encounter::{Fate, RoundResult};
    use crate::generate;

    use alpha_content::prelude::{ContentDb, FleetRole};

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    fn campaign(db: &ContentDb, seed: u64) -> Campaign {
        Campaign::new(db, generate(db, seed).unwrap(), Some(StationId(0))).unwrap()
    }

    /// Starve station 0 of a good it consumes and refresh the boards.
    fn short_of_something(campaign: &mut Campaign) -> GoodId {
        let good = campaign
            .here
            .economy
            .station(StationId(0))
            .consumed()
            .next()
            .expect("station 0 consumes something")
            .clone();
        campaign.here.economy.stations[0]
            .stock
            .get_mut(&good)
            .unwrap()
            .amount = 0.0;
        campaign.here.offers.clear();
        campaign.refresh_contracts();
        good
    }

    fn delivery_of(campaign: &Campaign, good: &GoodId) -> Contract {
        campaign
            .here
            .offers
            .iter()
            .find(|c| matches!(&c.task, Task::Delivery { good: g, .. } if g == good))
            .expect("a delivery for the missing good")
            .clone()
    }

    #[test]
    fn a_short_station_asks_for_a_delivery_and_pays_for_it() {
        let db = db();
        let mut campaign = (0..20)
            .map(|seed| campaign(&db, seed))
            .find(|c| {
                c.here
                    .economy
                    .station(StationId(0))
                    .consumed()
                    .next()
                    .is_some()
            })
            .unwrap();
        let good = short_of_something(&mut campaign);
        let offer = delivery_of(&campaign, &good);
        assert_eq!(offer.issuer, StationId(0));
        assert!(offer.reward > 0 && offer.expires > campaign.day && offer.deadline.is_none());
        let Task::Delivery { qty, .. } = offer.task.clone() else {
            unreachable!()
        };

        let owner = campaign.here.economy.station(StationId(0)).owner.clone();
        let standing = campaign.standing(&owner);
        let mut dock = campaign.dock(StationId(0)).unwrap();
        dock.take_contract(offer.id).unwrap();
        assert_eq!(dock.offers().iter().filter(|o| o.id == offer.id).count(), 0);
        assert_eq!(dock.deliver(offer.id), Err(ContractError::NotCarrying(0)));
        dock.campaign_mut()
            .player
            .cargo
            .insert(good.clone(), qty + 2);
        let credits = dock.campaign().player.credits;
        let stock = dock.campaign().here.economy.station(StationId(0)).stock[&good].amount;
        assert_eq!(dock.deliver(offer.id), Ok(offer.reward));
        let after = dock.campaign();
        assert_eq!(after.player.credits, credits + offer.reward);
        assert_eq!(after.player.cargo.get(&good), Some(&2));
        assert!(
            (after.here.economy.station(StationId(0)).stock[&good].amount - stock - f64::from(qty))
                .abs()
                < 1e-9
        );
        assert!(after.standing(&owner) > standing);
        assert_eq!(after.contracts().len(), 0);
    }

    #[test]
    fn a_late_contract_fails_and_costs_standing() {
        let db = db();
        let mut campaign = (0..20)
            .map(|seed| campaign(&db, seed))
            .find(|c| {
                c.here
                    .economy
                    .station(StationId(0))
                    .consumed()
                    .next()
                    .is_some()
            })
            .unwrap();
        let good = short_of_something(&mut campaign);
        let offer = delivery_of(&campaign, &good);
        campaign
            .dock(StationId(0))
            .unwrap()
            .take_contract(offer.id)
            .unwrap();
        let standing = campaign.standing(&offer.faction);
        let deadline = campaign.contracts()[0]
            .deadline
            .expect("taken jobs have a deadline");
        campaign.day = deadline + 0.5;
        campaign.refresh_contracts();
        assert_eq!(campaign.contracts().len(), 0);
        assert!(campaign.standing(&offer.faction) < standing);
        let news = campaign.take_unseen();
        assert!(
            news.iter().any(|n| n.text.starts_with("Contract failed")),
            "{news:?}"
        );
        assert!(campaign.take_unseen().is_empty(), "news is taken once");
    }

    #[test]
    fn a_bounty_is_paid_when_its_fleet_is_destroyed() {
        let db = db();
        // A campaign with a pirate and a station near enough to post on it.
        let mut found = None;
        for seed in 0..60 {
            let mut c = campaign(&db, seed);
            let Some(pirate) = c.here.fleets.iter().find(|f| f.role == FleetRole::Pirate) else {
                continue;
            };
            let (id, at) = (pirate.id, pirate.position);
            c.here.economy.rules.contracts.bounty_radius = 1.0e9;
            c.here.offers.clear();
            c.refresh_contracts();
            if c.here
                .offers
                .iter()
                .any(|o| matches!(o.task, Task::Bounty { fleet, .. } if fleet == id))
            {
                found = Some((c, id, at));
                break;
            }
        }
        let (mut campaign, pirate, at) = found.expect("some station posts a bounty");
        let offer = campaign
            .here
            .offers
            .iter()
            .find(|o| matches!(o.task, Task::Bounty { fleet, .. } if fleet == pirate))
            .unwrap()
            .clone();
        let position = campaign
            .here
            .system
            .station_position(offer.issuer, campaign.day);
        campaign.fleet.position = position;
        campaign
            .dock(offer.issuer)
            .unwrap()
            .take_contract(offer.id)
            .unwrap();
        campaign.docked().unwrap().undock();

        campaign.fleet.position = at;
        campaign.attack_for_test(&db, pirate);
        assert!(matches!(
            campaign.fight(&db),
            Some(crate::encounter::FightStart::Round(_))
        ));
        let enemies = campaign.round().unwrap().enemy_slots().len();
        let players = campaign.round().unwrap().player_slots().len();
        let credits = campaign.player.credits;
        let after = campaign
            .finish_round(
                &db,
                &RoundResult {
                    player: vec![Fate::Survived(None); players],
                    enemy: vec![Fate::Destroyed; enemies],
                },
            )
            .unwrap();
        assert_eq!(campaign.player.credits, credits + offer.reward);
        assert_eq!(after.bounties.len(), 1);
        assert_eq!(after.bounties[0].1, offer.reward);
        assert_eq!(campaign.contracts().len(), 0);
        assert!(
            campaign
                .take_unseen()
                .iter()
                .any(|n| n.text.starts_with("Contract done"))
        );
    }

    #[test]
    fn boards_refresh_daily_and_survive_a_save() {
        let db = db();
        let mut campaign = campaign(&db, 3);
        campaign.speed = TimeSpeed::X100;
        for _ in 0..3000 {
            campaign.step(glam::DVec2::ZERO);
        }
        assert!(campaign.contracts_day > 0);
        let rules = campaign.here.economy.rules.contracts;
        for station in &campaign.here.economy.stations {
            let count = campaign
                .here
                .offers
                .iter()
                .filter(|o| o.faction == station.owner)
                .count();
            assert!(count <= rules.offers_per_board as usize);
        }
        // Every station of a faction shows its faction's whole board.
        for index in 0..campaign.here.system.stations.len() {
            let station = StationId(u16::try_from(index).unwrap());
            if !campaign.here.economy.is_open(station) {
                continue;
            }
            let owner = campaign.here.economy.station(station).owner.clone();
            let board: Vec<_> = campaign
                .here
                .offers
                .iter()
                .filter(|o| o.faction == owner)
                .cloned()
                .collect();
            let mut probe = campaign.clone();
            probe.fleet.position = probe.here.system.station_position(station, probe.day);
            if let Ok(dock) = probe.dock(station) {
                assert_eq!(dock.offers(), board);
            }
        }
        let restored = Campaign::restore(&db, campaign.snapshot()).unwrap();
        assert_eq!(restored.here.offers, campaign.here.offers);
        assert_eq!(restored.next_contract, campaign.next_contract);
    }

    #[test]
    fn a_delivery_can_be_for_goods_from_another_system_with_time_for_the_trip() {
        let db = db();
        let mut campaign = Campaign::new_galaxy(&db, 11).unwrap();
        let good = campaign
            .here
            .economy
            .station(StationId(0))
            .consumed()
            .next()
            .expect("station 0 consumes something")
            .clone();
        // Nothing of it left in this system, so any source is abroad.
        for station in &mut campaign.here.economy.stations {
            if let Some(stock) = station.stock.get_mut(&good) {
                stock.amount = 0.0;
            }
        }
        campaign.here.offers.clear();
        campaign.refresh_contracts();
        let offer = delivery_of(&campaign, &good);
        let Task::Delivery { qty, .. } = offer.task else {
            unreachable!()
        };
        let days = campaign
            .nearest_source(StationId(0), &good, qty)
            .expect("another system has it");
        let rules = campaign.here.economy.rules.contracts;
        assert!(days > 1.0, "a trip between systems is long ({days})");
        let allowed = offer.allowed;
        let expected =
            f64::from(rules.delivery_days) + f64::from(rules.delivery_slack) * 2.0 * days;
        assert!((allowed - expected).abs() < 1e-9, "{allowed} vs {expected}");
        assert!(allowed > 2.0 * days, "time for the way there and back");
    }

    /// A campaign whose station 0 is short of a good that exactly one other
    /// station of the system holds, and the delivery on its board.
    fn one_source(db: &ContentDb) -> (Campaign, GoodId, StationId, Contract) {
        for seed in 0..40 {
            let mut campaign = campaign(db, seed);
            let Some(good) = campaign
                .here
                .economy
                .station(StationId(0))
                .consumed()
                .next()
                .cloned()
            else {
                continue;
            };
            let sellers: Vec<usize> = (1..campaign.here.economy.stations.len())
                .filter(|index| {
                    campaign.here.economy.stations[*index]
                        .stock
                        .contains_key(&good)
                })
                .collect();
            let Some(&source) = sellers.first() else {
                continue;
            };
            for (index, station) in campaign.here.economy.stations.iter_mut().enumerate() {
                if let Some(stock) = station.stock.get_mut(&good) {
                    stock.amount = if index == source { 5000.0 } else { 0.0 };
                }
            }
            campaign.here.offers.clear();
            campaign.refresh_contracts();
            let offer = delivery_of(&campaign, &good);
            let source = StationId(u16::try_from(source).unwrap());
            return (campaign, good, source, offer);
        }
        panic!("no seed has a station that is short of what one other station holds");
    }

    #[test]
    fn the_time_to_deliver_counts_from_taking_the_job() {
        let db = db();
        let (mut campaign, _, _, offer) = one_source(&db);
        assert_eq!(offer.deadline, None);
        campaign.day += 1.5;
        campaign.fleet.position = campaign
            .here
            .system
            .station_position(StationId(0), campaign.day);
        campaign.refresh_contracts();
        assert!(
            campaign.here.offers.iter().any(|o| o.id == offer.id),
            "still on offer"
        );
        campaign
            .dock(StationId(0))
            .unwrap()
            .take_contract(offer.id)
            .unwrap();
        let held = &campaign.contracts()[0];
        assert!((held.deadline.unwrap() - (campaign.day + held.allowed)).abs() < 1e-9);
        assert!(
            held.deadline.unwrap() > offer.expires,
            "the clock restarted"
        );
    }

    #[test]
    fn the_time_allowed_follows_the_route_from_where_it_was_taken() {
        let db = db();
        let (campaign, good, source, offer) = one_source(&db);
        let rules = campaign.here.economy.rules.contracts;
        let at = |station| campaign.here.system.station_position(station, campaign.day);
        let days = |a: StationId, b: StationId| at(a).distance(at(b)) / CRUISE_SPEED;

        // Taken at the asking station it is the posted figure.
        let asking = campaign.allowance(StationId(0), &offer);
        assert!(
            (asking - offer.allowed).abs() < 1e-9,
            "{asking} vs {}",
            offer.allowed
        );

        // Taken anywhere else: there to the source, then on to the asking station.
        let far = (0..campaign.here.system.stations.len())
            .map(|index| StationId(u16::try_from(index).unwrap()))
            .max_by(|a, b| days(*a, source).total_cmp(&days(*b, source)))
            .unwrap();
        let expected = f64::from(rules.delivery_days)
            + f64::from(rules.delivery_slack) * (days(far, source) + days(StationId(0), source));
        let got = campaign.allowance(far, &offer);
        assert!((got - expected).abs() < 1e-6, "{got} vs {expected}");
        assert!(got >= asking - 1e-9 || far == StationId(0));

        // With the goods gone everywhere the posted time stands.
        let mut campaign = campaign;
        for station in &mut campaign.here.economy.stations {
            if let Some(stock) = station.stock.get_mut(&good) {
                stock.amount = 0.0;
            }
        }
        assert_eq!(campaign.allowance(far, &offer), offer.allowed);
    }
}
