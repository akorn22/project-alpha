//! Visual effects plumbing: procedural textures, the effect events combat and
//! collisions emit, and the flashes, sparks, beams and shockwaves they turn
//! into.
//!
//! Gameplay code never spawns visuals itself. It writes an [`FxEvent`] and
//! this module decides what that looks like, so the look can change without
//! touching combat. Everything here is cosmetic: it uses its own RNG
//! ([`FxRng`]) and never feeds back into the simulation.

use alpha_sim::damage::DamageType;
use alpha_sim::rng::Rng;
use bevy::asset::RenderAssetUsages;
use bevy::color::Mix;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::ship::Team;
use crate::state::AppState;
use crate::style::{self, glow};

pub struct FxPlugin;

impl Plugin for FxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FxRng>()
            .init_resource::<FxQuality>()
            .init_resource::<FxBudget>()
            .add_message::<FxEvent>()
            .add_systems(Startup, build_fx_assets)
            .add_systems(
                Update,
                (
                    count_particles,
                    render_fx_events,
                    update_particles,
                    update_shockwaves,
                    update_fading,
                )
                    .chain()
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

/// How much the effects cost. `Low` turns bloom off and thins the sparks.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FxQuality {
    #[default]
    High,
    Low,
}

impl FxQuality {
    /// Most live particles at once.
    fn particle_cap(self) -> usize {
        match self {
            FxQuality::High => 900,
            FxQuality::Low => 250,
        }
    }

    /// Share of the sparks an effect asks for that is actually spawned.
    fn spark_share(self) -> f32 {
        match self {
            FxQuality::High => 1.0,
            FxQuality::Low => 0.5,
        }
    }
}

/// How many particles are alive, so effects can stop adding more.
#[derive(Resource, Debug, Default)]
pub struct FxBudget {
    pub live: usize,
    pub cap: usize,
}

impl FxBudget {
    /// How many more particles may be spawned this frame.
    #[must_use]
    pub fn room(&self) -> usize {
        self.cap.saturating_sub(self.live)
    }
}

fn count_particles(
    quality: Res<FxQuality>,
    particles: Query<(), With<Particle>>,
    mut budget: ResMut<FxBudget>,
) {
    budget.live = particles.iter().count();
    budget.cap = quality.particle_cap();
}

/// Something worth showing happened. Written by combat and collisions, drawn
/// here.
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub enum FxEvent {
    /// A shot landed. `direction` is the way it was travelling (zero when
    /// unknown), `shield` when the shield took it, `stripped` when it stripped
    /// an armour region, `player` when the ship hit is the one being flown, and
    /// `target` is the ship that was hit.
    Hit {
        target: Entity,
        point: Vec2,
        direction: Vec2,
        damage: f32,
        damage_type: DamageType,
        shield: bool,
        stripped: bool,
        player: bool,
    },
    /// A weapon fired from `position` along `direction`.
    Muzzle {
        position: Vec2,
        direction: Vec2,
        team: Team,
        heavy: bool,
    },
    /// A beam or hitscan bolt from `from` to `to`. `thick` for beams, `ion`
    /// for ion weapons, `hit` when it struck something at `to`.
    Beam {
        from: Vec2,
        to: Vec2,
        team: Team,
        thick: bool,
        ion: bool,
        hit: bool,
    },
    /// A warhead went off, with a blast of `radius`.
    Blast { point: Vec2, radius: f32 },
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
    /// A streak whose head is on the right (+x): bright, rounded, with a tail
    /// fading to the left.
    pub streak: Handle<Image>,
    /// A band that is brightest along the middle, the same all along its
    /// length: the cross-section of a beam.
    pub beam: Handle<Image>,
    /// Soft clouds of gas for the backdrop, fading to nothing at the edge.
    pub nebula: [Handle<Image>; 2],
    /// Transparent in the middle and dark towards the corners.
    pub vignette: Handle<Image>,
}

const DISC_SIZE: u32 = 64;
const RING_SIZE: u32 = 128;

fn build_fx_assets(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(FxAssets {
        soft_disc: images.add(soft_disc_image(DISC_SIZE)),
        ring: images.add(ring_image(RING_SIZE, 0.82, 0.12)),
        streak: images.add(streak_image(64, 16)),
        beam: images.add(beam_image(8, 32)),
        nebula: [
            images.add(nebula_image(192, 3)),
            images.add(nebula_image(192, 11)),
        ],
        vignette: images.add(vignette_image(128)),
    });
}

