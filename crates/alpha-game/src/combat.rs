//! Firing, projectile flight, swept collision and hull damage.
//!
//! Hits use a swept segment test from the projectile's previous position, so a
//! 700 u/s shot cannot tunnel through a 7-unit hull at 60 Hz. Collision is
//! team-based: hostile shots only hurt the player, player shots only hurt
//! hostiles. Friendly fire is a later, data-driven decision.

use alpha_sim::collision::{closest_point_on_segment, segment_hits_circle};
use alpha_sim::combat::Projectile;
use alpha_sim::rng::Rng;
use bevy::prelude::*;

use crate::arena::Arena;
use crate::ship::{FireRequest, Health, PlayerShip, ShipBody, ShipSystems, Team};
use crate::state::{AppState, playing};
use crate::visuals;

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SimRng>()
            .add_systems(
                FixedUpdate,
                (
                    crate::collisions::ship_collisions.after(crate::flight::step_ships),
                    fire_weapons,
                    step_bullets,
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

#[derive(Component, Debug)]
pub struct Bullet {
    pub projectile: Projectile,
    pub prev: Vec2,
    pub team: Team,
}

fn fire_weapons(
    mut commands: Commands,
    mut rng: ResMut<SimRng>,
    mut ships: Query<(Entity, &ShipBody, &mut ShipSystems, &Team, &mut FireRequest)>,
) {
    for (ship, body, mut systems, team, mut request) in &mut ships {
        if !request.0 {
            continue;
        }
        request.0 = false;

        for module in &mut systems.modules {
            if !module.operational {
                continue;
            }
            let Some(weapon) = module.weapon.as_mut() else {
                continue;
            };
            let Some(shot) = weapon.state.try_fire(
                &weapon.spec,
                body.state.heading + module.mount.angle,
                &mut rng.0,
            ) else {
                continue;
            };

            let muzzle = body.state.pos
                + module
                    .mount
                    .offset
                    .rotate(Vec2::from_angle(body.state.heading));
            let projectile = Projectile {
                pos: muzzle,
                vel: shot.velocity + body.state.vel,
                damage: shot.damage,
                radius: shot.radius,
                ttl: shot.lifetime,
            };
            commands.spawn((
                Name::new("projectile"),
                Bullet {
                    projectile,
                    prev: muzzle,
                    team: *team,
                },
                Transform::from_xyz(muzzle.x, muzzle.y, 2.0),
                Sprite::from_color(team.bullet_color(), Vec2::splat(shot.radius * 2.0)),
                DespawnOnExit(AppState::Combat),
            ));
            debug!(?ship, weapon = %module.module.name, "fired");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn step_bullets(
    mut commands: Commands,
    mut rng: ResMut<SimRng>,
    arena: Option<Res<Arena>>,
    mut bullets: Query<(Entity, &mut Bullet, &mut Transform)>,
    ships: Query<(Entity, &ShipBody, &Team, Option<&PlayerShip>)>,
    mut health: Query<&mut Health>,
    mut systems: Query<&mut ShipSystems>,
    mut next: ResMut<NextState<AppState>>,
) {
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

        let mut hit = false;
        for (ship, body, team, player) in &ships {
            if !bullet.team.is_hostile_to(*team) {
                continue;
            }
            let Ok(mut health) = health.get_mut(ship) else {
                continue;
            };
            if health.hull.is_destroyed() {
                continue;
            }
            if !segment_hits_circle(
                from,
                to,
                body.state.pos,
                body.radius + bullet.projectile.radius,
            ) {
                continue;
            }

            let impact = closest_point_on_segment(from, to, body.state.pos);
            let local_impact =
                Vec2::from_angle(-body.state.heading).rotate(impact - body.state.pos);

            // Damage a system near the impact. Weapons and engines stop working
            // when their module is destroyed; the flight step reads the flag on
            // the next tick.
            if let Ok(mut systems) = systems.get_mut(ship)
                && let Some(index) = systems.nearest_module(local_impact, body.radius * 2.0)
            {
                let module_name = systems.modules[index].module.name.clone();
                let mount = systems.modules[index].mount.clone();
                if systems.damage_module(index, bullet.projectile.damage * 0.7) {
                    let module_pos =
                        body.state.pos + mount.offset.rotate(Vec2::from_angle(body.state.heading));
                    info!("module destroyed: {module_name}");
                    visuals::spawn_burst(
                        &mut commands,
                        &mut rng.0,
                        module_pos,
                        Color::srgb(1.0, 0.55, 0.2),
                        10,
                    );
                }
            }

            let outcome = health.hull.damage(bullet.projectile.damage);
            hit = true;
            if outcome != alpha_sim::combat::Damage::Ignored {
                visuals::spawn_burst(
                    &mut commands,
                    &mut rng.0,
                    impact,
                    Color::srgb(1.0, 0.7, 0.3),
                    4,
                );
            }
            if outcome == alpha_sim::combat::Damage::Destroyed {
                commands.entity(ship).despawn();
                if player.is_some() {
                    next.set(AppState::Dead);
                }
            }
            break;
        }

        if hit {
            commands.entity(entity).despawn();
        }
    }
}

fn check_outcome(
    player: Query<&Health, With<PlayerShip>>,
    ships: Query<(&Health, &Team), Without<PlayerShip>>,
    mut next: ResMut<NextState<AppState>>,
) {
    if player.iter().any(|health| health.hull.is_destroyed()) {
        return;
    }
    // Only hostile ships count; allies also have AiPilot.
    let hostiles_alive = ships
        .iter()
        .any(|(health, team)| *team == Team::Hostile && !health.hull.is_destroyed());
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
