//! NPC fleets: traders that move goods between stations, patrols that loop
//! between their faction's stations and pirates that lurk at belts.
//!
//! They live in the same abstract system space as the player's fleet. Nothing
//! here uses money: a trader reads prices as a signal, then moves stock from
//! one station to another (see `docs/ECONOMY.md`).

use crate::economy::{Buyer, Economy};
use crate::system::{BodyId, BodyKind, StationId, System};
use alpha_content::prelude::{
    ContentDb, FactionId, FleetRole, FleetTemplateDef, FleetTemplateId, GoodId, ShipSpawn,
};
use alpha_sim::rng::Rng;
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A fleet is docked once it is this close to its station, in system units.
const ARRIVE: f64 = 2.0;
/// Days a fleet stays docked between jobs.
const DOCK_DAYS: f64 = 0.25;
/// Days a patrol stays at each station.
const PATROL_DAYS: f64 = 2.0;
/// Days before an idle trader looks for a job again.
const RETRY_DAYS: f64 = 1.0;
/// A job must clear this much profit over its cost to be worth the trip.
const MIN_MARGIN: f64 = 0.02;
/// How far from the belt marker a pirate loiters, in system units.
const LURK_RADIUS: f64 = 12.0;
/// A hostile fleet that sees the player this close leaves its post to
/// intercept, and gives up beyond the second distance.
const INTERCEPT_RANGE: f64 = 600.0;
const GIVE_UP_RANGE: f64 = 1200.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FleetId(pub u16);

/// What a fleet is doing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Plan {
    /// Docked until day `until`, then looks for the next job.
    Docked { station: StationId, until: f64 },
    /// A trader flying empty to `station` to buy `good` for `dest`.
    Pickup {
        station: StationId,
        good: GoodId,
        dest: StationId,
    },
    /// A trader flying its cargo to `station` to sell it.
    Deliver { station: StationId },
    /// A patrol flying to its next station.
    Patrol { to: StationId },
    /// A pirate waiting at a belt.
    Lurk { body: BodyId },
    /// A hostile fleet closing in on the player; `home` is where it lurks.
    Intercept { home: BodyId },
}

/// What the fleets can see of the player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Presence {
    pub position: DVec2,
    /// False while the player is docked: nobody attacks a docked fleet.
    pub targetable: bool,
}

impl Presence {
    /// Nobody to see.
    #[must_use]
    pub fn absent() -> Self {
        Self {
            position: DVec2::ZERO,
            targetable: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NpcFleet {
    pub id: FleetId,
    pub template: FleetTemplateId,
    pub name: String,
    pub role: FleetRole,
    pub faction: FactionId,
    pub ships: Vec<ShipSpawn>,
    /// Units per game day.
    pub speed: f64,
    /// Cargo volume of the whole fleet.
    pub capacity: f64,
    pub position: DVec2,
    pub heading: f64,
    /// What the fleet carries; a trader holds one good at a time.
    pub cargo: BTreeMap<GoodId, u32>,
    pub plan: Plan,
    /// Deliveries completed, and the cargo volume they carried.
    pub trips: u32,
    pub delivered: f64,
    /// The belt a pirate lurks at, so a rebuilt one returns to it.
    pub home: Option<BodyId>,
    /// The ships the fleet was built with, so it can be built again.
    pub original: Vec<ShipSpawn>,
    /// No new fight before this day; set after a battle so the survivors do
    /// not pounce again at once.
    pub engaged_until: f64,
    /// Fatigue levels from repeated fighting; they wear off over days.
    #[serde(default)]
    pub fatigue: f64,
    /// The fleet cannot move before this day: the player got away from it.
    #[serde(default)]
    pub stunned_until: f64,
}

/// Place the NPC fleets a new campaign starts with.
///
/// # Panics
/// If a template's ships do not build, which content validation rules out.
#[must_use]
pub fn spawn(db: &ContentDb, system: &System, economy: &Economy) -> Vec<NpcFleet> {
    let Some(params) = db.system_gen() else {
        return Vec::new();
    };
    let mut rng = Rng::new(system.seed ^ 0xF1EE_7F1E);
    let mut fleets = Vec::new();
    for (role, [low, high]) in [
        (FleetRole::Trader, params.traders),
        (FleetRole::Patrol, params.patrols),
        (FleetRole::Pirate, params.pirates),
    ] {
        let templates: Vec<&FleetTemplateDef> = db
            .fleet_templates()
            .filter(|template| template.role == role)
            .map(|template| &**template)
            .collect();
        if templates.is_empty() {
            continue;
        }
        let span = high - low + 1;
        let count =
            low + u32::try_from(below(&mut rng, usize::try_from(span).unwrap_or(1))).unwrap_or(0);
        for _ in 0..count {
            let template = pick_template(&mut rng, &templates);
            let id = FleetId(u16::try_from(fleets.len()).expect("few fleets"));
            if let Some(fleet) = place(db, system, economy, &mut rng, template, id) {
                fleets.push(fleet);
            }
        }
    }
    fleets
}

fn pick_template<'a>(rng: &mut Rng, templates: &[&'a FleetTemplateDef]) -> &'a FleetTemplateDef {
    let total: f32 = templates.iter().map(|template| template.weight).sum();
    let mut roll = rng.f32() * total;
    for template in templates {
        roll -= template.weight;
        if roll < 0.0 {
            return template;
        }
    }
    templates[templates.len() - 1]
}

