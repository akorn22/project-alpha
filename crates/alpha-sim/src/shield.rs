//! The single global shield pool per ship.
//!
//! Shields sit in front of armour and structure. A hit is scaled by the weapon
//! type's `shield_damage`. A hit that depletes the pool is absorbed in full:
//! nothing bleeds through. The shield then overloads and stays locked out for
//! `overload_base` plus a time that grows with the overflow, the damage beyond
//! what the pool still held, and the overflow also gives the breach its
//! `severity`, which decides how long grid-bound ship systems are knocked out.
//! After the lockout the shield recharges, absorbing nothing, and only comes
//! back up once the pool has reached `restart_fraction` of its capacity (full
//! by default), so the next hit never finds an empty shield. Manual disabling is the
//! counter-play: it absorbs nothing but regenerates faster, with no delay and
//! no energy cost, and can be switched back on at any time after a short
//! charge-up.

use serde::{Deserialize, Serialize};

/// Default seconds from switching a shield on until it absorbs hits, used when
/// content does not override it.
pub const DEFAULT_CHARGEUP_TIME: f32 = 0.5;
/// Default lockout after a breach, before any overflow is added.
pub const DEFAULT_OVERLOAD_BASE: f32 = 3.0;
/// Default extra lockout seconds per point of overflow.
pub const DEFAULT_OVERLOAD_PER_DAMAGE: f32 = 0.05;
/// Default longest lockout a single breach can cause, in seconds.
pub const DEFAULT_OVERLOAD_MAX: f32 = 12.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShieldStatus {
    #[default]
    Up,
    /// Breached: absorbs nothing and does not recharge until the lockout ends.
    Overloaded,
    /// Lockout over: absorbs nothing while the pool recharges, then comes back
    /// up once it holds `restart_fraction` of its capacity.
    Recharging,
    ManuallyDisabled,
    /// Switched on and not absorbing yet; up when `chargeup_remaining` ends.
    ChargingUp,
}

impl ShieldStatus {
    /// Down after a breach: locked out or recharging.
    #[must_use]
    pub fn is_breached(self) -> bool {
        matches!(self, ShieldStatus::Overloaded | ShieldStatus::Recharging)
    }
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
    /// Seconds of lockout left while overloaded.
    pub lockout_remaining: f32,
    /// Lockout after a breach before any overflow is added, in seconds.
    pub overload_base: f32,
    /// Extra lockout seconds per point of overflow.
    pub overload_per_damage: f32,
    /// Longest lockout one breach can cause, in seconds.
    pub overload_max: f32,
    /// Share of its capacity a breached shield must recharge before it comes
    /// back up. Full (1) by default; modules and special shields can lower it.
    pub restart_fraction: f32,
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
            lockout_remaining: 0.0,
            overload_base: DEFAULT_OVERLOAD_BASE,
            overload_per_damage: DEFAULT_OVERLOAD_PER_DAMAGE,
            overload_max: DEFAULT_OVERLOAD_MAX,
            restart_fraction: 1.0,
        }
    }
}

