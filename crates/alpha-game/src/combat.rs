//! Firing, projectile flight, swept collision and damage application.
//!
//! Hits use a swept segment test from the projectile's previous position, so a
//! fast shot cannot tunnel through a hull at 60 Hz. Projectiles hit every ship
//! except their owner, including allies. A hit is queued as a
//! [`ProjectileImpact`] and applied in deterministic spawn order.

use alpha_sim::collision::{
    HullShape, hull_closest_point, segment_circle_entry, segment_hull_entry,
};
use alpha_sim::combat::{Projectile, ProjectileKind, ProjectileSpec, lead_point};
use alpha_sim::damage::DamageType;
use alpha_sim::math::{angle_difference, wrap_angle};
use alpha_sim::rng::Rng;
use bevy::prelude::*;

use crate::arena::{Arena, Encounter};
use crate::content::CombatRules;
use crate::fx::FxEvent;
use crate::ship::{
    AutofireTarget, FireRequest, Health, PlayerShip, SelectedTarget, ShipBody, ShipEnergy,
    ShipSystems, Team, apply_internal_damage,
};
use crate::state::{AppState, playing};

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SimRng>()
            .init_resource::<ProjectileIds>()
            .add_message::<ProjectileImpact>()
            .add_systems(
                FixedUpdate,
                (
                    crate::collisions::ship_collisions.after(crate::flight::step_ships),
                    fire_control,
                    fire_weapons,
                    resolve_hitscans,
                    step_bullets,
                    apply_impacts,
                    check_outcome,
                )
                    .chain()
                    .run_if(playing),
            )
            .add_systems(
                RunFixedMainLoop,
                interpolate_bullets.in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
            );
    }
}

/// Seeded once per arena spawn (see `arena::spawn_arena`). Keeping it in a
/// resource rather than using thread-local randomness keeps the sim replayable.
#[derive(Resource)]
pub struct SimRng(pub Rng);

impl Default for SimRng {
    fn default() -> Self {
        Self(Rng::new(0xA1FA_51A1))
    }
}

#[derive(Resource, Default)]
struct ProjectileIds(u64);

impl ProjectileIds {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(1);
        self.0
    }
}

#[derive(Component, Debug)]
pub struct Bullet {
    pub projectile: Projectile,
    pub prev: Vec2,
    pub owner: Entity,
    pub team: Team,
    pub order: u64,
    pub selected_target: Option<Entity>,
    pub target: Option<Entity>,
    pub seeker_failed: bool,
}

#[derive(Component, Debug)]
struct Hitscan {
    owner: Entity,
    team: Team,
    from: Vec2,
    direction: Vec2,
    range: f32,
    damage: f32,
    damage_type: DamageType,
    projectile: ProjectileSpec,
    order: u64,
}

#[derive(Message, Debug, Clone)]
pub struct ProjectileImpact {
    /// Monotonic shot id. Impacts are applied in this order.
    pub order: u64,
    pub target: Entity,
    pub point: Vec2,
    pub damage: f32,
    pub damage_type: DamageType,
    pub impulse: Vec2,
    /// World-space direction the hit travels in, for crossing the armour
    /// regions behind the struck one. Zero for a hit with no path.
    pub direction: Vec2,
    /// Armour penetration multiplier of this hit.
    pub penetration: f32,
}

type ShipQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ShipBody,
        &'static Team,
        Option<&'static Health>,
    ),
>;

/// A ship as a projectile target: entity, position, heading, hull, velocity,
/// whether it is already destroyed, and the radius of its shield while that is
/// up. A raised shield is what a shot meets first, not the hull behind it.
type HullTarget<'a> = (Entity, Vec2, f32, &'a HullShape, Vec2, bool, Option<f32>);

fn hull_targets<'a>(ships: &'a ShipQuery) -> impl Iterator<Item = HullTarget<'a>> + 'a {
    ships.iter().map(|(entity, body, _, health)| {
        (
            entity,
            body.state.pos,
            body.state.heading,
            &body.hull,
            body.state.vel,
            health.is_some_and(|health| health.is_destroyed()),
            health
                .and_then(|health| health.shield.as_ref())
                .filter(|shield| shield.is_up())
                .map(|_| crate::ship::shield_radius(&body.hull)),
        )
    })
}

/// The point of a circle closest to `point`: `point` itself when it is inside.
fn circle_closest_point(point: Vec2, center: Vec2, radius: f32) -> Vec2 {
    let offset = point - center;
    if offset.length_squared() <= radius * radius {
        point
    } else {
        center + offset.normalize_or_zero() * radius
    }
}

/// The first hull (or raised shield) the segment enters, skipping its owner.
/// `inflate` is the projectile's radius.
fn earliest_ship_hit<'a>(
    from: Vec2,
    to: Vec2,
    owner: Entity,
    inflate: f32,
    ships: impl Iterator<Item = HullTarget<'a>>,
) -> Option<(f32, Entity, Vec2, Vec2)> {
    let mut best: Option<(f32, Entity, Vec2, Vec2)> = None;
    for (entity, position, heading, hull, velocity, destroyed, shield) in ships {
        if entity == owner || destroyed {
            continue;
        }
        let entry = match shield {
            Some(radius) => segment_circle_entry(from, to, position, radius + inflate),
            None => segment_hull_entry(from, to, position, heading, hull, inflate),
        };
        let Some((t, point)) = entry else {
            continue;
        };
        let replace = best.is_none_or(|(best_t, best_entity, _, _)| {
            t < best_t - 1e-6
                || ((t - best_t).abs() <= 1e-6 && entity.to_bits() < best_entity.to_bits())
        });
        if replace {
            best = Some((t, entity, point, velocity));
        }
    }
    best
}

