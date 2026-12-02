//! Fire control: choosing what each ship shoots at, and firing the weapons.
//!
//! [`fire_control`] fills a [`FireRequest`] from manual aim, the selected
//! group, autofire and point defence; [`fire_weapons`] turns an accepted
//! request into a bullet or a [`Hitscan`], and [`resolve_hitscans`] traces the
//! instant shots and applies the damage they find.

use alpha_sim::combat::{Projectile, ProjectileKind, lead_point};
use alpha_sim::damage::DamageType;
use alpha_sim::math::{angle_difference, wrap_angle};
use bevy::prelude::*;

use super::mining::{Rock, RockImpact, earliest_rock_hit};
use super::{
    Bullet, Hitscan, ProjectileIds, ProjectileImpact, ShipQuery, SimRng, earliest_rocket_hit,
    earliest_ship_hit, hull_targets, line_is_clear,
};
use crate::content::CombatRules;
use crate::render::fx::FxEvent;
use crate::ship::{
    AutofireTarget, FireRequest, SelectedTarget, ShipBody, ShipEnergy, ShipSystems, Team,
};
use crate::state::AppState;

#[allow(clippy::too_many_lines)]
pub(super) fn fire_control(
    mut requests: Query<(
        Entity,
        &ShipBody,
        &ShipSystems,
        &SelectedTarget,
        &Team,
        &mut FireRequest,
    )>,
    ships: ShipQuery,
    rockets: Query<(Entity, &Bullet)>,
) {
    let rocket_contacts: Vec<(Entity, Vec2, Vec2, Team)> = rockets
        .iter()
        .filter_map(|(entity, bullet)| {
            let spec = bullet.projectile.projectile;
            (spec.kind == ProjectileKind::Rocket && bullet.projectile.health > 0.0).then_some((
                entity,
                bullet.projectile.pos,
                bullet.projectile.vel,
                bullet.team,
            ))
        })
        .collect();
    let contacts: Vec<(Entity, Vec2, Vec2, Team)> = ships
        .iter()
        .filter(|(_, _, _, health)| health.is_none_or(|health| !health.is_destroyed()))
        .map(|(entity, body, team, _)| (entity, body.state.pos, body.state.vel, *team))
        .collect();

    for (entity, body, systems, selected, team, mut request) in &mut requests {
        request.autofire_targets = [None; 5];
        if systems.autofire_groups == 0 {
            continue;
        }

        let nearest_hostile = || {
            contacts
                .iter()
                .filter(|(candidate, _, _, candidate_team)| {
                    *candidate != entity && *candidate_team != *team
                })
                .min_by(|(a, pos_a, _, _), (b, pos_b, _, _)| {
                    pos_a
                        .distance_squared(body.state.pos)
                        .total_cmp(&pos_b.distance_squared(body.state.pos))
                        .then_with(|| a.to_bits().cmp(&b.to_bits()))
                })
                .copied()
        };
        let nearest_rocket = || {
            rocket_contacts
                .iter()
                .filter(|(candidate, _, _, rocket_team)| {
                    *candidate != entity && *rocket_team != *team
                })
                .min_by(|(a, pos_a, _, _), (b, pos_b, _, _)| {
                    pos_a
                        .distance_squared(body.state.pos)
                        .total_cmp(&pos_b.distance_squared(body.state.pos))
                        .then_with(|| a.to_bits().cmp(&b.to_bits()))
                })
                .copied()
        };

        for index in 0..5 {
            let bit = 1_u8 << index;
            if systems.autofire_groups & bit == 0 {
                continue;
            }
            let priority = systems.group_priorities[index];
            let rocket_target = if matches!(
                priority,
                alpha_content::defs::AutofirePriority::PointDefence
                    | alpha_content::defs::AutofirePriority::PointDefenceThenTarget
            ) {
                nearest_rocket()
            } else {
                None
            };
            if let Some((target_entity, position, velocity, _)) = rocket_target {
                request.autofire_targets[index] = Some(AutofireTarget {
                    entity: target_entity,
                    position,
                    velocity,
                });
                continue;
            }
            if priority == alpha_content::defs::AutofirePriority::PointDefence {
                continue;
            }
            let target = match priority {
                alpha_content::defs::AutofirePriority::Target
                | alpha_content::defs::AutofirePriority::PointDefenceThenTarget => selected
                    .entity
                    .and_then(|selected_entity| {
                        contacts
                            .iter()
                            .find(|(candidate, _, _, candidate_team)| {
                                *candidate == selected_entity && *candidate_team != *team
                            })
                            .copied()
                    })
                    .or_else(nearest_hostile),
                alpha_content::defs::AutofirePriority::Nearest => nearest_hostile(),
                alpha_content::defs::AutofirePriority::PointDefence => None,
            };
            if let Some((target_entity, position, velocity, _)) = target
                && line_is_clear(entity, *team, body.state.pos, position, &ships)
            {
                request.autofire_targets[index] = Some(AutofireTarget {
                    entity: target_entity,
                    position,
                    velocity,
                });
            }
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::type_complexity
)]
pub(super) fn fire_weapons(
    mut commands: Commands,
    mut rng: ResMut<SimRng>,
    mut ids: ResMut<ProjectileIds>,
    rules: Option<Res<CombatRules>>,
    mut fx: MessageWriter<FxEvent>,
    mut ships: Query<
        (
            Entity,
            &mut ShipBody,
            &mut ShipSystems,
            &Team,
            &SelectedTarget,
            &mut FireRequest,
            Option<&mut ShipEnergy>,
        ),
        Without<crate::ship::Shrouded>,
    >,
) {
    let beam_interval = rules.as_ref().map_or(0.1, |rules| {
        rules.beam_pulse_interval.max(alpha_sim::FIXED_DT)
    });
    let rules = rules
        .as_ref()
        .map_or_else(CombatRules::default, |rules| **rules);
    for (owner, mut body, mut systems, team, selected, mut request, mut energy) in &mut ships {
        // Recoil of this tick's shots: hull-local mount and world impulse.
        let mut recoil: Vec<(Vec2, Vec2)> = Vec::new();
        let control = systems.fire_control();
        for module in &mut systems.modules {
            if !module.operational || module.disrupted > 0.0 {
                if let Some(weapon) = &mut module.weapon {
                    weapon.beam_active = false;
                }
                continue;
            }
            let Some(weapon) = module.weapon.as_mut() else {
                continue;
            };
            if weapon.spec.projectile.kind == ProjectileKind::Beam {
                weapon.beam_active = false;
            }
            if request.alpha_strike && weapon.spec.projectile.anti_projectile {
                continue;
            }
            let group_bit = 1_u8 << (weapon.group.saturating_sub(1).min(7));
            // The player's selected groups always track the cursor, firing or
            // not, and take priority over autofire. Other autofire groups
            // track their target whenever they have one, and fire once it is
            // in range.
            let tracking = request.manual && request.selected_groups & group_bit != 0;
            let manual = request.manual && (request.alpha_strike || (request.trigger && tracking));
            let autofire = !tracking && request.autofire_groups & group_bit != 0;
            if !manual && !autofire && !tracking {
                continue;
            }
            let group_index = usize::from(weapon.group.saturating_sub(1).min(4));
            let mount = module.mount.clone();
            let muzzle = body.state.pos + mount.offset.rotate(Vec2::from_angle(body.state.heading));
            let autofire_target = request.autofire_targets[group_index];
            let aim = if manual || tracking {
                request.aim
            } else {
                // Autofire only shoots at its own target, led for this weapon.
                let Some(target) = autofire_target else {
                    continue;
                };
                let speed = if weapon.spec.projectile.is_hitscan() {
                    f32::INFINITY
                } else {
                    weapon.spec.projectile.speed
                };
                Some(lead_point(
                    muzzle,
                    body.state.vel,
                    target.position,
                    target.velocity,
                    speed,
                ))
            };
            let fixed_angle = wrap_angle(body.state.heading + mount.angle);
            let in_range = aim.is_none_or(|point| {
                (point - muzzle).length() <= weapon.spec.projectile.nominal_range()
            });
            let desired_angle = aim.map_or(fixed_angle, |aim| (aim - muzzle).to_angle());
            // Every weapon slews inside its mount's arc. Hardpoints simply have
            // a small arc; turrets have a large one. The mount facing still
            // bounds the servo travel.
            let desired_local = wrap_angle(desired_angle - body.state.heading);
            let target_local = mount.clamp_aim(desired_local);
            let error = angle_difference(weapon.current_angle, target_local);
            let step =
                weapon.spec.turn_rate * control.tracking * mount.tracking() * alpha_sim::FIXED_DT;
            weapon.current_angle = wrap_angle(weapon.current_angle + error.clamp(-step, step));
            let fire_angle = wrap_angle(body.state.heading + weapon.current_angle);
            let can_fire = angle_difference(fire_angle, desired_angle).abs() <= 0.05;
            let firing = manual || (autofire && in_range);
            if !firing {
                // Only tracking: the cursor, or a target still out of range.
                weapon.beam_timer = 0.0;
                continue;
            }

            if weapon.spec.projectile.kind == ProjectileKind::Beam {
                if !can_fire {
                    weapon.beam_timer = 0.0;
                    continue;
                }
                let Some(dps) = weapon.spec.beam_dps else {
                    continue;
                };
                weapon.beam_active = true;
                weapon.beam_timer = (weapon.beam_timer - alpha_sim::FIXED_DT).max(0.0);
                if weapon.beam_timer > 0.0 {
                    continue;
                }
                weapon.beam_timer = beam_interval;
                weapon.beam_active = true;
                let power = energy.as_ref().map_or(1.0, |energy| energy.grants().beams);
                commands.spawn((
                    Name::new("beam"),
                    Hitscan {
                        owner,
                        team: *team,
                        from: muzzle,
                        direction: Vec2::from_angle(fire_angle),
                        range: weapon.spec.projectile.nominal_range(),
                        damage: dps * mount.damage() * beam_interval * power,
                        damage_type: weapon.spec.damage_type,
                        projectile: weapon.spec.projectile,
                        order: ids.next(),
                    },
                    DespawnOnExit(AppState::Combat),
                ));
                continue;
            }

            if !can_fire {
                continue;
            }
            let interval = weapon.spec.firing.interval;
            let mut shots = 0;
            let mut spec = weapon.spec;
            spec.damage *= mount.damage();
            spec.spread *= control.spread;
            if let Some(guidance) = &mut spec.projectile.guidance {
                guidance.seek_range *= control.seek_range;
            }
            while let Some(shot) = weapon.state.try_fire_with_energy(
                &spec,
                fire_angle,
                &mut rng.0,
                energy.as_deref_mut().map(|energy| &mut energy.0),
            ) {
                shots += 1;
                fx.write(FxEvent::Muzzle {
                    position: muzzle,
                    direction: Vec2::from_angle(fire_angle),
                    team: *team,
                    heavy: shot.damage >= 40.0,
                });
                if shot.projectile.is_hitscan() {
                    let direction = shot.velocity.normalize_or_zero();
                    if direction.length_squared() <= f32::EPSILON {
                        break;
                    }
                    commands.spawn((
                        Name::new("hitscan"),
                        Hitscan {
                            owner,
                            team: *team,
                            from: muzzle,
                            direction,
                            range: shot.projectile.nominal_range(),
                            damage: shot.damage,
                            damage_type: shot.damage_type,
                            projectile: shot.projectile,
                            order: ids.next(),
                        },
                        DespawnOnExit(AppState::Combat),
                    ));
                } else {
                    recoil.push((
                        mount.offset,
                        -shot.velocity
                            * shot.projectile.mass
                            * rules.damage.profile(shot.damage_type).impulse
                            * rules.impulse_gain,
                    ));
                    let mut projectile = Projectile::from_shot(muzzle, &shot);
                    projectile.vel += body.state.vel;
                    commands.spawn((
                        Name::new("projectile"),
                        Bullet {
                            projectile,
                            prev: muzzle,
                            owner,
                            team: *team,
                            order: ids.next(),
                            selected_target: if manual {
                                selected.entity
                            } else {
                                autofire_target
                                    .map(|target| target.entity)
                                    .or(selected.entity)
                            },
                            target: None,
                            seeker_failed: false,
                        },
                        Transform::from_xyz(
                            muzzle.x,
                            muzzle.y,
                            crate::render::style::z::PROJECTILE,
                        ),
                        Sprite::from_color(
                            team.bullet_color(),
                            Vec2::splat(shot.projectile.radius * 2.0),
                        ),
                        DespawnOnExit(AppState::Combat),
                    ));
                }
                if interval > f32::EPSILON || shots >= weapon.spec.firing.burst {
                    break;
                }
            }
            if shots > 0 {
                debug!(?owner, weapon = %module.module.name, shots, "fired");
            }
        }
        let spin_cap = body.hit_spin_cap(rules.max_hit_spin, rules.max_hit_spin_share);
        for (point, impulse) in recoil {
            body.apply_impulse(point, impulse, rules.max_hit_delta_v, spin_cap);
        }
        request.trigger = false;
        request.alpha_strike = false;
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn resolve_hitscans(
    mut commands: Commands,
    mut impacts: MessageWriter<ProjectileImpact>,
    mut rock_impacts: MessageWriter<RockImpact>,
    mut fx: MessageWriter<FxEvent>,
    rules: Option<Res<CombatRules>>,
    hitscans: Query<(Entity, &Hitscan)>,
    ships: ShipQuery,
    rocks: Query<(Entity, &Rock)>,
    mut rockets: ParamSet<(Query<(Entity, &Bullet)>, Query<(Entity, &mut Bullet)>)>,
) {
    let rules = rules
        .as_ref()
        .map_or_else(CombatRules::default, |rules| **rules);
    let rocket_contacts: Vec<(Entity, Vec2, f32, Team)> = rockets
        .p0()
        .iter()
        .filter_map(|(entity, bullet)| {
            let spec = bullet.projectile.projectile;
            (spec.kind == ProjectileKind::Rocket && bullet.projectile.health > 0.0).then_some((
                entity,
                bullet.projectile.pos,
                spec.radius,
                bullet.team,
            ))
        })
        .collect();

    for (entity, hitscan) in &hitscans {
        let to = hitscan.from + hitscan.direction * hitscan.range;
        let best_ship =
            earliest_ship_hit(hitscan.from, to, hitscan.owner, 0.0, hull_targets(&ships));
        // A rock in front of the ship takes the hit and shields it.
        let best_rock =
            earliest_rock_hit(hitscan.from, to, 0.0, rocks.iter()).filter(|(rock_t, _, _)| {
                best_ship.is_none_or(|(ship_t, _, _, _)| *rock_t < ship_t - 1e-6)
            });
        let best_ship = best_ship.filter(|_| best_rock.is_none());
        let best_rocket = hitscan
            .projectile
            .anti_projectile
            .then(|| {
                earliest_rocket_hit(
                    hitscan.from,
                    to,
                    hitscan.team,
                    hitscan.projectile.radius,
                    rocket_contacts.iter().copied(),
                )
            })
            .flatten();
        let end = match (best_ship, best_rocket) {
            _ if best_rock.is_some() && best_rocket.is_none() => {
                best_rock.map_or(to, |(_, _, point)| point)
            }
            (Some((ship_t, _, _point, _)), Some((rocket_t, _))) if rocket_t < ship_t - 1e-6 => {
                hitscan.from + hitscan.direction * (rocket_t * hitscan.range)
            }
            (Some((_, _, point, _)), _) => point,
            (None, Some((rocket_t, _))) => {
                hitscan.from + hitscan.direction * (rocket_t * hitscan.range)
            }
            (None, None) => to,
        };

        let rocket_is_first = best_rocket.is_some_and(|(rocket_t, _)| {
            best_ship.is_none_or(|(ship_t, _, _, _)| rocket_t < ship_t - 1e-6)
        });
        if rocket_is_first {
            let (rocket_t, rocket_entity) = best_rocket.expect("checked above");
            let distance = rocket_t * hitscan.range;
            let damage = hitscan.damage
                * hitscan.projectile.damage_factor(distance)
                * rules.damage.profile(hitscan.damage_type).projectile_damage;
            if let Ok((_, mut rocket)) = rockets.p1().get_mut(rocket_entity) {
                rocket.projectile.health -= damage;
                if rocket.projectile.health <= 0.0 {
                    commands.entity(rocket_entity).try_despawn();
                }
            }
        } else if let Some((rock_t, target, point)) = best_rock {
            rock_impacts.write(RockImpact {
                order: hitscan.order,
                target,
                point,
                damage: hitscan.damage * hitscan.projectile.damage_factor(rock_t * hitscan.range),
                efficiency: hitscan.projectile.mining_efficiency,
            });
        } else if let Some((ship_t, target, point, _)) = best_ship {
            impacts.write(ProjectileImpact {
                order: hitscan.order,
                target,
                point,
                damage: hitscan.damage * hitscan.projectile.damage_factor(ship_t * hitscan.range),
                damage_type: hitscan.damage_type,
                impulse: Vec2::ZERO,
                direction: hitscan.direction,
                penetration: hitscan.projectile.penetration,
            });
        }
        fx.write(FxEvent::Beam {
            from: hitscan.from,
            to: end,
            team: hitscan.team,
            thick: hitscan.projectile.kind == ProjectileKind::Beam,
            ion: hitscan.damage_type == DamageType::Ion,
            hit: best_ship.is_some() || best_rocket.is_some() || best_rock.is_some(),
        });
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests;
