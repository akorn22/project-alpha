//! The single global shield pool per ship.
//!
//! Shields sit in front of armour and structure. A hit is scaled by the weapon
//! type's `shield_damage`; if it depletes the pool the shield collapses, the
//! leftover is converted back and bleeds into the normal armour/structure
//! resolver, and the shield enters an overload cooldown. Manual disabling is the
//! counter-play: it absorbs nothing but regenerates faster, with no delay and no
//! energy cost.

use serde::{Deserialize, Serialize};

/// Default overload cooldown, used when content does not override it.
pub const DEFAULT_OVERLOAD_TIME: f32 = 8.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShieldStatus {
    #[default]
    Up,
    Overloaded,
    ManuallyDisabled,
}

/// Runtime shield state for one ship.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShieldState {
    pub current: f32,
    pub max: f32,
    /// Regeneration per second while active.
    pub regen: f32,
    /// Seconds without shield damage before regeneration starts.
    pub recharge_delay: f32,
    pub since_last_damage: f32,
    pub status: ShieldStatus,
    pub overload_remaining: f32,
    pub overload_time: f32,
    /// Energy drawn per second while the shield is up.
    pub upkeep: f32,
    /// Extra energy drawn per second while regenerating.
    pub regen_cost: f32,
}

impl Default for ShieldState {
    fn default() -> Self {
        Self {
            current: 0.0,
            max: 0.0,
            regen: 0.0,
            recharge_delay: 4.0,
            since_last_damage: 0.0,
            status: ShieldStatus::Up,
            overload_remaining: 0.0,
            overload_time: DEFAULT_OVERLOAD_TIME,
            upkeep: 0.0,
            regen_cost: 0.0,
        }
    }
}

/// What happened to one incoming hit at the shield layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShieldAbsorb {
    /// Damage left for armour/structure after the shield.
    pub bleed: f32,
    /// Effective damage removed by the shield.
    pub absorbed: f32,
    pub collapsed: bool,
}

impl ShieldState {
    #[must_use]
    pub fn new(capacity: f32, regen: f32, recharge_delay: f32) -> Self {
        let max = capacity.max(0.0);
        Self {
            current: max,
            max,
            regen: regen.max(0.0),
            recharge_delay: recharge_delay.max(0.0),
            ..Default::default()
        }
    }

    #[must_use]
    pub fn present(&self) -> bool {
        self.max > 0.0
    }