fn below(rng: &mut Rng, len: usize) -> usize {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let index = (rng.f32() * len as f32) as usize;
    index.min(len - 1)
}

fn place(
    db: &ContentDb,
    system: &System,
    economy: &Economy,
    rng: &mut Rng,
    template: &FleetTemplateDef,
    id: FleetId,
) -> Option<NpcFleet> {
    let capacity: f64 = template
        .ships
        .iter()
        .map(|ship| db.build_ship(ship).map(|build| f64::from(build.cargo)))
        .sum::<Result<f64, _>>()
        .expect("fleet templates are validated to build");
    let faction = template.ships[0].faction.clone();
    let stations: Vec<StationId> = system.stations.iter().map(|station| station.id).collect();
    let not_abandoned: Vec<StationId> = stations
        .iter()
        .copied()
        .filter(|id| !economy.station(*id).abandoned)
        .collect();
    let (plan, position, faction) = match template.role {
        FleetRole::Trader | FleetRole::Patrol => {
            // Patrols start at a station of their own faction when there is one.
            let own: Vec<StationId> = not_abandoned
                .iter()
                .copied()
                .filter(|id| Some(&economy.station(*id).owner) == faction.as_ref())
                .collect();
            let pool = if template.role == FleetRole::Patrol && !own.is_empty() {
                &own
            } else {
                &not_abandoned
            };
            if pool.is_empty() {
                return None;
            }
            let station = pool[below(rng, pool.len())];
            let faction = faction.unwrap_or_else(|| economy.station(station).owner.clone());
            (
                Plan::Docked {
                    station,
                    until: 0.0,
                },
                system.station_position(station, 0.0),
                faction,
            )
        }
        FleetRole::Pirate => {
            let belts: Vec<BodyId> = system
                .bodies
                .iter()
                .filter(|body| matches!(body.kind, BodyKind::Belt { .. }))
                .map(|body| body.id)
                .collect();
            if belts.is_empty() {
                return None;
            }
            let body = belts[below(rng, belts.len())];
            let faction = faction.expect("pirate templates name a faction");
            (
                Plan::Lurk { body },
                system.body_position(body, 0.0),
                faction,
            )
        }
    };
    let home = match plan {
        Plan::Lurk { body } => Some(body),
        _ => None,
    };
    Some(NpcFleet {
        id,
        template: template.id.clone(),
        name: template.name.clone(),
        role: template.role,
        faction,
        ships: template.ships.clone(),
        speed: f64::from(template.speed),
        capacity,
        position,
        heading: 0.0,
        cargo: BTreeMap::new(),
        plan,
        trips: 0,
        delivered: 0.0,
        home,
        original: template.ships.clone(),
        engaged_until: 0.0,
        fatigue: 0.0,
        stunned_until: 0.0,
    })
}

