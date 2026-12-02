//! Turning a resolved content build into simulation values.
//!
//! [`build_systems`] maps every fitted engine to a `Thruster` and every fitted
//! module to a [`ModuleRuntime`]; [`weapon_spec`] converts a weapon definition
//! and [`ai_params_for_build`] derives the AI's engagement range from it.

use alpha_content::ShipBuild;
use alpha_content::defs::{AutofirePriority, DamageType as ContentDamageType, ModuleKind};
use alpha_sim::ai::AiParams;
use alpha_sim::combat::{
    AmmoSpec, FiringSpec, FuelSpec, GuidanceSpec, ProjectileKind, ProjectileSpec, WeaponSpec,
    WeaponState,
};
use alpha_sim::damage::DamageType;
use alpha_sim::flight::{FlightParams, Thruster};
use bevy::prelude::*;

use super::{ModuleRuntime, ShipSystems, WeaponRuntime};

pub fn weapon_spec(def: &alpha_content::defs::WeaponDef) -> WeaponSpec {
    let projectile = def.projectile.as_ref().map_or_else(
        || ProjectileSpec {
            kind: ProjectileKind::Ballistic,
            speed: def.projectile_speed,
            mass: 0.02,
            radius: def.projectile_radius,
            lifetime: def.projectile_lifetime,
            mining_efficiency: def.mining_efficiency,
            ..Default::default()
        },
        |projectile| ProjectileSpec {
            kind: projectile_kind(projectile.kind),
            speed: projectile.speed.unwrap_or(def.projectile_speed),
            mass: projectile.mass,
            radius: projectile.radius.unwrap_or(def.projectile_radius),
            lifetime: projectile.lifetime.unwrap_or(def.projectile_lifetime),
            drag: projectile.drag,
            thrust: projectile.thrust.map(|fuel| FuelSpec {
                accel: fuel.accel,
                fuel_time: fuel.fuel_time,
            }),
            damage_distance: projectile.damage_distance,
            falloff_fraction: projectile.falloff_fraction,
            blast_radius: projectile.blast_radius,
            health: projectile.health,
            anti_projectile: projectile.anti_projectile,
            penetration: projectile.penetration,
            blast_penetration: projectile.blast_penetration,
            guidance: projectile.guidance.as_ref().map(|guidance| GuidanceSpec {
                blind_fire: guidance
                    .blind_fire
                    .map_or(0.0, |blind_fire| blind_fire.time.max(0.0)),
                turn_rate: guidance.aiming.turn_rate.max(0.0),
                seek_range: guidance.aiming.seek_range.max(0.0),
                seek_cone: guidance.aiming.seek_cone.max(0.0),
            }),
            mining_efficiency: def.mining_efficiency,
        },
    );
    let firing = def.firing.as_ref().map_or(
        FiringSpec {
            burst: 1,
            interval: 0.0,
            cooldown: def.cooldown,
        },
        |firing| FiringSpec {
            burst: firing.burst.max(1),
            interval: firing.interval.max(0.0),
            cooldown: firing.cooldown.unwrap_or(def.cooldown),
        },
    );
    let ammo = def.ammo.as_ref().map(|ammo| AmmoSpec {
        capacity: ammo.capacity.max(1),
        reload_time: ammo.reload_time.max(0.0),
        reload_amount: ammo
            .reload_amount
            .unwrap_or(ammo.capacity)
            .min(ammo.capacity),
        max_reloads: ammo.max_reloads,
    });
    WeaponSpec {
        damage: def.damage,
        damage_type: damage_type(def.damage_type),
        firing,
        ammo,
        spread: def.spread,
        projectile,
        beam_dps: def.beam_dps,
        energy_per_shot: def.energy.map_or(0.0, |energy| energy.per_shot),
        energy_per_second: def.energy.map_or(0.0, |energy| energy.per_second),
        turn_rate: def.turn_rate,
    }
}

fn projectile_kind(kind: alpha_content::defs::ProjectileKind) -> ProjectileKind {
    match kind {
        alpha_content::defs::ProjectileKind::Ballistic => ProjectileKind::Ballistic,
        alpha_content::defs::ProjectileKind::Hitscan => ProjectileKind::Hitscan,
        alpha_content::defs::ProjectileKind::Rocket => ProjectileKind::Rocket,
        alpha_content::defs::ProjectileKind::Beam => ProjectileKind::Beam,
    }
}

fn damage_type(damage_type: ContentDamageType) -> DamageType {
    match damage_type {
        ContentDamageType::Kinetic => DamageType::Kinetic,
        ContentDamageType::Thermal => DamageType::Thermal,
        ContentDamageType::Explosive => DamageType::Explosive,
        ContentDamageType::Ion => DamageType::Ion,
    }
}

/// The flight model of a build's thrusters alone, for the refit stats: which
/// thrust each pilot channel gets from the fitted thrusters and their slots.
#[must_use]
pub fn thruster_preview(build: &ShipBuild) -> FlightParams {
    let thrusters = build
        .fitted
        .iter()
        .filter_map(|fitted| match &fitted.module.effect {
            ModuleKind::Thruster {
                thrust,
                energy_per_thrust,
            } => Some(Thruster {
                energy_per_thrust: *energy_per_thrust,
                ..Thruster::new(
                    fitted.mount.offset,
                    Vec2::from_angle(fitted.mount.angle),
                    *thrust,
                )
            }),
            _ => None,
        })
        .collect();
    let mut params = FlightParams {
        thrusters,
        ..FlightParams::default()
    };
    params.allocate();
    params
}

