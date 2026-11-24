//! The single global shield pool per ship.
//!
//! Shields sit in front of armour and structure. A hit is scaled by the weapon
//! type's `shield_damage`; if it depletes the pool the shield collapses, the
//! leftover is converted back and bleeds into the normal armour/structure
//! resolver, and the shield overloads: it stays down while it recharges to full
//! at its normal regen rate, then comes back up on its own. Manual disabling is
//! the counter-play: it absorbs nothing but regenerates faster, with no delay
//! and no energy cost, and can be switched back on at any time after a short
//! charge-up.

use serde::{Deserialize, Serialize};

/// Default seconds from switching a shield on until it absorbs hits, used when
/// content does not override it.
pub const DEFAULT_CHARGEUP_TIME: f32 = 0.5;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShieldStatus {
    #[default]
    Up,
    /// Collapsed: absorbs nothing and recharges to full before coming back up.
    Overloaded,
    ManuallyDisabled,
    /// Switched on and not absorbing yet; up when `chargeup_remaining` ends.
    ChargingUp,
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
    /// Seconds from switching the shield on until it absorbs hits.
    pub chargeup_time: f32,
    pub chargeup_remaining: f32,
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
            chargeup_time: DEFAULT_CHARGEUP_TIME,
            chargeup_remaining: 0.0,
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
        if damage <= 0.0 || !self.is_up() || shield_damage <= f32::EPSILON {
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

        match self.status {
            ShieldStatus::ChargingUp => {
                self.chargeup_remaining = (self.chargeup_remaining - dt).max(0.0);
                if self.chargeup_remaining <= 0.0 {
                    self.status = ShieldStatus::Up;
                }
            }
            ShieldStatus::Overloaded => {
                // No recharge delay: the cooldown is the time to refill.
                self.regenerate(regen_factor.clamp(0.0, 1.0), dt);
                if self.current >= self.max {
                    self.status = ShieldStatus::Up;
                }
            }
            ShieldStatus::ManuallyDisabled => self.regenerate(2.0, dt),
            ShieldStatus::Up => {
                if self.since_last_damage >= self.recharge_delay {
                    self.regenerate(regen_factor.clamp(0.0, 1.0), dt);
                }
            }
        }
    }

    fn regenerate(&mut self, factor: f32, dt: f32) {
        if self.max <= 0.0 || factor <= 0.0 || self.regen <= 0.0 {
            return;
        }
        self.current = (self.current + self.regen * factor * dt).min(self.max);
    }

    /// Toggle the manual disable. Switching on goes through a short charge-up
    /// before the shield absorbs again. An overloaded shield ignores the toggle
    /// until it has recharged.
    pub fn toggle_manual(&mut self) {
        if !self.present() {
            return;
        }
        match self.status {
            ShieldStatus::Up | ShieldStatus::ChargingUp => {
                self.status = ShieldStatus::ManuallyDisabled;
            }
            ShieldStatus::ManuallyDisabled => {
                self.chargeup_remaining = self.chargeup_time.max(0.0);
                self.status = if self.chargeup_remaining > 0.0 {
                    ShieldStatus::ChargingUp
                } else {
                    ShieldStatus::Up
                };
            }
            ShieldStatus::Overloaded => {}
        }
    }

    /// Energy demand for one tick, in energy units.
    #[must_use]
    pub fn demand(&self, dt: f32) -> f32 {
        if !self.present() {
            return 0.0;
        }
        let refilling = self.current < self.max && self.regen > 0.0;
        let per_second = match self.status {
            ShieldStatus::Up => {
                let regenerating = refilling && self.since_last_damage >= self.recharge_delay;
                self.upkeep + if regenerating { self.regen_cost } else { 0.0 }
            }
            ShieldStatus::Overloaded if refilling => self.regen_cost,
            _ => 0.0,
        };
        per_second.max(0.0) * dt.max(0.0)
    }

    /// Add the bonuses of a repaired shield module back. Current charge is
    /// kept; a shield that had no capacity left comes back overloaded, so it
    /// recharges to full before it absorbs.
    pub fn restore_module(&mut self, capacity: f32, regen: f32, upkeep: f32, regen_cost: f32) {
        let was_present = self.present();
        self.max += capacity.max(0.0);
        self.regen += regen.max(0.0);
        self.upkeep += upkeep.max(0.0);
        self.regen_cost += regen_cost.max(0.0);
        if !was_present && self.present() {
            self.current = 0.0;
            self.status = ShieldStatus::Overloaded;
        }
    }

    /// Remove the bonuses of a disabled shield module. Current charge is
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
        assert_eq!(shield.status, ShieldStatus::Overloaded);

        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        let result = shield.absorb(30.0, 0.5);
        // 30 * 0.5 = 15 effective; 5 leftover converts back to 10 raw.
        assert!((result.bleed - 10.0).abs() < 1e-5);
    }

    #[test]
    fn an_overloaded_shield_recharges_to_full_before_coming_back_up() {
        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        shield.regen_cost = 2.0;
        assert!(shield.absorb(20.0, 1.0).collapsed);

        // Down while recharging: hits pass through and the toggle is ignored.
        let hit = shield.absorb(5.0, 1.0);
        assert!(!hit.collapsed);
        assert!((hit.bleed - 5.0).abs() < 1e-5);
        shield.toggle_manual();
        assert_eq!(shield.status, ShieldStatus::Overloaded);
        assert!(
            (shield.demand(1.0) - 2.0).abs() < 1e-5,
            "refill costs regen energy"
        );

        // A brownout slows the refill; there is no recharge delay.
        shield.tick(1.0, 0.5);
        assert!((shield.current - 2.5).abs() < 1e-5);
        shield.tick(1.0, 1.0);
        assert_eq!(shield.status, ShieldStatus::Overloaded);
        shield.tick(0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::Up);
        assert!((shield.current - 10.0).abs() < 1e-5);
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
    }

    #[test]
    fn switching_on_charges_up_before_absorbing() {
        let mut shield = ShieldState::new(40.0, 5.0, 10.0);
        shield.toggle_manual();
        shield.toggle_manual();
        assert_eq!(shield.status, ShieldStatus::ChargingUp);
        let hit = shield.absorb(10.0, 1.0);
        assert!(
            (hit.bleed - 10.0).abs() < 1e-5,
            "not absorbing while charging"
        );
        shield.tick(DEFAULT_CHARGEUP_TIME * 0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::ChargingUp);
        shield.tick(DEFAULT_CHARGEUP_TIME * 0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::Up);
        assert!(!shield.absorb(10.0, 1.0).collapsed);
        assert!((shield.current - 30.0).abs() < 1e-5);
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

    #[test]
    fn a_restored_shield_module_recharges_before_absorbing() {
        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        shield.disable_module(10.0, 5.0, 0.0, 0.0);
        shield.restore_module(10.0, 5.0, 0.0, 0.0);
        assert_eq!(shield.status, ShieldStatus::Overloaded);
        assert!((shield.max - 10.0).abs() < 1e-5);
        shield.tick(2.0, 1.0);
        assert_eq!(shield.status, ShieldStatus::Up);
    }
}