/// A trade a trader could do: buy `qty` of `good` at `from`, sell at `to`.
struct Job {
    from: StationId,
    to: StationId,
    good: GoodId,
    score: f64,
}

/// Advance every fleet by `dt` game days.
pub fn advance(
    fleets: &mut [NpcFleet],
    system: &System,
    economy: &mut Economy,
    day: f64,
    dt: f64,
    player: Presence,
) {
    for fleet in fleets {
        step_fleet(fleet, system, economy, day, dt, player);
    }
}

/// Fly towards `target` for `dt` days. Returns true on arrival.
fn fly(fleet: &mut NpcFleet, target: DVec2, dt: f64) -> bool {
    let to_target = target - fleet.position;
    let distance = to_target.length();
    let reach = fleet.speed * dt;
    if distance <= reach.max(ARRIVE) {
        if distance > 1e-9 {
            fleet.heading = to_target.to_angle();
        }
        fleet.position = target;
        return true;
    }
    fleet.position += to_target / distance * reach;
    fleet.heading = to_target.to_angle();
    false
}

fn step_fleet(
    fleet: &mut NpcFleet,
    system: &System,
    economy: &mut Economy,
    day: f64,
    dt: f64,
    player: Presence,
) {
    if day < fleet.stunned_until {
        return;
    }
    match fleet.plan.clone() {
        Plan::Docked { station, until } => {
            // Ride along with the station as it orbits.
            fleet.position = system.station_position(station, day);
            // shortcut: NPC repairs are free and instant at their own stations;
            // charge them yard goods once NPC upkeep is modelled.
            if economy.station(station).owner == fleet.faction {
                for ship in &mut fleet.ships {
                    ship.condition = None;
                }
            }
            if day >= until {
                decide(fleet, system, economy, station, day);
            }
        }
        Plan::Pickup {
            station,
            good,
            dest,
        } => {
            if fly(fleet, system.station_position(station, day), dt) {
                pick_up(fleet, system, economy, station, &good, dest, day);
            }
        }
        Plan::Deliver { station } => {
            if fly(fleet, system.station_position(station, day), dt) {
                deliver(fleet, economy, station, day);
            }
        }
        Plan::Patrol { to } => {
            if fly(fleet, system.station_position(to, day), dt) {
                fleet.plan = Plan::Docked {
                    station: to,
                    until: day + PATROL_DAYS,
                };
            }
        }
        Plan::Lurk { body } => {
            // Hold position near the belt marker as it orbits.
            let anchor =
                system.body_position(body, day) + DVec2::from_angle(day * 0.7) * LURK_RADIUS;
            fleet.heading = (anchor - fleet.position).to_angle();
            fleet.position = anchor;
            if sees(fleet, economy, day, player, INTERCEPT_RANGE) {
                fleet.plan = Plan::Intercept { home: body };
            }
        }
        Plan::Intercept { home } => {
            if sees(fleet, economy, day, player, GIVE_UP_RANGE) {
                fly(fleet, player.position, dt);
            } else {
                fleet.plan = Plan::Lurk { body: home };
            }
        }
    }
}

/// Whether a hostile fleet, free to fight, can see the player within `range`.
fn sees(fleet: &NpcFleet, economy: &Economy, day: f64, player: Presence, range: f64) -> bool {
    player.targetable
        && day >= fleet.engaged_until
        && economy.is_hostile(&fleet.faction)
        && fleet.position.distance(player.position) <= range
}

