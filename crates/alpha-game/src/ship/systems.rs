//! The fitted module list: who takes internal damage, what the crew repairs and
//! how a shield breach disrupts the grid.

use alpha_content::defs::{AutofirePriority, ModuleKind, UtilityEffect};
use alpha_sim::flight::FlightBonus;
use bevy::prelude::*;

use super::ModuleRuntime;

#[derive(Component, Debug)]
pub struct ShipSystems {
    pub modules: Vec<ModuleRuntime>,
    pub selected_groups: u8,
    pub autofire_groups: u8,
    pub group_priorities: [AutofirePriority; 5],
    /// The module the crew is repairing, if any.
    pub repair_target: Option<usize>,
}

/// What a ship's working ECM does to hostile missiles near it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jamming {
    pub radius: f32,
    /// Share of the missile's turn rate taken away.
    pub penalty: f32,
    /// Chance per second that a missile loses its lock.
    pub lock_break: f32,
}

/// Weapon multipliers of a ship's fire-control modules; all 1.0 without any.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FireControl {
    pub tracking: f32,
    pub spread: f32,
    pub seek_range: f32,
}

impl Default for FireControl {
    fn default() -> Self {
        Self {
            tracking: 1.0,
            spread: 1.0,
            seek_range: 1.0,
        }
    }
}

impl Default for ShipSystems {
    fn default() -> Self {
        Self {
            modules: Vec::new(),
            selected_groups: 1,
            autofire_groups: 0,
            group_priorities: [AutofirePriority::Target; 5],
            repair_target: None,
        }
    }
}

impl ShipSystems {
    /// How internal damage around a hull-local impact point is shared among
    /// the working modules: `(module index, damage)` pairs adding up to
    /// `amount`. Weights fall off with distance over `radius` (always wide
    /// enough that the nearest module takes part), so the nearest module takes
    /// the most and its neighbours the rest. Armour plating is not a target,
    /// and offline modules are skipped so later hits go to something working.
    /// Empty when no module can take damage.
    pub fn spread_damage(&self, local: Vec2, amount: f32, radius: f32) -> Vec<(usize, f32)> {
        let targets: Vec<(usize, f32)> = self
            .modules
            .iter()
            .enumerate()
            .filter(|(_, module)| {
                module.operational && !matches!(module.module.effect, ModuleKind::Armor { .. })
            })
            .map(|(index, module)| (index, module.mount.offset.distance(local)))
            .collect();
        let Some(nearest) = targets
            .iter()
            .map(|(_, distance)| *distance)
            .reduce(f32::min)
        else {
            return Vec::new();
        };
        let reach = radius.max(nearest * 1.25).max(f32::EPSILON);
        let weights: Vec<(usize, f32)> = targets
            .iter()
            .map(|&(index, distance)| (index, (1.0 - distance / reach).max(0.0).powi(2)))
            .filter(|(_, weight)| *weight > 0.0)
            .collect();
        let total: f32 = weights.iter().map(|(_, weight)| weight).sum();
        weights
            .into_iter()
            .map(|(index, weight)| (index, amount * weight / total))
            .collect()
    }

    /// Damage a module. Returns `true` if this hit took it offline.
    pub fn damage_module(&mut self, index: usize, amount: f32) -> bool {
        let Some(module) = self.modules.get_mut(index) else {
            return false;
        };
        if !module.operational || amount <= 0.0 {
            return false;
        }
        module.health = (module.health - amount).max(0.0);
        if module.health <= 0.0 {
            module.operational = false;
            true
        } else {
            false
        }
    }

    pub fn operational(&self) -> usize {
        self.modules
            .iter()
            .filter(|module| module.operational)
            .count()
    }

    /// The module the crew should work on: an offline module first (the one
    /// already in progress, else the first in fitting order), then a damaged
    /// working one, again keeping the current one. Armour plating cannot be
    /// repaired in combat.
    fn pick_repair_target(&self) -> Option<usize> {
        let current = self
            .repair_target
            .filter(|index| self.modules.get(*index).is_some());
        let repairable =
            |index: &usize| !matches!(self.modules[*index].module.effect, ModuleKind::Armor { .. });
        let offline = |index: &usize| repairable(index) && !self.modules[*index].operational;
        let damaged = |index: &usize| {
            let module = &self.modules[*index];
            repairable(index) && module.health < module.max_health
        };
        current
            .filter(offline)
            .or_else(|| (0..self.modules.len()).find(offline))
            .or_else(|| current.filter(damaged))
            .or_else(|| (0..self.modules.len()).find(damaged))
    }

