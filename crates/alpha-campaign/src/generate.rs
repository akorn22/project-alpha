//! System generation: a pure function of the content set and a seed.
//!
//! Layout follows the usual procedural-system recipe: orbit slots spaced
//! roughly geometrically outward from the star (compare the Titius-Bode law,
//! <https://en.wikipedia.org/wiki/Titius%E2%80%93Bode_law>), with gas giants
//! beyond the frost line and rocky planets inside it.

use crate::orbit::Orbit;
use crate::system::{
    BeltOre, Body, BodyId, BodyKind, Station, StationId, System, Well, Zone, ZoneAnchor,
};
use alpha_content::prelude::{
    ContentDb, FactionId, GoodId, Relation, StarClassDef, StationArchetypeDef, SystemGenDef,
};
use alpha_sim::rng::Rng;
use std::collections::BTreeMap;
use std::f64::consts::TAU;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GenError {
    #[error("no system generation parameters in the content set")]
    NoSystemGen,
    #[error("the system generation parameters have no star classes")]
    NoStarClass,
    #[error("a station consumes `{0}` but no station archetype produces it")]
    NoProducer(GoodId),
    #[error("no station archetype has a shipyard")]
    NoShipyard,
    #[error("the content set has no factions to own stations")]
    NoFaction,
    #[error("a station archetype has to be placed but there is no body to host it")]
    NoHost,
}

/// Station orbit radius, in body radii.
const STATION_ORBIT: [f32; 2] = [1.8, 2.6];
/// Moons start this many body radii out, outside every station orbit.
const MOON_INNER: f32 = 3.0;
/// Belt half-width as a fraction of its orbit radius.
const BELT_HALF_WIDTH: f64 = 0.1;
/// Most stations the random fill puts on one body.
const MAX_FILL_PER_BODY: usize = 2;

/// Generate the system for `seed`. The same content and seed always give the
/// same system.
///
/// # Errors
/// When the content cannot make a playable system: no parameters, no shipyard
/// archetype, or a consumed good nobody produces.
pub fn generate(db: &ContentDb, seed: u64) -> Result<System, GenError> {
    let params = &**db.system_gen().ok_or(GenError::NoSystemGen)?;
    let mut rng = Rng::new(seed);

    let class = &params.star_classes
        [pick(&mut rng, &params.star_classes, |c| c.weight).ok_or(GenError::NoStarClass)?];
    let name = pick_name(&mut rng, &params.star_names);
    let mut bodies = Vec::new();
    lay_out_bodies(&mut rng, params, class, &name, &mut bodies);

    let mut stations = Vec::new();
    let owners = Owners::new(db, params.hostile_station_chance)?;
    place_stations(&mut rng, db, params, &owners, &mut bodies, &mut stations)?;
    balance_sizes(db, &mut stations, f64::from(params.flow));

    let mut system = System {
        seed,
        well: Well {
            name: name.clone(),
            class: class.id.clone(),
            color: class.color,
            radius: f64::from(class.radius),
        },
        name,
        bodies,
        stations,
        zones: class
            .corona
            .iter()
            .filter_map(|corona| {
                let hazard = db.hazard(&corona.hazard)?;
                Some(Zone {
                    hazard: corona.hazard.clone(),
                    effect: hazard.effect,
                    avoid: hazard.avoid,
                    name: "Corona".to_owned(),
                    anchor: ZoneAnchor::Well,
                    radius: f64::from(corona.radius),
                })
            })
            .collect(),
        edge_radius: 0.0,
        darkening_span: 0.0,
    };
    let reach = (0..system.bodies.len())
        .map(|index| system.reach(BodyId(index_u16(index))))
        .chain(
            (0..system.stations.len())
                .map(|index| system.station_reach(StationId(index_u16(index)))),
        )
        .fold(0.0, f64::max);
    system.edge_radius = reach * range(&mut rng, params.edge_factor);
    system.darkening_span = system.edge_radius * f64::from(params.darkening_fraction);
    crate::zones::scatter(&mut rng, db, params, &mut system, reach);
    Ok(system)
}

