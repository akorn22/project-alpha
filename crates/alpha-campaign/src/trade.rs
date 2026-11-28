//! Traders choosing where to haul goods, and crossing between systems.
//!
//! A trader reads prices as a signal, in its own system and in every other one
//! (shortcut: traders know every market of the galaxy at once; price news
//! should travel once visibility exists). A job to another system is scored
//! like a local one, profit over days, with the trip counted in: out to the
//! shell, across the interstellar map to where the target system will be, and
//! in to its station. So distant systems only draw traders when the price gap
//! is wide or the launch window is good (DECISIONS 0037).

use crate::campaign::Campaign;
use crate::economy::{Buyer, Economy};
use crate::fleets::{FleetId, MIN_MARGIN, NpcFleet, Plan, RETRY_DAYS, whole};
use crate::jump::{ENTER_INSET, EXIT_OFFSET, crossing_days};
use crate::state::SystemState;
use crate::system::{Location, StationId, System, SystemId};
use alpha_content::prelude::{FleetRole, GoodId};
use glam::DVec2;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// A trade a trader could do: buy `good` at `from`, sell at `to`, which is in
/// the system `abroad` when that is set.
struct Job {
    from: StationId,
    to: StationId,
    abroad: Option<SystemId>,
    good: GoodId,
    /// Units to load: what the destination will take.
    units: u32,
    score: f64,
}

type Spot = (SystemId, StationId, GoodId);

/// Goods traders are already on their way to load or to sell. Prices only move
/// once the goods arrive, so without this a whole fleet of traders reads the
/// same price gap and all go for it, stripping the source and flooding the
/// destination.
#[derive(Default)]
struct Pledges {
    /// Units on their way to a station to be sold.
    incoming: BTreeMap<Spot, u32>,
    /// Units traders mean to take from a station.
    outgoing: BTreeMap<Spot, u32>,
}

impl Pledges {
    /// Count what `fleet`, in system `home`, is set to do under `plan`.
    fn note(&mut self, fleet: &NpcFleet, home: SystemId, plan: &Plan) {
        let loaded = |pledges: &mut Self, system: SystemId, dest: StationId| {
            for (good, units) in &fleet.cargo {
                *pledges
                    .incoming
                    .entry((system, dest, good.clone()))
                    .or_default() += units;
            }
        };
        match plan {
            Plan::Pickup {
                station,
                good,
                dest,
                abroad,
                units,
            } => {
                *self
                    .outgoing
                    .entry((home, *station, good.clone()))
                    .or_default() += units;
                *self
                    .incoming
                    .entry((abroad.unwrap_or(home), *dest, good.clone()))
                    .or_default() += units;
            }
            Plan::Deliver { station } => loaded(self, home, *station),
            Plan::Leave { to, dest } | Plan::Transit { to, dest } => loaded(self, *to, *dest),
            _ => {}
        }
    }

    fn incoming(&self, system: SystemId, station: StationId, good: &GoodId) -> u32 {
        let key = (system, station, good.clone());
        self.incoming.get(&key).copied().unwrap_or(0)
    }

    fn outgoing(&self, system: SystemId, station: StationId, good: &GoodId) -> u32 {
        let key = (system, station, good.clone());
        self.outgoing.get(&key).copied().unwrap_or(0)
    }
}

/// What a trader can see of the galaxy: every star system, and the
/// interstellar map between them.
struct Outlook<'a> {
    pledges: RefCell<Pledges>,
    systems: Vec<(SystemId, &'a SystemState)>,
    space: &'a System,
    /// Multiplier on a fleet's speed between the systems.
    pace: f64,
    day: f64,
}

/// The goods and the first-unit prices of one buying decision.
struct Offer<'a> {
    home: SystemId,
    pledges: &'a Pledges,
    good: &'a GoodId,
    /// Volume of one unit.
    volume: f64,
    /// Units the trader can load: its hold, and what the source has.
    cap: u32,
    buy_first: f64,
}

fn days_between(fleet: &NpcFleet, from: DVec2, to: DVec2) -> f64 {
    from.distance(to) / fleet.speed
}

