//! How projectiles look in flight: glowing streaks that point the way they
//! travel, and exhaust trails behind rockets and torpedoes.
//!
//! The simulation owns the `Bullet`; this only dresses its sprite and reads its
//! velocity.

use alpha_sim::combat::{ProjectileKind, ProjectileSpec};
use bevy::prelude::*;
use bevy::sprite::Anchor;

use crate::combat::Bullet;
use crate::render::fx::{FxAssets, FxBudget, FxRng, Particle, spawn_particle};
use crate::render::style::glow;
use crate::ship::Team;
use crate::state::AppState;

pub struct ProjectileFxPlugin;

impl Plugin for ProjectileFxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (dress_projectiles, orient_projectiles, emit_trails)
                .chain()
                .run_if(in_state(AppState::Combat)),
        );
    }
}

/// What a projectile looks like.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectileLook {
    /// Length and width of the streak, in world units.
    pub length: f32,
    pub width: f32,
    pub color: Color,
    /// Size and colour of the exhaust trail, for rockets.
    pub trail: Option<(f32, Color)>,
}

/// The look of a projectile of this kind fired by `team`: rounds glow in the
/// firing team's colour, rockets and torpedoes burn hot and leave a trail.
#[must_use]
pub fn projectile_look(spec: &ProjectileSpec, team: Team) -> ProjectileLook {
    let warm = Color::srgb(1.0, 0.7, 0.35);
    if spec.kind == ProjectileKind::Rocket {
        let torpedo = spec.radius >= 7.0 || spec.blast_radius.is_some_and(|radius| radius >= 100.0);
        let (length, width) = if torpedo { (26.0, 13.0) } else { (16.0, 8.0) };
        ProjectileLook {
            length,
            width,
            color: glow(warm, 2.4),
            trail: Some((width * 0.7, glow(warm, 1.6).with_alpha(0.55))),
        }
    } else {
        let point_defence = spec.anti_projectile;
        let heavy = spec.radius >= 6.0;
        let length = (spec.speed * 0.03).clamp(8.0, 34.0) * if heavy { 1.4 } else { 1.0 };
        let width = if point_defence {
            2.5
        } else {
            (spec.radius * 2.0).clamp(3.0, 12.0)
        };
        ProjectileLook {
            length,
            width,
            color: glow(team.bullet_color(), if heavy { 3.0 } else { 2.0 }),
            trail: None,
        }
    }
}

/// Replace the plain square sprite of a new projectile with its streak. The
/// head of the streak sits on the projectile's position.
fn dress_projectiles(
    mut commands: Commands,
    assets: Option<Res<FxAssets>>,
    bullets: Query<(Entity, &Bullet), Added<Bullet>>,
) {
    let Some(assets) = assets else {
        return;
    };
    for (entity, bullet) in &bullets {
        let look = projectile_look(&bullet.projectile.projectile, bullet.team);
        commands.entity(entity).insert((
            Sprite {
                image: assets.streak.clone(),
                color: look.color,
                custom_size: Some(Vec2::new(look.length, look.width)),
                ..default()
            },
            Anchor::CENTER_RIGHT,
        ));
    }
}

/// Point the streak along the way the projectile is moving.
fn orient_projectiles(mut bullets: Query<(&Bullet, &mut Transform)>) {
    for (bullet, mut transform) in &mut bullets {
        let velocity = bullet.projectile.vel;
        if velocity.length_squared() > 1e-4 {
            transform.rotation = Quat::from_rotation_z(velocity.to_angle());
        }
    }
}

