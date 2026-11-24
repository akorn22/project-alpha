//! Weapons, projectiles and their resolved flight envelopes, without any ECS.
//!
//! A weapon is a cadence plus a `Shot` description; the game decides where the
//! shot spawns (a hardpoint or turret) and which entity owns it.

use crate::damage::DamageType;
use crate::rng::Rng;
use glam::Vec2;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectileKind {
    #[default]
    Ballistic,
    Hitscan,
    Rocket,
    Beam,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FuelSpec {
    /// Acceleration along the projectile's current heading while fuel remains.
    pub accel: f32,
    /// Seconds of fuel.
    pub fuel_time: f32,
}

impl Default for FuelSpec {
    fn default() -> Self {
        Self {
            accel: 0.0,
            fuel_time: 0.0,
        }
    }
}

/// Resolved projectile behaviour and its computed flight envelope.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProjectileSpec {
    pub kind: ProjectileKind,
    /// Muzzle speed relative to the shooter. Unused by hitscan/beam.
    pub speed: f32,
    /// Mass used for impulse transfer.
    pub mass: f32,
    pub radius: f32,
    pub lifetime: f32,
    /// 1/s velocity damping. 0 keeps constant speed.
    pub drag: f32,
    pub thrust: Option<FuelSpec>,
    /// Full-damage distance for hitscan/beam; the input for max range.
    pub damage_distance: Option<f32>,
    /// Fraction of `damage_distance` over which damage falls to zero.
    pub falloff_fraction: f32,
    pub blast_radius: Option<f32>,
    /// Hit points for point-defence-targetable rockets.
    pub health: Option<f32>,
    pub anti_projectile: bool,
}

impl Default for ProjectileSpec {
    fn default() -> Self {
        Self {
            kind: ProjectileKind::Ballistic,
            speed: 700.0,
            mass: 0.02,
            radius: 3.0,
            lifetime: 2.0,
            drag: 0.0,
            thrust: None,
            damage_distance: None,
            falloff_fraction: 0.05,
            blast_radius: None,
            health: None,
            anti_projectile: false,
        }
    }
}

impl ProjectileSpec {
    #[must_use]
    pub fn is_hitscan(self) -> bool {
        matches!(self.kind, ProjectileKind::Hitscan | ProjectileKind::Beam)
    }

    #[must_use]
    pub fn is_rocket(self) -> bool {
        matches!(self.kind, ProjectileKind::Rocket)
    }

    /// Nominal range for a shooter at rest relative to the target.
    #[must_use]
    pub fn nominal_range(self) -> f32 {
        if self.is_hitscan() {
            let distance = self.damage_distance.unwrap_or(0.0).max(0.0);
            distance * (1.0 + self.falloff_fraction.max(0.0))
        } else if self.is_rocket() {
            self.rocket_range()
        } else {
            ballistic_range(self.speed, self.lifetime, self.drag)
        }
    }

    /// Damage multiplier at a hit distance. Non-hitscan projectiles do full
    /// damage until they expire.
    #[must_use]
    pub fn damage_factor(self, distance: f32) -> f32 {
        let Some(damage_distance) = self.damage_distance.filter(|value| *value > 0.0) else {
            return 1.0;
        };
        if distance <= damage_distance {
            return 1.0;
        }
        let falloff = damage_distance * self.falloff_fraction.max(0.0);
        if falloff <= f32::EPSILON {
            return 0.0;
        }
        1.0 - ((distance - damage_distance) / falloff).clamp(0.0, 1.0)
    }

    fn rocket_range(self) -> f32 {
        let fuel = self.thrust.unwrap_or_default();
        let boost_time = fuel.fuel_time.clamp(0.0, self.lifetime.max(0.0));
        if fuel.accel <= 0.0 || boost_time <= 0.0 {
            return ballistic_range(self.speed, self.lifetime, self.drag);
        }
        let drag = self.drag.max(0.0);
        if drag <= f32::EPSILON {
            let boost_distance =
                self.speed * boost_time + 0.5 * fuel.accel * boost_time * boost_time;
            let end_speed = self.speed + fuel.accel * boost_time;
            return boost_distance + end_speed * (self.lifetime - boost_time).max(0.0);
        }
        let term = fuel.accel / drag;
        let boost_distance =
            term * boost_time + ((self.speed - term) / drag) * (1.0 - (-drag * boost_time).exp());
        let end_speed = term + (self.speed - term) * (-drag * boost_time).exp();
        boost_distance
            + (end_speed / drag) * (1.0 - (-drag * (self.lifetime - boost_time).max(0.0)).exp())
    }
}