    #[must_use]
    pub fn is_up(&self) -> bool {
        self.present() && self.status == ShieldStatus::Up
    }

    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.max <= 0.0 {
            0.0
        } else {
            (self.current / self.max).clamp(0.0, 1.0)
        }
    }

    /// Absorb one hit. `shield_damage` is the damage type's efficiency.
    pub fn absorb(&mut self, damage: f32, shield_damage: f32) -> ShieldAbsorb {
        if damage <= 0.0 || !self.is_up() || self.current <= 0.0 || shield_damage <= f32::EPSILON {
            return ShieldAbsorb {
                bleed: damage.max(0.0),
                absorbed: 0.0,
                collapsed: false,
            };
        }

        self.since_last_damage = 0.0;
        let effective = damage * shield_damage;
        if effective < self.current {
            self.current = (self.current - effective).max(0.0);
            return ShieldAbsorb {
                bleed: 0.0,
                absorbed: effective / shield_damage,
                collapsed: false,
            };
        }

        let leftover = (effective - self.current).max(0.0);
        let absorbed = self.current / shield_damage;
        self.current = 0.0;
        self.status = ShieldStatus::Overloaded;
        self.overload_remaining = self.overload_time;
        ShieldAbsorb {
            bleed: leftover / shield_damage,
            absorbed,
            collapsed: true,
        }
    }

    /// Advance timers and regenerate. `regen_factor` is the energy grant for
    /// the shield class; manual regeneration ignores it because it is free.
    pub fn tick(&mut self, dt: f32, regen_factor: f32) {
        let dt = dt.max(0.0);
        self.since_last_damage += dt;

        if self.status == ShieldStatus::Overloaded {
            self.overload_remaining = (self.overload_remaining - dt).max(0.0);
            if self.overload_remaining <= 0.0 {
                self.status = ShieldStatus::Up;
                self.current = 0.0;
            }
            return;
        }

        if self.max <= 0.0 || self.current >= self.max {
            return;
        }

        let factor = if self.status == ShieldStatus::ManuallyDisabled {
            2.0
        } else if self.since_last_damage >= self.recharge_delay {
            regen_factor.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if factor <= 0.0 || self.regen <= 0.0 {
            return;
        }
        self.current = (self.current + self.regen * factor * dt).min(self.max);
    }

    /// Toggle the manual disable. A collapsed shield can also be switched to
    /// manual mode, which cancels the remaining overload.
    pub fn toggle_manual(&mut self) {
        if !self.present() {
            return;
        }
        self.status = if self.status == ShieldStatus::ManuallyDisabled {
            ShieldStatus::Up
        } else {
            ShieldStatus::ManuallyDisabled
        };
        if self.status == ShieldStatus::ManuallyDisabled {
            self.overload_remaining = 0.0;
        }
    }

    /// Energy demand for one tick, in energy units.
    #[must_use]
    pub fn demand(&self, dt: f32) -> f32 {
        if !self.is_up() {
            return 0.0;
        }
        let regenerating = self.current < self.max
            && self.since_last_damage >= self.recharge_delay
            && self.regen > 0.0;
        (self.upkeep + if regenerating { self.regen_cost } else { 0.0 }).max(0.0) * dt.max(0.0)
    }

    /// Remove the bonuses of a destroyed shield module. Current charge is
    /// clamped to the new maximum and a zero-capacity shield stays down.
    pub fn disable_module(&mut self, capacity: f32, regen: f32, upkeep: f32, regen_cost: f32) {
        self.max = (self.max - capacity.max(0.0)).max(0.0);
        self.regen = (self.regen - regen.max(0.0)).max(0.0);
        self.upkeep = (self.upkeep - upkeep.max(0.0)).max(0.0);
        self.regen_cost = (self.regen_cost - regen_cost.max(0.0)).max(0.0);
        self.current = self.current.min(self.max);
        if self.max <= 0.0 {
            self.current = 0.0;
            self.status = ShieldStatus::Up;
            self.overload_remaining = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_hit_is_fully_absorbed() {
        let mut shield = ShieldState::new(40.0, 5.0, 4.0);
        let result = shield.absorb(10.0, 1.0);
        assert!(result.absorbed > 0.0);
        assert_eq!(result.bleed, 0.0);
        assert!(!result.collapsed);
        assert!((shield.current - 30.0).abs() < 1e-5);
    }

    #[test]
    fn collapse_bleeds_the_leftover_back_as_armour_damage() {
        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        let result = shield.absorb(20.0, 0.5);
        assert!(result.collapsed);
        assert!((result.absorbed - 20.0).abs() < 1e-5);
        // 20 * 0.5 = 10 effective damage, exactly the pool; no bleed.
        assert!(result.bleed.abs() < 1e-5);
        assert!((shield.current).abs() < 1e-5);
        assert_eq!(shield.overload_remaining, 8.0);

        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        let result = shield.absorb(30.0, 0.5);
        // 30 * 0.5 = 15 effective; 5 leftover converts back to 10 raw.
        assert!((result.bleed - 10.0).abs() < 1e-5);
    }

    #[test]
    fn overload_recovers_after_its_timer_then_regenerates() {
        let mut shield = ShieldState::new(10.0, 5.0, 2.0);
        shield.overload_time = 3.0;
        shield.absorb(20.0, 1.0);
        assert_eq!(shield.status, ShieldStatus::Overloaded);
        shield.tick(2.0, 1.0);
        assert_eq!(shield.status, ShieldStatus::Overloaded);
        shield.tick(1.0, 1.0);
        assert_eq!(shield.status, ShieldStatus::Up);
        // Recharge delay starts from the collapse; since_last_damage already 3 s.
        shield.tick(1.0, 1.0);
        assert!(shield.current > 0.0, "shield should start regenerating");
    }

    #[test]
    fn an_empty_up_shield_does_not_collapse_again() {
        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        let first = shield.absorb(20.0, 1.0);
        assert!(first.collapsed);
        let overload_time = shield.overload_time;
        shield.tick(overload_time, 1.0);
        assert_eq!(shield.status, ShieldStatus::Up);
        assert!(shield.current.abs() < 1e-5);

        let second = shield.absorb(1.0, 1.0);
        assert!(!second.collapsed);
        assert!(second.absorbed.abs() < 1e-5);
        assert!((second.bleed - 1.0).abs() < 1e-5);
        assert_eq!(shield.status, ShieldStatus::Up);
        assert!(shield.overload_remaining.abs() < 1e-5);
    }

    #[test]
    fn manual_disable_regenerates_at_double_rate_without_delay() {
        let mut shield = ShieldState::new(40.0, 5.0, 10.0);
        shield.current = 10.0;
        shield.toggle_manual();
        assert_eq!(shield.status, ShieldStatus::ManuallyDisabled);
        shield.tick(1.0, 0.0);
        assert!((shield.current - 20.0).abs() < 1e-5);
        assert!(shield.demand(1.0).abs() < 1e-5);
        shield.toggle_manual();
        assert_eq!(shield.status, ShieldStatus::Up);
    }

    #[test]
    fn disabled_shield_module_clamps_the_pool() {
        let mut shield = ShieldState::new(40.0, 5.0, 4.0);
        shield.current = 35.0;
        shield.disable_module(30.0, 4.0, 1.0, 2.0);
        assert!((shield.max - 10.0).abs() < 1e-5);
        assert!((shield.current - 10.0).abs() < 1e-5);
        shield.disable_module(10.0, 1.0, 0.0, 0.0);
        assert!(!shield.present());
        assert!(shield.current.abs() < 1e-5);
    }
}