#[allow(clippy::cast_possible_truncation)] // radii fit f32 easily
fn lay_out_bodies(
    rng: &mut Rng,
    params: &SystemGenDef,
    class: &StarClassDef,
    star: &str,
    bodies: &mut Vec<Body>,
) {
    let slots = int(rng, params.planet_count);
    // The innermost orbit clears the corona, with room for a station orbiting
    // the planet or a moon at its closest.
    let clearance = class.corona.as_ref().map_or(0.0, |corona| {
        (f64::from(corona.radius) * 1.1
            + f64::from(params.giant_radius[1]) * f64::from(STATION_ORBIT[1]))
            / ((1.0 - f64::from(params.max_eccentricity))
                * (1.0 - f64::from(params.moon_zone_fraction)))
    });
    let mut radius = (f64::from(params.inner_orbit) * range(rng, [0.9, 1.1])).max(clearance);
    for slot in 0..slots {
        let numeral = roman(slot + 1);
        let id = BodyId(index_u16(bodies.len()));
        let period = |radius: f64| {
            f64::from(params.inner_period_days) * (radius / f64::from(params.inner_orbit)).powf(1.5)
        };
        // Mostly prograde, now and then retrograde.
        let sign = if rng.chance(0.9) { 1.0 } else { -1.0 };

        if rng.chance(params.belt_chance) {
            let ore = pick(rng, &params.belt_ores, |ore| ore.weight).map(|index| BeltOre {
                good: params.belt_ores[index].good.clone(),
                richness: range(rng, params.belt_richness),
            });
            bodies.push(Body {
                id,
                name: format!("{star} {numeral} Belt"),
                kind: BodyKind::Belt {
                    inner: radius * (1.0 - BELT_HALF_WIDTH),
                    outer: radius * (1.0 + BELT_HALF_WIDTH),
                },
                parent: None,
                orbit: Orbit::circular(radius, angle(rng), sign * period(radius)),
                radius: f64::from(params.rocky_radius[0]),
                tags: vec!["belt".into(), "ore_rich".into()],
                ore,
            });
        } else if rng.chance(params.anomaly_chance) {
            bodies.push(Body {
                id,
                name: format!("{star} {numeral} Derelicts"),
                kind: BodyKind::Anomaly,
                parent: None,
                orbit: Orbit::circular(radius, angle(rng), sign * period(radius)),
                radius: f64::from(params.rocky_radius[0]),
                tags: vec!["anomaly".into(), "derelict".into()],
                ore: None,
            });
        } else {
            let in_zone =
                (class.habitable_zone[0]..=class.habitable_zone[1]).contains(&(radius as f32));
            let giant = rng.chance(if radius as f32 >= class.frost_line {
                0.8
            } else {
                0.05
            });
            let (kind, planet_radius, tags) = if giant {
                (
                    BodyKind::Giant,
                    range(rng, params.giant_radius),
                    vec!["gas_giant".to_owned()],
                )
            } else {
                let mut tags = vec!["rocky".to_owned()];
                if (radius as f32) < class.frost_line * 0.5 && rng.chance(0.5) {
                    tags.push("ore_rich".into());
                }
                if in_zone && rng.chance(0.7) {
                    tags.push("habitable".into());
                }
                (BodyKind::Rocky, range(rng, params.rocky_radius), tags)
            };
            bodies.push(Body {
                id,
                name: format!("{star} {numeral}"),
                kind,
                parent: None,
                orbit: Orbit {
                    semi_major: radius,
                    eccentricity: f64::from(rng.range(0.0, params.max_eccentricity)),
                    periapsis_angle: angle(rng),
                    mean_anomaly: angle(rng),
                    period_days: sign * period(radius),
                },
                radius: planet_radius,
                tags,
                ore: None,
            });
            add_moons(rng, params, bodies, id, &format!("{star} {numeral}"));
        }
        radius *= range(rng, params.orbit_ratio);
    }
}

