//! Things that make motion readable: a parallax starfield, the arena border,
//! engine blocks and exhaust particles, short-lived debris, and the range and
//! arc of the selected weapons. All vector art, no textures yet.

use alpha_sim::rng::Rng;
use bevy::math::{Isometry2d, Rot2};
use bevy::prelude::*;

use crate::arena::Arena;
use crate::camera::CameraZoom;
use crate::fleet::Tactical;
use crate::flight::PilotInput;
use crate::ship::{PlayerShip, SelectedTarget, ShipBody, ShipSystems, Team, group_color};
use crate::state::{AppState, playing};

const STARFIELD_SIZE: f32 = 2800.0;
const STAR_COUNT: usize = 220;

pub struct VisualsPlugin;

impl Plugin for VisualsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FxRng>()
            .add_systems(OnEnter(AppState::Combat), spawn_starfield)
            .add_systems(
                Update,
                (
                    scroll_stars,
                    update_particles,
                    draw_arena,
                    draw_reticle,
                    draw_player_marker,
                    draw_selected_target,
                    draw_tactical_contacts,
                    draw_weapon_ranges,
                )
                    .run_if(in_state(AppState::Combat)),
            )
            .add_systems(Update, draw_engine_fx.run_if(playing));
    }
}

/// Visual-only randomness. Kept separate from the simulation RNG so effects
/// never change weapon spread or AI decisions.
#[derive(Resource)]
pub(crate) struct FxRng(pub(crate) Rng);

impl Default for FxRng {
    fn default() -> Self {
        Self(Rng::new(0xF1EE_5EED))
    }
}

#[derive(Component, Debug)]
struct Star {
    /// Position in the repeating starfield tile.
    base: Vec2,
    /// 0 = infinitely far (moves with the camera), 1 = fixed in the world.
    parallax: f32,
}

fn spawn_starfield(mut commands: Commands, mut rng: ResMut<FxRng>) {
    for index in 0..STAR_COUNT {
        let brightness = rng.0.range(0.25, 0.9);
        let size = rng.0.range(0.8, 2.4);
        let color = Color::srgba(brightness, brightness * 1.02, brightness * 1.15, 0.9);
        commands.spawn((
            Name::new(format!("star {index}")),
            Star {
                base: Vec2::new(
                    rng.0.range(0.0, STARFIELD_SIZE),
                    rng.0.range(0.0, STARFIELD_SIZE),
                ),
                parallax: rng.0.range(0.15, 0.85),
            },
            Transform::from_xyz(0.0, 0.0, -10.0),
            Sprite::from_color(color, Vec2::splat(size)),
            DespawnOnExit(AppState::Combat),
        ));
    }
}

/// Keep the repeating star tile centred on the camera. Stars with lower
/// parallax move less, which reads as distance.
fn scroll_stars(
    camera: Query<&Transform, With<Camera2d>>,
    mut stars: Query<(&Star, &mut Transform), Without<Camera2d>>,
) {
    let Ok(camera) = camera.single() else {
        return;
    };
    let camera = camera.translation.truncate();
    let size = Vec2::splat(STARFIELD_SIZE);
    let half = size * 0.5;

    for (star, mut transform) in &mut stars {
        let relative = (star.base - camera * (1.0 - star.parallax)).rem_euclid(size) - half;
        transform.translation = (camera + relative).extend(-10.0);
    }
}

#[derive(Component, Debug)]
pub struct Particle {
    velocity: Vec2,
    ttl: f32,
    max_ttl: f32,
    color: Color,
}

/// Spawn a burst of debris. Called on hits and deaths.
pub fn spawn_burst(
    commands: &mut Commands,
    rng: &mut Rng,
    position: Vec2,
    color: Color,
    count: usize,
) {
    for _ in 0..count {
        let ttl = rng.range(0.12, 0.4);
        let direction = Vec2::from_angle(rng.range(0.0, std::f32::consts::TAU));
        commands.spawn((
            Name::new("debris"),
            Particle {
                velocity: direction * rng.range(40.0, 260.0),
                ttl,
                max_ttl: ttl,
                color,
            },
            Transform::from_xyz(position.x, position.y, 3.0),
            Sprite::from_color(color, Vec2::splat(rng.range(1.5, 4.0))),
            DespawnOnExit(AppState::Combat),
        ));
    }
}