/// Exhaust behind rockets and torpedoes.
fn emit_trails(
    mut commands: Commands,
    assets: Option<Res<FxAssets>>,
    budget: Res<FxBudget>,
    mut rng: ResMut<FxRng>,
    bullets: Query<(&Bullet, &Transform)>,
) {
    let Some(assets) = assets else {
        return;
    };
    let mut room = budget.room();
    for (bullet, transform) in &bullets {
        if room == 0 {
            break;
        }
        let look = projectile_look(&bullet.projectile.projectile, bullet.team);
        let Some((size, color)) = look.trail else {
            continue;
        };
        // Rockets burn only while they have fuel.
        if bullet
            .projectile
            .projectile
            .thrust
            .is_some_and(|fuel| bullet.projectile.age > fuel.fuel_time)
        {
            continue;
        }
        room -= 1;
        let ttl = rng.0.range(0.3, 0.5);
        let drift =
            Vec2::from_angle(rng.0.range(0.0, std::f32::consts::TAU)) * rng.0.range(2.0, 10.0);
        spawn_particle(
            &mut commands,
            &assets,
            transform.translation.truncate(),
            Particle {
                velocity: -bullet.projectile.vel * 0.04 + drift,
                ttl,
                max_ttl: ttl,
                color,
                size,
                end_scale: 0.3,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_sim::combat::{Projectile, Shot};
    use alpha_sim::damage::DamageType;

    fn rocket(radius: f32, blast: Option<f32>) -> ProjectileSpec {
        ProjectileSpec {
            kind: ProjectileKind::Rocket,
            radius,
            blast_radius: blast,
            ..Default::default()
        }
    }

    #[test]
    fn rockets_burn_and_trail_and_torpedoes_are_bigger() {
        let team = Team::Player;
        let rocket_look = projectile_look(&rocket(5.0, Some(60.0)), team);
        let torpedo_look = projectile_look(&rocket(8.0, Some(120.0)), team);
        assert!(rocket_look.trail.is_some() && torpedo_look.trail.is_some());
        assert!(torpedo_look.length > rocket_look.length);
        assert!(torpedo_look.width > rocket_look.width);
    }

    #[test]
    fn rounds_glow_in_their_team_colour_and_fast_ones_are_longer() {
        let slow = ProjectileSpec {
            speed: 300.0,
            ..Default::default()
        };
        let fast = ProjectileSpec {
            speed: 1200.0,
            ..Default::default()
        };
        let player = projectile_look(&slow, Team::Player);
        let hostile = projectile_look(&slow, Team::Hostile);
        assert_ne!(player.color.to_linear(), hostile.color.to_linear());
        assert!(projectile_look(&fast, Team::Player).length > player.length);
        assert!(player.trail.is_none());
    }

    #[test]
    fn point_defence_rounds_are_slim_and_heavy_slugs_are_long_and_bright() {
        let pd = ProjectileSpec {
            anti_projectile: true,
            ..Default::default()
        };
        let slug = ProjectileSpec {
            radius: 8.0,
            speed: 1200.0,
            ..Default::default()
        };
        let pd_look = projectile_look(&pd, Team::Player);
        let slug_look = projectile_look(&slug, Team::Player);
        assert!(pd_look.width < 3.0);
        assert!(slug_look.length > 34.0);
        assert!(slug_look.color.to_linear().blue > pd_look.color.to_linear().blue);
    }

    #[test]
    fn a_new_projectile_gets_a_streak_that_points_along_its_velocity() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
            .init_state::<AppState>()
            .init_resource::<FxBudget>()
            .init_resource::<FxRng>()
            .init_resource::<Assets<Image>>()
            .add_plugins(ProjectileFxPlugin);
        app.world_mut().insert_resource(FxAssets {
            soft_disc: Handle::default(),
            ring: Handle::default(),
            streak: Handle::default(),
            beam: Handle::default(),
            nebula: [Handle::default(), Handle::default()],
            vignette: Handle::default(),
        });
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Combat);
        app.update();

        let shot = Shot {
            velocity: Vec2::new(0.0, 500.0),
            damage: 10.0,
            damage_type: DamageType::Kinetic,
            projectile: ProjectileSpec::default(),
        };
        let bullet = app
            .world_mut()
            .spawn((
                Bullet {
                    projectile: Projectile::from_shot(Vec2::ZERO, &shot),
                    prev: Vec2::ZERO,
                    owner: Entity::PLACEHOLDER,
                    team: Team::Player,
                    order: 0,
                    selected_target: None,
                    target: None,
                    seeker_failed: false,
                },
                Transform::default(),
                Sprite::default(),
            ))
            .id();
        app.update();

        let sprite = app.world().get::<Sprite>(bullet).unwrap();
        let size = sprite.custom_size.expect("a streak has a size");
        assert!(size.x > size.y, "longer than wide");
        let transform = app.world().get::<Transform>(bullet).unwrap();
        // Heading +Y: the streak's +X head is rotated a quarter turn.
        let head = transform.rotation.mul_vec3(Vec3::X).truncate();
        assert!(
            head.distance(Vec2::Y) < 1e-4,
            "head points along the velocity"
        );
        assert!(app.world().get::<Anchor>(bullet).is_some());
    }
}
