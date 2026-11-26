//! The short-lived cosmetic entities: sparks, fades and shockwave rings.

use bevy::prelude::*;

use super::FxAssets;
use crate::render::style;
use crate::state::AppState;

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

pub(super) fn update_particles(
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
    pub(super) ttl: f32,
    pub(super) max_ttl: f32,
    pub(super) color: Color,
}

pub(super) fn update_fading(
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

pub(super) fn update_shockwaves(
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