/// Primitive engine readout: a small outlined rectangle per thruster plus an
/// exhaust plume and particles proportional to the current input. Main drives
/// are big, manoeuvring thrusters are small; disabled engines disappear.
fn draw_engine_fx(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut fx: ResMut<FxRng>,
    ships: Query<(&Transform, &ShipBody, &ShipSystems, &Team)>,
    mut gizmos: Gizmos,
) {
    let dt = time.delta_secs();

    for (transform, body, systems, team) in &ships {
        let rotate = |local: Vec2| transform.rotation.mul_vec3(local.extend(0.0)).truncate();
        let base = team.bullet_color();

        for module in &systems.modules {
            let Some(index) = module.thruster else {
                continue;
            };
            if !module.operational {
                continue;
            }
            let Some(thruster) = body.params.thrusters.get(index) else {
                continue;
            };
            if !thruster.enabled {
                continue;
            }

            let mut amount = thruster.control.amount(body.control);
            if body.control.boost && thruster.control.fires_on_boost() {
                amount *= body.params.boost_multiplier;
            }
            let amount = amount.clamp(0.0, 1.5);

            let direction = rotate(thruster.direction).normalize_or_zero();
            if direction.length_squared() < 0.5 {
                continue;
            }
            let position = transform.translation.truncate() + rotate(thruster.offset);
            let length = (thruster.thrust.sqrt() * 0.35).clamp(4.0, 18.0);
            let width = (length * 0.45).clamp(2.0, 7.0);
            let angle = direction.to_angle();

            let block_color = if amount > 0.02 {
                base.with_alpha((0.35 + 0.55 * amount.min(1.0)).min(0.95))
            } else {
                Color::srgba(0.3, 0.35, 0.42, 0.55)
            };
            gizmos.rect_2d(
                Isometry2d::new(position - direction * (length * 0.5), Rot2::radians(angle)),
                Vec2::new(length, width),
                block_color,
            );

            if amount <= 0.02 {
                continue;
            }

            let plume = length * (0.5 + 1.3 * amount.min(1.0));
            let plume_center = position - direction * (length + plume * 0.5);
            gizmos.rect_2d(
                Isometry2d::new(plume_center, Rot2::radians(angle)),
                Vec2::new(plume, width * 0.55),
                base.with_alpha(0.08 + 0.25 * amount.min(1.0)),
            );

            let emission = (amount.min(1.0) * 28.0 * dt).clamp(0.0, 1.0);
            if !fx.0.chance(emission) {
                continue;
            }
            let tangent = direction.perp();
            let velocity = -direction * fx.0.range(60.0, 190.0)
                + tangent * fx.0.range(-28.0, 28.0)
                + body.state.vel * 0.2;
            let ttl = fx.0.range(0.10, 0.24);
            let color = base.with_alpha(0.9);
            commands.spawn((
                Name::new("engine exhaust"),
                Particle {
                    velocity,
                    ttl,
                    max_ttl: ttl,
                    color,
                },
                Transform::from_xyz(plume_center.x, plume_center.y, 3.0),
                Sprite::from_color(color, Vec2::splat(fx.0.range(0.8, 2.2))),
                DespawnOnExit(AppState::Combat),
            ));
        }
    }
}