/// What happened to one incoming hit at the shield layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShieldAbsorb {
    /// Damage that is not absorbed and goes on to armour and structure. Only
    /// non-zero when the shield is not absorbing at all; a breaking hit is
    /// absorbed in full.
    pub bleed: f32,
    /// Damage removed by the shield.
    pub absorbed: f32,
    pub collapsed: bool,
    /// Damage beyond what the pool still held, in shield-damage units, scaled
    /// by the type's overflow factor. Zero unless the hit breached the shield.
    pub overflow: f32,
    /// `overflow` as a share of the pool's capacity: how hard the breach was.
    pub severity: f32,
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

    /// Absorb one hit. `shield_damage` is the damage type's efficiency and
    /// `overflow_factor` how much a breach by this type counts for.
    pub fn absorb(
        &mut self,
        damage: f32,
        shield_damage: f32,
        overflow_factor: f32,
    ) -> ShieldAbsorb {
        if damage <= 0.0 || !self.is_up() || shield_damage <= f32::EPSILON {
            return ShieldAbsorb {
                bleed: damage.max(0.0),
                absorbed: 0.0,
                collapsed: false,
                overflow: 0.0,
                severity: 0.0,
            };
        }

        self.since_last_damage = 0.0;
        let effective = damage * shield_damage;
        if effective < self.current {
            self.current = (self.current - effective).max(0.0);
            return ShieldAbsorb {
                bleed: 0.0,
                absorbed: damage,
                collapsed: false,
                overflow: 0.0,
                severity: 0.0,
            };
        }

        // The hit that breaks the shield is absorbed whole; what it had left
        // over decides how long the shield stays down and how hard the grid
        // is hit.
        let overflow = (effective - self.current).max(0.0) * overflow_factor.max(0.0);
        self.current = 0.0;
        self.status = ShieldStatus::Overloaded;
        self.lockout_remaining = (self.overload_base + overflow * self.overload_per_damage)
            .clamp(0.0, self.overload_max.max(self.overload_base));
        ShieldAbsorb {
            bleed: 0.0,
            absorbed: damage,
            collapsed: true,
            overflow,
            severity: overflow / self.max.max(f32::EPSILON),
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
                // Locked out: no absorbing and no regeneration.
                self.lockout_remaining = (self.lockout_remaining - dt).max(0.0);
                if self.lockout_remaining <= 0.0 {
                    self.status = ShieldStatus::Recharging;
                }
            }
            ShieldStatus::Recharging => {
                // No recharge delay, and nothing absorbed until it is ready.
                self.regenerate(regen_factor.clamp(0.0, 1.0), dt);
                if self.current >= self.restart_fraction.clamp(0.0, 1.0) * self.max - 1e-4 {
                    self.status = ShieldStatus::Up;
                    self.since_last_damage = 0.0;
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
            ShieldStatus::Overloaded | ShieldStatus::Recharging => {}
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
            ShieldStatus::Recharging if refilling => self.regen_cost,
            _ => 0.0,
        };
        per_second.max(0.0) * dt.max(0.0)
    }

    /// Add the bonuses of a repaired shield module back. Current charge is
    /// kept; a shield that had no capacity left comes back overloaded for the
    /// base lockout before it absorbs.
    pub fn restore_module(&mut self, capacity: f32, regen: f32, upkeep: f32, regen_cost: f32) {
        let was_present = self.present();
        self.max += capacity.max(0.0);
        self.regen += regen.max(0.0);
        self.upkeep += upkeep.max(0.0);
        self.regen_cost += regen_cost.max(0.0);
        if !was_present && self.present() {
            self.current = 0.0;
            self.status = ShieldStatus::Overloaded;
            self.lockout_remaining = self.overload_base;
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
        let result = shield.absorb(10.0, 1.0, 1.0);
        assert!(result.absorbed > 0.0);
        assert_eq!(result.bleed, 0.0);
        assert!(!result.collapsed);
        assert!((shield.current - 30.0).abs() < 1e-5);
    }

    #[test]
    fn the_breaking_hit_is_absorbed_whole_and_its_overflow_is_reported() {
        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        // 30 * 0.5 = 15 effective against a pool of 10: overflow 5.
        let result = shield.absorb(30.0, 0.5, 1.0);
        assert!(result.collapsed);
        assert_eq!(result.bleed, 0.0, "nothing bleeds through a breach");
        assert!((result.absorbed - 30.0).abs() < 1e-5);
        assert!((result.overflow - 5.0).abs() < 1e-5);
        assert!((result.severity - 0.5).abs() < 1e-5);
        assert!(shield.current.abs() < 1e-5);
        assert_eq!(shield.status, ShieldStatus::Overloaded);

        // An exact fit breaches without overflow.
        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        let result = shield.absorb(20.0, 0.5, 1.0);
        assert!(result.collapsed);
        assert!(result.overflow.abs() < 1e-5);
    }

    #[test]
    fn overflow_lengthens_the_lockout_and_the_type_factor_scales_it() {
        let lockout = |damage: f32, factor: f32| {
            let mut shield = ShieldState::new(10.0, 5.0, 4.0);
            shield.absorb(damage, 1.0, factor);
            shield.lockout_remaining
        };
        let base = lockout(10.0, 1.0);
        assert!((base - DEFAULT_OVERLOAD_BASE).abs() < 1e-5);
        assert!(lockout(30.0, 1.0) > base);
        assert!(lockout(30.0, 2.0) > lockout(30.0, 1.0));
        assert!(
            (lockout(10_000.0, 1.0) - DEFAULT_OVERLOAD_MAX).abs() < 1e-5,
            "the lockout is capped"
        );
    }

    #[test]
    fn after_the_lockout_the_shield_recharges_down_and_only_comes_up_full() {
        let mut shield = ShieldState::new(10.0, 5.0, 2.0);
        shield.regen_cost = 2.0;
        assert!(shield.absorb(20.0, 1.0, 1.0).collapsed);
        let lockout = shield.lockout_remaining;

        // Locked out: hits pass through, the toggle is ignored, nothing
        // recharges and nothing is paid for.
        let hit = shield.absorb(5.0, 1.0, 1.0);
        assert!(!hit.collapsed);
        assert!((hit.bleed - 5.0).abs() < 1e-5);
        shield.toggle_manual();
        assert_eq!(shield.status, ShieldStatus::Overloaded);
        assert!(
            shield.demand(1.0).abs() < 1e-5,
            "no regen cost while locked out"
        );
        shield.tick(lockout - 0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::Overloaded);
        assert!(shield.current.abs() < 1e-5);

        // Lockout over: recharging, still absorbing nothing, and it pays for
        // the recharge.
        shield.tick(0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::Recharging);
        assert!((shield.demand(1.0) - 2.0).abs() < 1e-5);
        let hit = shield.absorb(3.0, 1.0, 1.0);
        assert!(
            (hit.bleed - 3.0).abs() < 1e-5,
            "a recharging shield absorbs nothing"
        );
        shield.toggle_manual();
        assert_eq!(
            shield.status,
            ShieldStatus::Recharging,
            "the toggle is ignored"
        );

        // A brownout slows the recharge; it is up only when full.
        shield.tick(1.0, 0.5);
        assert!((shield.current - 2.5).abs() < 1e-5);
        shield.tick(1.0, 1.0);
        assert_eq!(shield.status, ShieldStatus::Recharging);
        shield.tick(0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::Up);
        assert!((shield.current - 10.0).abs() < 1e-5);
    }

    #[test]
    fn the_next_hit_after_coming_back_does_not_breach_it_again() {
        let mut shield = ShieldState::new(10.0, 5.0, 2.0);
        shield.absorb(20.0, 1.0, 1.0);
        shield.tick(shield.lockout_remaining, 1.0);
        for _ in 0..10 {
            shield.tick(1.0, 1.0);
        }
        assert_eq!(shield.status, ShieldStatus::Up);
        assert!(
            !shield.absorb(6.0, 1.0, 1.0).collapsed,
            "a full pool takes a hit"
        );
    }

    #[test]
    fn a_lower_restart_fraction_brings_the_shield_back_sooner() {
        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        shield.restart_fraction = 0.5;
        shield.absorb(20.0, 1.0, 1.0);
        shield.tick(shield.lockout_remaining, 1.0);
        assert_eq!(shield.status, ShieldStatus::Recharging);
        shield.tick(0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::Recharging);
        shield.tick(0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::Up);
        assert!((shield.current - 5.0).abs() < 1e-5);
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
        let hit = shield.absorb(10.0, 1.0, 1.0);
        assert!(
            (hit.bleed - 10.0).abs() < 1e-5,
            "not absorbing while charging"
        );
        shield.tick(DEFAULT_CHARGEUP_TIME * 0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::ChargingUp);
        shield.tick(DEFAULT_CHARGEUP_TIME * 0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::Up);
        assert!(!shield.absorb(10.0, 1.0, 1.0).collapsed);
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
    fn a_restored_shield_module_stays_locked_out_for_the_base_time() {
        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        shield.disable_module(10.0, 5.0, 0.0, 0.0);
        shield.restore_module(10.0, 5.0, 0.0, 0.0);
        assert_eq!(shield.status, ShieldStatus::Overloaded);
        assert!((shield.max - 10.0).abs() < 1e-5);
        shield.tick(DEFAULT_OVERLOAD_BASE - 0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::Overloaded);
        shield.tick(0.5, 1.0);
        assert_eq!(shield.status, ShieldStatus::Recharging);
    }
}
