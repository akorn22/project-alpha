//! The content registry: every definition, resolved and looked up by typed ID.
//!
//! A [`ContentDb`] is built from the files of all enabled mods (see
//! [`crate::mods`]) and is immutable while the game runs. It also resolves a
//! [`ShipSpawn`] into a [`ShipBuild`], which is what the game actually spawns:
//! the hull plus everything its modules add.
//!
//! Duplicate IDs are possible when a mod overrides base content; the loader
//! reports a warning and the later mod wins. The registry remembers where each
//! definition came from so those warnings can name the file.

use crate::defs::{
    ArmorRegionDef, CampaignStartDef, CombatDef, Definition, DefinitionKey, EconomyDef, FactionDef,
    FleetTemplateDef, GoodDef, GroupSettingDef, HandlingDef, HazardDef, ModManifest, ModuleDef,
    ModuleKind, MountDef, MountFitting, MountKind, MountSize, PrefitDef, ScenarioDef, ShipClass,
    ShipDef, ShipSpawn, StationArchetypeDef, SystemGenDef, UtilityEffect, WeaponClass, WeaponDef,
};
use crate::id::{
    CampaignStartId, CombatId, EconomyId, FactionId, FleetTemplateId, GoodId, HazardId, ModId,
    ModuleId, PrefitId, ScenarioId, ShipId, StationArchetypeId, SystemGenId, WeaponId,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Where a definition came from. Derefs to the definition for convenience.
#[derive(Debug, Clone)]
pub struct Sourced<T> {
    pub def: T,
    pub mod_id: ModId,
    pub path: PathBuf,
}

impl<T> std::ops::Deref for Sourced<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.def
    }
}

/// A discovered mod package.
#[derive(Debug, Clone)]
pub struct ModInfo {
    pub manifest: ModManifest,
    pub dir: PathBuf,
}

impl ModInfo {
    #[must_use]
    pub fn id(&self) -> &ModId {
        &self.manifest.id
    }
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Every definition of a loaded content set.
#[derive(Debug, Clone, Default)]
pub struct ContentDb {
    ships: BTreeMap<ShipId, Sourced<ShipDef>>,
    weapons: BTreeMap<WeaponId, Sourced<WeaponDef>>,
    modules: BTreeMap<ModuleId, Sourced<ModuleDef>>,
    factions: BTreeMap<FactionId, Sourced<FactionDef>>,
    scenarios: BTreeMap<ScenarioId, Sourced<ScenarioDef>>,
    combats: BTreeMap<CombatId, Sourced<CombatDef>>,
    goods: BTreeMap<GoodId, Sourced<GoodDef>>,
    station_archetypes: BTreeMap<StationArchetypeId, Sourced<StationArchetypeDef>>,
    system_gens: BTreeMap<SystemGenId, Sourced<SystemGenDef>>,
    economies: BTreeMap<EconomyId, Sourced<EconomyDef>>,
    campaign_starts: BTreeMap<CampaignStartId, Sourced<CampaignStartDef>>,
    fleet_templates: BTreeMap<FleetTemplateId, Sourced<FleetTemplateDef>>,
    prefits: BTreeMap<PrefitId, Sourced<PrefitDef>>,
    hazards: BTreeMap<HazardId, Sourced<HazardDef>>,
    mods: Vec<ModInfo>,
    /// FNV-1a over every loaded content file, in load order.
    fingerprint: u64,
}

impl ContentDb {
    pub(crate) fn new(mods: Vec<ModInfo>) -> Self {
        Self {
            mods,
            fingerprint: FNV_OFFSET,
            ..Default::default()
        }
    }

    /// A hash of everything that was loaded: the mod ids, and the path and
    /// text of every content file. Saves record it so they are never loaded
    /// against content that has changed.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// Mix one more piece of loaded content into the fingerprint.
    pub(crate) fn mix_fingerprint(&mut self, parts: &[&[u8]]) {
        for part in parts {
            for byte in *part {
                self.fingerprint ^= u64::from(*byte);
                self.fingerprint = self.fingerprint.wrapping_mul(FNV_PRIME);
            }
            // A separator, so adjacent parts cannot run together.
            self.fingerprint ^= 0xFF;
            self.fingerprint = self.fingerprint.wrapping_mul(FNV_PRIME);
        }
    }