/// Pick the next job for a fleet docked at `at`.
fn decide(fleet: &mut NpcFleet, system: &System, economy: &Economy, at: StationId, day: f64) {
    match fleet.role {
        FleetRole::Trader => {
            let job = if let Some((good, _)) = fleet.cargo.iter().next() {
                best_sale(fleet, system, economy, at, good, day)
            } else {
                best_job(fleet, system, economy, at, day)
            };
            fleet.plan = match job {
                Some(Next::Deliver(station)) => Plan::Deliver { station },
                Some(Next::Pickup {
                    station,
                    good,
                    dest,
                }) => Plan::Pickup {
                    station,
                    good,
                    dest,
                },
                None => Plan::Docked {
                    station: at,
                    until: day + RETRY_DAYS,
                },
            };
        }
        FleetRole::Patrol => {
            let next = next_patrol_stop(fleet, system, economy, at);
            fleet.plan = match next {
                Some(to) => Plan::Patrol { to },
                None => Plan::Docked {
                    station: at,
                    until: day + RETRY_DAYS,
                },
            };
        }
        FleetRole::Pirate => {}
    }
}

enum Next {
    Deliver(StationId),
    Pickup {
        station: StationId,
        good: GoodId,
        dest: StationId,
    },
}

/// The next station on a patrol: the next one of the fleet's own faction by
/// index, wrapping around.
fn next_patrol_stop(
    fleet: &NpcFleet,
    system: &System,
    economy: &Economy,
    at: StationId,
) -> Option<StationId> {
    let count = system.stations.len();
    (1..=count)
        .filter_map(|offset| {
            u16::try_from((usize::from(at.0) + offset) % count)
                .ok()
                .map(StationId)
        })
        .find(|id| {
            let state = economy.station(*id);
            !state.abandoned && state.owner == fleet.faction && *id != at
        })
}

fn days_between(fleet: &NpcFleet, from: DVec2, to: DVec2) -> f64 {
    from.distance(to) / fleet.speed
}

