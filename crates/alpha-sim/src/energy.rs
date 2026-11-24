//! The ship energy budget: reactor output, battery storage and the metered
//! switch that keeps old content free.
//!
//! Energy is metered only for a ship that fitted at least one reactor or
//! battery. Legacy ships have `metered == false`, so every consumer is free and
//! nothing browns out. For a metered ship each tick:
//!
//! 1. reactors refill the battery (`min(capacity, stored + output·dt)`),
//! 2. continuous demand is granted in the fixed order thrusters → shields →
//!    beams, each class scaled by `granted / demand`,
//! 3. discrete per-shot costs are paid afterwards with [`EnergyState::try_spend`].
//!
//! Keeping this here makes the budget deterministic and unit-testable; the game
//! only turns module data into a demand and applies the grant factors.

use serde::{Deserialize, Serialize};

/// Continuous demand for one tick, in energy units (already multiplied by
/// `dt` by the caller).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct EnergyDemand {
    pub thrusters: f32,
    pub shields: f32,
    pub beams: f32,
}

impl EnergyDemand {
    #[must_use]
    pub fn total(self) -> f32 {
        self.thrusters.max(0.0) + self.shields.max(0.0) + self.beams.max(0.0)
    }
}

/// The fraction of each continuous demand that was actually paid for this tick.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EnergyGrants {
    pub thrusters: f32,
    pub shields: f32,
    pub beams: f32,
}

impl Default for EnergyGrants {
    fn default() -> Self {
        Self {
            thrusters: 1.0,
            shields: 1.0,
            beams: 1.0,
        }
    }
}

impl EnergyGrants {
    #[must_use]
    pub fn all(amount: f32) -> Self {
        Self {
            thrusters: amount,
            shields: amount,
            beams: amount,
        }
    }
}

/// Runtime energy state of one ship.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EnergyState {
    pub stored: f32,
    pub capacity: f32,
    /// Reactor output per second.
    pub output: f32,
    /// Legacies without a reactor or battery are unmetered and free.
    pub metered: bool,
    /// True when the last tick could not fully feed a continuous class.
    pub brownout: bool,
    grants: EnergyGrants,
}

impl Default for EnergyState {
    fn default() -> Self {
        Self {
            stored: 0.0,
            capacity: 0.0,
            output: 0.0,
            metered: false,
            brownout: false,
            grants: EnergyGrants::default(),
        }
    }
}

impl EnergyState {
    #[must_use]
    pub fn new(capacity: f32, output: f32, metered: bool) -> Self {
        let capacity = capacity.max(0.0);
        Self {
            stored: capacity,
            capacity,
            output: output.max(0.0),
            metered,
            brownout: false,
            grants: EnergyGrants::default(),
        }
    }

