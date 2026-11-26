//! Automatic fire group assignment for the refit screen.
//!
//! Weapons are split into three functions that never share a group: special
//! weapons (limited ammo, rockets, expensive shots), sustained fire (held
//! down) and point defence. Inside a function, weapons are merged
//! agglomeratively while they are close enough: same weapon, overlapping
//! firing cones, similar facing and similar range.
//!
//! Group order follows how the player handles them in combat: special groups
//! come first, since they are fired by hand and must be quick to select, the
//! strongest at the top; then the sustained groups, which fire on their own;
//! point defence is last.

use alpha_content::ContentDb;
use alpha_content::defs::{ModuleKind, ProjectileKind, WeaponDef};
use alpha_content::id::WeaponId;

use super::refit::{RefitShip, loadout_module};

const MAX_GROUPS: usize = 5;
/// Clusters closer than this are merged. Roughly: same weapon, cones that
/// touch or nearly do, and ranges within a factor of two.
const MERGE_BELOW: f32 = 0.7;
/// A single shot costing at least this much energy counts as special.
const COSTLY_SHOT: f32 = 5.0;
/// Rockets can be shot down by point defence, so their damage is worth less
/// than that of a slug that always lands.
const INTERCEPTABLE_DISCOUNT: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Function {
    Special,
    Sustained,
    PointDefence,
}

#[derive(Debug, Clone)]
struct Feature {
    mount: String,
    weapon: WeaponId,
    projectile: ProjectileKind,
    function: Function,
    /// Direction of the firing cone relative to the hull, radians.
    facing: f32,
    /// Half-angle of the cone, radians.
    arc: f32,
    range: f32,
    /// Importance within its function: damage over all ammo for special
    /// weapons, sustained damage per second for the rest.
    weight: f32,
}

/// The result of grouping a ship's weapons.
#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    /// Group (1..=5) for each weapon mount.
    pub groups: Vec<(String, u8)>,
    pub point_defence_groups: Vec<u8>,
    pub special_groups: Vec<u8>,
    pub sustained_groups: Vec<u8>,
}

/// Group the weapons fitted on `ship`. Empty when there are none.
#[must_use]
pub fn plan(db: &ContentDb, ship: &RefitShip) -> Plan {
    let Some(hull) = db.ship(&ship.spawn.ship) else {
        return Plan::default();
    };
    let features: Vec<Feature> = hull
        .mounts
        .iter()
        .filter_map(|mount| {
            let module = loadout_module(&ship.spawn, &mount.id).and_then(|id| db.module(id))?;
            let ModuleKind::Weapon { weapon } = &module.effect else {
                return None;
            };
            let def = &db.weapon(weapon)?.def;
            Some(Feature {
                mount: mount.id.clone(),
                weapon: def.id.clone(),
                projectile: def
                    .projectile
                    .as_ref()
                    .map_or(ProjectileKind::Ballistic, |projectile| projectile.kind),
                function: function_of(def),
                facing: mount.angle,
                arc: mount.arc(),
                range: crate::ship::weapon_spec(def).projectile.nominal_range(),
                weight: weight_of(def),
            })
        })
        .collect();
    assign(&features)
}

fn function_of(def: &WeaponDef) -> Function {
    let projectile = def.projectile.as_ref();
    if projectile.is_some_and(|projectile| projectile.anti_projectile) {
        Function::PointDefence
    } else if def
        .ammo
        .as_ref()
        .is_some_and(|ammo| ammo.max_reloads.is_some())
        || projectile.is_some_and(|projectile| projectile.kind == ProjectileKind::Rocket)
        || def
            .energy
            .is_some_and(|energy| energy.per_shot >= COSTLY_SHOT)
    {
        Function::Special
    } else {
        Function::Sustained
    }
}