fn add_moons(
    rng: &mut Rng,
    params: &SystemGenDef,
    bodies: &mut Vec<Body>,
    planet: BodyId,
    name: &str,
) {
    if !rng.chance(params.moon_chance) {
        return;
    }
    let host = bodies[usize::from(planet.0)].clone();
    // Circular moon orbits inside this zone never reach a neighbouring planet.
    let zone = host.orbit.semi_major * f64::from(params.moon_zone_fraction);
    let mut orbit_radius = host.radius * f64::from(MOON_INNER);
    for letter in ('a'..='z').take(int(rng, [1, params.max_moons.max(1)]) as usize) {
        if orbit_radius * 1.5 > zone {
            break;
        }
        let id = BodyId(index_u16(bodies.len()));
        let mut tags = vec!["moon".to_owned()];
        if rng.chance(0.3) {
            tags.push("ore_rich".into());
        }
        bodies.push(Body {
            id,
            name: format!("{name}-{letter}"),
            kind: BodyKind::Rocky,
            parent: Some(planet),
            orbit: Orbit::circular(
                orbit_radius,
                angle(rng),
                satellite_period(params, orbit_radius, host.radius)
                    * if rng.chance(0.9) { 1.0 } else { -1.0 },
            ),
            radius: host.radius * range(rng, [0.2, 0.4]),
            tags,
            ore: None,
        });
        orbit_radius *= range(rng, [1.5, 2.0]);
    }
}

fn place_stations(
    rng: &mut Rng,
    db: &ContentDb,
    params: &SystemGenDef,
    owners: &Owners,
    bodies: &mut [Body],
    stations: &mut Vec<Station>,
) -> Result<(), GenError> {
    let archetypes: Vec<&StationArchetypeDef> = db.station_archetypes().map(|a| &**a).collect();
    let mut placer = Placer {
        rng,
        params,
        owners,
        archetypes,
        bodies,
        stations,
    };

    // Some systems have a core world, which is also a shipyard.
    let cores: Vec<_> = placer
        .archetypes
        .iter()
        .copied()
        .filter(|a| a.core)
        .collect();
    if !cores.is_empty() && placer.rng.chance(params.core_chance) {
        let core = pick(placer.rng, &cores, |a| a.weight).expect("non-empty");
        placer.place(cores[core])?;
    }
    // Every system has a shipyard.
    if !placer.has_shipyard() {
        let shipyards: Vec<_> = placer
            .archetypes
            .iter()
            .copied()
            .filter(|a| a.shipyard && !a.core)
            .collect();
        let shipyard = pick(placer.rng, &shipyards, |a| a.weight).ok_or(GenError::NoShipyard)?;
        placer.place(shipyards[shipyard])?;
    }

    // Random fill on bodies where an archetype fits as it is.
    let target = int(placer.rng, params.station_count) as usize;
    for _ in 0..target * 20 {
        if placer.stations.len() >= target {
            break;
        }
        let host = placer.rng.below(placer.bodies.len());
        let crowded = placer
            .stations
            .iter()
            .filter(|s| usize::from(s.host.0) == host)
            .count()
            >= MAX_FILL_PER_BODY;
        let fitting: Vec<_> = placer
            .archetypes
            .iter()
            .copied()
            .filter(|a| !a.core && fits(a, &placer.bodies[host]))
            .collect();
        if crowded || fitting.is_empty() {
            continue;
        }
        // Down-weight kinds already placed so the fill spreads out.
        let options: Vec<_> = fitting
            .iter()
            .map(|&kind| {
                let count = placer
                    .stations
                    .iter()
                    .filter(|s| s.archetype == kind.id)
                    .count();
                (kind, kind.weight / (1.0 + f32::from(index_u16(count))))
            })
            .collect();
        let choice = pick(placer.rng, &options, |option| option.1).expect("non-empty");
        placer.place_on(fitting[choice], host);
    }

    // Supply closure: every consumed good gets a producer.
    while let Some(good) = placer.missing_good() {
        let producers: Vec<_> = placer
            .archetypes
            .iter()
            .copied()
            .filter(|a| !a.core && a.produces.iter().any(|flow| flow.good == good))
            .collect();
        let choice =
            pick(placer.rng, &producers, |a| a.weight).ok_or(GenError::NoProducer(good))?;
        placer.place(producers[choice])?;
    }
    Ok(())
}