    /// A legacy ship with no power system: everything is free.
    #[must_use]
    pub fn unmetered() -> Self {
        Self::new(0.0, 0.0, false)
    }

    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.capacity <= 0.0 {
            0.0
        } else {
            (self.stored / self.capacity).clamp(0.0, 1.0)
        }
    }

    /// Grants from the most recent [`Self::tick`], used by flight and weapons.
    #[must_use]
    pub fn grants(&self) -> EnergyGrants {
        self.grants
    }

    /// Add reactor output and grant continuous demand for this tick.
    pub fn tick(&mut self, dt: f32, demand: EnergyDemand) -> EnergyGrants {
        if !self.metered {
            self.brownout = false;
            self.grants = EnergyGrants::default();
            return self.grants;
        }

        self.stored = (self.stored + self.output * dt.max(0.0)).clamp(0.0, self.capacity);
        let mut available = self.stored;
        let mut spent = 0.0_f32;

        let mut grant = |requested: f32| {
            let requested = requested.max(0.0);
            if requested <= f32::EPSILON {
                return 1.0;
            }
            let granted = requested.min(available.max(0.0));
            available -= granted;
            spent += granted;
            granted / requested
        };

        let thrusters = grant(demand.thrusters);
        let shields = grant(demand.shields);
        let beams = grant(demand.beams);
        self.grants = EnergyGrants {
            thrusters,
            shields,
            beams,
        };
        self.stored = (self.stored - spent).max(0.0);
        self.brownout = self.grants.thrusters < 0.999
            || self.grants.shields < 0.999
            || self.grants.beams < 0.999;
        self.grants
    }

    /// Pay a discrete cost in full. Returns `false` when the ship cannot afford
    /// it; there is no partial charge.
    pub fn try_spend(&mut self, amount: f32) -> bool {
        if !self.metered || amount <= f32::EPSILON {
            return true;
        }
        if self.stored + f32::EPSILON < amount {
            return false;
        }
        self.stored = (self.stored - amount).max(0.0);
        true
    }

    /// Remove a disabled reactor's output.
    pub fn disable_reactor(&mut self, power: f32) {
        self.output = (self.output - power.max(0.0)).max(0.0);
    }

    /// Add a repaired reactor's output back.
    pub fn restore_reactor(&mut self, power: f32) {
        self.output += power.max(0.0);
    }

    /// Remove a disabled battery's storage and clamp the charge.
    pub fn disable_battery(&mut self, capacity: f32) {
        self.capacity = (self.capacity - capacity.max(0.0)).max(0.0);
        self.stored = self.stored.min(self.capacity);
    }

    /// Add a repaired battery's storage back. It comes back empty.
    pub fn restore_battery(&mut self, capacity: f32) {
        self.capacity += capacity.max(0.0);
    }

    /// Time until the battery is empty at a sustained net draw. `None` means
    /// the reactor keeps up (or the ship is unmetered).
    #[must_use]
    pub fn time_to_empty(&self, sustained_draw: f32) -> Option<f32> {
        if !self.metered {
            return None;
        }
        let net = sustained_draw.max(0.0) - self.output;
        if net <= f32::EPSILON || self.capacity <= 0.0 {
            return None;
        }
        Some(self.stored.max(0.0) / net)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_ships_are_free_and_never_brown_out() {
        let mut energy = EnergyState::unmetered();
        let grants = energy.tick(
            1.0,
            EnergyDemand {
                thrusters: 100.0,
                shields: 100.0,
                beams: 100.0,
            },
        );
        assert_eq!(grants, EnergyGrants::default());
        assert!(!energy.brownout);
        assert!(energy.try_spend(1_000.0));
    }

    #[test]
    fn continuous_demand_is_granted_in_priority_order() {
        let mut energy = EnergyState::new(10.0, 0.0, true);
        let grants = energy.tick(
            1.0,
            EnergyDemand {
                thrusters: 6.0,
                shields: 6.0,
                beams: 6.0,
            },
        );
        assert!((grants.thrusters - 1.0).abs() < 1e-5);
        assert!((grants.shields - 4.0 / 6.0).abs() < 1e-5);
        assert!(grants.beams.abs() < 1e-5);
        assert!(energy.brownout);
        assert!(energy.stored.abs() < 1e-5);
    }

    #[test]
    fn reactor_output_refills_before_grants() {
        let mut energy = EnergyState::new(10.0, 4.0, true);
        energy.stored = 0.0;
        let grants = energy.tick(
            0.5,
            EnergyDemand {
                thrusters: 2.0,
                ..Default::default()
            },
        );
        assert!((grants.thrusters - 1.0).abs() < 1e-5);
        assert!(energy.stored.abs() < 1e-5);
    }

    #[test]
    fn discrete_costs_are_paid_in_full_or_not_at_all() {
        let mut energy = EnergyState::new(5.0, 0.0, true);
        assert!(energy.try_spend(3.0));
        assert!(!energy.try_spend(3.0));
        assert!((energy.stored - 2.0).abs() < 1e-5);
        assert!(energy.try_spend(2.0));
        assert!(energy.stored.abs() < 1e-5);
    }

    #[test]
    fn time_to_empty_uses_net_draw() {
        let mut energy = EnergyState::new(20.0, 5.0, true);
        assert_eq!(energy.time_to_empty(5.0), None);
        let time = energy.time_to_empty(10.0).expect("net draw drains");
        assert!((time - 4.0).abs() < 1e-5);
        energy.disable_battery(20.0);
        assert_eq!(energy.time_to_empty(10.0), None);
    }
}