fn update_particles(
    mut commands: Commands,
    time: Res<Time>,
    mut particles: Query<(Entity, &mut Particle, &mut Transform, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (entity, mut particle, mut transform, mut sprite) in &mut particles {
        particle.ttl -= dt;
        if particle.ttl <= 0.0 {
            commands.entity(entity).despawn();
            continue;
        }
        transform.translation += (particle.velocity * dt).extend(0.0);
        let alpha = (particle.ttl / particle.max_ttl).clamp(0.0, 1.0);
        sprite.color = particle.color.with_alpha(alpha);
    }
}

fn draw_selected_target(
    selected: Query<&SelectedTarget, With<PlayerShip>>,
    ships: Query<&ShipBody, Without<PlayerShip>>,
    mut gizmos: Gizmos,
) {
    let Ok(selected) = selected.single() else {
        return;
    };
    let Some(entity) = selected.entity else {
        return;
    };
    let Ok(body) = ships.get(entity) else {
        return;
    };
    gizmos.circle_2d(
        body.state.pos,
        body.radius() * 2.0,
        Color::srgba(0.74, 0.79, 0.84, 0.5),
    );
    gizmos.cross_2d(
        body.state.pos,
        body.radius() * 0.8,
        Color::srgba(0.74, 0.79, 0.84, 0.35),
    );
}

/// Zoom level from which contacts get rings, because hulls are only a few
/// pixels wide.
const CONTACT_ZOOM: f32 = 2.0;

fn camera_scale(camera: &Query<&Projection, With<Camera2d>>) -> f32 {
    match camera.single() {
        Ok(Projection::Orthographic(ortho)) => ortho.scale,
        _ => 1.0,
    }
}

/// Bigger contact rings in the tactical view and when zoomed far out.
fn draw_tactical_contacts(
    tactical: Res<Tactical>,
    zoom: Res<CameraZoom>,
    camera: Query<&Projection, With<Camera2d>>,
    ships: Query<(&ShipBody, &Team), Without<PlayerShip>>,
    mut gizmos: Gizmos,
) {
    if !tactical.active && zoom.0 < CONTACT_ZOOM {
        return;
    }
    let pixels = camera_scale(&camera);
    for (body, team) in &ships {
        let color = match team {
            Team::Player => Color::srgba(0.4, 0.85, 1.0, 0.8),
            Team::Hostile => Color::srgba(1.0, 0.4, 0.3, 0.8),
        };
        let (ring, cross) = if tactical.active {
            (64.0, 18.0)
        } else {
            ((10.0 * pixels).max(body.radius() * 1.6), 4.0 * pixels)
        };
        gizmos.circle_2d(body.state.pos, ring, color);
        gizmos.cross_2d(body.state.pos, cross, color);
    }
}

/// Range and arc of every working weapon in the selected fire groups: a small
/// fan at the ship shows the arc, a faint line at full range shows the reach,
/// and a short line shows where the weapon points. Weapons that would draw the
/// same arc are drawn once.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn draw_weapon_ranges(
    tactical: Res<Tactical>,
    camera: Query<&Projection, With<Camera2d>>,
    player: Query<(&ShipBody, &ShipSystems), With<PlayerShip>>,
    mut gizmos: Gizmos,
) {
    if tactical.active {
        return;
    }
    let Ok((body, systems)) = player.single() else {
        return;
    };
    let fan = 36.0 * camera_scale(&camera);
    let heading = Vec2::from_angle(body.state.heading);
    let mut drawn: Vec<(u8, i32, i32, i32)> = Vec::new();
    for module in &systems.modules {
        let Some(weapon) = &module.weapon else {
            continue;
        };
        let bit = 1_u8 << weapon.group.saturating_sub(1).min(7);
        if !module.operational || systems.selected_groups & bit == 0 {
            continue;
        }
        let range = weapon.spec.projectile.nominal_range();
        if range <= 0.0 {
            continue;
        }
        let muzzle = body.state.pos + module.mount.offset.rotate(heading);
        let facing = body.state.heading + module.mount.angle;
        let half_arc = module.mount.arc().clamp(0.0, std::f32::consts::PI);
        let color = group_color(weapon.group);

        let aim = Vec2::from_angle(body.state.heading + weapon.current_angle);
        gizmos.line_2d(muzzle, muzzle + aim * fan * 1.6, color.with_alpha(0.6));

        let key = (
            weapon.group,
            (module.mount.angle * 100.0).round() as i32,
            (half_arc * 100.0).round() as i32,
            range.round() as i32,
        );
        if drawn.contains(&key) {
            continue;
        }
        drawn.push(key);

        let arc = |radius: f32| {
            let steps = ((half_arc * 2.0 / 0.04).ceil() as usize).clamp(6, 160);
            (0..=steps).map(move |index| {
                let angle = facing - half_arc + 2.0 * half_arc * index as f32 / steps as f32;
                body.state.pos + Vec2::from_angle(angle) * radius
            })
        };
        gizmos.linestrip_2d(arc(range), color.with_alpha(0.3));
        let near = body.radius() + fan;
        if half_arc < std::f32::consts::PI - 1e-3 {
            let edges = [facing - half_arc, facing + half_arc]
                .map(|edge| body.state.pos + Vec2::from_angle(edge) * near);
            gizmos.linestrip_2d(
                std::iter::once(edges[0])
                    .chain(std::iter::once(body.state.pos))
                    .chain(std::iter::once(edges[1])),
                color.with_alpha(0.25),
            );
        }
        gizmos.linestrip_2d(arc(near), color.with_alpha(0.45));
    }
}

/// A thin ring around the ship the player is flying, so allies are easy to
/// tell apart from the player in a fleet fight.
fn draw_player_marker(
    tactical: Res<Tactical>,
    camera: Query<&Projection, With<Camera2d>>,
    player: Query<&ShipBody, With<PlayerShip>>,
    mut gizmos: Gizmos,
) {
    let Ok(body) = player.single() else {
        return;
    };
    if tactical.active {
        // At arena zoom the hull is tiny; mark the directly flown ship.
        gizmos.circle_2d(body.state.pos, 72.0, Color::srgba(0.85, 0.98, 1.0, 0.9));
        gizmos.cross_2d(body.state.pos, 22.0, Color::srgba(0.85, 0.98, 1.0, 0.9));
    } else {
        gizmos.circle_2d(
            body.state.pos,
            (body.radius() * 1.7).max(11.0 * camera_scale(&camera)),
            Color::srgba(0.8, 0.95, 1.0, 0.6),
        );
    }
}

/// Crosshair at the mouse position. The ship turns towards it.
fn draw_reticle(
    pilot: Res<PilotInput>,
    tactical: Res<Tactical>,
    paused: Res<crate::state::Paused>,
    mut gizmos: Gizmos,
) {
    if tactical.active || paused.0 {
        return;
    }
    let Some(cursor) = pilot.cursor else {
        return;
    };
    let color = Color::srgba(0.55, 0.95, 1.0, 0.75);
    gizmos.circle_2d(cursor, 9.0, color);
    gizmos.cross_2d(cursor, 6.0, color);
}

fn draw_arena(arena: Option<Res<Arena>>, mut gizmos: Gizmos) {
    if let Some(arena) = arena {
        let bounds = arena.0;
        gizmos.rect_2d(
            Isometry2d::IDENTITY,
            bounds.half_extents * 2.0,
            Color::srgba(0.25, 0.45, 0.7, 0.35),
        );
        // The soft border zone, so the push is visible before it happens.
        let inner = (bounds.half_extents - Vec2::splat(bounds.margin)).max(Vec2::ZERO) * 2.0;
        gizmos.rect_2d(
            Isometry2d::IDENTITY,
            inner,
            Color::srgba(0.25, 0.45, 0.7, 0.14),
        );
    }
}
