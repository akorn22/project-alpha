//! Firing, projectile flight, swept collision and damage application.
//!
//! Hits use a swept segment test from the projectile's previous position, so a
//! fast shot cannot tunnel through a hull at 60 Hz. Projectiles hit every ship
//! except their owner, including allies. A hit is queued as a
//! [`ProjectileImpact`] and applied in deterministic spawn order.

use alpha_content::defs::MountType;
use alpha_sim::collision::segment_circle_entry;
use alpha_sim::combat::{Projectile, ProjectileKind, ProjectileSpec};
use alpha_sim::damage::DamageType;
use alpha_sim::math::{angle_difference, wrap_angle};
use alpha_sim::rng::Rng;
use bevy::prelude::*;

use crate::arena::{Arena, Encounter};
use crate::content::CombatRules;
use crate::ship::{FireRequest, Health, PlayerShip, SelectedTarget, ShipBody, ShipSystems, Team};
use crate::state::{AppState, playing};
use crate::visuals::{self, FxRng};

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
            )
            .add_systems(
                Update,
                update_beam_flashes.run_if(in_state(AppState::Combat)),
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
    pub order: u64,
}

#[derive(Component, Debug)]
struct Hitscan {
    owner: Entity,
    from: Vec2,
    direction: Vec2,
    range: f32,
    damage: f32,
    damage_type: DamageType,
    projectile: ProjectileSpec,
    order: u64,
}

#[derive(Component, Debug)]
struct BeamFlash {
    ttl: f32,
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
}