impl Offer<'_> {
    /// Score selling at `to` of `economy` after `days` of travel, and keep it
    /// when it beats `best`.
    fn consider(
        &self,
        economy: &Economy,
        (to, abroad): (StationId, Option<SystemId>),
        from: StationId,
        from_economy: &Economy,
        days: f64,
        best: &mut Option<Job>,
    ) {
        let Ok((_, sell_first)) = economy.quote_as(to, self.good, Buyer::Npc) else {
            return;
        };
        if sell_first <= self.buy_first * (1.0 + MIN_MARGIN) {
            return;
        }
        let promised = self
            .pledges
            .incoming(abroad.unwrap_or(self.home), to, self.good);
        let room = economy
            .max_sell_as(to, self.good, Buyer::Npc)
            .saturating_sub(promised);
        let qty = self.cap.min(room);
        if qty == 0 {
            return;
        }
        // A job is worth the price gap it closes (relative, so a cheap good
        // that a station is starving for counts as much as a dear one) times
        // the volume it moves, per day. Prices only get worse as units are
        // traded, so the first unit's gap bounds it: a job that cannot beat the
        // best is skipped.
        let moved = f64::from(qty) * self.volume;
        let bound = (sell_first / self.buy_first - 1.0) * moved / (days + 1.0);
        if best.as_ref().is_some_and(|job| bound <= job.score) {
            return;
        }
        let (Ok(cost), Ok(income)) = (
            from_economy.buy_cost_as(from, self.good, qty, Buyer::Npc),
            economy.sell_income_as(to, self.good, qty, Buyer::Npc),
        ) else {
            return;
        };
        let profit = income - cost;
        if profit <= cost * MIN_MARGIN {
            return;
        }
        let score = profit / cost * moved / (days + 1.0);
        if best.as_ref().is_none_or(|job| score > job.score) {
            *best = Some(Job {
                from,
                to,
                abroad,
                good: self.good.clone(),
                units: qty,
                score,
            });
        }
    }
}

/// Where to sell the cargo a trader already holds: a station and the system
/// it is in when that is not this one.
fn best_sale(
    fleet: &NpcFleet,
    (home_id, home): (SystemId, &SystemState),
    outlook: &Outlook,
    at: StationId,
    good: &GoodId,
) -> Option<(StationId, Option<SystemId>)> {
    let units = *fleet.cargo.get(good)?;
    let day = outlook.day;
    let here = home.system.station_position(at, day);
    let pledges = outlook.pledges.borrow();
    let income = |economy: &Economy, (system, station): (SystemId, StationId)| {
        let room = economy
            .max_sell_as(station, good, Buyer::Npc)
            .saturating_sub(pledges.incoming(system, station, good));
        economy
            .sell_income_as(station, good, units.min(room), Buyer::Npc)
            .ok()
    };
    let local = home
        .system
        .stations
        .iter()
        .filter(|station| station.id != at)
        .filter_map(|station| {
            let days = days_between(fleet, here, home.system.station_position(station.id, day));
            Some((
                station.id,
                None,
                income(&home.economy, (home_id, station.id))? / (days + 1.0),
            ))
        });
    let abroad = outlook
        .systems
        .iter()
        .filter(|(id, _)| fleet.interstellar && *id != home_id)
        .flat_map(|(id, state)| {
            let days = crossing_days(
                outlook.space,
                (home_id, &home.system),
                here,
                (*id, &state.system),
                day,
                (fleet.speed, outlook.pace),
            );
            state.system.stations.iter().filter_map(move |station| {
                Some((
                    station.id,
                    Some(*id),
                    income(&state.economy, (*id, station.id))? / (days + 1.0),
                ))
            })
        });
    local
        .chain(abroad)
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(station, abroad, _)| (station, abroad))
}

/// The best job for an empty trader at `at` in `home`, local or abroad.
fn best_job(
    fleet: &NpcFleet,
    (home_id, home): (SystemId, &SystemState),
    outlook: &Outlook,
    at: StationId,
) -> Option<Job> {
    let (system, economy, day) = (&home.system, &home.economy, outlook.day);
    let here = system.station_position(at, day);
    let speed = fleet.speed;
    let mut best: Option<Job> = None;
    let pledges = outlook.pledges.borrow();
    for from in &system.stations {
        let there = system.station_position(from.id, day);
        let to_pickup = days_between(fleet, here, there);
        // Days from here to just inside each other system's shell.
        let abroad: Vec<(SystemId, &SystemState, f64)> = outlook
            .systems
            .iter()
            .filter(|(id, _)| fleet.interstellar && *id != home_id)
            .map(|(id, state)| {
                let crossing = crossing_days(
                    outlook.space,
                    (home_id, system),
                    there,
                    (*id, &state.system),
                    day + to_pickup,
                    (speed, outlook.pace),
                );
                (*id, *state, to_pickup + crossing)
            })
            .collect();
        for (good, info) in &economy.goods {
            let by_volume = whole(fleet.capacity / info.volume);
            let available = economy
                .max_buy_as(from.id, good, Buyer::Npc)
                .saturating_sub(pledges.outgoing(home_id, from.id, good));
            let cap = by_volume.min(available);
            let Ok((buy_first, _)) = economy.quote_as(from.id, good, Buyer::Npc) else {
                continue;
            };
            if cap == 0 {
                continue;
            }
            let offer = Offer {
                home: home_id,
                pledges: &pledges,
                good,
                volume: info.volume,
                cap,
                buy_first,
            };
            for to in system.stations.iter().filter(|to| to.id != from.id) {
                let days =
                    to_pickup + days_between(fleet, there, system.station_position(to.id, day));
                offer.consider(economy, (to.id, None), from.id, economy, days, &mut best);
            }
            for (id, state, days) in &abroad {
                for to in &state.system.stations {
                    offer.consider(
                        &state.economy,
                        (to.id, Some(*id)),
                        from.id,
                        economy,
                        *days,
                        &mut best,
                    );
                }
            }
        }
    }
    best
}