fn weight_of(def: &WeaponDef) -> f32 {
    if function_of(def) != Function::Special {
        return crate::ship::weapon_spec(def).sustained_dps();
    }
    // shortcut: unlimited reloads count as 10 magazines, tune if such weapons appear.
    #[allow(clippy::cast_precision_loss)]
    let rounds = def.ammo.as_ref().map_or(1, |ammo| {
        ammo.capacity * ammo.max_reloads.map_or(10, |reloads| reloads + 1)
    }) as f32;
    let interceptable = def
        .projectile
        .as_ref()
        .is_some_and(|projectile| projectile.kind == ProjectileKind::Rocket);
    def.damage
        * rounds
        * if interceptable {
            INTERCEPTABLE_DISCOUNT
        } else {
            1.0
        }
}

fn assign(features: &[Feature]) -> Plan {
    let mut plan = Plan::default();
    let has_point_defence = features
        .iter()
        .any(|feature| feature.function == Function::PointDefence);
    let limit = MAX_GROUPS - usize::from(has_point_defence);

    let mut clusters = clusters(features, limit);
    // Special, sustained, point defence; the heaviest cluster first in each.
    let weight = |cluster: &Vec<usize>| {
        cluster
            .iter()
            .map(|&index| features[index].weight)
            .sum::<f32>()
    };
    clusters.sort_by(|a: &Vec<usize>, b| {
        (features[a[0]].function as u8)
            .cmp(&(features[b[0]].function as u8))
            .then_with(|| weight(b).total_cmp(&weight(a)))
    });

    // Point defence sorts last, so it lands on the lowest unused group.
    for (group, cluster) in (1..).zip(&clusters) {
        match features[cluster[0]].function {
            Function::Special => plan.special_groups.push(group),
            Function::PointDefence => plan.point_defence_groups.push(group),
            Function::Sustained => plan.sustained_groups.push(group),
        }
        plan.groups.extend(
            cluster
                .iter()
                .map(|&index| (features[index].mount.clone(), group)),
        );
    }
    plan
}

/// Average-linkage agglomerative clustering within each function. Point
/// defence always ends up as a single cluster; the others keep merging until
/// everything left is far apart and the total fits in `limit`.
fn clusters(features: &[Feature], limit: usize) -> Vec<Vec<usize>> {
    let mut clusters: Vec<Vec<usize>> = (0..features.len()).map(|index| vec![index]).collect();
    loop {
        let non_point_defence = clusters
            .iter()
            .filter(|cluster| features[cluster[0]].function != Function::PointDefence)
            .count();
        let mut best: Option<(f32, usize, usize)> = None;
        for first in 0..clusters.len() {
            for second in first + 1..clusters.len() {
                let function = features[clusters[first][0]].function;
                if function != features[clusters[second][0]].function {
                    continue;
                }
                let distance = linkage(features, &clusters[first], &clusters[second]);
                let must_merge = function == Function::PointDefence || non_point_defence > limit;
                if (must_merge || distance < MERGE_BELOW)
                    && best.is_none_or(|(closest, ..)| distance < closest)
                {
                    best = Some((distance, first, second));
                }
            }
        }
        let Some((_, first, second)) = best else {
            return clusters;
        };
        let merged = clusters.remove(second);
        clusters[first].extend(merged);
    }
}

fn linkage(features: &[Feature], first: &[usize], second: &[usize]) -> f32 {
    let total: f32 = first
        .iter()
        .flat_map(|&a| second.iter().map(move |&b| (a, b)))
        .map(|(a, b)| distance(&features[a], &features[b]))
        .sum();
    #[allow(clippy::cast_precision_loss)]
    let pairs = (first.len() * second.len()) as f32;
    total / pairs
}