fn earliest_rocket_hit(
    from: Vec2,
    to: Vec2,
    owner_team: Team,
    extra_radius: f32,
    rockets: impl Iterator<Item = (Entity, Vec2, f32, Team)>,
) -> Option<(f32, Entity)> {
    let mut best: Option<(f32, Entity)> = None;
    for (entity, position, radius, team) in rockets {
        if team == owner_team {
            continue;
        }
        let Some((t, _)) = segment_circle_entry(from, to, position, radius + extra_radius) else {
            continue;
        };
        let replace = best.is_none_or(|(best_t, best_entity)| {
            t < best_t - 1e-6
                || ((t - best_t).abs() <= 1e-6 && entity.to_bits() < best_entity.to_bits())
        });
        if replace {
            best = Some((t, entity));
        }
    }
    best
}

/// No friendly hull other than the shooter's lies on the line before `to`.
fn line_is_clear(entity: Entity, team: Team, from: Vec2, to: Vec2, ships: &ShipQuery) -> bool {
    ships
        .iter()
        .filter(|(other, _, other_team, health)| {
            *other != entity
                && **other_team == team
                && health.is_none_or(|health| !health.is_destroyed())
        })
        .all(|(_, body, _, _)| {
            segment_hull_entry(
                from,
                to,
                body.state.pos,
                body.state.heading,
                &body.hull,
                0.0,
            )
            .is_none_or(|(t, _)| t >= 1.0 - 1e-4)
        })
}

#[allow(clippy::too_many_lines)]
fn fire_control(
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
fn fire_weapons(
    mut commands: Commands,
    mut rng: ResMut<SimRng>,
    mut ids: ResMut<ProjectileIds>,
    rules: Option<Res<CombatRules>>,
    mut fx: MessageWriter<FxEvent>,
    mut ships: Query<(
        Entity,
        &mut ShipBody,
        &mut ShipSystems,
        &Team,
        &SelectedTarget,
        &mut FireRequest,
        Option<&mut ShipEnergy>,
    )>,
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
            let relative = angle_difference(mount.angle, desired_local);
            let target_local = wrap_angle(mount.angle + relative.clamp(-mount.arc(), mount.arc()));
            let error = angle_difference(weapon.current_angle, target_local);
            let step = weapon.spec.turn_rate * alpha_sim::FIXED_DT;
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
                        damage: dps * beam_interval * power,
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
            while let Some(shot) = weapon.state.try_fire_with_energy(
                &weapon.spec,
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
                        Transform::from_xyz(muzzle.x, muzzle.y, crate::style::z::PROJECTILE),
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
fn resolve_hitscans(
    mut commands: Commands,
    mut impacts: MessageWriter<ProjectileImpact>,
    mut fx: MessageWriter<FxEvent>,
    rules: Option<Res<CombatRules>>,
    hitscans: Query<(Entity, &Hitscan)>,
    ships: ShipQuery,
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
            hit: best_ship.is_some() || best_rocket.is_some(),
        });
        commands.entity(entity).despawn();
    }
}

/// Entity, position, velocity, team and whether it is destroyed.
type ShipContact = (Entity, Vec2, Vec2, Team, bool);