    /// Loaded mods in load order.
    #[must_use]
    pub fn mods(&self) -> &[ModInfo] {
        &self.mods
    }

    #[must_use]
    pub fn ship(&self, id: &ShipId) -> Option<&Sourced<ShipDef>> {
        self.ships.get(id)
    }

    #[must_use]
    pub fn weapon(&self, id: &WeaponId) -> Option<&Sourced<WeaponDef>> {
        self.weapons.get(id)
    }

    #[must_use]
    pub fn module(&self, id: &ModuleId) -> Option<&Sourced<ModuleDef>> {
        self.modules.get(id)
    }

    #[must_use]
    pub fn faction(&self, id: &FactionId) -> Option<&Sourced<FactionDef>> {
        self.factions.get(id)
    }

    #[must_use]
    pub fn good(&self, id: &GoodId) -> Option<&Sourced<GoodDef>> {
        self.goods.get(id)
    }

    #[must_use]
    pub fn station_archetype(
        &self,
        id: &StationArchetypeId,
    ) -> Option<&Sourced<StationArchetypeDef>> {
        self.station_archetypes.get(id)
    }

    #[must_use]
    pub fn scenario(&self, id: &ScenarioId) -> Option<&Sourced<ScenarioDef>> {
        self.scenarios.get(id)
    }

    /// The global combat ruleset. The lowest ID wins, so base content sorts
    /// before mods; a mod overrides by reusing the base ID.
    #[must_use]
    pub fn combat(&self) -> Option<&Sourced<CombatDef>> {
        self.combats.values().next()
    }

    /// The scenario new games start with: the first one by ID.
    #[must_use]
    pub fn default_scenario(&self) -> Option<&Sourced<ScenarioDef>> {
        self.scenarios.values().next()
    }

    pub fn ships(&self) -> impl Iterator<Item = &Sourced<ShipDef>> {
        self.ships.values()
    }

    pub fn weapons(&self) -> impl Iterator<Item = &Sourced<WeaponDef>> {
        self.weapons.values()
    }

    pub fn modules(&self) -> impl Iterator<Item = &Sourced<ModuleDef>> {
        self.modules.values()
    }

    pub fn factions(&self) -> impl Iterator<Item = &Sourced<FactionDef>> {
        self.factions.values()
    }

    pub fn goods(&self) -> impl Iterator<Item = &Sourced<GoodDef>> {
        self.goods.values()
    }

    /// The system generation parameters. The lowest ID wins, so a mod
    /// overrides by reusing the base ID.
    #[must_use]
    pub fn system_gen(&self) -> Option<&Sourced<SystemGenDef>> {
        self.system_gens.values().next()
    }

    /// The economy tuning. The lowest ID wins, so a mod overrides by reusing
    /// the base ID.
    #[must_use]
    pub fn economy(&self) -> Option<&Sourced<EconomyDef>> {
        self.economies.values().next()
    }

    /// How a new campaign begins. The lowest ID wins.
    #[must_use]
    pub fn campaign_start(&self) -> Option<&Sourced<CampaignStartDef>> {
        self.campaign_starts.values().next()
    }

    #[must_use]
    pub fn fleet_template(&self, id: &FleetTemplateId) -> Option<&Sourced<FleetTemplateDef>> {
        self.fleet_templates.get(id)
    }

    pub fn fleet_templates(&self) -> impl Iterator<Item = &Sourced<FleetTemplateDef>> {
        self.fleet_templates.values()
    }

    /// Every map hazard, by ID.
    pub fn hazards(&self) -> impl Iterator<Item = &Sourced<HazardDef>> {
        self.hazards.values()
    }

    #[must_use]
    pub fn hazard(&self, id: &HazardId) -> Option<&Sourced<HazardDef>> {
        self.hazards.get(id)
    }