/// Production the generator aims for, as a multiple of what the system's
/// stations consume of a good.
const SUPPLY_MARGIN: f64 = 1.2;
/// Rounds of resizing; a chain of producers settles within a few.
const BALANCE_ROUNDS: usize = 60;
/// Producers are resized by at most this factor per round.
const BALANCE_STEP: f64 = 2.0;

/// Size the producers against demand. Stations are drawn with sizes that vary
/// by orders of magnitude, so left alone most systems cannot feed themselves
/// and their stations starve within a year. Cores and exchanges keep the size
/// they were drawn with, since they are the sinks; every other station is
/// scaled, together with the others that make the same good (so their sizes
/// still differ from each other), until its good is made [`SUPPLY_MARGIN`]
/// times as fast as the system uses it. Resizing a producer changes its demand
/// for the goods it consumes, so this repeats up the chain. Last, all sizes are
/// scaled alike so the system uses `flow` volume of goods a day, or more if
/// that would shrink a shipyard below its smallest size.
fn balance_sizes(db: &ContentDb, stations: &mut [Station], flow: f64) {
    let archetype = |station: &Station| db.station_archetype(&station.archetype);
    for _ in 0..BALANCE_ROUNDS {
        let mut supply: BTreeMap<&GoodId, f64> = BTreeMap::new();
        let mut demand: BTreeMap<&GoodId, f64> = BTreeMap::new();
        for station in &*stations {
            let Some(archetype) = archetype(station) else {
                continue;
            };
            for flow in &archetype.produces {
                *supply.entry(&flow.good).or_default() += f64::from(flow.rate) * station.size;
            }
            for flow in &archetype.consumes {
                *demand.entry(&flow.good).or_default() += f64::from(flow.rate) * station.size;
            }
        }
        let factors: Vec<f64> = stations
            .iter()
            .map(|station| {
                let Some(archetype) = archetype(station) else {
                    return 1.0;
                };
                if archetype.core || archetype.exchange {
                    return 1.0;
                }
                archetype
                    .produces
                    .iter()
                    .filter_map(|flow| {
                        let wanted = demand.get(&flow.good)? * SUPPLY_MARGIN;
                        Some(
                            (wanted / supply.get(&flow.good)?)
                                .clamp(1.0 / BALANCE_STEP, BALANCE_STEP),
                        )
                    })
                    .reduce(f64::max)
                    .unwrap_or(1.0)
            })
            .collect();
        if factors.iter().all(|factor| (factor - 1.0).abs() < 1e-3) {
            break;
        }
        for (station, factor) in stations.iter_mut().zip(factors) {
            station.size *= factor;
        }
    }
    // The traders can only move so much, so shrink or grow the whole system
    // alike, which keeps it balanced.
    let used: f64 = stations
        .iter()
        .filter_map(|station| Some((station, archetype(station)?)))
        .flat_map(|(station, archetype)| {
            archetype.consumes.iter().map(move |flow| {
                let volume = db
                    .good(&flow.good)
                    .map_or(1.0, |good| f64::from(good.volume));
                f64::from(flow.rate) * volume * station.size
            })
        })
        .sum();
    if flow > 0.0 && used > 0.0 {
        // A shipyard stays at least as big as its archetype's smallest size, or
        // it could not build anything from its own stock.
        let yard_floor = stations
            .iter()
            .filter_map(|station| {
                let archetype = archetype(station)?;
                archetype
                    .shipyard
                    .then(|| f64::from(archetype.size[0]) / station.size)
            })
            .fold(0.0, f64::max);
        let scale = (flow / used).max(yard_floor);
        for station in stations {
            station.size *= scale;
        }
    }
}

struct Placer<'a> {
    rng: &'a mut Rng,
    params: &'a SystemGenDef,
    owners: &'a Owners,
    archetypes: Vec<&'a StationArchetypeDef>,
    bodies: &'a mut [Body],
    stations: &'a mut Vec<Station>,
}