fn earliest_ship_hit(
    from: Vec2,
    to: Vec2,
    owner: Entity,
    extra_radius: f32,
    ships: impl Iterator<Item = (Entity, Vec2, f32, Vec2, bool)>,
) -> Option<(f32, Entity, Vec2, Vec2)> {
    let mut best: Option<(f32, Entity, Vec2, Vec2)> = None;
    for (entity, position, radius, velocity, destroyed) in ships {
        if entity == owner || destroyed {
            continue;
        }
        let Some((t, point)) = segment_circle_entry(from, to, position, radius + extra_radius)
        else {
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

fn fire_control(
    mut requests: Query<(
        Entity,
        &ShipBody,
        &ShipSystems,
        &SelectedTarget,
        &Team,
        &mut FireRequest,
    )>,
    ships: Query<(Entity, &ShipBody, &Team, Option<&Health>)>,
) {
    let contacts: Vec<(Entity, Vec2, Vec2, f32, Team)> = ships
        .iter()
        .filter(|(_, _, _, health)| health.is_none_or(|health| !health.is_destroyed()))
        .map(|(entity, body, team, _)| (entity, body.state.pos, body.state.vel, body.radius, *team))
        .collect();

    for (entity, body, systems, selected, team, mut request) in &mut requests {
        request.autofire_aim = None;
        if systems.autofire_groups == 0 {
            continue;
        }
        let nearest_only = systems
            .group_priorities
            .iter()
            .enumerate()
            .any(|(index, priority)| {
                *priority == alpha_content::defs::AutofirePriority::Nearest
                    && systems.autofire_groups & (1_u8 << index) != 0
            });
        let selected_contact = (!nearest_only)
            .then_some(selected.entity)
            .flatten()
            .and_then(|entity| {
                contacts
                    .iter()
                    .find(|(candidate, _, _, _, candidate_team)| {
                        *candidate == entity && *candidate_team == Team::Hostile
                    })
                    .copied()
            });
        let target = selected_contact.or_else(|| {
            contacts
                .iter()
                .filter(|(candidate, _, _, _, team)| *candidate != entity && *team == Team::Hostile)
                .min_by(|(a, pos_a, _, _, _), (b, pos_b, _, _, _)| {
                    pos_a
                        .distance_squared(body.state.pos)
                        .total_cmp(&pos_b.distance_squared(body.state.pos))
                        .then_with(|| a.to_bits().cmp(&b.to_bits()))
                })
                .copied()
        });
        if let Some((target_entity, position, velocity, _, _)) = target {
            let clear = contacts
                .iter()
                .filter(|(other, _, _, _, other_team)| {
                    *other != entity && *other != target_entity && *other_team == *team
                })
                .all(|(_, other_pos, _, other_radius, _)| {
                    segment_circle_entry(body.state.pos, position, *other_pos, *other_radius)
                        .is_none_or(|(t, _)| t >= 1.0 - 1e-4)
                });
            if clear {
                request.autofire_aim = Some(position + velocity * 0.2);
            }
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn fire_weapons(
    mut commands: Commands,
    mut rng: ResMut<SimRng>,
    mut ids: ResMut<ProjectileIds>,
    rules: Option<Res<CombatRules>>,
    mut ships: Query<(Entity, &ShipBody, &mut ShipSystems, &Team, &mut FireRequest)>,
) {
    let beam_interval = rules.as_ref().map_or(0.1, |rules| {
        rules.beam_pulse_interval.max(alpha_sim::FIXED_DT)
    });
    for (owner, body, mut systems, team, mut request) in &mut ships {
        for module in &mut systems.modules {
            if !module.operational {
                continue;
            }
            let Some(weapon) = module.weapon.as_mut() else {
                continue;
            };
            let group_bit = 1_u8 << (weapon.group.saturating_sub(1).min(7));
            let manual = request.manual
                && (request.alpha_strike
                    || (request.trigger && request.selected_groups & group_bit != 0));
            let autofire = request.autofire_groups & group_bit != 0;
            if !manual && !autofire {
                continue;
            }
            let aim = if manual {
                request.aim
            } else {
                request.autofire_aim.or(request.aim)
            };
            let mount = module.mount.clone();
            let muzzle = body.state.pos + mount.offset.rotate(Vec2::from_angle(body.state.heading));
            let fixed_angle = wrap_angle(body.state.heading + mount.angle);
            if autofire
                && !manual
                && aim.is_some_and(|point| {
                    (point - muzzle).length() > weapon.spec.projectile.nominal_range()
                })
            {
                continue;
            }
            let desired_angle = aim.map_or(fixed_angle, |aim| (aim - muzzle).to_angle());
            let mut fire_angle = fixed_angle;
            let mut can_fire = true;

            if mount.mount_type == MountType::Turret {
                let Some(turn_rate) = weapon.spec.turret_turn_rate.filter(|rate| *rate > 0.0)
                else {
                    continue;
                };
                let desired_local = wrap_angle(desired_angle - body.state.heading);
                let relative = angle_difference(mount.angle, desired_local);
                let target_local =
                    wrap_angle(mount.angle + relative.clamp(-mount.arc(), mount.arc()));
                let error = angle_difference(weapon.current_angle, target_local);
                let step = turn_rate * alpha_sim::FIXED_DT;
                weapon.current_angle = wrap_angle(weapon.current_angle + error.clamp(-step, step));
                fire_angle = wrap_angle(body.state.heading + weapon.current_angle);
                can_fire = angle_difference(fire_angle, desired_angle).abs() <= 0.05;
            } else {
                weapon.current_angle = mount.angle;
                // AI/autofire must keep a hardpoint target in its narrow arc.
                if !request.manual
                    && angle_difference(fixed_angle, desired_angle).abs() > mount.arc()
                {
                    can_fire = false;
                }
            }

            if weapon.spec.projectile.kind == ProjectileKind::Beam {
                if !can_fire {
                    weapon.beam_timer = 0.0;
                    continue;
                }
                let Some(dps) = weapon.spec.beam_dps else {
                    continue;
                };
                weapon.beam_timer = (weapon.beam_timer - alpha_sim::FIXED_DT).max(0.0);
                if weapon.beam_timer > 0.0 {
                    continue;
                }
                weapon.beam_timer = beam_interval;
                commands.spawn((
                    Name::new("beam"),
                    Hitscan {
                        owner,
                        from: muzzle,
                        direction: Vec2::from_angle(fire_angle),
                        range: weapon.spec.projectile.nominal_range(),
                        damage: dps * beam_interval,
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
            while let Some(shot) = weapon.state.try_fire(&weapon.spec, fire_angle, &mut rng.0) {
                shots += 1;
                if shot.projectile.is_hitscan() {
                    let direction = shot.velocity.normalize_or_zero();
                    if direction.length_squared() <= f32::EPSILON {
                        break;
                    }
                    commands.spawn((
                        Name::new("hitscan"),
                        Hitscan {
                            owner,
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
                    let mut projectile = Projectile::from_shot(muzzle, &shot);
                    projectile.vel += body.state.vel;
                    commands.spawn((
                        Name::new("projectile"),
                        Bullet {
                            projectile,
                            prev: muzzle,
                            owner,
                            order: ids.next(),
                        },
                        Transform::from_xyz(muzzle.x, muzzle.y, 2.0),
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
        request.trigger = false;
        request.alpha_strike = false;
    }
}

fn resolve_hitscans(
    mut commands: Commands,
    mut impacts: MessageWriter<ProjectileImpact>,
    hitscans: Query<(Entity, &Hitscan)>,
    ships: Query<(Entity, &ShipBody, Option<&Health>)>,
) {
    for (entity, hitscan) in &hitscans {
        let to = hitscan.from + hitscan.direction * hitscan.range;
        let best = earliest_ship_hit(
            hitscan.from,
            to,
            hitscan.owner,
            0.0,
            ships.iter().map(|(entity, body, health)| {
                (
                    entity,
                    body.state.pos,
                    body.radius,
                    body.state.vel,
                    health.is_some_and(Health::is_destroyed),
                )
            }),
        );

        let (distance, end) = best.map_or((hitscan.range, to), |(t, _, point, _)| {
            (t * hitscan.range, point)
        });
        if let Some((_, target, point, _)) = best {
            impacts.write(ProjectileImpact {
                order: hitscan.order,
                target,
                point,
                damage: hitscan.damage * hitscan.projectile.damage_factor(distance),
                damage_type: hitscan.damage_type,
                impulse: Vec2::ZERO,
            });
        }
        spawn_beam_flash(&mut commands, hitscan.from, end);
        commands.entity(entity).despawn();
    }
}

fn spawn_beam_flash(commands: &mut Commands, from: Vec2, to: Vec2) {
    let delta = to - from;
    let length = delta.length();
    if length <= 0.1 {
        return;
    }
    commands.spawn((
        Name::new("beam flash"),
        BeamFlash { ttl: 0.08 },
        Sprite::from_color(Color::srgba(0.45, 0.95, 1.0, 0.8), Vec2::new(length, 1.5)),
        Transform::from_xyz(
            f32::midpoint(from.x, to.x),
            f32::midpoint(from.y, to.y),
            3.0,
        )
        .with_rotation(Quat::from_rotation_z(delta.to_angle())),
        DespawnOnExit(AppState::Combat),
    ));
}

#[allow(clippy::too_many_arguments)]
fn step_bullets(
    mut commands: Commands,
    arena: Option<Res<Arena>>,
    rules: Option<Res<CombatRules>>,
    mut bullets: Query<(Entity, &mut Bullet, &mut Transform)>,
    mut impacts: MessageWriter<ProjectileImpact>,
    ships: Query<(Entity, &ShipBody, Option<&Health>)>,
) {
    let rules = rules
        .as_ref()
        .map_or_else(CombatRules::default, |rules| **rules);
    for (entity, mut bullet, mut transform) in &mut bullets {
        let Some((from, to)) = bullet.projectile.step(alpha_sim::FIXED_DT) else {
            commands.entity(entity).despawn();
            continue;
        };
        bullet.prev = from;
        transform.translation = to.extend(2.0);

        if let Some(arena) = &arena
            && !arena.0.contains(to, 64.0)
        {
            commands.entity(entity).despawn();
            continue;
        }

        let best = earliest_ship_hit(
            from,
            to,
            bullet.owner,
            bullet.projectile.projectile.radius,
            ships.iter().map(|(entity, body, health)| {
                (
                    entity,
                    body.state.pos,
                    body.radius,
                    body.state.vel,
                    health.is_some_and(Health::is_destroyed),
                )
            }),
        );

        let Some((_, target, point, target_velocity)) = best else {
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
        });

        if let Some(blast_radius) = bullet.projectile.projectile.blast_radius
            && blast_radius > 0.0
        {
            for (ship, body, health) in &ships {
                if health.is_some_and(Health::is_destroyed) {
                    continue;
                }
                let delta = point - body.state.pos;
                let distance = delta.length();
                if distance > blast_radius {
                    continue;
                }
                let scale = (1.0 - distance / blast_radius).clamp(0.0, 1.0);
                if scale <= 0.0 {
                    continue;
                }
                let radial = if distance > 1e-4 {
                    (-delta) / distance
                } else {
                    Vec2::ZERO
                };
                let blast_point = if distance > 1e-4 {
                    body.state.pos + delta / distance * body.radius
                } else {
                    body.state.pos
                };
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
                });
            }
        }
        commands.entity(entity).despawn();
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_impacts(
    mut commands: Commands,
    mut fx: ResMut<FxRng>,
    mut next: ResMut<NextState<AppState>>,
    mut impacts: MessageReader<ProjectileImpact>,
    rules: Option<Res<CombatRules>>,
    mut ships: Query<(
        &mut ShipBody,
        &mut Health,
        &mut ShipSystems,
        Option<&PlayerShip>,
    )>,
) {
    let rules = rules
        .as_ref()
        .map_or_else(CombatRules::default, |rules| **rules);
    let mut ordered: Vec<ProjectileImpact> = impacts.read().cloned().collect();
    ordered.sort_by_key(|impact| (impact.order, impact.target.to_bits()));

    for impact in ordered {
        let Ok((mut body, mut health, mut systems, player)) = ships.get_mut(impact.target) else {
            continue;
        };
        if health.is_destroyed() {
            continue;
        }
        let local_impact =
            Vec2::from_angle(-body.state.heading).rotate(impact.point - body.state.pos);
        let result = health.resolve_hit_with_rules(
            local_impact,
            impact.damage,
            impact.damage_type,
            &rules.damage,
        );
        if impact.impulse.length_squared() > f32::EPSILON {
            body.apply_impulse(local_impact, impact.impulse);
        }

        if result.structure_damage > 0.0
            && let Some(index) = systems.nearest_module(local_impact, body.radius * 2.0)
        {
            let module_name = systems.modules[index].module.name.clone();
            let mount = systems.modules[index].mount.clone();
            let damage =
                result.structure_damage * rules.damage.profile(impact.damage_type).module_damage;
            let disabled_module = systems.modules[index].module.clone();
            if systems.damage_module(index, damage) {
                health.apply_disabled_module(&disabled_module);
                let module_pos =
                    body.state.pos + mount.offset.rotate(Vec2::from_angle(body.state.heading));
                info!("module destroyed: {module_name}");
                visuals::spawn_burst(
                    &mut commands,
                    &mut fx.0,
                    module_pos,
                    Color::srgb(1.0, 0.55, 0.2),
                    10,
                );
            }
        }

        if !result.ignored {
            let color = if result.newly_stripped {
                Color::srgb(1.0, 0.45, 0.2)
            } else {
                Color::srgb(1.0, 0.7, 0.3)
            };
            visuals::spawn_burst(&mut commands, &mut fx.0, impact.point, color, 4);
        }
        if result.destroyed {
            commands.entity(impact.target).despawn();
            if player.is_some() {
                next.set(AppState::Dead);
            }
        }
    }
}

fn update_beam_flashes(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut flashes: Query<(Entity, &mut BeamFlash, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (entity, mut flash, mut sprite) in &mut flashes {
        flash.ttl -= dt;
        if flash.ttl <= 0.0 {
            commands.entity(entity).despawn();
        } else {
            sprite.color = Color::srgba(0.45, 0.95, 1.0, (flash.ttl / 0.08) * 0.8);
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
    use alpha_sim::damage::Structure;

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
            Health {
                structure: Structure::new(hull),
                armor: Vec::new(),
            },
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
        let ships = vec![
            (owner, Vec2::ZERO, 5.0, Vec2::ZERO, false),
            (ally, Vec2::new(10.0, 0.0), 5.0, Vec2::ZERO, false),
            (enemy, Vec2::new(20.0, 0.0), 5.0, Vec2::ZERO, false),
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
    #[ignore = "manual performance budget check"]
    fn projectile_sweep_benchmark() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let mut ships = Vec::new();
        for index in 0_u16..40 {
            let entity = app.world_mut().spawn_empty().id();
            let x = f32::from(index % 8) * 100.0;
            let y = f32::from(index / 8) * 100.0;
            ships.push((entity, Vec2::new(x, y), 8.0, Vec2::ZERO, false));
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
                    radius: 10.0,
                    control: alpha_sim::flight::ControlInput::default(),
                },
                Team::Hostile,
                Health {
                    structure: Structure::new(100.0),
                    armor: Vec::new(),
                },
            ))
            .id();
        let player = app
            .world_mut()
            .spawn((
                ShipBody {
                    state: alpha_sim::flight::ShipState::default(),
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    radius: 10.0,
                    control: alpha_sim::flight::ControlInput::default(),
                },
                Team::Player,
                ShipSystems {
                    autofire_groups: 1,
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
        assert!(
            request.autofire_aim.is_some_and(|aim| aim.x > 0.0),
            "autofire should aim at the selected enemy"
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