    /// Every premade fit, by ID.
    pub fn prefits(&self) -> impl Iterator<Item = &Sourced<PrefitDef>> {
        self.prefits.values()
    }

    pub fn campaign_starts(&self) -> impl Iterator<Item = &Sourced<CampaignStartDef>> {
        self.campaign_starts.values()
    }

    pub fn economies(&self) -> impl Iterator<Item = &Sourced<EconomyDef>> {
        self.economies.values()
    }

    pub fn system_gens(&self) -> impl Iterator<Item = &Sourced<SystemGenDef>> {
        self.system_gens.values()
    }

    pub fn station_archetypes(&self) -> impl Iterator<Item = &Sourced<StationArchetypeDef>> {
        self.station_archetypes.values()
    }

    pub fn scenarios(&self) -> impl Iterator<Item = &Sourced<ScenarioDef>> {
        self.scenarios.values()
    }

    pub fn combats(&self) -> impl Iterator<Item = &Sourced<CombatDef>> {
        self.combats.values()
    }

    /// Resolve a spawn into the numbers needed to simulate one ship.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError`] if the hull, a mount, a module or a weapon is
    /// missing, or if a module does not fit its mount.
    pub fn build_ship(&self, spawn: &ShipSpawn) -> Result<ShipBuild, BuildError> {
        let ship = self
            .ship(&spawn.ship)
            .ok_or_else(|| BuildError::UnknownShip {
                ship: spawn.ship.clone(),
            })?;

        let width = ship.width.unwrap_or(ship.length * 0.64).max(0.0);
        let mut build = ShipBuild {
            ship: ship.id.clone(),
            name: ship.name.clone(),
            class: ship.class,
            hull: ship.hull,
            mass: ship.mass,
            cargo: ship.cargo,
            length: ship.length,
            width,
            armor_regions: ship.armor_regions.clone(),
            group_settings: spawn.group_settings.clone(),
            handling: ship.handling,
            inertia: 0.0,
            fitted: Vec::new(),
            shield: 0.0,
            shield_regen: 0.0,
            shield_upkeep: 0.0,
            shield_regen_cost: 0.0,
            shield_boost: 0.0,
            shield_boost_regen: 0.0,
            shield_recharge_delay: 0.0,
            reactor_output: 0.0,
            battery_capacity: 0.0,
            sprite: ship.sprite.clone(),
        };

        for fitting in &spawn.loadout {
            self.apply_fitting(ship, fitting, &mut build)?;
        }

        // Moment of inertia from the hull as a rectangle plus each module as a
        // point mass at its mount. The scale factor maps game units to a usable
        // angular range; `inertia_multiplier` lets heavy hulls feel heavier.
        let hull_inertia = ship.mass * (ship.length * ship.length + width * width) / 12.0;
        let module_inertia: f32 = build
            .fitted
            .iter()
            .map(|fitted| fitted.module.mass * fitted.mount.offset.length_squared())
            .sum();
        build.inertia = (hull_inertia + module_inertia)
            * INERTIA_SCALE
            * ship.handling.inertia_multiplier.max(0.01);

        Ok(build)
    }

    /// Check whether a module can be fitted to a mount without building a
    /// whole ship. The hangar uses this to explain why a module is unavailable.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError`] for an unknown ship/mount/module, a wrong mount
    /// kind, an oversized module, or a missing fitting tag.
    pub fn check_fitting(
        &self,
        ship_id: &ShipId,
        mount_id: &str,
        module_id: &ModuleId,
    ) -> Result<(), BuildError> {
        let ship = self.ship(ship_id).ok_or_else(|| BuildError::UnknownShip {
            ship: ship_id.clone(),
        })?;
        let mount = ship
            .mounts
            .iter()
            .find(|mount| mount.id == mount_id)
            .ok_or_else(|| BuildError::UnknownMount {
                ship: ship_id.clone(),
                mount: mount_id.to_owned(),
            })?;
        let module = self
            .module(module_id)
            .ok_or_else(|| BuildError::UnknownModule {
                module: module_id.clone(),
            })?;
        self.check_fit(ship, mount, module)
    }

