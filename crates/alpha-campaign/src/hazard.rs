//! Hazard zones at work: auto-flight bends round the zones routing avoids, and
//! a fleet inside a zone pays for it (damage as a share of each ship's
//! structure, or a slower cruise), less what its modules protect.

use crate::campaign::Campaign;
use crate::system::System;
use alpha_content::prelude::{HazardEffect, HazardId, ModuleKind, ShipCondition, UtilityEffect};
use glam::DVec2;

/// A detour clears a zone's edge by this factor of its radius.
const DETOUR_MARGIN: f64 = 1.05;
/// A hazard wears ships down but never wrecks one: structure stops here.
const MIN_STRUCTURE: f32 = 0.05;

/// What one ship's modules protect against: `None` covers every hazard, and
/// the share cut is `0..=1`.
pub(crate) type Protection = Vec<(Option<HazardId>, f32)>;

impl System {
    /// Where to aim to get from `from` to `to` without crossing a zone that
    /// routing avoids: `to` itself when the way is clear, else a point along
    /// the tangent to the first zone in the way, on the side that bends the
    /// path least. Asked again every step, the fleet follows the zone's edge
    /// until the line to `to` clears it. A fleet already inside a zone, or
    /// bound for a point inside one, flies straight.
    // shortcut: detours one zone at a time with no path search; upgrade if
    // avoided zones start to overlap.
    #[must_use]
    pub fn detour(&self, day: f64, from: DVec2, to: DVec2) -> DVec2 {
        let leg = to - from;
        let length_squared = leg.length_squared();
        if length_squared < 1e-9 {
            return to;
        }
        let mut first: Option<(f64, DVec2, f64)> = None;
        for zone in self.zones.iter().filter(|zone| zone.avoid) {
            let centre = self.zone_position(zone, day);
            let radius = zone.radius * DETOUR_MARGIN;
            if from.distance(centre) <= radius || to.distance(centre) <= radius {
                continue;
            }
            let along = (centre - from).dot(leg) / length_squared;
            if along <= 0.0 || along >= 1.0 {
                continue;
            }
            let closest = from + leg * along;
            if closest.distance(centre) < radius && first.is_none_or(|(best, ..)| along < best) {
                first = Some((along, centre, radius));
            }
        }
        let Some((_, centre, radius)) = first else {
            return to;
        };
        let distance = from.distance(centre);
        let bend = (radius / distance).asin();
        // The zone is left of the path: pass it on the right, and the other way.
        let bend = if leg.perp_dot(centre - from) > 0.0 {
            -bend
        } else {
            bend
        };
        from + DVec2::from_angle(bend).rotate((centre - from) / distance) * distance
    }
}

/// The share of `hazard`'s effect these protections let through, `0..=1`.
fn exposure(protection: &Protection, hazard: &HazardId) -> f64 {
    protection
        .iter()
        .filter(|(covers, _)| covers.as_ref().is_none_or(|covered| covered == hazard))
        .map(|(_, reduction)| 1.0 - f64::from(*reduction))
        .product()
}

/// What the modules fitted to a ship protect against.
pub(crate) fn protection_of(
    db: &alpha_content::prelude::ContentDb,
    ship: &alpha_content::prelude::ShipSpawn,
) -> Protection {
    ship.loadout
        .iter()
        .filter_map(|fitting| db.module(&fitting.module))
        .filter_map(|module| match &module.effect {
            ModuleKind::Utility {
                effect: UtilityEffect::HazardProtection { hazard, reduction },
            } => Some((hazard.clone(), *reduction)),
            _ => None,
        })
        .collect()
}

impl Campaign {
    /// How fast the fleet cruises in the zones it is in, as a share of normal.
    /// The fleet moves as one, so its least protected ship decides.
    pub(crate) fn hazard_slowdown(&self) -> f64 {
        let mut speed = 1.0;
        for zone in self.zones_here() {
            if let HazardEffect::Slow { factor } = zone.effect {
                let worst = (0..self.ships.len())
                    .map(|index| {
                        self.protection
                            .get(index)
                            .map_or(1.0, |p| exposure(p, &zone.hazard))
                    })
                    .fold(0.0, f64::max);
                speed *= 1.0 - (1.0 - f64::from(factor)) * worst;
            }
        }
        speed
    }

