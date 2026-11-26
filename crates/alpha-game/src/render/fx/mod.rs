//! Visual effects plumbing: procedural textures, the effect events combat and
//! collisions emit, and the flashes, sparks, beams and shockwaves they turn
//! into.
//!
//! Gameplay code never spawns visuals itself. It writes an [`FxEvent`] and
//! this module decides what that looks like, so the look can change without
//! touching combat. Everything here is cosmetic: it uses its own RNG
//! ([`FxRng`]) and never feeds back into the simulation.
//!
//! * [`textures`] — the generated images every effect shares.
//! * [`particles`] — the short-lived sparks, fades and shockwave rings.
//! * [`events`] — turning an [`FxEvent`] into those pieces.

use alpha_sim::damage::DamageType;
use alpha_sim::rng::Rng;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;

use crate::ship::Team;
use crate::state::AppState;

mod events;
mod particles;
mod textures;

pub use particles::Particle;
pub(crate) use particles::spawn_particle;

pub struct FxPlugin;

impl Plugin for FxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FxRng>()
            .init_resource::<FxQuality>()
            .init_resource::<FxBudget>()
            .add_message::<FxEvent>()
            .add_systems(Startup, textures::build_fx_assets)
            .add_systems(
                Update,
                (
                    count_particles,
                    events::render_fx_events,
                    particles::update_particles,
                    particles::update_shockwaves,
                    particles::update_fading,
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
mod tests {
    use super::*;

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
}
