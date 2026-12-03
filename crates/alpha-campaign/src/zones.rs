//! Scattering hazard zones through a generated system (the rules are
//! `SystemGenDef.hazards`). A zone that routing avoids must leave every
//! station reachable and the zones apart, so it is only placed where it can
//! never touch a station's orbit or another avoided zone. Bodies move, so the
//! test is on the band of distances from the well each thing can ever occupy,
//! which is conservative: a zone is skipped rather than risked.

use crate::generate::{angle, index_u16, range};
use crate::system::{BodyId, BodyKind, System, Zone, ZoneAnchor};
use alpha_content::prelude::{ContentDb, HazardSpawnDef, SystemGenDef, ZoneSite};
use alpha_sim::rng::Rng;
use glam::DVec2;

/// Tries at finding room for a zone in open space.
const FREE_TRIES: usize = 8;
/// A zone's band is widened by this factor, the margin a detour keeps.
const BAND_MARGIN: f64 = 1.1;

/// A band of distances from the well.
type Band = (f64, f64);

fn overlap(a: Band, b: Band) -> bool {
    a.0 <= b.1 && b.0 <= a.1
}

/// The distances from the well a body can ever be at, parents' orbits included.
fn body_band(system: &System, id: BodyId) -> Band {
    let body = system.body(id);
    match (body.kind, body.parent) {
        (BodyKind::Belt { inner, outer }, _) => (inner, outer),
        (_, None) => (body.orbit.periapsis(), body.orbit.apoapsis()),
        (_, Some(parent)) => {
            let (low, high) = body_band(system, parent);
            let reach = body.orbit.apoapsis();
            (low - reach, high + reach)
        }
    }
}

fn zone_band(system: &System, zone: &Zone) -> Band {
    let radius = zone.radius * BAND_MARGIN;
    let (low, high) = match zone.anchor {
        ZoneAnchor::Well => (0.0, 0.0),
        ZoneAnchor::Body(body) => body_band(system, body),
        ZoneAnchor::Fixed(point) => (point.length(), point.length()),
    };
    ((low - radius).max(0.0), high + radius)
}

/// Whether an avoided `zone` would meet a station or another avoided zone.
fn blocked(system: &System, zone: &Zone) -> bool {
    let band = zone_band(system, zone);
    system.stations.iter().any(|station| {
        let (low, high) = body_band(system, station.host);
        let reach = station.orbit.apoapsis();
        overlap(band, (low - reach, high + reach))
    }) || system
        .zones
        .iter()
        .any(|other| other.avoid && overlap(band, zone_band(system, other)))
}

/// Add the zones the rules call for. `reach` is the farthest distance from the
/// well anything in the system gets to.
pub(crate) fn scatter(
    rng: &mut Rng,
    db: &ContentDb,
    params: &SystemGenDef,
    system: &mut System,
    reach: f64,
) {
    for rule in &params.hazards {
        let Some(hazard) = db.hazard(&rule.hazard) else {
            continue;
        };
        let mut add = |system: &mut System, anchor, radius: f64| -> bool {
            let zone = Zone {
                hazard: rule.hazard.clone(),
                effect: hazard.effect,
                avoid: hazard.avoid,
                name: hazard.name.clone(),
                anchor,
                radius,
            };
            if zone.avoid && blocked(system, &zone) {
                return false;
            }
            system.zones.push(zone);
            true
        };
        match rule.site {
            ZoneSite::Giants | ZoneSite::Belts => {
                let hosts: Vec<BodyId> = (0..system.bodies.len())
                    .map(|index| BodyId(index_u16(index)))
                    .filter(|id| {
                        matches!(
                            (rule.site, system.body(*id).kind),
                            (ZoneSite::Giants, BodyKind::Giant)
                                | (ZoneSite::Belts, BodyKind::Belt { .. })
                        )
                    })
                    .collect();
                for id in hosts {
                    if rng.chance(rule.chance) {
                        add(system, ZoneAnchor::Body(id), range(rng, rule.radius));
                    }
                }
            }
            ZoneSite::Free => free(rng, rule, system, reach, &mut add),
        }
    }
}

fn free(
    rng: &mut Rng,
    rule: &HazardSpawnDef,
    system: &mut System,
    reach: f64,
    add: &mut impl FnMut(&mut System, ZoneAnchor, f64) -> bool,
) {
    if !rng.chance(rule.chance) {
        return;
    }
    for _ in 0..FREE_TRIES {
        let radius = range(rng, rule.radius);
        let distance = reach * f64::from(rng.range(0.15, 0.95));
        let point = DVec2::from_angle(angle(rng)) * distance;
        if add(system, ZoneAnchor::Fixed(point), radius) {
            return;
        }
    }
}