impl Placer<'_> {
    /// Place on a random fitting body. When none fits, grant the archetype's
    /// site tags to a random body instead.
    // shortcut: granting tags makes e.g. a habitable body appear on demand;
    // upgrade to regenerating the layout if that reads as arbitrary in play.
    fn place(&mut self, archetype: &StationArchetypeDef) -> Result<(), GenError> {
        let fitting: Vec<usize> = (0..self.bodies.len())
            .filter(|&i| fits(archetype, &self.bodies[i]))
            .collect();
        let host = if fitting.is_empty() {
            let candidates: Vec<usize> = (0..self.bodies.len())
                .filter(|&i| {
                    self.bodies[i].parent.is_none()
                        && !matches!(self.bodies[i].kind, BodyKind::Belt { .. })
                })
                .collect();
            let pool = if candidates.is_empty() {
                (0..self.bodies.len()).collect()
            } else {
                candidates
            };
            if pool.is_empty() {
                return Err(GenError::NoHost);
            }
            let host = pool[self.rng.below(pool.len())];
            for tag in &archetype.site_tags {
                if !self.bodies[host].tags.contains(tag) {
                    self.bodies[host].tags.push(tag.clone());
                }
            }
            host
        } else {
            fitting[self.rng.below(fitting.len())]
        };
        self.place_on(archetype, host);
        Ok(())
    }

    fn has_shipyard(&self) -> bool {
        self.stations.iter().any(|station| {
            self.archetypes
                .iter()
                .any(|a| a.id == station.archetype && a.shipyard)
        })
    }

    fn place_on(&mut self, archetype: &StationArchetypeDef, host: usize) {
        let body = &self.bodies[host];
        let radius = body.radius * f64::from(self.rng.range(STATION_ORBIT[0], STATION_ORBIT[1]));
        let period = satellite_period(self.params, radius, body.radius);
        let base = format!("{} {}", archetype.name, body.name);
        let twins = self
            .stations
            .iter()
            .filter(|s| s.name.starts_with(&base))
            .count();
        let name = if twins == 0 {
            base
        } else {
            format!("{base} #{}", twins + 1)
        };
        let orbit = Orbit::circular(radius, angle(self.rng), period);
        let [size_low, size_high] = archetype.size;
        // Log-uniform, so small and huge stations are equally likely per decade.
        let size = f64::from(
            self.rng
                .range(size_low.ln(), size_high.ln().max(size_low.ln()))
                .exp(),
        );
        // The first station is the player's start: never hostile.
        let faction = self.owners.pick(self.rng, self.stations.is_empty());
        self.stations.push(Station {
            id: StationId(index_u16(self.stations.len())),
            name,
            archetype: archetype.id.clone(),
            host: body.id,
            orbit,
            size,
            faction,
        });
    }

    /// A good some placed station consumes that none produces.
    fn missing_good(&self) -> Option<GoodId> {
        let placed: Vec<&StationArchetypeDef> = self
            .stations
            .iter()
            .filter_map(|s| {
                self.archetypes
                    .iter()
                    .copied()
                    .find(|a| a.id == s.archetype)
            })
            .collect();
        placed
            .iter()
            .flat_map(|a| &a.consumes)
            .map(|flow| &flow.good)
            .find(|good| {
                !placed
                    .iter()
                    .any(|a| a.produces.iter().any(|flow| &flow.good == *good))
            })
            .cloned()
    }
}

/// Who can own stations: a main faction, others on good terms, and hostile ones.
struct Owners {
    main: FactionId,
    civil: Vec<FactionId>,
    hostile: Vec<FactionId>,
    hostile_chance: f32,
}

impl Owners {
    fn new(db: &ContentDb, hostile_chance: f32) -> Result<Self, GenError> {
        let split = |hostile: bool| -> Vec<FactionId> {
            db.factions()
                .filter(|f| (f.relation == Relation::Hostile) == hostile)
                .map(|f| f.id.clone())
                .collect()
        };
        let (civil, hostile) = (split(false), split(true));
        let main = civil
            .first()
            .or(hostile.first())
            .cloned()
            .ok_or(GenError::NoFaction)?;
        Ok(Self {
            main,
            civil,
            hostile,
            hostile_chance,
        })
    }