    #[allow(clippy::too_many_lines)]
    fn apply_fitting(
        &self,
        ship: &ShipDef,
        fitting: &MountFitting,
        build: &mut ShipBuild,
    ) -> Result<(), BuildError> {
        let mount = ship
            .mounts
            .iter()
            .find(|mount| mount.id == fitting.mount)
            .ok_or_else(|| BuildError::UnknownMount {
                ship: ship.id.clone(),
                mount: fitting.mount.clone(),
            })?;
        if build
            .fitted
            .iter()
            .any(|fitted| fitted.mount.id == mount.id)
        {
            return Err(BuildError::DuplicateMount {
                mount: mount.id.clone(),
            });
        }

        let module = self
            .module(&fitting.module)
            .ok_or_else(|| BuildError::UnknownModule {
                module: fitting.module.clone(),
            })?;

        self.check_fit(ship, mount, module)?;

        build.mass += module.mass;
        let mut fitted_weapon = None;
        match &module.effect {
            ModuleKind::Weapon { weapon } => {
                let weapon_def = self
                    .weapon(weapon)
                    .ok_or_else(|| BuildError::UnknownWeapon {
                        module: module.id.clone(),
                        weapon: weapon.clone(),
                    })?;
                fitted_weapon = Some(weapon_def.def.clone());
            }
            ModuleKind::Armor {
                region,
                armor_bonus,
                health_bonus,
                structure_bonus,
            } => {
                build.hull += *structure_bonus;
                // A module restricted to a region only fits a mount on it.
                if let Some(module_region) = region.as_deref()
                    && mount.armor_region.as_deref() != Some(module_region)
                {
                    return Err(BuildError::ArmorRegionMismatch {
                        mount: mount.id.clone(),
                        mount_region: mount.armor_region.clone().unwrap_or_default(),
                        module_region: module_region.to_owned(),
                    });
                }
                if let Some(region_id) = module.def.armor_region(mount) {
                    let Some(armor_region) = build
                        .armor_regions
                        .iter_mut()
                        .find(|candidate| candidate.id == region_id)
                    else {
                        return Err(BuildError::UnknownArmorRegion {
                            ship: ship.id.clone(),
                            region: region_id.to_owned(),
                        });
                    };
                    armor_region.armor += *armor_bonus;
                    armor_region.health += *health_bonus;
                } else if *structure_bonus <= 0.0 {
                    return Err(BuildError::ArmorWithoutRegion {
                        module: module.id.clone(),
                    });
                }
            }
            ModuleKind::Shield {
                capacity,
                regen,
                upkeep,
                regen_cost,
                recharge_delay,
            } => {
                build.shield += capacity;
                build.shield_regen += regen;
                build.shield_upkeep += upkeep;
                build.shield_regen_cost += regen_cost;
                build.shield_recharge_delay = build.shield_recharge_delay.max(*recharge_delay);
            }
            ModuleKind::Reactor { power } => {
                build.reactor_output += power;
            }
            ModuleKind::Battery { capacity } => {
                build.battery_capacity += capacity;
            }
            ModuleKind::Utility {
                effect: UtilityEffect::ShieldBooster { capacity, regen },
            } => {
                build.shield_boost += capacity;
                build.shield_boost_regen += regen;
            }
            ModuleKind::Utility {
                effect: UtilityEffect::Cargo { capacity },
            } => {
                build.cargo += capacity;
            }
            ModuleKind::Thruster { .. } | ModuleKind::Utility { .. } => {}
        }

        let is_point_defence = fitted_weapon
            .as_ref()
            .and_then(|weapon| weapon.projectile.as_ref())
            .is_some_and(|projectile| projectile.anti_projectile);
        build.fitted.push(FittedModule {
            mount: mount.clone(),
            module: module.def.clone(),
            weapon: fitted_weapon,
            group: fitting
                .group
                .unwrap_or(if is_point_defence { 2 } else { 1 })
                .clamp(1, 5),
            autofire: fitting.autofire,
        });
        Ok(())
    }

