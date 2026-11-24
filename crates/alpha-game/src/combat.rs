//! Firing, projectile flight, swept collision and hull damage.
//!
//! Hits use a swept segment test from the projectile's previous position, so a
//! 700 u/s shot cannot tunnel through a 7-unit hull at 60 Hz. Collision is
//! team-based: hostile shots only hurt the player, player shots only hurt
//! hostiles. Friendly fire is a later, data-driven decision.

use alpha_sim::collision::segment_circle_entry;
use alpha_sim::combat::Projectile;
use alpha_sim::rng::Rng;
use bevy::prelude::*;

use crate::arena::{Arena, Encounter};
use crate::content::CombatRules;
use crate::ship::{FireRequest, Health, PlayerShip, ShipBody, ShipSystems, Team};
use crate::state::{AppState, playing};
use crate::visuals::{self, FxRng};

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
            let mut projectile = Projectile::from_shot(muzzle, &shot);
            projectile.vel += body.state.vel;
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
    mut fx: ResMut<FxRng>,
    arena: Option<Res<Arena>>,
    mut bullets: Query<(Entity, &mut Bullet, &mut Transform)>,
    rules: Option<Res<CombatRules>>,
    ships: Query<(Entity, &ShipBody, &Team, Option<&PlayerShip>)>,
    mut health: Query<&mut Health>,
    mut systems: Query<&mut ShipSystems>,
    mut next: ResMut<NextState<AppState>>,
) {
    let rules = rules
        .as_ref()
        .map_or_else(alpha_sim::damage::DamageRules::default, |rules| rules.0);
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
            if health.is_destroyed() {
                continue;
            }
            let Some((_, impact)) = segment_circle_entry(
                from,
                to,
                body.state.pos,
                body.radius + bullet.projectile.radius,
            ) else {
                continue;
            };

            let local_impact =
                Vec2::from_angle(-body.state.heading).rotate(impact - body.state.pos);
            let damage_type = bullet.projectile.damage_type;
            let result = health.resolve_hit_with_rules(
                local_impact,
                bullet.projectile.damage,
                damage_type,
                &rules,
            );

            // Only damage that reaches structure can hurt an internal system.
            if result.structure_damage > 0.0
                && let Ok(mut systems) = systems.get_mut(ship)
                && let Some(index) = systems.nearest_module(local_impact, body.radius * 2.0)
            {
                let module_name = systems.modules[index].module.name.clone();
                let mount = systems.modules[index].mount.clone();
                let damage = result.structure_damage * rules.profile(damage_type).module_damage;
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

            hit = true;
            if !result.ignored {
                let color = if result.newly_stripped {
                    Color::srgb(1.0, 0.45, 0.2)
                } else {
                    Color::srgb(1.0, 0.7, 0.3)
                };
                visuals::spawn_burst(&mut commands, &mut fx.0, impact, color, 4);
            }
            if result.destroyed {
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
