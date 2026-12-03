//! Projectile guidance, the swept step and impact application.
//!
//! A bullet remembers its previous position and is swept from there to its new
//! one, so it cannot skip a hull. Every hit becomes a [`ProjectileImpact`],
//! applied in shot order by [`apply_impacts`].

use alpha_sim::collision::{hull_closest_point, segment_circle_entry};
use alpha_sim::combat::ProjectileKind;
use bevy::prelude::*;

use super::mining::{Rock, RockImpact, earliest_rock_hit};
use super::{
    Bullet, ProjectileImpact, ShipQuery, circle_closest_point, earliest_ship_hit, hull_targets,
};
use crate::content::CombatRules;
use crate::render::fx::FxEvent;
use crate::ship::Jamming;
use crate::ship::arena::Arena;
use crate::ship::{
    Health, PlayerShip, ShipBody, ShipEnergy, ShipSystems, Team, apply_internal_damage,
};
use crate::state::AppState;

/// Entity, position, velocity, team and whether it is destroyed./// Entity, position, velocity, team and whether it is destroyed.
type ShipContact = (Entity, Vec2, Vec2, Team, bool);

/// Position, team, radius and turn-rate cut of a ship's working ECM suite.
type Jammer = (Vec2, Team, Jamming);

fn guide_bullet(
    bullet: &mut Bullet,
    contacts: &[ShipContact],
    jammers: &[Jammer],
    rng: &mut alpha_sim::rng::Rng,
) {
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
    let jammers_in_range = jammers.iter().filter(|(pos, team, jamming)| {
        *team != bullet.team && bullet.projectile.pos.distance(*pos) <= jamming.radius
    });
    let mut jammed = 1.0;
    let mut keeps_lock = 1.0;
    for (_, _, jamming) in jammers_in_range {
        jammed *= 1.0 - jamming.penalty;
        keeps_lock *= 1.0 - jamming.lock_break * alpha_sim::FIXED_DT;
    }
    if keeps_lock < 1.0 && rng.chance(1.0 - keeps_lock) {
        bullet.target = None;
        bullet.seeker_failed = true;
        return;
    }
    bullet
        .projectile
        .steer(desired, guidance.turn_rate * jammed, alpha_sim::FIXED_DT);
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::type_complexity
)]
pub(super) fn step_bullets(
    mut commands: Commands,
    arena: Option<Res<Arena>>,
    rules: Option<Res<CombatRules>>,
    mut bullets: ParamSet<(
        Query<(Entity, &Bullet)>,
        Query<(Entity, &mut Bullet, &mut Transform)>,
    )>,
    mut impacts: MessageWriter<ProjectileImpact>,
    mut rock_impacts: MessageWriter<RockImpact>,
    mut fx: MessageWriter<FxEvent>,
    ships: ShipQuery,
    rocks: Query<(Entity, &Rock)>,
    ecm: Query<(&ShipBody, &Team, &ShipSystems)>,
    mut rng: ResMut<super::SimRng>,
) {
    let rules = rules
        .as_ref()
        .map_or_else(CombatRules::default, |rules| **rules);
    let jammers: Vec<Jammer> = ecm
        .iter()
        .filter_map(|(body, team, systems)| {
            systems
                .jamming()
                .map(|jamming| (body.state.pos, *team, jamming))
        })
        .collect();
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
        guide_bullet(&mut bullet, &contacts, &jammers, &mut rng.0);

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

        let rock_hit =
            earliest_rock_hit(from, to, bullet.projectile.projectile.radius, rocks.iter());
        if let Some((rock_t, rock, rock_point)) = rock_hit
            && ship_hit.is_none_or(|(ship_t, _, _, _)| rock_t < ship_t - 1e-6)
        {
            rock_impacts.write(RockImpact {
                order: bullet.order,
                target: rock,
                point: rock_point,
                damage: bullet.projectile.damage,
                efficiency: bullet.projectile.projectile.mining_efficiency,
            });
            commands.entity(entity).despawn();
            continue;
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
pub(super) fn apply_impacts(
    mut commands: Commands,
    mut fx: MessageWriter<FxEvent>,
    mut next: ResMut<NextState<AppState>>,
    campaign_battle: Option<Res<crate::campaign::CampaignBattle>>,
    mining_run: Option<Res<crate::campaign::CampaignMining>>,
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
            let spin_cap = body.hit_spin_cap(rules.max_hit_spin, rules.max_hit_spin_share)
                * systems.hit_spin_mult();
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
            commands.entity(impact.target).try_despawn();
            // In a campaign round another ship takes over (see `campaign::retreat`).
            if player.is_some() && campaign_battle.is_none() && mining_run.is_none() {
                next.set(AppState::Dead);
            }
        }
    }
}

pub(super) fn interpolate_bullets(
    fixed: Res<Time<Fixed>>,
    mut bullets: Query<(&Bullet, &mut Transform)>,
) {
    let alpha = fixed.overstep_fraction();
    for (bullet, mut transform) in &mut bullets {
        transform.translation = bullet.prev.lerp(bullet.projectile.pos, alpha).extend(2.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_sim::combat::{GuidanceSpec, Projectile, ProjectileSpec};

    fn missile(team: Team, target: Entity) -> Bullet {
        let spec = ProjectileSpec {
            kind: ProjectileKind::Rocket,
            guidance: Some(GuidanceSpec {
                blind_fire: 0.0,
                turn_rate: 2.0,
                seek_range: 1000.0,
                seek_cone: 1.0,
            }),
            ..ProjectileSpec::default()
        };
        let mut projectile = Projectile::from_shot(
            Vec2::ZERO,
            &alpha_sim::combat::Shot {
                velocity: Vec2::X * 100.0,
                damage: 10.0,
                damage_type: alpha_sim::damage::DamageType::Explosive,
                projectile: spec,
            },
        );
        projectile.age = 0.1;
        Bullet {
            projectile,
            prev: Vec2::ZERO,
            owner: Entity::PLACEHOLDER,
            team,
            order: 0,
            selected_target: None,
            target: Some(target),
            seeker_failed: false,
        }
    }

    #[test]
    fn hostile_ecm_can_break_a_missile_lock_and_friendly_ecm_cannot() {
        let target = Entity::from_raw_u32(7).unwrap();
        let contacts = [(
            target,
            Vec2::new(300.0, 0.0),
            Vec2::ZERO,
            Team::Hostile,
            false,
        )];
        let sure = Jamming {
            radius: 500.0,
            penalty: 0.0,
            // Per second, so over one tick this is certain.
            lock_break: 1000.0,
        };
        let mut rng = alpha_sim::rng::Rng::new(1);

        let mut jammed = missile(Team::Player, target);
        guide_bullet(
            &mut jammed,
            &contacts,
            &[(Vec2::new(300.0, 0.0), Team::Hostile, sure)],
            &mut rng,
        );
        assert!(jammed.seeker_failed && jammed.target.is_none());

        let mut friendly = missile(Team::Player, target);
        guide_bullet(
            &mut friendly,
            &contacts,
            &[(Vec2::new(300.0, 0.0), Team::Player, sure)],
            &mut rng,
        );
        assert!(!friendly.seeker_failed && friendly.target.is_some());

        let mut far = missile(Team::Player, target);
        guide_bullet(
            &mut far,
            &contacts,
            &[(Vec2::new(5000.0, 0.0), Team::Hostile, sure)],
            &mut rng,
        );
        assert!(!far.seeker_failed);
    }
}