fn guide_bullet(bullet: &mut Bullet, contacts: &[ShipContact]) {
    let Some(guidance) = bullet.projectile.projectile.guidance else {
        return;
    };
    if bullet.projectile.age < guidance.blind_fire {
        return;
    }

    if bullet.target.is_none() && !bullet.seeker_failed {
        let acquirable = |contact: &ShipContact| {
            contact.3 != bullet.team
                && !contact.4
                && bullet.projectile.pos.distance(contact.1) <= guidance.seek_range
        };
        let selected = bullet.selected_target.and_then(|entity| {
            contacts
                .iter()
                .find(|contact| contact.0 == entity && acquirable(contact))
        });
        let target = selected.or_else(|| {
            contacts
                .iter()
                .filter(|contact| {
                    acquirable(contact)
                        && alpha_sim::math::angle_difference(
                            bullet.projectile.vel.to_angle(),
                            (contact.1 - bullet.projectile.pos).to_angle(),
                        )
                        .abs()
                            <= guidance.seek_cone
                })
                .min_by(|a, b| {
                    bullet
                        .projectile
                        .pos
                        .distance_squared(a.1)
                        .total_cmp(&bullet.projectile.pos.distance_squared(b.1))
                        .then_with(|| a.0.to_bits().cmp(&b.0.to_bits()))
                })
        });
        bullet.target = target.map(|contact| contact.0);
        if bullet.target.is_none() {
            bullet.seeker_failed = true;
        }
    }

    let Some(target) = bullet.target else {
        return;
    };
    let Some(contact) = contacts.iter().find(|contact| contact.0 == target) else {
        bullet.target = None;
        bullet.seeker_failed = true;
        return;
    };
    let distance = bullet.projectile.pos.distance(contact.1);
    if contact.4 || contact.3 == bullet.team || distance > guidance.seek_range {
        bullet.target = None;
        bullet.seeker_failed = true;
        return;
    }
    let lead_time = distance / bullet.projectile.vel.length().max(1.0);
    let aim = contact.1 + contact.2 * lead_time;
    let desired = (aim - bullet.projectile.pos).to_angle();
    bullet
        .projectile
        .steer(desired, guidance.turn_rate, alpha_sim::FIXED_DT);
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::type_complexity
)]
fn step_bullets(
    mut commands: Commands,
    arena: Option<Res<Arena>>,
    rules: Option<Res<CombatRules>>,
    mut bullets: ParamSet<(
        Query<(Entity, &Bullet)>,
        Query<(Entity, &mut Bullet, &mut Transform)>,
    )>,
    mut impacts: MessageWriter<ProjectileImpact>,
    mut fx: MessageWriter<FxEvent>,
    ships: ShipQuery,
) {
    let rules = rules
        .as_ref()
        .map_or_else(CombatRules::default, |rules| **rules);
    let contacts: Vec<ShipContact> = ships
        .iter()
        .map(|(entity, body, team, health)| {
            (
                entity,
                body.state.pos,
                body.state.vel,
                *team,
                health.is_some_and(|health| health.is_destroyed()),
            )
        })
        .collect();
    let rockets: Vec<(Entity, Vec2, f32, f32, Team)> = bullets
        .p0()
        .iter()
        .filter_map(|(entity, bullet)| {
            let spec = bullet.projectile.projectile;
            (spec.kind == ProjectileKind::Rocket && bullet.projectile.health > 0.0).then_some((
                entity,
                bullet.projectile.pos,
                spec.radius,
                bullet.projectile.health,
                bullet.team,
            ))
        })
        .collect();
    let mut pd_hits: Vec<(Entity, f32)> = Vec::new();
    let mut bullet_query = bullets.p1();

    for (entity, mut bullet, mut transform) in &mut bullet_query {
        let Some((from, to)) = bullet.projectile.step(alpha_sim::FIXED_DT) else {
            commands.entity(entity).despawn();
            continue;
        };
        bullet.prev = from;
        transform.translation = to.extend(2.0);
        guide_bullet(&mut bullet, &contacts);

        if let Some(arena) = &arena
            && !arena.0.contains(to, 64.0)
        {
            commands.entity(entity).despawn();
            continue;
        }

        let ship_hit = earliest_ship_hit(
            from,
            to,
            bullet.owner,
            bullet.projectile.projectile.radius,
            hull_targets(&ships),
        );

        if bullet.projectile.projectile.anti_projectile {
            let mut rocket_hit: Option<(f32, Entity, f32)> = None;
            for (rocket_entity, rocket_pos, rocket_radius, rocket_health, rocket_team) in &rockets {
                if *rocket_entity == entity || *rocket_team == bullet.team {
                    continue;
                }
                let Some((t, _)) = segment_circle_entry(
                    from,
                    to,
                    *rocket_pos,
                    *rocket_radius + bullet.projectile.projectile.radius,
                ) else {
                    continue;
                };
                let replace = rocket_hit.is_none_or(|(best_t, best_entity, _)| {
                    t < best_t - 1e-6
                        || ((t - best_t).abs() <= 1e-6
                            && rocket_entity.to_bits() < best_entity.to_bits())
                });
                if replace {
                    rocket_hit = Some((t, *rocket_entity, *rocket_health));
                }
            }
            if let Some((rocket_t, rocket_entity, _)) = rocket_hit
                && ship_hit.is_none_or(|(ship_t, _, _, _)| rocket_t < ship_t - 1e-6)
            {
                let damage = bullet.projectile.damage
                    * rules
                        .damage
                        .profile(bullet.projectile.damage_type)
                        .projectile_damage;
                pd_hits.push((rocket_entity, damage));
                commands.entity(entity).despawn();
                continue;
            }
        }

        let Some((_, target, point, target_velocity)) = ship_hit else {
            continue;
        };
        let profile = rules.damage.profile(bullet.projectile.damage_type);
        let impulse = (bullet.projectile.vel - target_velocity)
            * bullet.projectile.projectile.mass
            * profile.impulse
            * rules.impulse_gain;
        impacts.write(ProjectileImpact {
            order: bullet.order,
            target,
            point,
            damage: bullet.projectile.damage,
            damage_type: bullet.projectile.damage_type,
            impulse,
            direction: bullet.projectile.vel - target_velocity,
            penetration: bullet.projectile.projectile.penetration,
        });

        if let Some(blast_radius) = bullet.projectile.projectile.blast_radius
            && blast_radius > 0.0
        {
            fx.write(FxEvent::Blast {
                point,
                radius: blast_radius,
            });
            for (ship, body, _, health) in &ships {
                if health.is_some_and(|health| health.is_destroyed()) {
                    continue;
                }
                // Damage falls off with the distance to the nearest point of
                // the hull, which is also where the blast pushes.
                let shield = health
                    .and_then(|health| health.shield.as_ref())
                    .filter(|shield| shield.is_up());
                let blast_point = match shield {
                    // A raised shield is what the blast reaches first.
                    Some(_) => circle_closest_point(
                        point,
                        body.state.pos,
                        crate::ship::shield_radius(&body.hull),
                    ),
                    None => {
                        hull_closest_point(point, body.state.pos, body.state.heading, &body.hull)
                    }
                };
                let distance = blast_point.distance(point);
                if distance > blast_radius {
                    continue;
                }
                let scale = (1.0 - distance / blast_radius).clamp(0.0, 1.0);
                if scale <= 0.0 {
                    continue;
                }
                let radial = (body.state.pos - point).normalize_or_zero();
                let blast_impulse = radial
                    * bullet.projectile.projectile.mass
                    * bullet.projectile.vel.length()
                    * profile.impulse
                    * rules.impulse_gain
                    * 0.5
                    * scale;
                impacts.write(ProjectileImpact {
                    order: bullet.order,
                    target: ship,
                    point: blast_point,
                    damage: bullet.projectile.damage * scale,
                    damage_type: bullet.projectile.damage_type,
                    impulse: blast_impulse,
                    direction: radial,
                    penetration: bullet.projectile.projectile.blast_penetration,
                });
            }
        }
        commands.entity(entity).despawn();
    }

    for (target_entity, damage) in pd_hits {
        if let Ok((_, mut target_bullet, _)) = bullet_query.get_mut(target_entity) {
            target_bullet.projectile.health -= damage;
            if target_bullet.projectile.health <= 0.0 {
                commands.entity(target_entity).try_despawn();
            }
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_impacts(
    mut commands: Commands,
    mut fx: MessageWriter<FxEvent>,
    mut next: ResMut<NextState<AppState>>,
    mut impacts: MessageReader<ProjectileImpact>,
    rules: Option<Res<CombatRules>>,
    mut ships: Query<(
        &mut ShipBody,
        &mut Health,
        &mut ShipSystems,
        Option<&PlayerShip>,
        Option<&mut ShipEnergy>,
    )>,
) {
    let rules = rules
        .as_ref()
        .map_or_else(CombatRules::default, |rules| **rules);
    let mut ordered: Vec<ProjectileImpact> = impacts.read().cloned().collect();
    ordered.sort_by_key(|impact| (impact.order, impact.target.to_bits()));

    for impact in ordered {
        let Ok((mut body, mut health, mut systems, player, mut energy)) =
            ships.get_mut(impact.target)
        else {
            continue;
        };
        if health.is_destroyed() {
            continue;
        }
        let local_impact =
            Vec2::from_angle(-body.state.heading).rotate(impact.point - body.state.pos);
        let local_direction = Vec2::from_angle(-body.state.heading).rotate(impact.direction);
        let result = health.resolve_hit_along(
            local_impact,
            local_direction,
            impact.damage,
            impact.damage_type,
            impact.penetration,
            &rules.damage,
        );
        if impact.impulse.length_squared() > f32::EPSILON {
            let spin_cap = body.hit_spin_cap(rules.max_hit_spin, rules.max_hit_spin_share);
            body.apply_impulse(
                local_impact,
                impact.impulse,
                rules.max_hit_delta_v,
                spin_cap,
            );
        }

        let internal = apply_internal_damage(
            &mut systems,
            &mut health,
            energy.as_deref_mut().map(|energy| &mut energy.0),
            result.internal_point,
            result.internal_damage,
            body.radius() * rules.module_spread_radius * result.spread,
        );
        for module in &internal.disabled {
            let module_pos = body.state.pos
                + module
                    .mount
                    .offset
                    .rotate(Vec2::from_angle(body.state.heading));
            info!("module disabled: {}", module.module.name);
            fx.write(FxEvent::ModuleLost {
                position: module_pos,
            });
        }
        let mut destroyed = result.destroyed;
        if internal.unabsorbed > 0.0 && !destroyed {
            health.structure.damage(internal.unabsorbed);
            destroyed = health.is_destroyed();
        }

        if result.shield_collapsed {
            for index in
                systems.disrupt_by_grid(result.shield_severity, rules.shield_disruption_time)
            {
                let name = systems.modules[index].module.name.clone();
                info!(module = %name, "shield breach knocked out a system");
            }
            fx.write(FxEvent::Breach {
                point: impact.point,
            });
        } else if !result.ignored {
            fx.write(FxEvent::Hit {
                target: impact.target,
                point: impact.point,
                direction: impact.direction.normalize_or_zero(),
                damage: impact.damage,
                damage_type: impact.damage_type,
                shield: result.shield_damage > 0.0,
                stripped: result.newly_stripped,
                player: player.is_some(),
            });
        }
        if destroyed {
            fx.write(FxEvent::Destroyed {
                position: body.state.pos,
                radius: body.radius(),
            });
            commands.entity(impact.target).despawn();
            if player.is_some() {
                next.set(AppState::Dead);
            }
        }
    }
}

fn check_outcome(
    encounter: Option<Res<Encounter>>,
    player: Query<&Health, With<PlayerShip>>,
    ships: Query<(&Health, &Team), Without<PlayerShip>>,
    mut next: ResMut<NextState<AppState>>,
) {
    // A missing/despawned player must never turn a mutual kill into a win.
    let Ok(player) = player.single() else {
        return;
    };
    if player.is_destroyed() {
        return;
    }
    // Scenarios with no hostiles are free-flight/test setups, not victories.
    if encounter.is_none_or(|encounter| encounter.hostiles == 0) {
        return;
    }
    // Only hostile ships count; allies also have AiPilot.
    let hostiles_alive = ships
        .iter()
        .any(|(health, team)| *team == Team::Hostile && !health.is_destroyed());
    if !hostiles_alive {
        next.set(AppState::Victory);
    }
}

fn interpolate_bullets(fixed: Res<Time<Fixed>>, mut bullets: Query<(&Bullet, &mut Transform)>) {
    let alpha = fixed.overstep_fraction();
    for (bullet, mut transform) in &mut bullets {
        transform.translation = bullet.prev.lerp(bullet.projectile.pos, alpha).extend(2.0);
    }
}

#[cfg(test)]
mod outcome_tests {
    use super::*;
    use crate::arena::Encounter;
    use crate::ship::{Health, PlayerShip};
    use alpha_sim::damage::{ShipHealth, Structure};

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<NextState<AppState>>()
            .add_systems(Update, check_outcome);
        app
    }

    fn spawn_player(app: &mut App, hull: f32) {
        app.world_mut().spawn((
            PlayerShip,
            Health(ShipHealth::new(Structure::new(hull), Vec::new())),
        ));
    }

    #[test]
    fn no_player_means_no_victory() {
        let mut app = app();
        app.insert_resource(Encounter { hostiles: 1 });
        app.update();
        assert!(matches!(
            app.world().resource::<NextState<AppState>>(),
            NextState::Unchanged
        ));
    }

    #[test]
    fn a_dead_player_does_not_win() {
        let mut app = app();
        app.insert_resource(Encounter { hostiles: 1 });
        spawn_player(&mut app, 0.0);
        app.update();
        assert!(matches!(
            app.world().resource::<NextState<AppState>>(),
            NextState::Unchanged
        ));
    }

    #[test]
    fn a_scenario_without_hostiles_is_not_a_victory() {
        let mut app = app();
        app.insert_resource(Encounter { hostiles: 0 });
        spawn_player(&mut app, 100.0);
        app.update();
        assert!(matches!(
            app.world().resource::<NextState<AppState>>(),
            NextState::Unchanged
        ));
    }

    #[test]
    fn friendly_fire_hits_the_nearest_ship_except_the_owner() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let owner = app.world_mut().spawn_empty().id();
        let ally = app.world_mut().spawn_empty().id();
        let enemy = app.world_mut().spawn_empty().id();
        let hull = crate::ship::tests::square_hull(4.0);
        let ships = vec![
            (owner, Vec2::ZERO, 0.0, &hull, Vec2::ZERO, false, None),
            (
                ally,
                Vec2::new(10.0, 0.0),
                0.0,
                &hull,
                Vec2::ZERO,
                false,
                None,
            ),
            (
                enemy,
                Vec2::new(20.0, 0.0),
                0.0,
                &hull,
                Vec2::ZERO,
                false,
                None,
            ),
        ];
        let hit = earliest_ship_hit(
            Vec2::new(-10.0, 0.0),
            Vec2::new(30.0, 0.0),
            owner,
            0.0,
            ships.into_iter(),
        )
        .expect("the ray hits something");
        assert_eq!(hit.1, ally, "friendly fire should hit the nearest ally");
    }

    #[test]
    fn a_raised_shield_is_hit_before_the_hull_and_a_lowered_one_is_not() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let target = app.world_mut().spawn_empty().id();
        let hull = crate::ship::tests::square_hull(10.0);
        let radius = crate::ship::shield_radius(&hull);
        let hit = |shield: Option<f32>| {
            earliest_ship_hit(
                Vec2::new(-100.0, 0.0),
                Vec2::new(100.0, 0.0),
                Entity::PLACEHOLDER,
                0.0,
                std::iter::once((target, Vec2::ZERO, 0.0, &hull, Vec2::ZERO, false, shield)),
            )
            .expect("the ray crosses the ship")
        };
        let (_, _, point, _) = hit(Some(radius));
        // The bubble reaches past the corner of the hull, so the ray meets it
        // at its own radius, not at the hull's edge.
        assert!((point.x + radius).abs() < 1e-3, "{point}");
        let (_, _, point, _) = hit(None);
        assert!((point.x + 10.0).abs() < 1e-3, "{point}");
        assert!(radius > hull.bound());
    }

    #[test]
    fn a_blast_outside_a_shield_reaches_its_surface_and_one_inside_stays_put() {
        let center = Vec2::new(10.0, 0.0);
        let outside = circle_closest_point(Vec2::new(60.0, 0.0), center, 20.0);
        assert!(outside.distance(Vec2::new(30.0, 0.0)) < 1e-4);
        let inside = Vec2::new(15.0, 2.0);
        assert_eq!(circle_closest_point(inside, center, 20.0), inside);
    }

    #[test]
    fn hitscan_pd_picks_the_earliest_hostile_rocket() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let friendly = app.world_mut().spawn_empty().id();
        let near = app.world_mut().spawn_empty().id();
        let far = app.world_mut().spawn_empty().id();
        let rockets = vec![
            (friendly, Vec2::new(10.0, 0.0), 2.0, Team::Player),
            (far, Vec2::new(80.0, 0.0), 2.0, Team::Hostile),
            (near, Vec2::new(40.0, 0.0), 2.0, Team::Hostile),
        ];
        let hit = earliest_rocket_hit(
            Vec2::ZERO,
            Vec2::new(200.0, 0.0),
            Team::Player,
            0.0,
            rockets.into_iter(),
        )
        .expect("a hostile rocket is on the line");
        assert_eq!(hit.1, near, "nearest hostile rocket wins");
    }

    #[test]
    #[ignore = "manual performance budget check"]
    fn projectile_sweep_benchmark() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let hull = crate::ship::tests::square_hull(8.0);
        let mut ships = Vec::new();
        for index in 0_u16..40 {
            let entity = app.world_mut().spawn_empty().id();
            let x = f32::from(index % 8) * 100.0;
            let y = f32::from(index / 8) * 100.0;
            ships.push((entity, Vec2::new(x, y), 0.3, &hull, Vec2::ZERO, false, None));
        }
        let start = std::time::Instant::now();
        let mut hits = 0;
        for index in 0_u16..500 {
            let from = Vec2::new(f32::from(index % 20) * 20.0, -100.0);
            let to = from + Vec2::new(0.0, 1200.0);
            if earliest_ship_hit(from, to, Entity::PLACEHOLDER, 0.0, ships.iter().copied())
                .is_some()
            {
                hits += 1;
            }
        }
        println!(
            "projectile sweep benchmark: 500 rays x 40 ships in {:?} ({hits} hits)",
            start.elapsed()
        );
    }

    #[test]
    fn autofire_aims_at_the_selected_target() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_systems(Update, fire_control);

        let enemy = app
            .world_mut()
            .spawn((
                ShipBody {
                    state: alpha_sim::flight::ShipState {
                        pos: Vec2::new(200.0, 0.0),
                        ..Default::default()
                    },
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    hull: crate::ship::tests::square_hull(10.0),
                    control: alpha_sim::flight::ControlInput::default(),
                },
                Team::Hostile,
                Health(ShipHealth::new(Structure::new(100.0), Vec::new())),
            ))
            .id();
        let player = app
            .world_mut()
            .spawn((
                ShipBody {
                    state: alpha_sim::flight::ShipState::default(),
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    hull: crate::ship::tests::square_hull(10.0),
                    control: alpha_sim::flight::ControlInput::default(),
                },
                Team::Player,
                ShipSystems {
                    autofire_groups: 0b11,
                    group_priorities: {
                        let mut priorities = [alpha_content::defs::AutofirePriority::Target; 5];
                        priorities[1] =
                            alpha_content::defs::AutofirePriority::PointDefenceThenTarget;
                        priorities
                    },
                    ..ShipSystems::default()
                },
                SelectedTarget {
                    entity: Some(enemy),
                },
                FireRequest::default(),
            ))
            .id();
        app.update();
        let request = app.world().get::<FireRequest>(player).unwrap();
        assert_eq!(
            request.autofire_targets[0].map(|target| target.entity),
            Some(enemy),
            "autofire should aim at the selected enemy"
        );
        assert_eq!(
            request.autofire_targets[1].map(|target| target.entity),
            Some(enemy),
            "point defence then target should aim at the selected enemy when no rocket is near"
        );
    }

    #[test]
    fn a_hostile_nearest_group_aims_at_the_player() {
        use alpha_content::defs::AutofirePriority;

        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_systems(Update, fire_control);

        let body_at = |pos: Vec2| ShipBody {
            state: alpha_sim::flight::ShipState {
                pos,
                ..Default::default()
            },
            prev: alpha_sim::flight::ShipState::default(),
            params: alpha_sim::flight::FlightParams::default(),
            hull: crate::ship::tests::square_hull(10.0),
            control: alpha_sim::flight::ControlInput::default(),
        };

        let player = app
            .world_mut()
            .spawn((body_at(Vec2::new(200.0, 0.0)), Team::Player))
            .id();
        app.world_mut()
            .spawn((body_at(Vec2::new(0.0, 50.0)), Team::Hostile));
        let shooter = app
            .world_mut()
            .spawn((
                body_at(Vec2::ZERO),
                Team::Hostile,
                ShipSystems {
                    autofire_groups: 1,
                    group_priorities: [AutofirePriority::Nearest; 5],
                    ..ShipSystems::default()
                },
                SelectedTarget { entity: None },
                FireRequest::default(),
            ))
            .id();

        app.update();
        let request = app.world().get::<FireRequest>(shooter).unwrap();
        assert_eq!(
            request.autofire_targets[0].map(|target| target.entity),
            Some(player),
            "a hostile nearest group should aim at the player"
        );
    }

    #[test]
    fn a_held_beam_browns_out_on_an_empty_battery() {
        use alpha_sim::combat::WeaponSpec;
        use alpha_sim::energy::EnergyState;

        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<SimRng>()
            .init_resource::<ProjectileIds>()
            .add_message::<FxEvent>()
            .add_systems(Update, (crate::flight::tick_power, fire_weapons).chain());

        let spec = WeaponSpec {
            beam_dps: Some(45.0),
            energy_per_second: 12.0,
            projectile: ProjectileSpec {
                kind: ProjectileKind::Beam,
                damage_distance: Some(450.0),
                ..ProjectileSpec::default()
            },
            ..WeaponSpec::default()
        };
        let module = weapon_module("beam", spec, 1);
        let request = FireRequest {
            autofire_groups: 1,
            autofire_targets: [
                Some(AutofireTarget {
                    entity: Entity::PLACEHOLDER,
                    position: Vec2::new(100.0, 0.0),
                    velocity: Vec2::ZERO,
                }),
                None,
                None,
                None,
                None,
            ],
            ..FireRequest::default()
        };
        app.world_mut().spawn((
            ShipBody {
                state: alpha_sim::flight::ShipState::default(),
                prev: alpha_sim::flight::ShipState::default(),
                params: alpha_sim::flight::FlightParams::default(),
                hull: crate::ship::tests::square_hull(10.0),
                control: alpha_sim::flight::ControlInput::default(),
            },
            Team::Player,
            ShipSystems {
                modules: vec![module],
                autofire_groups: 1,
                ..ShipSystems::default()
            },
            SelectedTarget { entity: None },
            request,
            ShipEnergy(EnergyState::new(0.0, 0.0, true)),
            Health(ShipHealth::new(Structure::new(100.0), Vec::new())),
        ));

        for _ in 0..10 {
            app.update();
        }
        let world = app.world_mut();
        let mut query = world.query::<&Hitscan>();
        let damage: Vec<f32> = query.iter(world).map(|hitscan| hitscan.damage).collect();
        assert!(damage.len() >= 2, "the beam should pulse repeatedly");
        assert!(damage[0] > 0.0);
        assert!(
            damage[1] < damage[0],
            "an empty battery should weaken the next beam pulse"
        );
    }

    /// A turret with a half-circle arc carrying `spec`, in fire group `group`.
    fn weapon_module(
        name: &str,
        spec: alpha_sim::combat::WeaponSpec,
        group: u8,
    ) -> crate::ship::ModuleRuntime {
        let mut module = crate::ship::tests::module(name, Vec2::ZERO, 10.0);
        module.mount.kind = alpha_content::defs::MountKind::Weapon;
        module.mount.mount_type = alpha_content::defs::MountType::Turret;
        module.mount.arc = Some(std::f32::consts::PI);
        module.weapon = Some(crate::ship::WeaponRuntime {
            state: alpha_sim::combat::WeaponState::from_spec(&spec),
            spec,
            current_angle: 0.0,
            beam_timer: 0.0,
            beam_active: false,
            group,
        });
        module
    }

    /// Rounds in the test laser's magazine; fewer means it fired.
    const MAGAZINE: u32 = 150;

    fn point_defence_laser() -> alpha_sim::combat::WeaponSpec {
        alpha_sim::combat::WeaponSpec {
            damage: 4.0,
            ammo: Some(alpha_sim::combat::AmmoSpec {
                capacity: MAGAZINE,
                reload_time: 3.0,
                reload_amount: MAGAZINE,
                max_reloads: None,
            }),
            damage_type: DamageType::Thermal,
            firing: alpha_sim::combat::FiringSpec {
                burst: 3,
                interval: 0.02,
                cooldown: 0.15,
            },
            turn_rate: 6.0,
            projectile: ProjectileSpec {
                kind: ProjectileKind::Hitscan,
                damage_distance: Some(320.0),
                anti_projectile: true,
                ..ProjectileSpec::default()
            },
            ..alpha_sim::combat::WeaponSpec::default()
        }
    }

    /// The player ship at the origin with one point-defence turret in group 2.
    fn spawn_point_defence_ship(app: &mut App, cursor: Option<Vec2>) -> Entity {
        let mut priorities = [alpha_content::defs::AutofirePriority::Target; 5];
        priorities[1] = alpha_content::defs::AutofirePriority::PointDefence;
        app.world_mut()
            .spawn((
                PlayerShip,
                ShipBody {
                    state: alpha_sim::flight::ShipState::default(),
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    hull: crate::ship::tests::square_hull(10.0),
                    control: alpha_sim::flight::ControlInput::default(),
                },
                Team::Player,
                ShipSystems {
                    modules: vec![weapon_module("pd", point_defence_laser(), 2)],
                    autofire_groups: 0b10,
                    group_priorities: priorities,
                    ..ShipSystems::default()
                },
                SelectedTarget { entity: None },
                FireRequest {
                    aim: cursor,
                    manual: true,
                    selected_groups: 0b01,
                    autofire_groups: 0b10,
                    ..FireRequest::default()
                },
            ))
            .id()
    }

    fn combat_app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<SimRng>()
            .init_resource::<ProjectileIds>()
            .add_message::<ProjectileImpact>()
            .add_message::<FxEvent>()
            .add_systems(
                Update,
                (
                    crate::flight::step_ships,
                    fire_control,
                    fire_weapons,
                    resolve_hitscans,
                    step_bullets,
                )
                    .chain(),
            );
        app
    }

    #[test]
    fn a_selected_group_tracks_the_cursor_without_firing() {
        let mut app = combat_app();
        let mut pd = weapon_module("pd", point_defence_laser(), 1);
        pd.mount.angle = 0.0;
        let ship = app
            .world_mut()
            .spawn((
                PlayerShip,
                ShipBody {
                    state: alpha_sim::flight::ShipState::default(),
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    hull: crate::ship::tests::square_hull(10.0),
                    control: alpha_sim::flight::ControlInput::default(),
                },
                Team::Player,
                ShipSystems {
                    modules: vec![pd],
                    selected_groups: 0b01,
                    ..ShipSystems::default()
                },
                SelectedTarget { entity: None },
                FireRequest {
                    aim: Some(Vec2::new(0.0, 100.0)),
                    manual: true,
                    selected_groups: 0b01,
                    ..FireRequest::default()
                },
            ))
            .id();

        for _ in 0..60 {
            app.update();
        }
        let systems = app.world().get::<ShipSystems>(ship).unwrap();
        let weapon = systems.modules[0].weapon.as_ref().unwrap();
        assert!(
            (weapon.current_angle - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
            "the turret should point at the cursor, got {}",
            weapon.current_angle
        );
        assert_eq!(
            weapon.state.rounds(),
            MAGAZINE,
            "tracking alone must not fire"
        );
    }

    #[test]
    fn point_defence_shoots_down_a_crossing_rocket() {
        let mut app = combat_app();
        let ship = spawn_point_defence_ship(&mut app, None);
        let rocket_spec = ProjectileSpec {
            kind: ProjectileKind::Rocket,
            speed: 180.0,
            radius: 4.0,
            lifetime: 10.0,
            health: Some(12.0),
            ..ProjectileSpec::default()
        };
        let start = Vec2::new(250.0, -150.0);
        let rocket = app
            .world_mut()
            .spawn((
                Bullet {
                    projectile: Projectile {
                        pos: start,
                        vel: Vec2::new(0.0, 180.0),
                        damage: 20.0,
                        damage_type: DamageType::Explosive,
                        projectile: rocket_spec,
                        ttl: 10.0,
                        age: 0.0,
                        health: 12.0,
                    },
                    prev: start,
                    owner: ship,
                    team: Team::Hostile,
                    order: 1,
                    selected_target: None,
                    target: None,
                    seeker_failed: false,
                },
                Transform::from_translation(start.extend(2.0)),
            ))
            .id();

        for _ in 0..90 {
            app.update();
        }
        assert!(
            app.world().get::<Bullet>(rocket).is_none(),
            "the point-defence laser should burn the rocket down while it crosses"
        );
    }

    #[test]
    fn point_defence_without_a_rocket_holds_fire() {
        let mut app = combat_app();
        let ship = spawn_point_defence_ship(&mut app, Some(Vec2::new(100.0, 0.0)));
        for _ in 0..30 {
            app.update();
        }
        let systems = app.world().get::<ShipSystems>(ship).unwrap();
        let rounds = systems.modules[0].weapon.as_ref().unwrap().state.rounds();
        assert_eq!(rounds, MAGAZINE, "no shot may be fired at the cursor");
    }

    #[test]
    fn an_autofire_group_tracks_its_target_and_fires_once_in_range() {
        let mut app = combat_app();
        let ship = app
            .world_mut()
            .spawn((
                PlayerShip,
                ShipBody {
                    state: alpha_sim::flight::ShipState::default(),
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    hull: crate::ship::tests::square_hull(10.0),
                    control: alpha_sim::flight::ControlInput::default(),
                },
                Team::Player,
                ShipSystems {
                    modules: vec![weapon_module("laser", point_defence_laser(), 2)],
                    autofire_groups: 0b10,
                    selected_groups: 0b01,
                    ..ShipSystems::default()
                },
                SelectedTarget { entity: None },
                FireRequest {
                    aim: Some(Vec2::new(-100.0, 0.0)),
                    manual: true,
                    selected_groups: 0b01,
                    autofire_groups: 0b10,
                    ..FireRequest::default()
                },
            ))
            .id();
        // 600 units straight up: beyond the laser's 336-unit range.
        let hostile = app
            .world_mut()
            .spawn((
                ShipBody {
                    state: alpha_sim::flight::ShipState {
                        pos: Vec2::new(0.0, 600.0),
                        ..Default::default()
                    },
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    hull: crate::ship::tests::square_hull(10.0),
                    control: alpha_sim::flight::ControlInput::default(),
                },
                Team::Hostile,
            ))
            .id();

        for _ in 0..60 {
            app.update();
        }
        let weapon = |app: &App| {
            app.world().get::<ShipSystems>(ship).unwrap().modules[0]
                .weapon
                .clone()
                .unwrap()
        };
        let tracked = weapon(&app);
        assert!(
            (tracked.current_angle - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
            "an unselected autofire group tracks its target, got {}",
            tracked.current_angle
        );
        assert_eq!(tracked.state.rounds(), MAGAZINE, "out of range: no shot");

        app.world_mut()
            .get_mut::<ShipBody>(hostile)
            .unwrap()
            .state
            .pos = Vec2::new(0.0, 200.0);
        for _ in 0..10 {
            app.update();
        }
        assert!(weapon(&app).state.rounds() < MAGAZINE, "in range: it fires");
    }

    #[test]
    fn kestrel_coilgun_time_to_kill_stays_in_band() {
        use alpha_content::load_mods;
        use alpha_sim::combat::WeaponState;
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let report = load_mods(&root);
        let scenario = report
            .db
            .scenario(&"base.scenario.skirmish".parse().unwrap())
            .expect("base skirmish");
        let mut spawn = scenario.player.clone();
        spawn.loadout.retain(|fitting| fitting.mount != "nose");
        spawn.loadout.push(alpha_content::defs::MountFitting {
            mount: "nose".into(),
            module: "base.module.coilgun".parse().unwrap(),
            group: Some(1),
            autofire: None,
        });
        let build = report
            .db
            .build_ship(&spawn)
            .expect("coilgun Kestrel builds");
        let weapon_def = build
            .fitted
            .iter()
            .find_map(|fitted| fitted.weapon.as_ref())
            .expect("a weapon");
        let spec = crate::ship::weapon_spec(weapon_def);
        let mut state = WeaponState::from_spec(&spec);
        let mut health = Health::from_build(&build);
        let rules = alpha_sim::damage::DamageRules::default();
        let mut rng = alpha_sim::rng::Rng::new(1);
        let dt = 1.0 / 60.0;
        let mut elapsed = 0.0_f32;
        while !health.is_destroyed() && elapsed < 90.0 {
            elapsed += dt;
            state.update(dt);
            if state.try_fire(&spec, 0.0, &mut rng).is_some() {
                health.resolve_hit_with_rules(
                    Vec2::new(10.0, 0.0),
                    spec.damage,
                    spec.damage_type,
                    &rules,
                );
            }
        }
        assert!(health.is_destroyed(), "the target should eventually die");
        assert!(
            (25.0..=40.0).contains(&elapsed),
            "one coilgun should kill the Kestrel in 25-40 s, got {elapsed:.2}s"
        );
    }

    #[test]
    fn clearing_the_hostiles_wins() {
        let mut app = app();
        app.insert_resource(Encounter { hostiles: 1 });
        spawn_player(&mut app, 100.0);
        app.update();
        assert!(matches!(
            app.world().resource::<NextState<AppState>>(),
            NextState::Pending(AppState::Victory)
        ));
    }
}