impl Campaign {
    /// Tell every trader that is docked and ready where to go next.
    pub(crate) fn plan_traders(&mut self) {
        let day = self.day;
        let ready = |fleet: &NpcFleet| {
            fleet.role == FleetRole::Trader
                && day >= fleet.stunned_until
                && matches!(fleet.plan, Plan::Docked { until, .. } if day >= until)
        };
        if !std::iter::once(&self.here)
            .chain(&self.away)
            .any(|state| state.fleets.iter().any(ready))
        {
            return;
        }
        let mut orders: Vec<(Location, FleetId, Plan)> = Vec::new();
        {
            let Some(space) = self
                .place(Location::Interstellar)
                .map(|state| &state.system)
            else {
                return;
            };
            let mut pledges = Pledges::default();
            for state in std::iter::once(&self.here).chain(&self.away) {
                if let Location::System(id) = state.location {
                    for fleet in state.fleets.iter().filter(|f| f.role == FleetRole::Trader) {
                        pledges.note(fleet, id, &fleet.plan);
                    }
                } else {
                    for fleet in &state.fleets {
                        pledges.note(fleet, SystemId(0), &fleet.plan);
                    }
                }
            }
            let outlook = Outlook {
                pledges: RefCell::new(pledges),
                systems: std::iter::once(&self.here)
                    .chain(&self.away)
                    .filter_map(|state| match state.location {
                        Location::System(id) => Some((id, state)),
                        Location::Interstellar => None,
                    })
                    .collect(),
                space,
                pace: f64::from(self.galaxy.interstellar_speed),
                day,
            };
            for &(id, state) in &outlook.systems {
                for fleet in state.fleets.iter().filter(|fleet| ready(fleet)) {
                    let Plan::Docked { station, .. } = fleet.plan else {
                        continue;
                    };
                    let plan = next_plan(fleet, (id, state), &outlook, station);
                    outlook.pledges.borrow_mut().note(fleet, id, &plan);
                    orders.push((state.location, fleet.id, plan));
                }
            }
        }
        for (location, id, plan) in orders {
            let fleet = self
                .place_mut(location)
                .and_then(|state| state.fleets.iter_mut().find(|fleet| fleet.id == id));
            if let Some(fleet) = fleet {
                fleet.plan = plan;
            }
        }
    }

    /// Move the traders that have jumped: out of a system's shell onto the
    /// interstellar map, or from there into the system they were heading for.
    /// They come out where the player would: beside the marker on the side they
    /// left, just inside the shell on the side they came from.
    pub(crate) fn transfer_fleets(&mut self) {
        let crossing_ready =
            |state: &SystemState, fleet: &NpcFleet| match (&fleet.plan, state.location) {
                (Plan::Leave { .. }, Location::System(_)) => {
                    fleet.position.length() > state.system.edge_radius
                }
                (Plan::Transit { .. }, Location::Interstellar) => true,
                _ => false,
            };
        if !std::iter::once(&self.here).chain(&self.away).any(|state| {
            state
                .fleets
                .iter()
                .any(|fleet| crossing_ready(state, fleet))
        }) {
            return;
        }
        let entry = f64::from(self.galaxy.entry_radius);
        let day = self.day;
        let Some(space) = self
            .place(Location::Interstellar)
            .map(|state| &state.system)
        else {
            return;
        };
        let markers: Vec<DVec2> = space
            .bodies
            .iter()
            .map(|body| space.body_position(body.id, day))
            .collect();
        let mut edges = vec![0.0; markers.len()];
        for state in std::iter::once(&self.here).chain(&self.away) {
            if let Location::System(id) = state.location {
                edges[usize::from(id.0)] = state.system.edge_radius;
            }
        }
        let mut moved: Vec<(Location, NpcFleet)> = Vec::new();
        for state in std::iter::once(&mut self.here).chain(&mut self.away) {
            if !state
                .fleets
                .iter()
                .any(|fleet| crossing_ready(state, fleet))
            {
                continue;
            }
            let location = state.location;
            let mut staying = Vec::new();
            for mut fleet in std::mem::take(&mut state.fleets) {
                let crossing = match (&fleet.plan, location) {
                    (Plan::Leave { to, dest }, Location::System(id))
                        if crossing_ready(state, &fleet) =>
                    {
                        let side = fleet.position.normalize_or(DVec2::X);
                        Some((
                            Location::Interstellar,
                            markers[usize::from(id.0)] + side * entry * EXIT_OFFSET,
                            Plan::Transit {
                                to: *to,
                                dest: *dest,
                            },
                        ))
                    }
                    (Plan::Transit { to, dest }, Location::Interstellar) => {
                        let marker = markers[usize::from(to.0)];
                        (fleet.position.distance(marker) <= entry).then(|| {
                            let side = (fleet.position - marker).normalize_or(DVec2::X);
                            (
                                Location::System(*to),
                                side * edges[usize::from(to.0)] * ENTER_INSET,
                                Plan::Deliver { station: *dest },
                            )
                        })
                    }
                    _ => None,
                };
                match crossing {
                    Some((to, position, plan)) => {
                        fleet.position = position;
                        fleet.plan = plan;
                        moved.push((to, fleet));
                    }
                    None => staying.push(fleet),
                }
            }
            state.fleets = staying;
        }
        for (location, fleet) in moved {
            if let Some(state) = self.place_mut(location) {
                state.fleets.push(fleet);
            }
        }
    }
}