    /// Wear the fleet's ships for `dt` days in the zones it is in.
    pub(crate) fn apply_hazards(&mut self, dt: f64) {
        let wear: Vec<(HazardId, f64)> = self
            .zones_here()
            .filter_map(|zone| match zone.effect {
                HazardEffect::Damage {
                    structure_fraction_per_day,
                } => Some((
                    zone.hazard.clone(),
                    f64::from(structure_fraction_per_day) * dt,
                )),
                HazardEffect::Slow { .. } => None,
            })
            .collect();
        for (index, ship) in self.ships.iter_mut().enumerate() {
            let protection = self.protection.get(index);
            let share: f64 = wear
                .iter()
                .map(|(hazard, share)| share * protection.map_or(1.0, |p| exposure(p, hazard)))
                .sum();
            if share <= 0.0 {
                continue;
            }
            #[allow(clippy::cast_possible_truncation)] // a share of structure
            let share = share as f32;
            let condition = ship.condition.get_or_insert_with(|| ShipCondition {
                structure: 1.0,
                armor: Vec::new(),
                modules: Vec::new(),
            });
            condition.structure =
                (condition.structure - share).max(MIN_STRUCTURE.min(condition.structure));
        }
    }

    /// The zones the fleet is inside.
    fn zones_here(&self) -> impl Iterator<Item = &crate::system::Zone> {
        let system = &self.here.system;
        system.zones.iter().filter(|zone| {
            system
                .zone_position(zone, self.day)
                .distance(self.fleet.position)
                <= zone.radius
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::generate;
    use crate::system::{Zone, ZoneAnchor};
    use alpha_content::prelude::{ContentDb, MountFitting};

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    fn zone(effect: HazardEffect, avoid: bool, radius: f64) -> Zone {
        Zone {
            hazard: "base.hazard.corona".parse().unwrap(),
            effect,
            avoid,
            name: "Zone".to_owned(),
            anchor: ZoneAnchor::Well,
            radius,
        }
    }

    fn damage(per_day: f32) -> HazardEffect {
        HazardEffect::Damage {
            structure_fraction_per_day: per_day,
        }
    }

    /// A campaign whose only zone is `zone`, with the fleet at `at`.
    fn campaign_with(db: &ContentDb, zone: Zone, at: DVec2) -> Campaign {
        let mut campaign = Campaign::new(db, generate(db, 3).unwrap(), None).unwrap();
        campaign.here.system.zones = vec![zone];
        campaign.fleet.position = at;
        campaign
    }

    fn structure(campaign: &Campaign) -> f32 {
        campaign.ships[0]
            .condition
            .as_ref()
            .map_or(1.0, |condition| condition.structure)
    }

    #[test]
    fn a_detour_bends_round_a_zone_and_still_arrives() {
        let db = db();
        let mut system = generate(&db, 3).unwrap();
        system.zones = vec![zone(damage(0.1), true, 100.0)];
        let (start, goal) = (DVec2::new(-1000.0, 20.0), DVec2::new(1000.0, 0.0));
        assert_ne!(
            system.detour(0.0, start, goal),
            goal,
            "the star is in the way"
        );

        let (mut at, mut closest) = (start, f64::MAX);
        for _ in 0..1000 {
            if at.distance(goal) < 20.0 {
                break;
            }
            let aim = system.detour(0.0, at, goal);
            at += (aim - at).normalize() * 10.0;
            closest = closest.min(at.length());
        }
        assert!(at.distance(goal) < 20.0, "arrived at {at}");
        assert!(closest >= 100.0, "stayed out of the zone: {closest}");

        // A zone that is not avoided, one off to the side, and an endpoint
        // inside the zone all fly straight.
        let straight = |system: &System, from, to| system.detour(0.0, from, to) == to;
        system.zones = vec![zone(damage(0.1), false, 100.0)];
        assert!(straight(&system, start, goal));
        system.zones = vec![zone(damage(0.1), true, 100.0)];
        assert!(straight(&system, start, DVec2::new(1000.0, 400.0)));
        assert!(straight(&system, start, DVec2::new(10.0, 0.0)));
        assert!(straight(&system, DVec2::new(10.0, 0.0), goal));
    }

    #[test]
    fn auto_flight_goes_round_the_star() {
        let db = db();
        let mut campaign =
            campaign_with(&db, zone(damage(0.5), true, 100.0), DVec2::new(-600.0, 5.0));
        campaign.fleet.position = DVec2::new(-600.0, 5.0);
        campaign.select(crate::campaign::Target::Point(DVec2::new(600.0, 0.0)));
        campaign.speed = crate::campaign::TimeSpeed::X1;
        let mut closest = f64::MAX;
        for _ in 0..20_000 {
            campaign.step(DVec2::ZERO);
            closest = closest.min(campaign.fleet.position.length());
            if !campaign.fleet.auto_flight {
                break;
            }
        }
        assert!(campaign.fleet.position.distance(DVec2::new(600.0, 0.0)) < 30.0);
        assert!(closest >= 100.0, "went through the zone: {closest}");
        assert_eq!(structure(&campaign), 1.0, "and took no damage");
    }

    #[test]
    fn a_fleet_in_a_zone_loses_structure_by_share_and_protection_cuts_it() {
        let db = db();
        let mut campaign = campaign_with(&db, zone(damage(0.5), true, 100.0), DVec2::ZERO);
        let dt = 0.1;
        campaign.apply_hazards(dt);
        assert!(
            (structure(&campaign) - 0.95).abs() < 1e-6,
            "{}",
            structure(&campaign)
        );

        // 70% protection from this hazard, and a general 50% on top.
        campaign.ships[0].condition = None;
        campaign.protection = vec![vec![
            (Some("base.hazard.corona".parse().unwrap()), 0.7),
            (None, 0.5),
            (Some("base.hazard.other".parse().unwrap()), 0.9),
        ]];
        campaign.apply_hazards(dt);
        let lost = 1.0 - structure(&campaign);
        assert!((lost - 0.05 * 0.3 * 0.5).abs() < 1e-6, "{lost}");

        // Outside the zone nothing happens; a total protection is immune.
        campaign.ships[0].condition = None;
        campaign.fleet.position = DVec2::new(500.0, 0.0);
        campaign.apply_hazards(dt);
        assert_eq!(campaign.ships[0].condition, None);
        campaign.fleet.position = DVec2::ZERO;
        campaign.protection = vec![vec![(None, 1.0)]];
        campaign.apply_hazards(dt);
        assert_eq!(campaign.ships[0].condition, None);
    }

    #[test]
    fn steering_through_the_star_costs_structure() {
        let db = db();
        let mut campaign =
            campaign_with(&db, zone(damage(0.5), true, 100.0), DVec2::new(-150.0, 0.0));
        campaign.speed = crate::campaign::TimeSpeed::X1;
        for _ in 0..600 {
            campaign.step(DVec2::X);
        }
        assert!(campaign.fleet.position.x > 100.0, "flew through");
        assert!(structure(&campaign) < 1.0);
    }

    #[test]
    fn a_hazard_wears_a_ship_down_but_never_destroys_it() {
        let db = db();
        let mut campaign = campaign_with(&db, zone(damage(0.5), true, 100.0), DVec2::ZERO);
        for _ in 0..100 {
            campaign.apply_hazards(1.0);
        }
        assert_eq!(structure(&campaign), MIN_STRUCTURE);
    }

    #[test]
    fn a_slow_zone_slows_the_fleet_by_its_least_protected_ship() {
        let db = db();
        let slow = HazardEffect::Slow { factor: 0.5 };
        let mut campaign = campaign_with(&db, zone(slow, false, 100.0), DVec2::ZERO);
        assert!((campaign.hazard_slowdown() - 0.5).abs() < 1e-9);
        campaign.protection = vec![vec![(None, 0.5)]];
        assert!((campaign.hazard_slowdown() - 0.75).abs() < 1e-9);
        campaign.fleet.position = DVec2::new(500.0, 0.0);
        assert_eq!(campaign.hazard_slowdown(), 1.0);
    }

    #[test]
    fn fitted_protection_modules_are_read_from_the_loadout() {
        let db = db();
        let campaign = Campaign::new(&db, generate(&db, 3).unwrap(), None).unwrap();
        assert_eq!(campaign.protection, vec![Vec::new()], "no shield fitted");
        let mut ship = campaign.ships[0].clone();
        ship.loadout.push(MountFitting {
            mount: "extra".into(),
            module: "base.module.heat_shield".parse().unwrap(),
            ..ship.loadout[0].clone()
        });
        assert_eq!(
            protection_of(&db, &ship),
            vec![(Some("base.hazard.corona".parse().unwrap()), 0.7)]
        );
    }
}
