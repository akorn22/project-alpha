//! Weapons, projectiles and hull damage, without any ECS.
//!
//! A weapon is a cadence plus a `Shot` description; the game decides where the
//! shot spawns (a hardpoint) and which entity owns it.

use crate::damage::DamageType;
use crate::rng::Rng;
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Resolved weapon numbers, copied from content at spawn time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeaponSpec {
    pub damage: f32,
    pub damage_type: DamageType,
    /// Seconds between shots.
    pub cooldown: f32,
    /// Muzzle speed in units/s, relative to the firing ship.
    pub projectile_speed: f32,
    /// Random cone half-angle in radians.
    pub spread: f32,
    pub projectile_lifetime: f32,
    pub projectile_radius: f32,
    /// Reserved for the energy system.
    pub energy_cost: f32,
}

impl Default for WeaponSpec {
    fn default() -> Self {
        Self {
            damage: 5.0,
            damage_type: DamageType::Kinetic,
            cooldown: 0.15,
            projectile_speed: 700.0,
            spread: 0.0,
            projectile_lifetime: 2.0,
            projectile_radius: 3.0,
            energy_cost: 0.0,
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
    /// `aim` is the world-space firing angle, normally the shooter's heading
    /// plus a mount's local angle.
    pub fn try_fire(&mut self, spec: &WeaponSpec, aim: f32, rng: &mut Rng) -> Option<Shot> {
        if !self.ready() {
            return None;
        }
        self.cooldown = spec.cooldown.max(0.0);
        let angle = aim + rng.symmetric(spec.spread);
        let direction = Vec2::from_angle(angle);
        Some(Shot {
            velocity: direction * spec.projectile_speed,
            damage: spec.damage,
            damage_type: spec.damage_type,
            radius: spec.projectile_radius,
            lifetime: spec.projectile_lifetime,
        })
    }
}

/// What a shot does when it leaves the barrel. The game turns this into an
/// entity and adds the shooter's velocity if it wants momentum inheritance.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub velocity: Vec2,
    pub damage: f32,
    pub damage_type: DamageType,
    pub radius: f32,
    pub lifetime: f32,
}

/// A projectile in flight.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Projectile {
    pub pos: Vec2,
    pub vel: Vec2,
    pub damage: f32,
    pub damage_type: DamageType,
    pub radius: f32,
    /// Seconds left before it despawns.
    pub ttl: f32,
}

impl Projectile {
    #[must_use]
    pub fn from_shot(pos: Vec2, shot: &Shot) -> Self {
        Self {
            pos,
            vel: shot.velocity,
            damage: shot.damage,
            damage_type: shot.damage_type,
            radius: shot.radius,
            ttl: shot.lifetime,
        }
    }

    /// Advance the projectile and report whether it is still alive.
    ///
    /// Returns the position it travelled through, which a swept collision
    /// check can use at high speeds.
    pub fn step(&mut self, dt: f32) -> Option<(Vec2, Vec2)> {
        let from = self.pos;
        self.pos += self.vel * dt;
        self.ttl -= dt;
        (self.ttl > 0.0).then_some((from, self.pos))
    }
}

/// Hull points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Hull {
    pub current: f32,
    pub max: f32,
}

impl Hull {
    #[must_use]
    pub fn new(max: f32) -> Self {
        let max = max.max(0.0);
        Self { current: max, max }
    }

    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.max <= 0.0 {
            0.0
        } else {
            (self.current / self.max).clamp(0.0, 1.0)
        }
    }

    #[must_use]
    pub fn is_destroyed(&self) -> bool {
        self.current <= 0.0
    }

    pub fn damage(&mut self, amount: f32) -> Damage {
        if amount <= 0.0 || self.is_destroyed() {
            return Damage::Ignored;
        }
        self.current = (self.current - amount).max(0.0);
        if self.is_destroyed() {
            Damage::Destroyed
        } else {
            Damage::Damaged
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Damage {
    /// Nothing happened (already dead, or zero damage).
    Ignored,
    Damaged,
    Destroyed,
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
            projectile_speed: 100.0,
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
            radius: 1.0,
            lifetime: 0.5,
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
    fn hull_clamps_and_reports_death_once() {
        let mut hull = Hull::new(10.0);
        assert_eq!(hull.damage(4.0), Damage::Damaged);
        assert_eq!(hull.fraction(), 0.6);
        assert_eq!(hull.damage(100.0), Damage::Destroyed);
        assert!(hull.is_destroyed());
        assert_eq!(hull.damage(1.0), Damage::Ignored);
        assert_eq!(hull.current, 0.0);
    }
}
