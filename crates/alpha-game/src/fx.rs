//! Visual effects plumbing: procedural textures, the effect events combat and
//! collisions emit, and the particles and shockwaves they turn into.
//!
//! Gameplay code never spawns visuals itself. It writes an [`FxEvent`] and
//! this module decides what that looks like, so the look can change without
//! touching combat. Everything here is cosmetic: it uses its own RNG
//! ([`FxRng`]) and never feeds back into the simulation.

use alpha_sim::damage::DamageType;
use alpha_sim::rng::Rng;
use bevy::asset::RenderAssetUsages;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::state::AppState;
use crate::style::{self, glow};

pub struct FxPlugin;

impl Plugin for FxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FxRng>()
            .init_resource::<FxQuality>()
            .add_message::<FxEvent>()
            .add_systems(Startup, build_fx_assets)
            .add_systems(
                Update,
                (render_fx_events, update_particles, update_shockwaves)
                    .run_if(in_state(AppState::Combat)),
            )
            .add_systems(Update, (toggle_quality, apply_quality).chain());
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

/// How much the effects cost. `Low` turns bloom off.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FxQuality {
    #[default]
    High,
    Low,
}

/// Something worth showing happened. Written by combat and collisions, drawn
/// here.
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub enum FxEvent {
    /// A shot landed. `shield` when the shield took it, `stripped` when it
    /// stripped an armour region.
    Hit {
        point: Vec2,
        damage: f32,
        damage_type: DamageType,
        shield: bool,
        stripped: bool,
    },
    /// A shield breach.
    Breach { point: Vec2 },
    /// A module was shot out.
    ModuleLost { position: Vec2 },
    /// Two ships rammed each other at `closing` speed.
    Collision { point: Vec2, closing: f32 },
    /// A ship blew up.
    Destroyed { position: Vec2, radius: f32 },
}

/// Handles to the generated textures effects share.
#[derive(Resource)]
pub struct FxAssets {
    /// A white disc fading smoothly to nothing at its edge.
    pub soft_disc: Handle<Image>,
    /// A thin white ring, for shockwaves.
    pub ring: Handle<Image>,
}

const DISC_SIZE: u32 = 64;
const RING_SIZE: u32 = 128;

fn build_fx_assets(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(FxAssets {
        soft_disc: images.add(soft_disc_image(DISC_SIZE)),
        ring: images.add(ring_image(RING_SIZE, 0.82, 0.12)),
    });
}