    /// A faction colour, falling back to neutral grey for unaffiliated ships.
    #[must_use]
    pub fn faction_color(&self, faction: Option<&FactionId>) -> [u8; 3] {
        faction
            .and_then(|id| self.faction(id))
            .map_or(crate::defs::DEFAULT_FACTION_COLOR, |faction| faction.color)
    }

    pub(crate) fn insert(
        &mut self,
        def: Definition,
        mod_id: &ModId,
        path: &std::path::Path,
    ) -> Option<(DefinitionKey, ModId)> {
        let key = def.key();
        macro_rules! store {
            ($map:expr, $def:expr) => {{
                let id = $def.id.clone();
                let sourced = Sourced {
                    def: $def,
                    mod_id: mod_id.clone(),
                    path: path.to_path_buf(),
                };
                match $map.insert(id, sourced) {
                    Some(old) => Some((key, old.mod_id)),
                    None => None,
                }
            }};
        }
        match def {
            Definition::Ship(def) => store!(self.ships, def),
            Definition::Weapon(def) => store!(self.weapons, def),
            Definition::Module(def) => store!(self.modules, def),
            Definition::Faction(def) => store!(self.factions, def),
            Definition::Scenario(def) => store!(self.scenarios, def),
            Definition::Combat(def) => store!(self.combats, def),
            Definition::Good(def) => store!(self.goods, def),
            Definition::StationArchetype(def) => store!(self.station_archetypes, def),
            Definition::SystemGen(def) => store!(self.system_gens, def),
            Definition::Economy(def) => store!(self.economies, def),
            Definition::CampaignStart(def) => store!(self.campaign_starts, def),
            Definition::FleetTemplate(def) => store!(self.fleet_templates, def),
            Definition::Prefit(def) => store!(self.prefits, def),
            Definition::Hazard(def) => store!(self.hazards, def),
        }
    }
}

/// A ship resolved from content: hull stats plus everything its modules add.
/// Converts mass/distances into angular acceleration. Arbitrary but fixed, so
/// hulls compare consistently and data can be tuned against it.
const INERTIA_SCALE: f32 = 0.05;

#[derive(Debug, Clone)]
pub struct ShipBuild {
    pub ship: ShipId,
    pub name: String,
    pub class: ShipClass,
    pub hull: f32,
    pub mass: f32,
    pub length: f32,
    pub width: f32,
    /// Regional armour after fitted plates have been applied.
    pub armor_regions: Vec<ArmorRegionDef>,
    pub group_settings: Vec<GroupSettingDef>,
    /// Moment of inertia, derived from hull size/mass and fitted module masses.
    pub inertia: f32,
    pub handling: HandlingDef,
    pub fitted: Vec<FittedModule>,
    /// Cargo volume: the hull's own plus every fitted hold.
    pub cargo: f32,
    pub shield: f32,
    pub shield_regen: f32,
    pub shield_upkeep: f32,
    pub shield_regen_cost: f32,
    /// Capacity and regeneration added by shield boosters. They only count on
    /// a ship that has a shield module.
    pub shield_boost: f32,
    pub shield_boost_regen: f32,
    /// Longest recharge delay of any fitted shield module.
    pub shield_recharge_delay: f32,
    pub reactor_output: f32,
    pub battery_capacity: f32,
    pub sprite: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FittedModule {
    pub mount: MountDef,
    pub module: ModuleDef,
    /// Resolved weapon profile when this module is a weapon.
    pub weapon: Option<WeaponDef>,
    pub group: u8,
    pub autofire: Option<bool>,
}

impl ContentDb {
    /// The whole fitting rule: the module's kind matches the slot's, it is no
    /// bigger than the slot, and a weapon's class matches the slot's class
    /// (a slot without a class takes any).
    fn check_fit(
        &self,
        ship: &ShipDef,
        mount: &MountDef,
        module: &ModuleDef,
    ) -> Result<(), BuildError> {
        if mount.kind != module.effect.mount_kind() {
            return Err(BuildError::WrongKind {
                ship: ship.id.clone(),
                mount: mount.id.clone(),
                mount_kind: mount.kind,
                module: module.id.clone(),
                module_kind: module.effect.mount_kind(),
            });
        }
        if !mount.size.fits(module.size) {
            return Err(BuildError::TooBig {
                mount: mount.id.clone(),
                mount_size: mount.size,
                module: module.id.clone(),
                module_size: module.size,
            });
        }
        if let (Some(slot_class), ModuleKind::Weapon { weapon }) =
            (mount.weapon_class, &module.effect)
        {
            let weapon_def = self
                .weapon(weapon)
                .ok_or_else(|| BuildError::UnknownWeapon {
                    module: module.id.clone(),
                    weapon: weapon.clone(),
                })?;
            if weapon_def.class != slot_class {
                return Err(BuildError::WrongWeaponClass {
                    mount: mount.id.clone(),
                    mount_class: slot_class,
                    module: module.id.clone(),
                    weapon_class: weapon_def.class,
                });
            }
        }
        Ok(())
    }
}

/// A spawn that cannot be built from the loaded content.
#[derive(Debug, Clone, thiserror::Error)]
pub enum BuildError {
    #[error("unknown ship `{ship}`")]
    UnknownShip { ship: ShipId },
    #[error("ship `{ship}` has no mount `{mount}`")]
    UnknownMount { ship: ShipId, mount: String },
    #[error("mount `{mount}` is fitted more than once")]
    DuplicateMount { mount: String },
    #[error("unknown module `{module}`")]
    UnknownModule { module: ModuleId },
    #[error("unknown weapon `{weapon}` (needed by module `{module}`)")]
    UnknownWeapon { module: ModuleId, weapon: WeaponId },
    #[error("unknown armour region `{region}` on ship `{ship}`")]
    UnknownArmorRegion { ship: ShipId, region: String },
    #[error(
        "mount `{mount}` protects region `{mount_region}`, but module `{module_region}` reinforces a different region"
    )]
    ArmorRegionMismatch {
        mount: String,
        mount_region: String,
        module_region: String,
    },
    #[error("armour module `{module}` has no region and no structure bonus")]
    ArmorWithoutRegion { module: ModuleId },
    #[error(
        "ship `{ship}` slot `{mount}` is a {mount_kind} slot, but module `{module}` is a {module_kind} module"
    )]
    WrongKind {
        ship: ShipId,
        mount: String,
        mount_kind: MountKind,
        module: ModuleId,
        module_kind: MountKind,
    },
    #[error("slot `{mount}` is {mount_size}, but module `{module}` is {module_size}: too big")]
    TooBig {
        mount: String,
        mount_size: MountSize,
        module: ModuleId,
        module_size: MountSize,
    },
    #[error(
        "slot `{mount}` takes {mount_class} weapons, but module `{module}` is a {weapon_class} weapon"
    )]
    WrongWeaponClass {
        mount: String,
        mount_class: WeaponClass,
        module: ModuleId,
        weapon_class: WeaponClass,
    },
}

/// Counts for the start-up log and HUD.
#[derive(Debug, Clone, Copy, Default)]
pub struct ContentStats {
    pub mods: usize,
    pub ships: usize,
    pub weapons: usize,
    pub modules: usize,
    pub factions: usize,
    pub scenarios: usize,
    pub goods: usize,
    pub station_archetypes: usize,
}

impl ContentDb {
    #[must_use]
    pub fn stats(&self) -> ContentStats {
        ContentStats {
            mods: self.mods.len(),
            ships: self.ships.len(),
            weapons: self.weapons.len(),
            modules: self.modules.len(),
            factions: self.factions.len(),
            scenarios: self.scenarios.len(),
            goods: self.goods.len(),
            station_archetypes: self.station_archetypes.len(),
        }
    }
}