fn ballistic_range(speed: f32, lifetime: f32, drag: f32) -> f32 {
    if drag <= f32::EPSILON {
        speed.max(0.0) * lifetime.max(0.0)
    } else {
        (speed.max(0.0) / drag) * (1.0 - (-drag * lifetime.max(0.0)).exp())
    }
}

/// Resolved weapon numbers, copied from content at spawn time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeaponSpec {
    pub damage: f32,
    pub damage_type: DamageType,
    /// Seconds between shots.
    pub cooldown: f32,
    /// Random cone half-angle in radians.
    pub spread: f32,
    pub projectile: ProjectileSpec,
    /// Damage per second for held beam weapons.
    pub beam_dps: Option<f32>,
    /// Reserved for the energy system.
    pub energy_cost: f32,
    /// Turret tracking rate. `None` means the weapon is hardpoint-only.
    pub turret_turn_rate: Option<f32>,
}

impl Default for WeaponSpec {
    fn default() -> Self {
        Self {
            damage: 5.0,
            damage_type: DamageType::Kinetic,
            cooldown: 0.15,
            spread: 0.0,
            projectile: ProjectileSpec::default(),
            beam_dps: None,
            energy_cost: 0.0,
            turret_turn_rate: None,
        }
    }
}

/// Per-weapon state that lives on a ship.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct WeaponState {
    cooldown: f32,
}

impl WeaponState {
    #[must_use]
    pub fn ready(&self) -> bool {
        self.cooldown <= 0.0
    }

    /// Seconds until the weapon can fire again.
    #[must_use]
    pub fn cooldown(&self) -> f32 {
        self.cooldown.max(0.0)
    }

    pub fn update(&mut self, dt: f32) {
        self.cooldown = (self.cooldown - dt).max(0.0);
    }

    /// Fire if off cooldown, otherwise do nothing.
    ///
    /// `aim` is the world-space firing angle. Spread is applied here so every
    /// projectile/hitscan follows the same deterministic rule.
    pub fn try_fire(&mut self, spec: &WeaponSpec, aim: f32, rng: &mut Rng) -> Option<Shot> {
        if !self.ready() {
            return None;
        }
        self.cooldown = spec.cooldown.max(0.0);
        let angle = aim + rng.symmetric(spec.spread);
        let direction = Vec2::from_angle(angle);
        Some(Shot {
            velocity: direction * spec.projectile.speed,
            damage: spec.damage,
            damage_type: spec.damage_type,
            projectile: spec.projectile,
        })
    }
}

/// What a shot does when it leaves the barrel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub velocity: Vec2,
    pub damage: f32,
    pub damage_type: DamageType,
    pub projectile: ProjectileSpec,
}

/// A projectile in flight.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Projectile {
    pub pos: Vec2,
    pub vel: Vec2,
    pub damage: f32,
    pub damage_type: DamageType,
    pub projectile: ProjectileSpec,
    /// Seconds left before it despawns.
    pub ttl: f32,
    pub age: f32,
    /// Hit points for point-defence-targetable rockets.
    pub health: f32,
}

impl Projectile {
    #[must_use]
    pub fn from_shot(pos: Vec2, shot: &Shot) -> Self {
        Self {
            pos,
            vel: shot.velocity,
            damage: shot.damage,
            damage_type: shot.damage_type,
            projectile: shot.projectile,
            ttl: shot.projectile.lifetime,
            age: 0.0,
            health: shot.projectile.health.unwrap_or(0.0),
        }
    }