fn white_image(width: u32, height: u32, data: Vec<u8>) -> Image {
    Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn alpha_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// White RGBA pixels whose alpha comes from `alpha(u, v)`, with `u` from 0 at
/// the left to 1 at the right and `v` from -1 at the top to 1 at the bottom.
#[allow(clippy::cast_precision_loss)]
fn alpha_image(width: u32, height: u32, alpha: impl Fn(f32, f32) -> f32) -> Image {
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let u = (x as f32 + 0.5) / width as f32;
            let v = ((y as f32 + 0.5) / height as f32) * 2.0 - 1.0;
            data.extend_from_slice(&[255, 255, 255, alpha_byte(alpha(u, v))]);
        }
    }
    white_image(width, height, data)
}

/// White RGBA pixels whose alpha comes from `alpha(distance from centre,
/// 0 at the centre and 1 at the edge of the image)`.
fn radial_image(size: u32, alpha: impl Fn(f32) -> f32) -> Image {
    alpha_image(size, size, |u, v| {
        let x = u * 2.0 - 1.0;
        alpha((x * x + v * v).sqrt())
    })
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

/// A streak with its head on the right: the brightness builds along its length
/// and the tip is rounded off.
#[must_use]
pub fn streak_image(width: u32, height: u32) -> Image {
    alpha_image(width, height, |u, v| {
        let along = u.powf(1.6);
        let tip = ((1.0 - u) / 0.12).clamp(0.0, 1.0).sqrt();
        along * tip * (1.0 - v.abs()).powf(1.5)
    })
}

/// A band, bright along its middle, constant along its length.
#[must_use]
pub fn beam_image(width: u32, height: u32) -> Image {
    alpha_image(width, height, |_, v| (1.0 - v.abs()).powi(2))
}

/// A deterministic pseudo-random value in `0.0..1.0` for a lattice point.
fn lattice(x: i32, y: i32, seed: u32) -> f32 {
    let mut hash = x.cast_unsigned().wrapping_mul(0x9E37_79B1)
        ^ y.cast_unsigned().wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    hash ^= hash >> 15;
    hash = hash.wrapping_mul(0x2C1B_3C6D);
    hash ^= hash >> 12;
    hash = hash.wrapping_mul(0x297A_2D39);
    hash ^= hash >> 15;
    #[allow(clippy::cast_precision_loss)]
    let value = (hash >> 8) as f32 / (1_u32 << 24) as f32;
    value
}

/// Smooth value noise: lattice values blended with a smoothstep.
#[allow(clippy::cast_possible_truncation)]
fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (smooth(fx), smooth(fy));
    let (ix, iy) = (x0 as i32, y0 as i32);
    let top = lattice(ix, iy, seed) * (1.0 - sx) + lattice(ix + 1, iy, seed) * sx;
    let bottom = lattice(ix, iy + 1, seed) * (1.0 - sx) + lattice(ix + 1, iy + 1, seed) * sx;
    top * (1.0 - sy) + bottom * sy
}

/// A cloud of gas: four octaves of noise under a radial mask, so it fades to
/// nothing before the edge of the image.
#[must_use]
pub fn nebula_image(size: u32, seed: u32) -> Image {
    alpha_image(size, size, |u, v| {
        let x = u * 2.0 - 1.0;
        let mask = (1.0 - (x * x + v * v).sqrt()).clamp(0.0, 1.0).powf(1.3);
        let (px, py) = (u * 4.0, (v * 0.5 + 0.5) * 4.0);
        let mut total = 0.0;
        let mut amplitude = 0.5;
        let mut frequency = 1.0;
        for octave in 0..4 {
            total += amplitude * value_noise(px * frequency, py * frequency, seed + octave);
            amplitude *= 0.5;
            frequency *= 2.0;
        }
        ((total * 1.5 - 0.3).clamp(0.0, 1.0)) * mask
    })
}