/// Where to sell the cargo a trader already holds.
fn best_sale(
    fleet: &NpcFleet,
    system: &System,
    economy: &Economy,
    at: StationId,
    good: &GoodId,
    day: f64,
) -> Option<Next> {
    let units = *fleet.cargo.get(good)?;
    let here = system.station_position(at, day);
    system
        .stations
        .iter()
        .filter(|station| station.id != at)
        .filter_map(|station| {
            let income = economy
                .sell_income_as(
                    station.id,
                    good,
                    units.min(economy.max_sell_as(station.id, good, Buyer::Npc)),
                    Buyer::Npc,
                )
                .ok()?;
            let days = days_between(fleet, here, system.station_position(station.id, day));
            Some((station.id, income / (days + 1.0)))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(station, _)| Next::Deliver(station))
}

/// The best (source, destination, good) for an empty trader at `at`.
fn best_job(
    fleet: &NpcFleet,
    system: &System,
    economy: &Economy,
    at: StationId,
    day: f64,
) -> Option<Next> {
    let here = system.station_position(at, day);
    let mut best: Option<Job> = None;
    for (good, info) in &economy.goods {
        let units_by_volume = whole(fleet.capacity / info.volume);
        if units_by_volume == 0 {
            continue;
        }
        for from in &system.stations {
            let Ok((buy_first, _)) = economy.quote_as(from.id, good, Buyer::Npc) else {
                continue;
            };
            let available = economy.max_buy_as(from.id, good, Buyer::Npc);
            if available == 0 {
                continue;
            }
            for to in &system.stations {
                if to.id == from.id {
                    continue;
                }
                // Cheap rejection: the first unit must sell for more than it cost.
                let Ok((_, sell_first)) = economy.quote_as(to.id, good, Buyer::Npc) else {
                    continue;
                };
                if sell_first <= buy_first * (1.0 + MIN_MARGIN) {
                    continue;
                }
                let room = economy.max_sell_as(to.id, good, Buyer::Npc);
                let qty = units_by_volume.min(available).min(room);
                if qty == 0 {
                    continue;
                }
                let (Ok(cost), Ok(income)) = (
                    economy.buy_cost_as(from.id, good, qty, Buyer::Npc),
                    economy.sell_income_as(to.id, good, qty, Buyer::Npc),
                ) else {
                    continue;
                };
                let profit = income - cost;
                if profit <= cost * MIN_MARGIN {
                    continue;
                }
                let there = system.station_position(from.id, day);
                let days = days_between(fleet, here, there)
                    + days_between(fleet, there, system.station_position(to.id, day));
                let score = profit / (days + 1.0);
                if best.as_ref().is_none_or(|job| score > job.score) {
                    best = Some(Job {
                        from: from.id,
                        to: to.id,
                        good: good.clone(),
                        score,
                    });
                }
            }
        }
    }
    best.map(|job| Next::Pickup {
        station: job.from,
        good: job.good,
        dest: job.to,
    })
}

/// A trader reached the source: buy what the destination will still take.
fn pick_up(
    fleet: &mut NpcFleet,
    system: &System,
    economy: &mut Economy,
    station: StationId,
    good: &GoodId,
    dest: StationId,
    day: f64,
) {
    let volume = economy.goods[good].volume;
    let qty = whole(fleet.capacity / volume)
        .min(economy.max_buy_as(station, good, Buyer::Npc))
        .min(economy.max_sell_as(dest, good, Buyer::Npc));
    let worthwhile = qty > 0
        && match (
            economy.buy_cost_as(station, good, qty, Buyer::Npc),
            economy.sell_income_as(dest, good, qty, Buyer::Npc),
        ) {
            (Ok(cost), Ok(income)) => income > cost * (1.0 + MIN_MARGIN),
            _ => false,
        };
    fleet.position = system.station_position(station, day);
    if worthwhile {
        economy.remove_stock(station, good, qty);
        fleet.cargo.insert(good.clone(), qty);
        fleet.plan = Plan::Deliver { station: dest };
    } else {
        // The opportunity is gone: look again from here.
        fleet.plan = Plan::Docked {
            station,
            until: day + DOCK_DAYS,
        };
    }
}

/// A trader reached the destination: sell what the station will take.
fn deliver(fleet: &mut NpcFleet, economy: &mut Economy, station: StationId, day: f64) {
    let held: Vec<(GoodId, u32)> = fleet.cargo.iter().map(|(g, u)| (g.clone(), *u)).collect();
    for (good, units) in held {
        let sold = units.min(economy.max_sell_as(station, &good, Buyer::Npc));
        if sold == 0 {
            continue;
        }
        economy.add_stock(station, &good, sold);
        fleet.delivered += f64::from(sold) * economy.goods[&good].volume;
        if sold == units {
            fleet.cargo.remove(&good);
        } else {
            fleet.cargo.insert(good, units - sold);
        }
    }
    fleet.trips += 1;
    fleet.plan = Plan::Docked {
        station,
        until: day + DOCK_DAYS,
    };
}

/// Whole units in a nonnegative amount.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(amount: f64) -> u32 {
    amount.max(0.0).min(f64::from(u32::MAX)).floor() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::{Campaign, TimeSpeed};
    use crate::generate;
    use alpha_content::load_mods;
    use alpha_content::prelude::ShipCondition;
    use glam::DVec2;
    use std::path::Path;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
    }

    fn campaign(db: &ContentDb, seed: u64) -> Campaign {
        let system = generate(db, seed).unwrap();
        Campaign::new(db, system, None).unwrap()
    }

    #[test]
    fn fleets_are_repaired_at_their_own_stations() {
        let db = db();
        let mut campaign = (0..40)
            .map(|seed| campaign(&db, seed))
            .find(|c| {
                c.here.fleets.iter().any(|f| {
                    matches!(f.plan, Plan::Docked { station, .. } if c.here.economy.station(station).owner == f.faction)
                })
            })
            .expect("some fleet starts at its own station");
        let economy = campaign.here.economy.clone();
        let fleet = campaign
            .here.fleets
            .iter_mut()
            .find(|f| matches!(f.plan, Plan::Docked { station, .. } if economy.station(station).owner == f.faction))
            .unwrap();
        let id = fleet.id;
        fleet.ships[0].condition = Some(ShipCondition {
            structure: 0.2,
            armor: Vec::new(),
            modules: Vec::new(),
        });
        campaign.speed = TimeSpeed::X1;
        campaign.step(DVec2::ZERO);
        let fleet = campaign.here.fleets.iter().find(|f| f.id == id).unwrap();
        assert_eq!(fleet.ships[0].condition, None);
    }

    /// Stock of every good at every station, plus what the fleets carry.
    fn total_goods(campaign: &Campaign) -> f64 {
        let stocked: f64 = campaign
            .here
            .economy
            .stations
            .iter()
            .flat_map(|station| station.stock.values())
            .map(|stock| stock.amount)
            .sum();
        let carried: f64 = campaign
            .here
            .fleets
            .iter()
            .flat_map(|fleet| fleet.cargo.values())
            .map(|units| f64::from(*units))
            .sum();
        stocked + carried
    }

    #[test]
    fn a_campaign_starts_with_fleets_of_every_role() {
        let db = db();
        let params = &**db.system_gen().unwrap();
        let (mut traders, mut patrols, mut pirates) = (0, 0, 0);
        for seed in 0..40 {
            let campaign = campaign(&db, seed);
            let count = |role| {
                campaign
                    .here
                    .fleets
                    .iter()
                    .filter(|f| f.role == role)
                    .count()
            };
            let t = count(FleetRole::Trader);
            assert!(
                t >= params.traders[0] as usize && t <= params.traders[1] as usize,
                "seed {seed}: {t} traders"
            );
            traders += t;
            patrols += count(FleetRole::Patrol);
            pirates += count(FleetRole::Pirate);
            for fleet in &campaign.here.fleets {
                assert!(fleet.speed > 0.0 && fleet.position.is_finite());
                assert!(fleet.role != FleetRole::Trader || fleet.capacity > 0.0);
            }
        }
        assert!(
            traders > 100 && patrols > 20 && pirates > 20,
            "{traders} {patrols} {pirates}"
        );
    }

    #[test]
    fn moving_goods_never_creates_or_destroys_any() {
        let db = db();
        let mut campaign = campaign(&db, 3);
        // Markets start in balance, so empty one to give the traders a reason.
        let ore: GoodId = "base.good.ore".parse().unwrap();
        let dry = campaign
            .here
            .economy
            .stations
            .iter()
            .position(|station| station.stock.contains_key(&ore))
            .unwrap();
        campaign.here.economy.stations[dry]
            .stock
            .get_mut(&ore)
            .unwrap()
            .amount = 0.0;
        let before = total_goods(&campaign);
        // Fleets alone: no production or consumption in between.
        let dt = 0.05;
        let mut day = 0.0;
        for _ in 0..4000 {
            day += dt;
            advance(
                &mut campaign.here.fleets,
                &campaign.here.system,
                &mut campaign.here.economy,
                day,
                dt,
                Presence::absent(),
            );
        }
        let after = total_goods(&campaign);
        assert!(
            (after - before).abs() < 1e-6,
            "goods went from {before} to {after}"
        );
        assert!(
            campaign.here.fleets.iter().map(|f| f.trips).sum::<u32>() > 0,
            "nobody traded"
        );
    }

    #[test]
    fn traders_carry_goods_from_where_they_are_cheap_to_where_they_are_dear() {
        let db = db();
        let mut campaign = campaign(&db, 3);
        campaign.speed = TimeSpeed::X10;
        // Starve one station of ore and fill another to the brim.
        let ore: GoodId = "base.good.ore".parse().unwrap();
        let (mut source, mut sink) = (None, None);
        for (index, station) in campaign.here.economy.stations.iter().enumerate() {
            if station.stock.contains_key(&ore) {
                if source.is_none() {
                    source = Some(index);
                } else if sink.is_none() {
                    sink = Some(index);
                }
            }
        }
        let (source, sink) = (source.unwrap(), sink.unwrap());
        let base = |s: &crate::economy::StationState| s.stock[&ore].amount;
        campaign.here.economy.stations[sink]
            .stock
            .get_mut(&ore)
            .unwrap()
            .amount = 0.0;
        let before = (
            base(&campaign.here.economy.stations[source]),
            base(&campaign.here.economy.stations[sink]),
        );
        for _ in 0..3000 {
            campaign.step(glam::DVec2::ZERO);
        }
        let after = (
            base(&campaign.here.economy.stations[source]),
            base(&campaign.here.economy.stations[sink]),
        );
        assert!(
            after.1 > before.1,
            "the empty station got no ore: {before:?} -> {after:?}"
        );
    }

    #[test]
    fn nobody_trades_with_an_abandoned_station() {
        let db = db();
        let mut campaign = campaign(&db, 3);
        campaign.here.economy.stations[0].abandoned = true;
        let frozen: Vec<(GoodId, f64)> = campaign.here.economy.stations[0]
            .stock
            .iter()
            .map(|(good, stock)| (good.clone(), stock.amount))
            .collect();
        let dt = 0.05;
        let mut day = 0.0;
        for _ in 0..4000 {
            day += dt;
            advance(
                &mut campaign.here.fleets,
                &campaign.here.system,
                &mut campaign.here.economy,
                day,
                dt,
                Presence::absent(),
            );
        }
        for (good, amount) in frozen {
            assert_eq!(
                campaign.here.economy.stations[0].stock[&good].amount, amount,
                "{good}"
            );
        }
    }

    #[test]
    fn patrols_visit_several_stations_and_pirates_stay_at_their_belt() {
        let db = db();
        let mut seen_patrol = false;
        let mut seen_pirate = false;
        for seed in 0..30 {
            let mut campaign = campaign(&db, seed);
            let mut visited: BTreeMap<FleetId, std::collections::BTreeSet<u16>> = BTreeMap::new();
            let dt = 0.1;
            let mut day = 0.0;
            for _ in 0..1200 {
                day += dt;
                advance(
                    &mut campaign.here.fleets,
                    &campaign.here.system,
                    &mut campaign.here.economy,
                    day,
                    dt,
                    Presence::absent(),
                );
                for fleet in &campaign.here.fleets {
                    match &fleet.plan {
                        Plan::Docked { station, .. } if fleet.role == FleetRole::Patrol => {
                            visited.entry(fleet.id).or_default().insert(station.0);
                        }
                        Plan::Lurk { body } => {
                            let near = campaign.here.system.body_position(*body, day);
                            assert!(fleet.position.distance(near) <= LURK_RADIUS + 1e-6);
                            seen_pirate = true;
                        }
                        _ => {}
                    }
                }
            }
            for fleet in campaign
                .here
                .fleets
                .iter()
                .filter(|f| f.role == FleetRole::Patrol)
            {
                let stops = visited
                    .get(&fleet.id)
                    .map_or(0, std::collections::BTreeSet::len);
                let own = campaign
                    .here
                    .economy
                    .stations
                    .iter()
                    .filter(|s| s.owner == fleet.faction)
                    .count();
                assert!(
                    stops >= own.min(2),
                    "seed {seed}: patrol stopped at {stops} of {own}"
                );
                seen_patrol = true;
            }
        }
        assert!(seen_patrol && seen_pirate);
    }

    #[test]
    fn fleets_stay_inside_the_system_and_the_run_is_reproducible() {
        let db = db();
        let run = |seed| {
            let mut campaign = campaign(&db, seed);
            campaign.speed = TimeSpeed::X100;
            // Out of every fleet's sight, so no fight stops the clock.
            campaign.fleet.position = glam::DVec2::new(1.0e7, 0.0);
            for _ in 0..6000 {
                campaign.step(glam::DVec2::ZERO);
            }
            campaign
        };
        for seed in [3, 5, 11] {
            let (a, b) = (run(seed), run(seed));
            assert_eq!(a, b, "seed {seed} diverged");
            for fleet in &a.here.fleets {
                assert!(
                    fleet.position.length() < a.here.system.edge_radius,
                    "seed {seed}"
                );
            }
            // Stock stays sound with traders moving it around.
            for station in &a.here.economy.stations {
                for stock in station.stock.values() {
                    assert!(stock.amount.is_finite() && stock.amount >= 0.0);
                }
            }
        }
    }
}