    /// Advance the projectile and report whether it is still alive.
    ///
    /// Returns the position it travelled through, which a swept collision
    /// check can use at high speeds.
    pub fn step(&mut self, dt: f32) -> Option<(Vec2, Vec2)> {
        if let Some(fuel) = self.projectile.thrust
            && self.age < fuel.fuel_time
            && fuel.accel > 0.0
        {
            let direction = self.vel.normalize_or_zero();
            self.vel += direction * fuel.accel * dt;
        }
        self.vel /= 1.0 + self.projectile.drag.max(0.0) * dt;
        let from = self.pos;
        self.pos += self.vel * dt;
        self.ttl -= dt;
        self.age += dt;
        (self.ttl > 0.0).then_some((from, self.pos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_gates_firing() {
        let spec = WeaponSpec {
            cooldown: 0.5,
            ..Default::default()
        };
        let mut state = WeaponState::default();
        let mut rng = Rng::new(1);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_none());
        state.update(0.25);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_none());
        state.update(0.25);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
    }

    #[test]
    fn spread_stays_inside_the_cone() {
        let spec = WeaponSpec {
            spread: 0.1,
            cooldown: 0.0,
            projectile: ProjectileSpec {
                speed: 100.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut state = WeaponState::default();
        let mut rng = Rng::new(9);
        for _ in 0..1000 {
            let shot = state.try_fire(&spec, 1.0, &mut rng).unwrap();
            let angle = shot.velocity.to_angle();
            assert!((angle - 1.0).abs() <= 0.1 + 1e-5);
            assert!((shot.velocity.length() - 100.0).abs() < 1e-3);
        }
    }

    #[test]
    fn projectiles_expire() {
        let shot = Shot {
            velocity: Vec2::X * 10.0,
            damage: 1.0,
            damage_type: DamageType::Kinetic,
            projectile: ProjectileSpec {
                speed: 10.0,
                lifetime: 0.5,
                radius: 1.0,
                ..Default::default()
            },
        };
        let mut projectile = Projectile::from_shot(Vec2::ZERO, &shot);
        let mut steps = 0;
        while projectile.step(0.1).is_some() {
            steps += 1;
        }
        assert!(steps > 0, "never travelled");
        assert!(projectile.ttl <= 0.0);
        assert!(
            projectile.pos.x > 4.0,
            "only travelled {}",
            projectile.pos.x
        );
    }

    #[test]
    fn ballistic_range_matches_speed_and_expiry() {
        let spec = ProjectileSpec {
            speed: 100.0,
            lifetime: 2.0,
            drag: 0.0,
            ..Default::default()
        };
        assert!((spec.nominal_range() - 200.0).abs() < 1e-4);
    }

    #[test]
    fn drag_reduces_ballistic_range() {
        let no_drag = ProjectileSpec {
            speed: 100.0,
            lifetime: 2.0,
            drag: 0.0,
            ..Default::default()
        };
        let with_drag = ProjectileSpec {
            drag: 0.5,
            ..no_drag
        };
        assert!(with_drag.nominal_range() < no_drag.nominal_range());
    }

    #[test]
    fn rocket_fuel_adds_range_and_then_coasts() {
        let rocket = ProjectileSpec {
            kind: ProjectileKind::Rocket,
            speed: 100.0,
            lifetime: 3.0,
            thrust: Some(FuelSpec {
                accel: 100.0,
                fuel_time: 1.0,
            }),
            ..Default::default()
        };
        assert!(rocket.nominal_range() > 300.0);
        let mut projectile = Projectile::from_shot(
            Vec2::ZERO,
            &Shot {
                velocity: Vec2::X * 100.0,
                damage: 1.0,
                damage_type: DamageType::Explosive,
                projectile: rocket,
            },
        );
        projectile.step(1.0);
        assert!(projectile.vel.x > 100.0, "fuel should accelerate");
        let speed_after_fuel = projectile.vel.x;
        projectile.step(1.0);
        assert!(
            (projectile.vel.x - speed_after_fuel).abs() < 1e-3,
            "coast should keep momentum"
        );
    }

    #[test]
    fn laser_damage_falls_off_to_zero_at_max_range() {
        let laser = ProjectileSpec {
            kind: ProjectileKind::Hitscan,
            damage_distance: Some(100.0),
            falloff_fraction: 0.05,
            ..Default::default()
        };
        assert!((laser.nominal_range() - 105.0).abs() < 1e-4);
        assert_eq!(laser.damage_factor(100.0), 1.0);
        assert!(laser.damage_factor(102.5) < 1.0);
        assert_eq!(laser.damage_factor(105.0), 0.0);
    }
}