/// Clear in the middle, dark towards the corners.
#[must_use]
pub fn vignette_image(size: u32) -> Image {
    radial_image(size, |distance| {
        let t = ((distance - 0.55) / 0.8).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t) * 0.75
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
    /// shrinks, above 1 smoke or a flash spreads.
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

/// A shape that stays put and fades out: a beam, a muzzle flash.
#[derive(Component, Debug)]
pub struct Fading {
    ttl: f32,
    max_ttl: f32,
    color: Color,
}

fn update_fading(
    mut commands: Commands,
    time: Res<Time>,
    mut shapes: Query<(Entity, &mut Fading, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (entity, mut fading, mut sprite) in &mut shapes {
        fading.ttl -= dt;
        if fading.ttl <= 0.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let life = (fading.ttl / fading.max_ttl).clamp(0.0, 1.0);
        sprite.color = fading.color.with_alpha(fading.color.alpha() * life);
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
        sprite.color = wave.color.with_alpha(wave.color.alpha() * (1.0 - progress));
    }
}

/// Spawns the pieces of an effect, drawing on a particle budget.
struct Spawner<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    assets: &'a FxAssets,
    rng: &'a mut Rng,
    /// Particles still allowed this frame.
    room: usize,
    spark_share: f32,
}

impl Spawner<'_, '_, '_> {
    /// A bright speck that swells and fades where it stands.
    fn flash(&mut self, position: Vec2, color: Color, size: f32, ttl: f32) {
        if self.room == 0 {
            return;
        }
        self.room -= 1;
        spawn_particle(
            self.commands,
            self.assets,
            position,
            Particle {
                velocity: Vec2::ZERO,
                ttl,
                max_ttl: ttl,
                color: glow(color, 3.5),
                size,
                end_scale: 1.6,
            },
        );
    }

    /// Sparks leaving `position`: spread over `spread` radians either side of
    /// `axis`, or in every direction when `axis` is zero.
    #[allow(clippy::too_many_arguments)]
    fn sparks(
        &mut self,
        position: Vec2,
        axis: Vec2,
        spread: f32,
        color: Color,
        count: usize,
        speed: (f32, f32),
        ttl: (f32, f32),
    ) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let count = ((count as f32 * self.spark_share).ceil() as usize).min(self.room);
        let base = if axis == Vec2::ZERO {
            0.0
        } else {
            axis.to_angle()
        };
        let cone = if axis == Vec2::ZERO {
            std::f32::consts::PI
        } else {
            spread
        };
        self.room -= count;
        for _ in 0..count {
            let life = self.rng.range(ttl.0, ttl.1);
            let direction = Vec2::from_angle(base + self.rng.range(-cone, cone));
            spawn_particle(
                self.commands,
                self.assets,
                position,
                Particle {
                    velocity: direction * self.rng.range(speed.0, speed.1),
                    ttl: life,
                    max_ttl: life,
                    color: glow(color, 2.5),
                    size: self.rng.range(2.5, 6.5),
                    end_scale: 0.4,
                },
            );
        }
    }

    fn ring(&mut self, position: Vec2, color: Color, start: f32, end: f32, ttl: f32) {
        spawn_shockwave(
            self.commands,
            self.assets,
            position,
            glow(color, 2.0),
            start,
            end,
            ttl,
        );
    }

    /// A fading streak from `from` to `to`, `width` wide.
    fn streak(
        &mut self,
        image: &Handle<Image>,
        from: Vec2,
        to: Vec2,
        width: f32,
        color: Color,
        ttl: f32,
    ) {
        let delta = to - from;
        let length = delta.length();
        if length <= 0.1 {
            return;
        }
        self.commands.spawn((
            Name::new("streak"),
            Fading {
                ttl,
                max_ttl: ttl,
                color,
            },
            Sprite {
                image: image.clone(),
                color,
                custom_size: Some(Vec2::new(length, width)),
                ..default()
            },
            Transform::from_xyz(
                f32::midpoint(from.x, to.x),
                f32::midpoint(from.y, to.y),
                style::z::PARTICLE - 0.1,
            )
            .with_rotation(Quat::from_rotation_z(delta.to_angle())),
            DespawnOnExit(AppState::Combat),
        ));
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
    ((2.0 + damage / 12.0) as usize).clamp(3, 10)
}

/// The colour a weapon's beam or bolt glows: ion is violet, everything else
/// shows the firing team.
fn beam_color(team: Team, ion: bool) -> Color {
    if ion {
        style::damage_color(DamageType::Ion)
    } else {
        team.bullet_color()
    }
}

#[allow(clippy::too_many_lines)]
fn render_fx_events(
    mut commands: Commands,
    mut events: MessageReader<FxEvent>,
    mut rng: ResMut<FxRng>,
    budget: Res<FxBudget>,
    quality: Res<FxQuality>,
    assets: Option<Res<FxAssets>>,
) {
    let Some(assets) = assets else {
        events.clear();
        return;
    };
    let mut fx = Spawner {
        commands: &mut commands,
        assets: &assets,
        rng: &mut rng.0,
        room: budget.room(),
        spark_share: quality.spark_share(),
    };
    for event in events.read() {
        match *event {
            FxEvent::Hit {
                point,
                direction,
                damage,
                damage_type,
                shield,
                stripped,
                ..
            } => {
                let size = (6.0 + damage * 0.12).clamp(6.0, 18.0);
                // Sparks spray back the way the shot came from.
                let back = -direction.normalize_or_zero();
                if shield {
                    fx.flash(point, style::SHIELD, size, 0.1);
                    fx.ring(point, style::SHIELD, 2.0, 10.0 + size, 0.25);
                    fx.sparks(
                        point,
                        back,
                        1.2,
                        style::SHIELD,
                        3,
                        (40.0, 140.0),
                        (0.1, 0.25),
                    );
                    continue;
                }
                let color = style::damage_color(damage_type);
                match damage_type {
                    DamageType::Kinetic => {
                        fx.flash(point, color, size, 0.08);
                        fx.sparks(
                            point,
                            back,
                            0.9,
                            color,
                            hit_sparks(damage),
                            (80.0, 260.0),
                            (0.15, 0.4),
                        );
                    }
                    DamageType::Thermal => {
                        fx.flash(point, color, size * 1.6, 0.14);
                        fx.sparks(point, Vec2::ZERO, 0.0, color, 3, (20.0, 80.0), (0.25, 0.5));
                    }
                    DamageType::Explosive => {
                        fx.flash(point, color, size * 1.3, 0.1);
                        fx.ring(point, color, 3.0, size * 1.8, 0.22);
                        fx.sparks(
                            point,
                            Vec2::ZERO,
                            0.0,
                            color,
                            hit_sparks(damage),
                            (60.0, 220.0),
                            (0.15, 0.4),
                        );
                    }
                    DamageType::Ion => {
                        fx.flash(point, color, size, 0.1);
                        fx.ring(point, color, 2.0, size * 1.3, 0.2);
                        fx.sparks(
                            point,
                            Vec2::ZERO,
                            0.0,
                            color,
                            5,
                            (120.0, 280.0),
                            (0.06, 0.16),
                        );
                    }
                }
                if stripped {
                    fx.sparks(
                        point,
                        Vec2::ZERO,
                        0.0,
                        style::WARNING,
                        8,
                        (40.0, 160.0),
                        (0.2, 0.5),
                    );
                    fx.ring(point, style::WARNING, 3.0, size * 1.6, 0.3);
                }
            }
            FxEvent::Muzzle {
                position,
                direction,
                team,
                heavy,
            } => {
                let color = team.bullet_color();
                let (size, length, width) = if heavy {
                    (16.0, 30.0, 12.0)
                } else {
                    (9.0, 16.0, 6.0)
                };
                fx.flash(position, color, size, 0.06);
                let forward = direction.normalize_or_zero();
                let streak = fx.assets.streak.clone();
                fx.streak(
                    &streak,
                    position,
                    position + forward * length,
                    width,
                    glow(color, 3.0),
                    0.05,
                );
            }
            FxEvent::Beam {
                from,
                to,
                team,
                thick,
                ion,
                hit,
            } => {
                let color = beam_color(team, ion);
                let (glow_width, core_width, ttl) = if thick {
                    (7.0, 1.8, 0.1)
                } else {
                    (4.0, 1.1, 0.12)
                };
                let beam = fx.assets.beam.clone();
                fx.streak(
                    &beam,
                    from,
                    to,
                    glow_width,
                    glow(color, 1.8).with_alpha(0.7),
                    ttl,
                );
                fx.streak(
                    &beam,
                    from,
                    to,
                    core_width,
                    glow(color.mix(&Color::WHITE, 0.6), 3.0),
                    ttl,
                );
                if hit {
                    fx.flash(to, color, if thick { 14.0 } else { 9.0 }, 0.12);
                }
            }
            FxEvent::Blast { point, radius } => {
                let color = style::damage_color(DamageType::Explosive);
                fx.flash(point, color, radius * 0.7, 0.14);
                fx.ring(point, color, radius * 0.1, radius, 0.35);
                fx.sparks(
                    point,
                    Vec2::ZERO,
                    0.0,
                    style::EMBER,
                    14,
                    (60.0, 260.0),
                    (0.2, 0.5),
                );
            }
            FxEvent::Breach { point } => {
                fx.sparks(
                    point,
                    Vec2::ZERO,
                    0.0,
                    style::SHIELD,
                    14,
                    (40.0, 260.0),
                    (0.15, 0.45),
                );
                fx.flash(point, style::SHIELD, 22.0, 0.16);
                fx.ring(point, style::SHIELD, 4.0, 38.0, 0.35);
            }
            FxEvent::ModuleLost { position } => {
                fx.sparks(
                    position,
                    Vec2::ZERO,
                    0.0,
                    style::EMBER,
                    10,
                    (40.0, 260.0),
                    (0.15, 0.45),
                );
                fx.flash(position, style::EMBER, 12.0, 0.12);
            }
            FxEvent::Collision { point, closing } => {
                fx.sparks(
                    point,
                    Vec2::ZERO,
                    0.0,
                    Color::srgb(1.0, 0.8, 0.45),
                    collision_sparks(closing),
                    (40.0, 260.0),
                    (0.15, 0.45),
                );
                fx.flash(point, Color::srgb(1.0, 0.85, 0.5), 14.0, 0.1);
            }
            FxEvent::Destroyed { position, radius } => {
                fx.sparks(
                    position,
                    Vec2::ZERO,
                    0.0,
                    style::EMBER,
                    36,
                    (40.0, 260.0),
                    (0.15, 0.45),
                );
                fx.sparks(
                    position,
                    Vec2::ZERO,
                    0.0,
                    Color::srgb(1.0, 0.92, 0.7),
                    14,
                    (40.0, 260.0),
                    (0.15, 0.45),
                );
                fx.flash(position, Color::srgb(1.0, 0.9, 0.7), radius * 2.2, 0.25);
                fx.ring(position, style::EMBER, radius * 0.3, radius * 3.2, 0.6);
                fx.ring(
                    position,
                    Color::srgb(1.0, 0.95, 0.8),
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
    fn the_streak_is_brightest_near_its_head_and_fades_to_its_tail() {
        let streak = streak_image(64, 16);
        let middle_row = 8;
        let tail = alpha_at(&streak, 4, middle_row);
        let body = alpha_at(&streak, 40, middle_row);
        let head = alpha_at(&streak, 56, middle_row);
        let tip = alpha_at(&streak, 63, middle_row);
        assert!(tail < body && body < head, "{tail} {body} {head}");
        assert!(tip < head, "the tip is rounded off");
        assert!(alpha_at(&streak, 56, 0) < head / 2, "and thin at the edges");
    }

    #[test]
    fn the_beam_band_is_the_same_along_its_length_and_bright_in_the_middle() {
        let beam = beam_image(8, 32);
        assert_eq!(alpha_at(&beam, 0, 16), alpha_at(&beam, 7, 16));
        assert!(alpha_at(&beam, 3, 16) > 230);
        assert!(alpha_at(&beam, 3, 0) < 10);
    }

    #[test]
    fn a_nebula_fades_out_at_the_edge_and_has_structure_inside() {
        let nebula = nebula_image(192, 3);
        assert_eq!(alpha_at(&nebula, 0, 0), 0);
        assert_eq!(alpha_at(&nebula, 191, 96), 0);
        let inside: Vec<u8> = (60..130).map(|x| alpha_at(&nebula, x, 96)).collect();
        assert!(inside.iter().any(|alpha| *alpha > 40));
        assert!(
            inside.iter().max() > inside.iter().min(),
            "clouds are not flat"
        );
        let other = nebula_image(192, 11);
        assert_ne!(nebula.data, other.data, "seeds make different clouds");
        assert_eq!(nebula.data, nebula_image(192, 3).data, "and are repeatable");
    }

    #[test]
    fn the_vignette_is_clear_in_the_middle_and_dark_in_the_corners() {
        let vignette = vignette_image(128);
        assert_eq!(alpha_at(&vignette, 64, 64), 0);
        assert!(alpha_at(&vignette, 1, 1) > 120);
        assert!(alpha_at(&vignette, 64, 4) > alpha_at(&vignette, 64, 40));
    }

    #[test]
    fn spark_counts_grow_with_the_hit_and_stay_bounded() {
        assert!(hit_sparks(120.0) > hit_sparks(5.0));
        assert_eq!(hit_sparks(10_000.0), 10);
        assert_eq!(collision_sparks(10.0), 4);
        assert_eq!(collision_sparks(10_000.0), 18);
    }

    #[test]
    fn the_particle_budget_leaves_room_until_the_cap() {
        let budget = FxBudget {
            live: 100,
            cap: 250,
        };
        assert_eq!(budget.room(), 150);
        let full = FxBudget {
            live: 400,
            cap: 250,
        };
        assert_eq!(full.room(), 0);
        assert!(FxQuality::Low.particle_cap() < FxQuality::High.particle_cap());
    }

    fn effects_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
            .init_state::<AppState>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_plugins(FxPlugin);
        // `build_fx_assets` needs an image store; the app has none, so add it.
        app.init_resource::<Assets<Image>>();
        app.update();
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Combat);
        app.update();
        app
    }

    fn count<T: Component>(app: &mut App) -> usize {
        let mut query = app.world_mut().query::<&T>();
        query.iter(app.world()).count()
    }

    #[test]
    fn events_become_particles_and_shockwaves_that_expire() {
        let mut app = effects_app();
        app.world_mut().write_message(FxEvent::Destroyed {
            position: Vec2::ZERO,
            radius: 20.0,
        });
        app.world_mut().write_message(FxEvent::Hit {
            target: Entity::PLACEHOLDER,
            point: Vec2::new(5.0, 5.0),
            direction: Vec2::X,
            damage: 30.0,
            damage_type: DamageType::Kinetic,
            shield: false,
            stripped: false,
            player: false,
        });
        app.update();
        assert!(count::<Particle>(&mut app) >= 40);
        assert_eq!(count::<Shockwave>(&mut app), 2);
    }

    #[test]
    fn a_beam_draws_two_layers_and_a_flare_where_it_hits() {
        let mut app = effects_app();
        app.world_mut().write_message(FxEvent::Beam {
            from: Vec2::ZERO,
            to: Vec2::new(100.0, 0.0),
            team: Team::Player,
            thick: true,
            ion: false,
            hit: true,
        });
        app.update();
        assert_eq!(count::<Fading>(&mut app), 2);
        assert_eq!(count::<Particle>(&mut app), 1, "the impact flare");

        app.world_mut().write_message(FxEvent::Beam {
            from: Vec2::ZERO,
            to: Vec2::new(100.0, 0.0),
            team: Team::Hostile,
            thick: false,
            ion: false,
            hit: false,
        });
        app.update();
        assert_eq!(count::<Particle>(&mut app), 1, "no flare when it missed");
    }

    #[test]
    fn a_muzzle_flash_and_a_blast_have_their_own_shapes() {
        let mut app = effects_app();
        app.world_mut().write_message(FxEvent::Muzzle {
            position: Vec2::ZERO,
            direction: Vec2::X,
            team: Team::Player,
            heavy: false,
        });
        app.world_mut().write_message(FxEvent::Blast {
            point: Vec2::new(30.0, 0.0),
            radius: 60.0,
        });
        app.update();
        assert_eq!(count::<Fading>(&mut app), 1, "the muzzle streak");
        assert_eq!(count::<Shockwave>(&mut app), 1, "the blast ring");
    }

    #[test]
    fn sparks_stop_at_the_particle_cap() {
        let mut app = effects_app();
        for _ in 0..200 {
            app.world_mut().write_message(FxEvent::Destroyed {
                position: Vec2::ZERO,
                radius: 20.0,
            });
        }
        app.update();
        let cap = FxQuality::High.particle_cap();
        assert!(count::<Particle>(&mut app) <= cap);
        assert!(
            count::<Particle>(&mut app) >= cap - 5,
            "it fills up to the cap"
        );
    }
}