    /// The effects of the utility modules that are working right now:
    /// operational and not disrupted.
    pub fn active_utilities(&self) -> impl Iterator<Item = UtilityEffect> + '_ {
        self.modules
            .iter()
            .filter(|module| module.operational && module.disrupted <= 0.0)
            .filter_map(|module| match &module.module.effect {
                ModuleKind::Utility { effect } => Some(effect.clone()),
                _ => None,
            })
    }

    /// Product of all working crew quarters' repair multipliers.
    pub fn repair_mult(&self) -> f32 {
        self.active_utilities()
            .map(|effect| match effect {
                UtilityEffect::CrewQuarters { repair_mult } => repair_mult,
                _ => 1.0,
            })
            .product()
    }

    /// Product of all working surge protectors' timeout multipliers.
    pub fn breach_timeout_mult(&self) -> f32 {
        self.active_utilities()
            .map(|effect| match effect {
                UtilityEffect::SurgeProtector { timeout_mult } => timeout_mult,
                _ => 1.0,
            })
            .product()
    }

    /// Weapon multipliers from the working fire-control modules.
    pub fn fire_control(&self) -> FireControl {
        let mut control = FireControl::default();
        for effect in self.active_utilities() {
            match effect {
                UtilityEffect::TargetingComputer {
                    tracking_mult,
                    spread_mult,
                } => {
                    control.tracking *= tracking_mult;
                    control.spread *= spread_mult;
                }
                UtilityEffect::SensorArray { seek_range_mult } => {
                    control.seek_range *= seek_range_mult;
                }
                _ => {}
            }
        }
        control
    }

    /// Flight changes from the working afterburners, dampers and gyros.
    pub fn flight_bonus(&self) -> FlightBonus {
        let mut bonus = FlightBonus::default();
        for effect in self.active_utilities() {
            match effect {
                UtilityEffect::Afterburner { boost_bonus } => bonus.boost += boost_bonus,
                UtilityEffect::InertialDampers { angular_drag_add } => {
                    bonus.angular_drag += angular_drag_add;
                }
                UtilityEffect::GyroStabiliser { turn_mult, .. } => bonus.turn_thrust *= turn_mult,
                _ => {}
            }
        }
        bonus
    }

    /// Product of the working gyro stabilisers' hit-spin multipliers.
    pub fn hit_spin_mult(&self) -> f32 {
        self.active_utilities()
            .map(|effect| match effect {
                UtilityEffect::GyroStabiliser { hit_spin_mult, .. } => hit_spin_mult,
                _ => 1.0,
            })
            .product()
    }

    /// The strongest working ECM suite's effect on each number, if any.
    pub fn jamming(&self) -> Option<Jamming> {
        self.active_utilities()
            .filter_map(|effect| match effect {
                UtilityEffect::EcmSuite {
                    radius,
                    turn_penalty,
                    lock_break,
                } => Some(Jamming {
                    radius,
                    penalty: turn_penalty,
                    lock_break,
                }),
                _ => None,
            })
            .reduce(|a, b| Jamming {
                radius: a.radius.max(b.radius),
                penalty: a.penalty.max(b.penalty),
                lock_break: a.lock_break.max(b.lock_break),
            })
    }

    /// How far from the hull the working salvage rigs pull free ore in.
    pub fn ore_pull_range(&self) -> f32 {
        self.active_utilities()
            .map(|effect| match effect {
                UtilityEffect::Salvage { pull_range, .. } => pull_range,
                _ => 0.0,
            })
            .sum()
    }

    /// Armour health per second the working nanite plating restores per region.
    pub fn armour_regeneration(&self) -> f32 {
        self.active_utilities()
            .map(|effect| match effect {
                UtilityEffect::NanitePlating { armour_per_s } => armour_per_s,
                _ => 0.0,
            })
            .sum()
    }

    /// Let the crew repair one module for `dt`. `rate` is the share of max
    /// health repaired per second. Returns the module that came back online,
    /// so the caller can restore its effects.
    pub fn repair(&mut self, dt: f32, rate: f32, online_fraction: f32) -> Option<usize> {
        self.repair_target = self.pick_repair_target();
        let index = self.repair_target?;
        let module = &mut self.modules[index];
        module.health =
            (module.health + module.max_health * rate.max(0.0) * dt).min(module.max_health);
        if !module.operational
            && module.health >= module.max_health * online_fraction.clamp(0.0, 1.0)
        {
            module.operational = true;
            return Some(index);
        }
        None
    }

    /// Advance disruption timers. Disrupted modules keep their health.
    pub fn update_disruption(&mut self, dt: f32) {
        for module in &mut self.modules {
            module.disrupted = (module.disrupted - dt).max(0.0);
        }
    }

    /// Knock out the working modules that depend on the energy grid after a
    /// shield breach. A module is out for `severity * dependence *
    /// max_timeout` seconds (never more than `max_timeout`), so a weak breach
    /// only takes the most grid-bound systems, briefly, and a hard one takes
    /// most of them for longer. No health is lost, and a longer timeout already
    /// running is kept. Returns the modules whose timeout grew.
    pub fn disrupt_by_grid(&mut self, severity: f32, max_timeout: f32) -> Vec<usize> {
        let max_timeout = max_timeout.max(0.0) * self.breach_timeout_mult();
        let mut affected = Vec::new();
        for (index, module) in self.modules.iter_mut().enumerate() {
            if !module.operational || module.grid_dependence <= 0.0 {
                continue;
            }
            let timeout = (severity * module.grid_dependence * max_timeout).clamp(0.0, max_timeout);
            if timeout > module.disrupted {
                module.disrupted = timeout;
                affected.push(index);
            }
        }
        affected
    }

    /// Names of modules currently disrupted by a shield collapse.
    pub fn disrupted_names(&self) -> Vec<&str> {
        self.modules
            .iter()
            .filter(|module| module.operational && module.disrupted > 0.0)
            .map(|module| module.module.name.as_str())
            .collect()
    }

    pub fn total(&self) -> usize {
        self.modules.len()
    }

    /// Names of offline modules, for the HUD and the result screen.
    pub fn offline_names(&self) -> Vec<&str> {
        self.modules
            .iter()
            .filter(|module| !module.operational)
            .map(|module| module.module.name.as_str())
            .collect()
    }
}