fn distance(a: &Feature, b: &Feature) -> f32 {
    use std::f32::consts::{FRAC_PI_2, PI};
    let weapon = if a.weapon == b.weapon {
        0.0
    } else if a.projectile == b.projectile {
        0.3
    } else {
        0.6
    };
    let apart = (a.facing - b.facing).rem_euclid(2.0 * PI);
    let apart = apart.min(2.0 * PI - apart);
    // Cones that overlap cost nothing; a gap between them does.
    let gap = (apart - a.arc - b.arc).max(0.0);
    let range = (a.range.max(1.0) / b.range.max(1.0)).ln().abs();
    weapon + gap / FRAC_PI_2 + 0.3 * apart / PI + range
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feature(mount: &str, weapon: &str, function: Function, facing: f32, arc: f32) -> Feature {
        Feature {
            mount: mount.to_owned(),
            weapon: weapon.parse().unwrap(),
            projectile: ProjectileKind::Ballistic,
            function,
            facing,
            arc,
            range: 400.0,
            weight: 1.0,
        }
    }

    fn group_of(plan: &Plan, mount: &str) -> u8 {
        plan.groups
            .iter()
            .find(|(name, _)| name == mount)
            .map(|(_, group)| *group)
            .unwrap()
    }

    #[test]
    fn identical_forward_guns_share_a_group_and_opposite_broadsides_do_not() {
        use std::f32::consts::FRAC_PI_2;
        let plan = assign(&[
            feature("a", "base.weapon.autocannon", Function::Sustained, 0.0, 0.1),
            feature("b", "base.weapon.autocannon", Function::Sustained, 0.0, 0.1),
            feature(
                "c",
                "base.weapon.autocannon",
                Function::Sustained,
                FRAC_PI_2,
                0.1,
            ),
            feature(
                "d",
                "base.weapon.autocannon",
                Function::Sustained,
                -FRAC_PI_2,
                0.1,
            ),
        ]);
        assert_eq!(group_of(&plan, "a"), group_of(&plan, "b"));
        assert_ne!(group_of(&plan, "c"), group_of(&plan, "d"));
        assert_ne!(group_of(&plan, "a"), group_of(&plan, "c"));
    }

    #[test]
    fn point_defence_takes_the_lowest_unused_group_and_functions_never_mix() {
        let plan = assign(&[
            feature(
                "gun",
                "base.weapon.autocannon",
                Function::Sustained,
                0.0,
                2.1,
            ),
            feature("pd1", "base.weapon.pd", Function::PointDefence, 0.0, 2.1),
            feature("pd2", "base.weapon.pd", Function::PointDefence, 3.0, 2.1),
            feature("tube", "base.weapon.torpedo", Function::Special, 0.0, 0.1),
        ]);
        assert_eq!(group_of(&plan, "tube"), 1);
        assert_eq!(group_of(&plan, "gun"), 2);
        assert_eq!(group_of(&plan, "pd1"), 3);
        assert_eq!(group_of(&plan, "pd2"), 3);
        assert_eq!(plan.special_groups, [1]);
        assert_eq!(plan.sustained_groups, [2]);
        assert_eq!(plan.point_defence_groups, [3]);
    }

    #[test]
    fn heavier_special_groups_come_first() {
        let mut spinal = feature("spinal", "base.weapon.spinal", Function::Special, 0.0, 0.1);
        spinal.weight = 855.0;
        let tubes = ["tube_a", "tube_b"].map(|mount| {
            let mut tube = feature(mount, "base.weapon.torpedo", Function::Special, 0.3, 0.1);
            tube.weight = 360.0;
            tube.projectile = ProjectileKind::Rocket;
            tube.range = 900.0;
            tube
        });
        let mut features = vec![tubes[0].clone(), tubes[1].clone(), spinal];
        features.push(feature(
            "gun",
            "base.weapon.autocannon",
            Function::Sustained,
            0.0,
            0.1,
        ));
        let plan = assign(&features);
        assert_eq!(group_of(&plan, "spinal"), 1);
        assert_eq!(group_of(&plan, "tube_a"), 2);
        assert_eq!(group_of(&plan, "tube_b"), 2);
        assert_eq!(group_of(&plan, "gun"), 3);
    }

    #[test]
    fn never_more_than_five_groups_even_for_scattered_weapons() {
        let features: Vec<Feature> = (0..12)
            .map(|index| {
                #[allow(clippy::cast_precision_loss)]
                let angle = index as f32 * 0.5;
                feature(
                    &format!("m{index}"),
                    &format!("base.weapon.w{}", index % 4),
                    Function::Sustained,
                    angle,
                    0.1,
                )
            })
            .collect();
        let plan = assign(&features);
        assert_eq!(plan.groups.len(), 12);
        assert!(plan.groups.iter().all(|(_, group)| (1..=5).contains(group)));
    }
}