    fn pick(&self, rng: &mut Rng, start: bool) -> FactionId {
        if start {
            return self.main.clone();
        }
        if !self.hostile.is_empty() && rng.chance(self.hostile_chance) {
            return self.hostile[rng.below(self.hostile.len())].clone();
        }
        // Mostly the main faction, sometimes another civil one.
        if self.civil.len() > 1 && rng.chance(0.2) {
            return self.civil[rng.below(self.civil.len())].clone();
        }
        self.main.clone()
    }
}

fn fits(archetype: &StationArchetypeDef, body: &Body) -> bool {
    archetype
        .site_tags
        .iter()
        .all(|tag| body.tags.contains(tag))
}

fn satellite_period(params: &SystemGenDef, radius: f64, body_radius: f64) -> f64 {
    f64::from(params.satellite_period_days) * (radius / body_radius).powf(1.5)
}

pub(crate) fn index_u16(index: usize) -> u16 {
    u16::try_from(index).expect("a system has far fewer than 65536 bodies")
}

pub(crate) fn angle(rng: &mut Rng) -> f64 {
    TAU * f64::from(rng.f32())
}

pub(crate) fn range(rng: &mut Rng, [low, high]: [f32; 2]) -> f64 {
    f64::from(rng.range(low, high))
}

/// Uniform index below `len` (`len` > 0).
/// Uniform integer in the inclusive range.
fn int(rng: &mut Rng, [low, high]: [u32; 2]) -> u32 {
    low + u32::from(index_u16(rng.below((high - low + 1) as usize)))
}

/// Index of an item drawn with probability proportional to its weight.
fn pick<T>(rng: &mut Rng, items: &[T], weight: impl Fn(&T) -> f32) -> Option<usize> {
    let total: f32 = items.iter().map(&weight).sum();
    let mut roll = rng.f32() * total;
    for (index, item) in items.iter().enumerate() {
        roll -= weight(item);
        if roll < 0.0 {
            return Some(index);
        }
    }
    items.len().checked_sub(1)
}

fn pick_name(rng: &mut Rng, names: &[String]) -> String {
    pick(rng, names, |_| 1.0).map_or_else(|| "Unnamed".to_owned(), |index| names[index].clone())
}

