//! Hull, armour and shield damage, and the module bonuses that feed it.

use alpha_content::ShipBuild;
use alpha_content::defs::{
    ModuleCondition, ModuleKind, RegionCondition, ShipCondition, UtilityEffect,
};
use alpha_sim::damage::{ArmorRegion, ShipHealth, Structure};
use alpha_sim::energy::EnergyState;
use alpha_sim::shield::ShieldState;
use bevy::prelude::*;

use super::{ModuleRuntime, ShipSystems};

/// Bevy component wrapper around the simulation health state.
#[derive(Component, Debug, Clone)]
pub struct Health(pub ShipHealth);

impl std::ops::Deref for Health {
    type Target = ShipHealth;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Health {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Health {
    #[must_use]
    pub fn from_build(build: &ShipBuild) -> Self {
        let armor = build
            .armor_regions
            .iter()
            .map(|region| {
                ArmorRegion::new(
                    region.id.clone(),
                    region.polygon.clone(),
                    region.armor,
                    region.health,
                )
            })
            .collect();
        let shield = (build.shield > 0.0).then(|| ShieldState {
            current: build.shield + build.shield_boost,
            max: build.shield + build.shield_boost,
            regen: build.shield_regen + build.shield_boost_regen,
            recharge_delay: build.shield_recharge_delay,
            upkeep: build.shield_upkeep,
            regen_cost: build.shield_regen_cost,
            ..Default::default()
        });
        Self(ShipHealth::with_shield(
            Structure::new(build.hull),
            armor,
            shield,
        ))
    }

    /// Remove or restore a module's armour and shield bonuses when it goes
    /// offline or comes back online. Armour plating is never repaired in
    /// combat, so it only ever loses its bonus.
    fn set_module_bonus(&mut self, fitted: &ModuleRuntime, online: bool) {
        let module = &fitted.module;
        match &module.effect {
            ModuleKind::Armor {
                armor_bonus,
                health_bonus,
                ..
            } => {
                if let Some(region) = module.armor_region(&fitted.mount)
                    && !online
                {
                    self.remove_armor_bonus(region, *armor_bonus, *health_bonus);
                }
            }
            ModuleKind::Shield {
                capacity,
                regen,
                upkeep,
                regen_cost,
                ..
            } => {
                if let Some(shield) = &mut self.shield {
                    if online {
                        shield.restore_module(*capacity, *regen, *upkeep, *regen_cost);
                    } else {
                        shield.disable_module(*capacity, *regen, *upkeep, *regen_cost);
                    }
                }
            }
            ModuleKind::Utility {
                effect: UtilityEffect::ShieldBooster { capacity, regen },
            } => {
                if let Some(shield) = &mut self.shield {
                    if online {
                        shield.restore_module(*capacity, *regen, 0.0, 0.0);
                    } else {
                        shield.disable_module(*capacity, *regen, 0.0, 0.0);
                    }
                }
            }
            _ => {}
        }
    }

    /// Nanites close armour damage: every region that is not stripped gains
    /// `amount` health, up to its maximum. Stripped regions stay stripped.
    pub fn regenerate_armour(&mut self, amount: f32) {
        for region in self.armor.iter_mut().filter(|region| !region.stripped) {
            region.health = (region.health + amount).min(region.max_health);
        }
    }

    /// Remove the bonuses of a disabled armour plate. Current region health is
    /// clamped to the new maximum.
    fn remove_armor_bonus(&mut self, region_id: &str, armor_bonus: f32, health_bonus: f32) {
        let Some(region) = self.armor.iter_mut().find(|region| region.id == region_id) else {
            return;
        };
        region.armor = (region.armor - armor_bonus).max(0.0);
        region.max_health = (region.max_health - health_bonus).max(0.0);
        region.health = region.health.min(region.max_health);
        if region.max_health <= 0.0 {
            region.health = 0.0;
            region.stripped = true;
        }
    }
}

/// Apply a module going offline (`online == false`) or coming back online:
/// its armour, shield, reactor and battery contributions are removed or
/// restored. Weapons and engines only check `operational`.
pub fn set_module_online(
    health: &mut Health,
    energy: Option<&mut EnergyState>,
    fitted: &ModuleRuntime,
    online: bool,
) {
    health.set_module_bonus(fitted, online);
    let Some(energy) = energy else {
        return;
    };
    match fitted.module.effect {
        ModuleKind::Reactor { power } if online => energy.restore_reactor(power),
        ModuleKind::Reactor { power } => energy.disable_reactor(power),
        ModuleKind::Battery { capacity } if online => energy.restore_battery(capacity),
        ModuleKind::Battery { capacity } => energy.disable_battery(capacity),
        _ => {}
    }
}

/// What one round of internal damage did to a ship's modules.
#[derive(Debug, Default)]
pub struct InternalDamage {
    /// Modules this damage took offline (as they were just before).
    pub disabled: Vec<ModuleRuntime>,
    /// Damage no working module was left to take. The hull takes it instead,
    /// so a ship with its systems shot out does not become harder to kill.
    pub unabsorbed: f32,
}

/// Spread `amount` of internal damage over the modules around the hull-local
/// impact point (see [`ShipSystems::spread_damage`]), taking offline those
/// that run out of health.
pub fn apply_internal_damage(
    systems: &mut ShipSystems,
    health: &mut Health,
    mut energy: Option<&mut EnergyState>,
    local: Vec2,
    amount: f32,
    radius: f32,
) -> InternalDamage {
    let mut outcome = InternalDamage::default();
    if amount <= 0.0 {
        return outcome;
    }
    let shares = systems.spread_damage(local, amount, radius);
    if shares.is_empty() {
        outcome.unabsorbed = amount;
        return outcome;
    }
    for (index, share) in shares {
        let before = systems.modules[index].clone();
        if systems.damage_module(index, share) {
            set_module_online(health, energy.as_deref_mut(), &before, false);
            outcome.disabled.push(before);
        }
    }
    outcome
}

fn share(current: f32, max: f32) -> f32 {
    if max > 0.0 {
        (current / max).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The damage a ship carries, for keeping it past the fight; `None` when it is
/// at full health (shields recharge, so they are not part of it).
pub fn condition_of(health: &Health, systems: &ShipSystems) -> Option<ShipCondition> {
    let modules: Vec<ModuleCondition> = systems
        .modules
        .iter()
        .filter(|module| !module.operational || module.health < module.max_health)
        .map(|module| ModuleCondition {
            mount: module.mount.id.clone(),
            module: module.module.id.clone(),
            health: share(module.health, module.max_health),
            offline: !module.operational,
        })
        .collect();
    let whole = modules.is_empty()
        && health.structure.current >= health.structure.max
        && health
            .armor
            .iter()
            .all(|region| !region.stripped && region.health >= region.max_health);
    (!whole).then(|| ShipCondition {
        structure: health.structure.fraction(),
        armor: health
            .armor
            .iter()
            .map(|region| RegionCondition {
                region: region.id.clone(),
                health: share(region.health, region.max_health),
                stripped: region.stripped,
            })
            .collect(),
        modules,
    })
}

/// Put a ship freshly built from its loadout back into the state `condition`
/// describes. Modules come first, so offline plating has already taken its
/// bonus off a region before the region's share is applied.
pub fn apply_condition(
    condition: &ShipCondition,
    health: &mut Health,
    systems: &mut ShipSystems,
    mut energy: Option<&mut EnergyState>,
) {
    for module in &mut systems.modules {
        let Some(kept) = condition.module(&module.mount.id, &module.module.id) else {
            continue;
        };
        module.health = module.max_health * kept.health.clamp(0.0, 1.0);
        if kept.offline && module.operational {
            module.operational = false;
            set_module_online(health, energy.as_deref_mut(), module, false);
        }
    }
    for kept in &condition.armor {
        if let Some(region) = health
            .armor
            .iter_mut()
            .find(|region| region.id == kept.region)
        {
            region.health = region.max_health * kept.health.clamp(0.0, 1.0);
            region.stripped |= kept.stripped;
        }
    }
    health.structure.current = health.structure.max * condition.structure.clamp(0.0, 1.0);
}