/// Autofire and priority a fire group falls back to when content does not set
/// them. A group is point defence when more than half its weapons are.
#[must_use]
pub(crate) fn group_defaults(build: &ShipBuild, group: u8) -> (bool, AutofirePriority) {
    let mut weapons = 0_usize;
    let mut point_defence = 0_usize;
    for fitted in &build.fitted {
        if fitted.group != group {
            continue;
        }
        if let Some(weapon) = &fitted.weapon {
            weapons += 1;
            if weapon
                .projectile
                .as_ref()
                .is_some_and(|projectile| projectile.anti_projectile)
            {
                point_defence += 1;
            }
        }
    }
    let point_defence = point_defence * 2 > weapons;
    (
        point_defence,
        if point_defence {
            AutofirePriority::PointDefence
        } else {
            AutofirePriority::Target
        },
    )
}

/// Resolve fitted content into simulation thrusters and damageable modules.
#[allow(clippy::too_many_lines)]
pub(super) fn build_systems(build: &ShipBuild, player: bool) -> (FlightParams, ShipSystems) {
    let mut thrusters = Vec::new();
    let mut modules = Vec::with_capacity(build.fitted.len());
    let mut autofire_groups = 0_u8;
    let mut group_priorities = [AutofirePriority::Target; 5];
    for group in 1..=5 {
        group_priorities[usize::from(group - 1)] = group_defaults(build, group).1;
    }
    for setting in &build.group_settings {
        if let Some(slot) = group_priorities.get_mut(usize::from(setting.group.saturating_sub(1))) {
            *slot = setting.priority;
        }
    }

    for fitted in &build.fitted {
        let mount = fitted.mount.clone();
        let module = fitted.module.clone();
        let mut thruster = None;
        let mut weapon = None;

        match &module.effect {
            ModuleKind::Thruster {
                thrust,
                energy_per_thrust,
            } => {
                let index = thrusters.len();
                thrusters.push(Thruster {
                    energy_per_thrust: *energy_per_thrust,
                    ..Thruster::new(mount.offset, Vec2::from_angle(mount.angle), *thrust)
                });
                thruster = Some(index);
            }
            ModuleKind::Weapon { .. } => {
                if let Some(def) = &fitted.weapon {
                    let spec = weapon_spec(def);
                    let bit = 1_u8 << (fitted.group.saturating_sub(1).min(7));
                    let group_autofire = build
                        .group_settings
                        .iter()
                        .find(|setting| setting.group == fitted.group)
                        .and_then(|setting| setting.autofire)
                        .or(fitted.autofire)
                        .unwrap_or(!player || group_defaults(build, fitted.group).0);
                    if group_autofire {
                        autofire_groups |= bit;
                    }
                    weapon = Some(WeaponRuntime {
                        state: WeaponState::from_spec(&spec),
                        spec,
                        current_angle: mount.angle,
                        beam_timer: 0.0,
                        beam_active: false,
                        group: fitted.group,
                    });
                }
            }
            ModuleKind::Armor { .. }
            | ModuleKind::Shield { .. }
            | ModuleKind::Reactor { .. }
            | ModuleKind::Battery { .. }
            | ModuleKind::Utility { .. } => {}
        }

        modules.push(ModuleRuntime {
            max_health: module.health.max(1.0),
            health: module.health.max(1.0),
            operational: true,
            disrupted: 0.0,
            grid_dependence: module.grid_dependence(fitted.weapon.as_ref()),
            thruster,
            weapon,
            mount,
            module,
        });
    }

    let mut params = FlightParams {
        mass: build.mass,
        inertia: build.inertia,
        linear_drag: build.handling.linear_drag,
        angular_drag: build.handling.angular_drag,
        boost_multiplier: build.handling.boost_multiplier,
        bonus: alpha_sim::flight::FlightBonus::default(),
        thrusters,
    };
    params.allocate();

    (
        params,
        ShipSystems {
            modules,
            selected_groups: u8::from(player),
            autofire_groups,
            group_priorities,
            repair_target: None,
        },
    )
}

pub(super) fn ai_params_for_build(build: &ShipBuild) -> AiParams {
    let mut weighted_range = 0.0_f32;
    let mut total_weight = 0.0_f32;
    let mut projectile_speed = None;
    for fitted in &build.fitted {
        let Some(weapon) = &fitted.weapon else {
            continue;
        };
        let spec = weapon_spec(weapon);
        let weight = spec.sustained_dps().max(0.1);
        weighted_range += spec.projectile.nominal_range() * weight;
        total_weight += weight;
        if projectile_speed.is_none() && !spec.projectile.anti_projectile {
            projectile_speed = Some(spec.projectile.speed);
        }
    }
    let defaults = AiParams::default();
    if total_weight <= f32::EPSILON {
        return defaults;
    }
    let engage_range = weighted_range / total_weight;
    let standoff_limit = engage_range * 0.8;
    AiParams {
        engage_range,
        standoff: (engage_range * 0.45).clamp(80.0_f32.min(standoff_limit), standoff_limit),
        projectile_speed: projectile_speed.unwrap_or(defaults.projectile_speed),
        ..defaults
    }
}