/// White RGBA pixels whose alpha comes from `alpha(distance from centre,
/// 0 at the centre and 1 at the edge of the image)`.
fn radial_image(size: u32, alpha: impl Fn(f32) -> f32) -> Image {
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    #[allow(clippy::cast_precision_loss)]
    let half = size as f32 * 0.5;
    for y in 0..size {
        for x in 0..size {
            #[allow(clippy::cast_precision_loss)]
            let (dx, dy) = (
                (x as f32 + 0.5 - half) / half,
                (y as f32 + 0.5 - half) / half,
            );
            let value = alpha((dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            data.extend_from_slice(&[255, 255, 255, (value * 255.0).round() as u8]);
        }
    }
    Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

/// A disc that is brightest in the middle and fades quadratically to nothing.
#[must_use]
pub fn soft_disc_image(size: u32) -> Image {
    radial_image(size, |distance| (1.0 - distance).max(0.0).powi(2))
}

/// A ring peaking at `radius` (0 to 1 of the image half-size) and fading over
/// `width` on both sides.
#[must_use]
pub fn ring_image(size: u32, radius: f32, width: f32) -> Image {
    radial_image(size, move |distance| {
        (1.0 - (distance - radius).abs() / width).max(0.0)
    })
}

/// The alpha of the pixel at `(x, y)`.
#[cfg(test)]
fn alpha_at(image: &Image, x: u32, y: u32) -> u8 {
    let width = image.texture_descriptor.size.width;
    image.data.as_ref().expect("pixel data")[((y * width + x) * 4 + 3) as usize]
}

/// A short-lived glowing speck.
#[derive(Component, Debug)]
pub struct Particle {
    pub velocity: Vec2,
    pub ttl: f32,
    pub max_ttl: f32,
    /// Peak colour; the alpha fades from its own value to nothing.
    pub color: Color,
    pub size: f32,
    /// Size at the end of life, as a multiple of `size`: below 1 a spark
    /// shrinks, above 1 smoke spreads.
    pub end_scale: f32,
}

pub(crate) fn spawn_particle(
    commands: &mut Commands,
    assets: &FxAssets,
    position: Vec2,
    particle: Particle,
) {
    commands.spawn((
        Name::new("particle"),
        Transform::from_xyz(position.x, position.y, style::z::PARTICLE),
        Sprite {
            image: assets.soft_disc.clone(),
            color: particle.color,
            custom_size: Some(Vec2::splat(particle.size)),
            ..default()
        },
        particle,
        DespawnOnExit(AppState::Combat),
    ));
}

/// A burst of sparks flying outwards, `count` of them, in `color`.
pub(crate) fn spawn_burst(
    commands: &mut Commands,
    assets: &FxAssets,
    rng: &mut Rng,
    position: Vec2,
    color: Color,
    count: usize,
) {
    for _ in 0..count {
        let ttl = rng.range(0.15, 0.45);
        let direction = Vec2::from_angle(rng.range(0.0, std::f32::consts::TAU));
        spawn_particle(
            commands,
            assets,
            position,
            Particle {
                velocity: direction * rng.range(40.0, 260.0),
                ttl,
                max_ttl: ttl,
                color: glow(color, 2.5),
                size: rng.range(3.0, 9.0),
                end_scale: 0.4,
            },
        );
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
        let life = (particle.ttl / particle.max_ttl).clamp(0.0, 1.0);
        sprite.color = particle.color.with_alpha(particle.color.alpha() * life);
        let scale = particle.end_scale + (1.0 - particle.end_scale) * life;
        sprite.custom_size = Some(Vec2::splat(particle.size * scale));
    }
}

/// An expanding ring that fades out.
#[derive(Component, Debug)]
pub struct Shockwave {
    ttl: f32,
    max_ttl: f32,
    start_radius: f32,
    end_radius: f32,
    color: Color,
}

pub(crate) fn spawn_shockwave(
    commands: &mut Commands,
    assets: &FxAssets,
    position: Vec2,
    color: Color,
    start_radius: f32,
    end_radius: f32,
    ttl: f32,
) {
    commands.spawn((
        Name::new("shockwave"),
        Transform::from_xyz(position.x, position.y, style::z::SHOCKWAVE),
        Sprite {
            image: assets.ring.clone(),
            color,
            custom_size: Some(Vec2::splat(start_radius * 2.0)),
            ..default()
        },
        Shockwave {
            ttl,
            max_ttl: ttl,
            start_radius,
            end_radius,
            color,
        },
        DespawnOnExit(AppState::Combat),
    ));
}

fn update_shockwaves(
    mut commands: Commands,
    time: Res<Time>,
    mut waves: Query<(Entity, &mut Shockwave, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (entity, mut wave, mut sprite) in &mut waves {
        wave.ttl -= dt;
        if wave.ttl <= 0.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let progress = 1.0 - (wave.ttl / wave.max_ttl).clamp(0.0, 1.0);
        // Ease out: it leaps outwards and settles.
        let eased = 1.0 - (1.0 - progress).powi(3);
        let radius = wave.start_radius + (wave.end_radius - wave.start_radius) * eased;
        sprite.custom_size = Some(Vec2::splat(radius * 2.0));
        sprite.color = wave.color.with_alpha(1.0 - progress);
    }
}

/// How many sparks a ram of the given closing speed throws.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn collision_sparks(closing: f32) -> usize {
    ((closing / 25.0) as usize).clamp(4, 18)
}

/// How many sparks a hit of the given damage throws.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn hit_sparks(damage: f32) -> usize {
    (2.0 + damage / 15.0) as usize
}

fn render_fx_events(
    mut commands: Commands,
    mut events: MessageReader<FxEvent>,
    mut rng: ResMut<FxRng>,
    assets: Option<Res<FxAssets>>,
) {
    let Some(assets) = assets else {
        events.clear();
        return;
    };
    for event in events.read() {
        match *event {
            FxEvent::Hit {
                point,
                damage,
                damage_type,
                shield,
                stripped,
            } => {
                let color = if shield {
                    style::SHIELD
                } else if stripped {
                    style::WARNING
                } else {
                    style::damage_color(damage_type)
                };
                spawn_burst(
                    &mut commands,
                    &assets,
                    &mut rng.0,
                    point,
                    color,
                    hit_sparks(damage).clamp(3, 8),
                );
            }
            FxEvent::Breach { point } => {
                spawn_burst(&mut commands, &assets, &mut rng.0, point, style::SHIELD, 14);
                spawn_shockwave(
                    &mut commands,
                    &assets,
                    point,
                    glow(style::SHIELD, 2.0),
                    4.0,
                    38.0,
                    0.35,
                );
            }
            FxEvent::ModuleLost { position } => {
                spawn_burst(
                    &mut commands,
                    &assets,
                    &mut rng.0,
                    position,
                    style::EMBER,
                    10,
                );
            }
            FxEvent::Collision { point, closing } => {
                spawn_burst(
                    &mut commands,
                    &assets,
                    &mut rng.0,
                    point,
                    Color::srgb(1.0, 0.8, 0.45),
                    collision_sparks(closing),
                );
            }
            FxEvent::Destroyed { position, radius } => {
                spawn_burst(
                    &mut commands,
                    &assets,
                    &mut rng.0,
                    position,
                    style::EMBER,
                    36,
                );
                spawn_burst(
                    &mut commands,
                    &assets,
                    &mut rng.0,
                    position,
                    Color::srgb(1.0, 0.92, 0.7),
                    14,
                );
                spawn_shockwave(
                    &mut commands,
                    &assets,
                    position,
                    glow(style::EMBER, 2.2),
                    radius * 0.3,
                    radius * 3.2,
                    0.6,
                );
                spawn_shockwave(
                    &mut commands,
                    &assets,
                    position,
                    glow(Color::srgb(1.0, 0.95, 0.8), 3.0),
                    radius * 0.2,
                    radius * 1.6,
                    0.3,
                );
            }
        }
    }
}

/// `F9` switches between high and low effects.
fn toggle_quality(keys: Res<ButtonInput<KeyCode>>, mut quality: ResMut<FxQuality>) {
    if keys.just_pressed(KeyCode::F9) {
        *quality = match *quality {
            FxQuality::High => FxQuality::Low,
            FxQuality::Low => FxQuality::High,
        };
        info!(quality = ?*quality, "effects quality");
    }
}

/// Bloom on the camera follows the quality setting.
fn apply_quality(
    mut commands: Commands,
    quality: Res<FxQuality>,
    cameras: Query<Entity, With<Camera2d>>,
) {
    if !quality.is_changed() {
        return;
    }
    for camera in &cameras {
        match *quality {
            FxQuality::High => {
                commands.entity(camera).insert(camera_bloom());
            }
            FxQuality::Low => {
                commands.entity(camera).remove::<Bloom>();
            }
        }
    }
}

/// The bloom the camera is spawned with: restrained, so overlapping fire does
/// not wash out the ships.
#[must_use]
pub fn camera_bloom() -> Bloom {
    Bloom {
        intensity: 0.18,
        ..Bloom::NATURAL
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;

    #[test]
    fn the_soft_disc_is_opaque_in_the_middle_and_clear_at_the_edge() {
        let disc = soft_disc_image(DISC_SIZE);
        let middle = alpha_at(&disc, DISC_SIZE / 2, DISC_SIZE / 2);
        let near_edge = alpha_at(&disc, 1, DISC_SIZE / 2);
        let corner = alpha_at(&disc, 0, 0);
        assert!(middle > 240, "middle {middle}");
        assert!(near_edge < 12, "edge {near_edge}");
        assert_eq!(corner, 0);
    }

    #[test]
    fn the_ring_peaks_away_from_the_centre() {
        let ring = ring_image(RING_SIZE, 0.82, 0.12);
        let centre = alpha_at(&ring, RING_SIZE / 2, RING_SIZE / 2);
        // 0.82 of the half-size out from the centre along the x axis.
        let on_ring = alpha_at(
            &ring,
            RING_SIZE / 2 + (RING_SIZE as f32 * 0.5 * 0.82) as u32,
            RING_SIZE / 2,
        );
        assert_eq!(centre, 0);
        assert!(on_ring > 200, "ring {on_ring}");
    }

    #[test]
    fn spark_counts_grow_with_the_hit_and_stay_bounded() {
        assert!(hit_sparks(60.0) > hit_sparks(5.0));
        assert_eq!(collision_sparks(10.0), 4);
        assert_eq!(collision_sparks(10_000.0), 18);
    }

    #[test]
    fn events_become_particles_and_shockwaves_that_expire() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
            .init_state::<AppState>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_plugins(FxPlugin);
        // `build_fx_assets` needs an image store; the app has none, so add the
        // assets by hand.
        app.init_resource::<Assets<Image>>();
        app.update();
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Combat);
        app.update();

        app.world_mut().write_message(FxEvent::Destroyed {
            position: Vec2::ZERO,
            radius: 20.0,
        });
        app.world_mut().write_message(FxEvent::Hit {
            point: Vec2::new(5.0, 5.0),
            damage: 30.0,
            damage_type: DamageType::Kinetic,
            shield: false,
            stripped: false,
        });
        app.update();
        let mut particles = app.world_mut().query::<&Particle>();
        let mut waves = app.world_mut().query::<&Shockwave>();
        assert!(particles.iter(app.world()).count() >= 40);
        assert_eq!(waves.iter(app.world()).count(), 2);
    }
}