fn roman(mut number: u32) -> String {
    let mut out = String::new();
    for (value, symbol) in [(10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while number >= value {
            out.push_str(symbol);
            number -= value;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> ContentDb {
        alpha_content::fixtures::db()
    }

    #[test]
    fn same_seed_same_system_and_other_seeds_differ() {
        let db = content();
        assert_eq!(generate(&db, 7).unwrap(), generate(&db, 7).unwrap());
        assert_ne!(generate(&db, 7).unwrap(), generate(&db, 8).unwrap());
    }

    #[test]
    fn many_seeds_make_sound_systems() {
        let db = content();
        let params = &**db.system_gen().unwrap();
        for seed in 0..1000 {
            let system = generate(&db, seed).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            check_orbits(&system, params, seed);
            check_stations(&db, &system, seed);
            check_edge(&system, seed);
        }
    }

    #[test]
    fn every_system_has_a_corona_that_no_body_or_station_enters() {
        let db = content();
        for seed in 0..300 {
            let system = generate(&db, seed).unwrap();
            let coronas: Vec<_> = system
                .zones
                .iter()
                .filter(|zone| zone.anchor == ZoneAnchor::Well)
                .collect();
            let [zone] = &coronas[..] else {
                panic!("seed {seed}: expected one corona, got {:?}", system.zones);
            };
            assert_eq!(zone.anchor, ZoneAnchor::Well);
            assert!(db.hazard(&zone.hazard).unwrap().avoid, "seed {seed}");
            assert!(zone.radius > system.well.radius, "seed {seed}");
            for index in 0..system.bodies.len() {
                let id = BodyId(index_u16(index));
                let body = system.body(id);
                let nearest = match body.kind {
                    BodyKind::Belt { inner, .. } => inner,
                    _ => body.orbit.periapsis() - body.radius,
                };
                if body.parent.is_none() {
                    assert!(
                        nearest > zone.radius,
                        "seed {seed}: {} in corona",
                        body.name
                    );
                }
            }
            for station in &system.stations {
                assert!(
                    system.station_position(station.id, 0.0).length() > zone.radius,
                    "seed {seed}: {} in corona",
                    station.name
                );
            }
        }
    }

    /// Every day worth testing: a few orbits of the slowest body.
    fn sample_days() -> impl Iterator<Item = f64> {
        (0..120).map(|step| f64::from(step) * 7.3)
    }

    #[test]
    fn avoided_zones_never_meet_a_station_or_each_other_and_the_start_is_clear() {
        let db = content();
        let avoided = |system: &System| -> Vec<usize> {
            (0..system.zones.len())
                .filter(|&index| system.zones[index].avoid)
                .collect()
        };
        for seed in 0..400 {
            let system = generate(&db, seed).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            let zones = avoided(&system);
            for day in sample_days() {
                for &index in &zones {
                    let zone = &system.zones[index];
                    let centre = system.zone_position(zone, day);
                    for station in &system.stations {
                        let at = system.station_position(station.id, day);
                        assert!(
                            at.distance(centre) > zone.radius * 1.05,
                            "seed {seed} day {day}: {} sits in {}",
                            station.name,
                            zone.name
                        );
                    }
                    for &other in zones.iter().filter(|&&other| other > index) {
                        let other = &system.zones[other];
                        assert!(
                            centre.distance(system.zone_position(other, day))
                                > zone.radius + other.radius,
                            "seed {seed} day {day}: {} meets {}",
                            zone.name,
                            other.name
                        );
                    }
                }
            }
            // Zones stay inside the shell.
            for zone in &system.zones {
                let far = system.zone_position(zone, 0.0).length() + zone.radius;
                assert!(far < system.edge_radius * 1.5, "seed {seed}: {}", zone.name);
            }
        }
        // The fleet starts clear of every avoided zone, so it can leave.
        for seed in 0..60 {
            let campaign = crate::campaign::Campaign::new(&db, generate(&db, seed).unwrap(), None)
                .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            for zone in campaign.here.system.zones.iter().filter(|zone| zone.avoid) {
                let centre = campaign.here.system.zone_position(zone, 0.0);
                assert!(
                    campaign.fleet.position.distance(centre) > zone.radius * 1.05,
                    "seed {seed}: the fleet starts in {}",
                    zone.name
                );
            }
        }
    }

    #[test]
    fn systems_vary_in_stars_hazards_and_anomalies() {
        let db = content();
        let mut classes = std::collections::BTreeSet::new();
        let mut hazards = std::collections::BTreeSet::new();
        let mut anomalies = 0;
        for seed in 0..400 {
            let system = generate(&db, seed).unwrap();
            classes.insert(system.well.class.clone());
            hazards.extend(system.zones.iter().map(|zone| zone.hazard.to_string()));
            anomalies += system
                .bodies
                .iter()
                .filter(|body| body.kind == BodyKind::Anomaly)
                .count();
        }
        let params = &**db.system_gen().unwrap();
        assert_eq!(classes.len(), params.star_classes.len(), "{classes:?}");
        assert_eq!(hazards.len(), db.hazards().count(), "{hazards:?}");
        assert!(anomalies > 20, "{anomalies}");
    }

    #[test]
    fn belts_have_ore_from_the_table_and_other_bodies_have_none() {
        let db = content();
        let params = &**db.system_gen().unwrap();
        let [low, high] = params.belt_richness;
        let mut belts = 0;
        for seed in 0..200 {
            for body in &generate(&db, seed).unwrap().bodies {
                match (&body.kind, &body.ore) {
                    (BodyKind::Belt { .. }, Some(ore)) => {
                        belts += 1;
                        assert!(params.belt_ores.iter().any(|entry| entry.good == ore.good));
                        assert!((f64::from(low)..=f64::from(high)).contains(&ore.richness));
                    }
                    (BodyKind::Belt { .. }, None) => panic!("seed {seed}: a belt without ore"),
                    (_, ore) => assert!(ore.is_none(), "seed {seed}: ore on {}", body.name),
                }
            }
        }
        assert!(belts > 0, "no belts in 200 seeds");
    }

    #[test]
    fn stations_have_widely_varying_sizes_and_sensible_owners() {
        let db = content();
        let (mut smallest, mut largest) = (f64::MAX, 0.0_f64);
        let (mut cores, mut hostile) = (0, 0);
        for seed in 0..300 {
            let system = generate(&db, seed).unwrap();
            let start = &system.stations[0];
            assert_eq!(
                db.faction(&start.faction).unwrap().relation,
                alpha_content::prelude::Relation::Friendly,
                "seed {seed}: the first station must not be hostile"
            );
            for station in &system.stations {
                let archetype = db.station_archetype(&station.archetype).unwrap();
                assert!(
                    station.size > 0.0 && station.size.is_finite(),
                    "seed {seed}: {} size {}",
                    station.name,
                    station.size
                );
                if archetype.shipyard {
                    assert!(
                        station.size >= f64::from(archetype.size[0]) * 0.999,
                        "seed {seed}: yard {} size {}",
                        station.name,
                        station.size
                    );
                }
                smallest = smallest.min(station.size);
                largest = largest.max(station.size);
                cores += usize::from(archetype.core);
                hostile += usize::from(
                    db.faction(&station.faction).unwrap().relation
                        == alpha_content::prelude::Relation::Hostile,
                );
            }
        }
        assert!(largest / smallest > 50.0, "sizes {smallest}..{largest}");
        assert!(cores > 50 && cores < 250, "core worlds in {cores} of 300");
        assert!(hostile > 0, "no hostile stations in 300 systems");
    }

    fn check_orbits(system: &System, params: &SystemGenDef, seed: u64) {
        // Top-level orbits are ordered outward and never overlap.
        let mut previous_outer = 0.0;
        for body in system.bodies.iter().filter(|b| b.parent.is_none()) {
            let (inner, outer) = match body.kind {
                BodyKind::Belt { inner, outer } => (inner, outer),
                _ => (body.orbit.periapsis(), body.orbit.apoapsis()),
            };
            assert!(
                inner > previous_outer,
                "seed {seed}: {} overlaps",
                body.name
            );
            previous_outer = outer;
        }
        // Moons keep to their zone, outside the planet.
        for moon in system.bodies.iter().filter(|b| b.parent.is_some()) {
            let planet = system.body(moon.parent.unwrap());
            assert!(moon.orbit.apoapsis() >= planet.radius * 3.0 - 1e-9);
            assert!(
                moon.orbit.apoapsis()
                    <= planet.orbit.semi_major * f64::from(params.moon_zone_fraction),
                "seed {seed}: {} leaves its zone",
                moon.name
            );
        }
    }

    fn check_stations(db: &ContentDb, system: &System, seed: u64) {
        assert_ne!(system.stations.len(), 0);
        let archetypes: Vec<_> = system
            .stations
            .iter()
            .map(|s| &**db.station_archetype(&s.archetype).unwrap())
            .collect();
        assert!(
            archetypes.iter().any(|a| a.shipyard),
            "seed {seed}: no shipyard"
        );
        for (station, archetype) in system.stations.iter().zip(&archetypes) {
            let host = system.body(station.host);
            assert!(
                fits(archetype, host),
                "seed {seed}: {} on {}",
                station.name,
                host.name
            );
            for flow in &archetype.consumes {
                assert!(
                    archetypes
                        .iter()
                        .any(|a| a.produces.iter().any(|p| p.good == flow.good)),
                    "seed {seed}: {} lacks a supplier of {}",
                    station.name,
                    flow.good
                );
            }
        }
    }

    fn check_edge(system: &System, seed: u64) {
        for index in 0..system.bodies.len() {
            assert!(
                system.edge_radius > system.reach(BodyId(index_u16(index))),
                "seed {seed}"
            );
        }
        for index in 0..system.stations.len() {
            let id = StationId(index_u16(index));
            assert!(system.edge_radius > system.station_reach(id), "seed {seed}");
            for day in [0.0, 13.7, 5000.0] {
                let distance = system.station_position(id, day).length();
                assert!(distance.is_finite() && distance < system.station_reach(id) + 1e-6);
            }
        }
    }
}