/// What a docked trader does next: sell the cargo it holds, or find a job.
fn next_plan(
    fleet: &NpcFleet,
    (id, state): (SystemId, &SystemState),
    outlook: &Outlook,
    at: StationId,
) -> Plan {
    let retry = Plan::Docked {
        station: at,
        until: outlook.day + RETRY_DAYS,
    };
    if let Some((good, _)) = fleet.cargo.iter().next() {
        return best_sale(fleet, (id, state), outlook, at, good).map_or(
            retry,
            |(station, abroad)| match abroad {
                Some(to) => Plan::Leave { to, dest: station },
                None => Plan::Deliver { station },
            },
        );
    }
    best_job(fleet, (id, state), outlook, at).map_or(retry, |job| Plan::Pickup {
        station: job.from,
        good: job.good,
        dest: job.to,
        abroad: job.abroad,
        units: job.units,
    })
}

#[cfg(test)]
mod tests {
    use crate::campaign::{Campaign, TimeSpeed};
    use crate::fleets::{FleetId, Plan};
    use crate::system::Location;
    use alpha_content::load_mods;
    use alpha_content::prelude::{ContentDb, FleetRole};
    use glam::DVec2;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
    }

    fn traders(campaign: &Campaign) -> BTreeMap<FleetId, (Location, bool)> {
        std::iter::once(&campaign.here)
            .chain(&campaign.away)
            .flat_map(|state| {
                state
                    .fleets
                    .iter()
                    .filter(|fleet| fleet.role == FleetRole::Trader)
                    .map(|fleet| (fleet.id, (state.location, !fleet.cargo.is_empty())))
            })
            .collect()
    }

    #[test]
    fn traders_haul_goods_between_systems_and_come_out_where_they_were_heading() {
        let db = db();
        let mut campaign = Campaign::new_galaxy(&db, 11).unwrap();
        // Keep the player out of it: nobody is hunted, nobody docks.
        for state in std::iter::once(&mut campaign.here).chain(&mut campaign.away) {
            for fleet in &mut state.fleets {
                fleet.engaged_until = f64::MAX;
            }
        }
        let start = traders(&campaign);
        campaign.speed = TimeSpeed::X100;
        let mut crossed = BTreeSet::new();
        let mut arrived_loaded = false;
        for _ in 0..3000 {
            campaign.step(DVec2::ZERO);
            for (id, (location, loaded)) in traders(&campaign) {
                if location == Location::Interstellar {
                    crossed.insert(id);
                }
                if loaded && crossed.contains(&id) && matches!(location, Location::System(_)) {
                    arrived_loaded = true;
                }
            }
        }
        let end = traders(&campaign);
        assert_eq!(start.len(), end.len(), "no trader is lost on the way");
        assert!(
            !crossed.is_empty(),
            "some trader crossed interstellar space"
        );
        assert!(arrived_loaded, "a trader came out of it with its cargo");
        let moved = end
            .iter()
            .filter(|(id, (location, _))| {
                matches!(location, Location::System(_)) && start[id].0 != *location
            })
            .count();
        assert!(moved > 0, "some trader ended up in another system");
        // Whoever is in transit is on the interstellar map and heading somewhere.
        let space = campaign.place(Location::Interstellar).unwrap();
        for fleet in &space.fleets {
            assert!(
                matches!(fleet.plan, Plan::Transit { .. }),
                "{:?}",
                fleet.plan
            );
        }
    }
}
