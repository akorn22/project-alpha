//! The data model that mods author.
//!
//! Everything here is plain `serde` data: no Bevy, no simulation state. One
//! `.ron` file contains exactly one [`Definition`] whose `kind` field picks the
//! variant, e.g.
//!
//! ```ron
//! (
//!     kind: "ship",
//!     id: "base.ship.kestrel",
//!     name: "Kestrel",
//!     // ...
//! )
//! ```
//!
//! New fields should have `#[serde(default)]` so that old mods keep loading;
//! bump [`crate::CONTENT_API_VERSION`] only for breaking changes.

use crate::id::{
    CampaignStartId, CombatId, EconomyId, FactionId, FleetTemplateId, GoodId, HazardId, ModuleId,
    PrefitId, ScenarioId, ShipId, StationArchetypeId, SystemGenId, WeaponId,
};
use glam::Vec2;
use serde::{Deserialize, Serialize};

fn default_api() -> u32 {
    crate::CONTENT_API_VERSION
}
fn default_radius() -> f32 {
    6.0
}
fn default_mass() -> f32 {
    8.0
}
fn default_length() -> f32 {
    14.0
}
fn default_lifetime() -> f32 {
    2.0
}
fn default_boost() -> f32 {
    1.5
}
fn default_inertia_multiplier() -> f32 {
    1.0
}
fn default_module_health() -> f32 {
    25.0
}
fn default_true() -> bool {
    true
}

/// One content file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Definition {
    Ship(ShipDef),
    Weapon(WeaponDef),
    Module(ModuleDef),
    Faction(FactionDef),
    Scenario(ScenarioDef),
    Combat(CombatDef),
    Good(GoodDef),
    StationArchetype(StationArchetypeDef),
    SystemGen(SystemGenDef),
    Economy(EconomyDef),
    CampaignStart(CampaignStartDef),
    FleetTemplate(FleetTemplateDef),
    Prefit(PrefitDef),
    Hazard(HazardDef),
}

impl Definition {
    /// Stable key used for duplicate detection and error messages.
    #[must_use]
    pub fn key(&self) -> DefinitionKey {
        match self {
            Definition::Ship(def) => DefinitionKey::Ship(def.id.clone()),
            Definition::Weapon(def) => DefinitionKey::Weapon(def.id.clone()),
            Definition::Module(def) => DefinitionKey::Module(def.id.clone()),
            Definition::Faction(def) => DefinitionKey::Faction(def.id.clone()),
            Definition::Scenario(def) => DefinitionKey::Scenario(def.id.clone()),
            Definition::Combat(def) => DefinitionKey::Combat(def.id.clone()),
            Definition::Good(def) => DefinitionKey::Good(def.id.clone()),
            Definition::StationArchetype(def) => DefinitionKey::StationArchetype(def.id.clone()),
            Definition::SystemGen(def) => DefinitionKey::SystemGen(def.id.clone()),
            Definition::Economy(def) => DefinitionKey::Economy(def.id.clone()),
            Definition::CampaignStart(def) => DefinitionKey::CampaignStart(def.id.clone()),
            Definition::FleetTemplate(def) => DefinitionKey::FleetTemplate(def.id.clone()),
            Definition::Prefit(def) => DefinitionKey::Prefit(def.id.clone()),
            Definition::Hazard(def) => DefinitionKey::Hazard(def.id.clone()),
        }
    }

    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Definition::Ship(_) => "ship",
            Definition::Weapon(_) => "weapon",
            Definition::Module(_) => "module",
            Definition::Faction(_) => "faction",
            Definition::Scenario(_) => "scenario",
            Definition::Combat(_) => "combat",
            Definition::Good(_) => "good",
            Definition::StationArchetype(_) => "station_archetype",
            Definition::SystemGen(_) => "system_gen",
            Definition::Economy(_) => "economy",
            Definition::CampaignStart(_) => "campaign_start",
            Definition::FleetTemplate(_) => "fleet_template",
            Definition::Prefit(_) => "prefit",
            Definition::Hazard(_) => "hazard",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DefinitionKey {
    Ship(ShipId),
    Weapon(WeaponId),
    Module(ModuleId),
    Faction(FactionId),
    Scenario(ScenarioId),
    Combat(CombatId),
    Good(GoodId),
    StationArchetype(StationArchetypeId),
    SystemGen(SystemGenId),
    Economy(EconomyId),
    CampaignStart(CampaignStartId),
    FleetTemplate(FleetTemplateId),
    Prefit(PrefitId),
    Hazard(HazardId),
}

impl std::fmt::Display for DefinitionKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DefinitionKey::Ship(id) => write!(f, "ship `{id}`"),
            DefinitionKey::Weapon(id) => write!(f, "weapon `{id}`"),
            DefinitionKey::Module(id) => write!(f, "module `{id}`"),
            DefinitionKey::Faction(id) => write!(f, "faction `{id}`"),
            DefinitionKey::Scenario(id) => write!(f, "scenario `{id}`"),
            DefinitionKey::Combat(id) => write!(f, "combat `{id}`"),
            DefinitionKey::Good(id) => write!(f, "good `{id}`"),
            DefinitionKey::StationArchetype(id) => write!(f, "station archetype `{id}`"),
            DefinitionKey::SystemGen(id) => write!(f, "system generation `{id}`"),
            DefinitionKey::Economy(id) => write!(f, "economy `{id}`"),
            DefinitionKey::CampaignStart(id) => write!(f, "campaign start `{id}`"),
            DefinitionKey::FleetTemplate(id) => write!(f, "fleet template `{id}`"),
            DefinitionKey::Prefit(id) => write!(f, "prefit `{id}`"),
            DefinitionKey::Hazard(id) => write!(f, "hazard `{id}`"),
        }
    }
}

/// A hull. Its `mounts` are the fitting points that make up ship
/// customisation; `handling` is copied into the flight simulation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShipDef {
    pub id: ShipId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub class: ShipClass,
    /// Hull points before armour modules.
    pub hull: f32,
    /// Base mass in tons; modules add to it (and future physics uses it).
    #[serde(default = "default_mass")]
    pub mass: f32,
    /// Cargo volume the hull carries by itself; cargo holds add to it.
    #[serde(default)]
    pub cargo: f32,
    /// What a shipyard needs to build one. Empty: not sold in a campaign.
    #[serde(default)]
    pub recipe: Vec<Ingredient>,
    /// Reputation tier needed to buy it (see [`ModuleDef::tier`]).
    #[serde(default)]
    pub tier: u8,
    /// Length of the hull mesh in world units.
    #[serde(default = "default_length")]
    pub length: f32,
    /// Width of the hull. Used for the hull's moment of inertia and, later,
    /// hit geometry. Defaults to 0.64 × length when omitted.
    #[serde(default)]
    pub width: Option<f32>,
    /// Regional armour plates. Empty means the hull takes all damage directly
    /// on structure, matching old content.
    #[serde(default)]
    pub armor_regions: Vec<ArmorRegionDef>,
    #[serde(default)]
    pub handling: HandlingDef,
    /// Fitting points. Empty means the hull cannot carry modules yet.
    #[serde(default)]
    pub mounts: Vec<MountDef>,
    /// Optional sprite path, relative to the mod directory (needs assets).
    #[serde(default)]
    pub sprite: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipClass {
    #[default]
    Interceptor,
    Fighter,
    Corvette,
    Frigate,
    Cruiser,
    Battleship,
}

impl ShipClass {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            ShipClass::Interceptor => "Interceptor",
            ShipClass::Fighter => "Fighter",
            ShipClass::Corvette => "Corvette",
            ShipClass::Frigate => "Frigate",
            ShipClass::Cruiser => "Cruiser",
            ShipClass::Battleship => "Battleship",
        }
    }
}

/// Hull behaviour that is not a thruster: drag and mass-distribution tuning.
///
/// Thrust and turning come from fitted engine modules (see [`ModuleKind`]),
/// so a hull's flight profile is the sum of its engines, their mounts and its
/// inertia. This type only holds the remaining global characteristics.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandlingDef {
    /// Linear drag coefficient (1/s). Higher stops the ship faster.
    #[serde(default)]
    pub linear_drag: f32,
    /// Angular drag coefficient (1/s).
    #[serde(default)]
    pub angular_drag: f32,
    /// Multiplier for main-engine thrust while boosting.
    #[serde(default = "default_boost")]
    pub boost_multiplier: f32,
    /// Scales the computed moment of inertia. Heavy hulls set this > 1 to feel
    /// more sluggish without changing their mass.
    #[serde(default = "default_inertia_multiplier")]
    pub inertia_multiplier: f32,
}

impl Default for HandlingDef {
    fn default() -> Self {
        Self {
            linear_drag: 0.3,
            angular_drag: 0.5,
            boost_multiplier: 1.5,
            inertia_multiplier: 1.0,
        }
    }
}

/// A convex hull-local armour region.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArmorRegionDef {
    /// Unique within the hull, e.g. `nose`, `core`, `rear`.
    pub id: String,
    /// Convex polygon in hull-local coordinates, counter-clockwise, +X forward.
    pub polygon: Vec<Vec2>,
    /// Mitigation value while the region is not stripped.
    #[serde(default)]
    pub armor: f32,
    /// Armour hit points.
    pub health: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MountDef {
    /// Unique within the hull, e.g. `nose`, `left_wing`.
    pub id: String,
    /// Position relative to the hull centre, +X forward.
    #[serde(default)]
    pub offset: Vec2,
    /// Extra rotation relative to the hull, in radians.
    #[serde(default)]
    pub angle: f32,
    #[serde(default)]
    pub size: MountSize,
    #[serde(default)]
    pub kind: MountKind,
    /// The class of weapon this mount takes. Omitted: any class (a universal
    /// mount). Ignored for non-weapon mounts.
    #[serde(default)]
    pub weapon_class: Option<WeaponClass>,
    /// Armour region reinforced by a fitted armour plate. The region must exist
    /// on the hull.
    #[serde(default)]
    pub armor_region: Option<String>,
    /// Weapon mount behaviour. Ignored for non-weapon mounts.
    #[serde(default)]
    pub mount_type: MountType,
    /// Half-angle in radians. Defaults from `mount_type` when omitted.
    #[serde(default)]
    pub arc: Option<f32>,
    /// Multiplies the fitted weapon's slew rate. Defaults from `mount_type`.
    #[serde(default)]
    pub tracking_mult: Option<f32>,
    /// Multiplies the fitted weapon's damage. Defaults from `mount_type`.
    #[serde(default)]
    pub damage_mult: Option<f32>,
    /// Sectors the weapon cannot aim into, as hull-relative `(from, to)`
    /// angles in radians, counter-clockwise from `from`. For turrets that
    /// would otherwise shoot through their own hull.
    #[serde(default)]
    pub blind: Vec<(f32, f32)>,
}

impl MountDef {
    #[must_use]
    pub fn arc(&self) -> f32 {
        self.arc.unwrap_or_else(|| self.mount_type.default_arc())
    }

    #[must_use]
    pub fn tracking(&self) -> f32 {
        self.tracking_mult
            .unwrap_or_else(|| self.mount_type.default_tracking())
    }

    #[must_use]
    pub fn damage(&self) -> f32 {
        self.damage_mult
            .unwrap_or_else(|| self.mount_type.default_damage())
    }

    /// Whether a hull-relative direction falls in one of the blind sectors.
    #[must_use]
    pub fn is_blind(&self, angle: f32) -> bool {
        self.blind
            .iter()
            .any(|&(from, to)| sector_offset(angle, from) <= sector_offset(to, from))
    }

    /// The nearest hull-relative direction this mount can aim at for a
    /// desired one: clamped to the arc around the mount angle, then moved out
    /// of any blind sector to its nearer edge.
    #[must_use]
    pub fn clamp_aim(&self, desired: f32) -> f32 {
        let arc = self.arc();
        let relative = wrap(desired - self.angle).clamp(-arc, arc);
        let aim = wrap(self.angle + relative);
        for &(from, to) in &self.blind {
            if sector_offset(aim, from) <= sector_offset(to, from) {
                let to_from = sector_offset(aim, from);
                let to_to = sector_offset(to, aim);
                return if to_from <= to_to {
                    wrap(from)
                } else {
                    wrap(to)
                };
            }
        }
        aim
    }
}

fn wrap(angle: f32) -> f32 {
    let turn = std::f32::consts::TAU;
    (angle + std::f32::consts::PI).rem_euclid(turn) - std::f32::consts::PI
}

/// Counter-clockwise angle from `from` to `angle`, in `[0, TAU)`.
fn sector_offset(angle: f32, from: f32) -> f32 {
    (angle - from).rem_euclid(std::f32::consts::TAU)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MountSize {
    #[default]
    Small,
    Medium,
    Large,
}

impl std::fmt::Display for MountSize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl MountSize {
    /// A module of `module` size may be fitted into a mount of `self` size.
    #[must_use]
    pub fn fits(self, module: MountSize) -> bool {
        self >= module
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            MountSize::Small => "small",
            MountSize::Medium => "medium",
            MountSize::Large => "large",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MountKind {
    #[default]
    Weapon,
    /// A thruster slot: any thruster module fits, and the slot's position and
    /// direction decide what it does.
    Thruster,
    Armor,
    /// An internal slot for shields, reactors, batteries and support modules.
    System,
}

impl std::fmt::Display for MountKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl MountKind {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            MountKind::Weapon => "weapon",
            MountKind::Thruster => "thruster",
            MountKind::Armor => "armor",
            MountKind::System => "system",
        }
    }
}

/// The broad family of a weapon. A weapon slot takes one class, or any class
/// when it declares none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeaponClass {
    /// Guns that throw solid slugs and shells.
    Ballistic,
    /// Lasers, ion and plasma weapons.
    Energy,
    /// Rockets, missiles, torpedoes and bombs.
    Missile,
}

impl std::fmt::Display for WeaponClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl WeaponClass {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            WeaponClass::Ballistic => "ballistic",
            WeaponClass::Energy => "energy",
            WeaponClass::Missile => "missile",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DamageType {
    #[default]
    Kinetic,
    Thermal,
    Explosive,
    Ion,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MountType {
    #[default]
    Hardpoint,
    Turret,
    /// A fixed gun: no real arc, a damage bonus for committing the hull to
    /// the aim.
    Fixed,
    /// A flank battery: a wide arc to the side, slower to track.
    Broadside,
}

impl std::fmt::Display for MountType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl MountType {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            MountType::Hardpoint => "hardpoint",
            MountType::Turret => "turret",
            MountType::Fixed => "fixed",
            MountType::Broadside => "broadside",
        }
    }

    #[must_use]
    pub fn default_arc(self) -> f32 {
        match self {
            MountType::Hardpoint => 0.10,
            MountType::Turret => 2.1,
            MountType::Fixed => 0.01,
            MountType::Broadside => 0.9,
        }
    }

    #[must_use]
    pub fn default_tracking(self) -> f32 {
        match self {
            MountType::Broadside => 0.6,
            _ => 1.0,
        }
    }

    #[must_use]
    pub fn default_damage(self) -> f32 {
        match self {
            MountType::Fixed => 1.1,
            _ => 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FiringDef {
    #[serde(default = "default_burst")]
    pub burst: u32,
    #[serde(default)]
    pub interval: f32,
    /// Falls back to the flat `cooldown` field when omitted.
    #[serde(default)]
    pub cooldown: Option<f32>,
}

fn default_burst() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmmoDef {
    pub capacity: u32,
    pub reload_time: f32,
    #[serde(default)]
    pub reload_amount: Option<u32>,
    #[serde(default)]
    pub max_reloads: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectileKind {
    #[default]
    Ballistic,
    Hitscan,
    Rocket,
    Beam,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectileDef {
    #[serde(default)]
    pub kind: ProjectileKind,
    /// Muzzle speed relative to the shooter. Falls back to the flat weapon field.
    #[serde(default)]
    pub speed: Option<f32>,
    #[serde(default = "default_projectile_mass")]
    pub mass: f32,
    #[serde(default)]
    pub radius: Option<f32>,
    #[serde(default)]
    pub lifetime: Option<f32>,
    #[serde(default)]
    pub drag: f32,
    #[serde(default)]
    pub thrust: Option<FuelDef>,
    #[serde(default)]
    pub damage_distance: Option<f32>,
    #[serde(default = "default_falloff_fraction")]
    pub falloff_fraction: f32,
    #[serde(default)]
    pub blast_radius: Option<f32>,
    #[serde(default)]
    pub health: Option<f32>,
    #[serde(default)]
    pub anti_projectile: bool,
    /// Armour penetration of a direct hit, as a multiplier on its damage when
    /// it meets armour. Above 1 for armour-piercing slugs.
    #[serde(default = "default_penetration")]
    pub penetration: f32,
    /// The same for the blast: fragments penetrate poorly but still tear
    /// plating open.
    #[serde(default = "default_blast_penetration")]
    pub blast_penetration: f32,
    #[serde(default)]
    pub guidance: Option<GuidanceDef>,
}

fn default_penetration() -> f32 {
    1.0
}
fn default_blast_penetration() -> f32 {
    0.5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuidanceDef {
    #[serde(default)]
    pub blind_fire: Option<BlindFireDef>,
    pub aiming: AimingDef,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlindFireDef {
    pub time: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AimingDef {
    pub turn_rate: f32,
    pub seek_range: f32,
    pub seek_cone: f32,
}

fn default_projectile_mass() -> f32 {
    0.02
}
fn default_falloff_fraction() -> f32 {
    0.05
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FuelDef {
    pub accel: f32,
    pub fuel_time: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeaponDef {
    pub id: WeaponId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Damage per projectile.
    pub damage: f32,
    /// Damage family used by armour/shield/module resolution.
    #[serde(default)]
    pub damage_type: DamageType,
    /// Which weapon slots take this weapon.
    pub class: WeaponClass,
    /// Tracking rate in rad/s. Every weapon slews within its mount's arc at
    /// this rate; a hardpoint simply has a much smaller arc than a turret.
    pub turn_rate: f32,
    /// Projectile/hitscan behaviour. If omitted, the flat speed/lifetime/radius
    /// fields below define a ballistic projectile.
    #[serde(default)]
    pub projectile: Option<ProjectileDef>,
    /// Beam damage per second. Required for `kind: beam`.
    #[serde(default)]
    pub beam_dps: Option<f32>,
    /// Burst/firing pattern. Omitted means one shot with the flat cooldown.
    #[serde(default)]
    pub firing: Option<FiringDef>,
    /// Magazine and reload behaviour. Omitted means unlimited rounds.
    #[serde(default)]
    pub ammo: Option<AmmoDef>,
    /// Seconds between shots.
    pub cooldown: f32,
    /// Projectile muzzle speed, relative to the firing ship.
    pub projectile_speed: f32,
    /// Random cone half-angle in radians.
    #[serde(default)]
    pub spread: f32,
    /// Seconds before a projectile despawns.
    #[serde(default = "default_lifetime")]
    pub projectile_lifetime: f32,
    #[serde(default = "default_radius")]
    pub projectile_radius: f32,
    /// Energy cost block. Omitted means the weapon is free to fire.
    #[serde(default)]
    pub energy: Option<EnergyCostDef>,
    /// The share of an asteroid's ore that survives this weapon, 0 to 1. Every
    /// weapon cracks rocks; one with 0 pulverises them and leaves no ore.
    #[serde(default)]
    pub mining_efficiency: f32,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnergyCostDef {
    /// Paid in full before a projectile/pulse shot.
    #[serde(default)]
    pub per_shot: f32,
    /// Drawn while a held beam is firing.
    #[serde(default)]
    pub per_second: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleDef {
    pub id: ModuleId,
    pub name: String,
    /// A shorter name for tight spaces such as the weapon panel
    /// (`PD Laser`). Omitted: the full name, cut to fit when it is too long.
    #[serde(default)]
    pub short_name: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub size: MountSize,
    #[serde(default)]
    pub mass: f32,
    /// Structural hit points of this module. Modules can be disabled or
    /// destroyed by enemy fire; weapons and engines stop working when they are.
    #[serde(default = "default_module_health")]
    pub health: f32,
    /// Fitting tags, matched against a mount's `accepts` list. Keep them short
    /// and lowercase (`laser`, `kinetic`, `missile`, `support`, …). Mods may
    /// invent tags; unknown tags simply never match.
    #[serde(default)]
    pub tags: Vec<String>,
    /// How much this module relies on the ship's energy grid, from 0 (not at
    /// all) to 1 (completely). A shield breach knocks out grid-bound systems
    /// for a time that scales with it. Omitted: a default from the module's
    /// kind (see [`ModuleDef::grid_dependence`]).
    #[serde(default)]
    pub grid_dependence: Option<f32>,
    /// What a shipyard needs to build one. Empty: not sold in a campaign.
    #[serde(default)]
    pub recipe: Vec<Ingredient>,
    /// Reputation tier needed to buy it: 0 and 1 for neutral standing, 2 only
    /// for friendly.
    #[serde(default)]
    pub tier: u8,
    pub effect: ModuleKind,
}

impl ModuleDef {
    /// The name to show where space is tight.
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.short_name.as_deref().unwrap_or(&self.name)
    }

    /// How much this module relies on the energy grid, in `0.0..=1.0`: the
    /// explicit value, else a default from its kind. Beams and other
    /// energy-cost weapons are grid-bound; kinetic weapons and launchers have
    /// autoloaders; reactors, batteries and plating do not depend on the grid.
    #[must_use]
    pub fn grid_dependence(&self, weapon: Option<&WeaponDef>) -> f32 {
        if let Some(value) = self.grid_dependence {
            return value.clamp(0.0, 1.0);
        }
        match &self.effect {
            ModuleKind::Weapon { .. } => weapon.map_or(0.3, |weapon| {
                let beam = weapon
                    .projectile
                    .as_ref()
                    .is_some_and(|projectile| projectile.kind == ProjectileKind::Beam);
                let energy = weapon
                    .energy
                    .is_some_and(|cost| cost.per_shot > 0.0 || cost.per_second > 0.0);
                if beam {
                    1.0
                } else if energy {
                    0.8
                } else {
                    0.3
                }
            }),
            ModuleKind::Thruster {
                energy_per_thrust, ..
            } => {
                if *energy_per_thrust > 0.0 {
                    0.5
                } else {
                    0.2
                }
            }
            ModuleKind::Shield { .. } => 0.2,
            ModuleKind::Utility { .. } => 0.5,
            ModuleKind::Armor { .. } | ModuleKind::Reactor { .. } | ModuleKind::Battery { .. } => {
                0.0
            }
        }
    }

    /// The armour region this module reinforces when fitted to `mount`: its
    /// own region if it names one, otherwise the mount's. `None` for
    /// non-armour modules and for a brace in a mount without a region.
    #[must_use]
    pub fn armor_region<'a>(&'a self, mount: &'a MountDef) -> Option<&'a str> {
        match &self.effect {
            ModuleKind::Armor { region, .. } => region.as_deref().or(mount.armor_region.as_deref()),
            _ => None,
        }
    }
}

/// What a module does, picked with a `type` field inside `effect`:
///
/// ```ron
/// effect: ( type: "weapon", weapon: "base.weapon.pulse_laser" )
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ModuleKind {
    Weapon {
        weapon: WeaponId,
    },
    Armor {
        /// Armour region this module is restricted to. Omit it for plating
        /// that reinforces whichever region its mount covers (or, in a mount
        /// without a region, for a structure brace).
        #[serde(default)]
        region: Option<String>,
        /// Additional mitigation value for the region.
        #[serde(default)]
        armor_bonus: f32,
        /// Additional armour hit points for the region.
        #[serde(default)]
        health_bonus: f32,
        /// Additional structure hit points.
        #[serde(default)]
        structure_bonus: f32,
    },
    Shield {
        capacity: f32,
        regen: f32,
        /// Energy per second while the shield is up.
        #[serde(default)]
        upkeep: f32,
        /// Extra energy per second while regenerating.
        #[serde(default)]
        regen_cost: f32,
        /// Seconds without shield damage before regeneration starts.
        #[serde(default = "default_shield_recharge_delay")]
        recharge_delay: f32,
    },
    /// A thruster at the mount's position, pointing along the mount's angle.
    /// `thrust` is its maximum force. What it is used for follows from the
    /// slot: the flight model fires it for whichever pilot channels its
    /// position and direction suit, so placement matters.
    Thruster {
        thrust: f32,
        /// Energy per unit of actual thrust per second. Default 0 keeps
        /// thrusters free.
        #[serde(default)]
        energy_per_thrust: f32,
    },
    Reactor {
        power: f32,
    },
    Battery {
        capacity: f32,
    },
    /// A support system with its own effect, active while the module works.
    Utility {
        effect: UtilityEffect,
    },
}

/// What a utility module does, picked with a `type` field inside the module's
/// `effect`:
///
/// ```ron
/// effect: ( type: "utility", effect: ( type: "crew_quarters", repair_mult: 1.5 ) )
/// ```
///
/// Effects only count while the module is operational and not disrupted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UtilityEffect {
    /// Multiplies the crew's module repair rate.
    CrewQuarters { repair_mult: f32 },
    /// Regenerates the health of armour regions that are not stripped, in
    /// points per second per region. A stripped region stays stripped.
    NanitePlating { armour_per_s: f32 },
    /// Multiplies how long a shield breach disrupts grid-bound modules
    /// (below 1 shortens it).
    SurgeProtector { timeout_mult: f32 },
    /// Adds shield capacity and regeneration to a ship that has a shield.
    ShieldBooster { capacity: f32, regen: f32 },
    /// Multiplies the ship's weapon tracking speed and shot spread (below 1
    /// tightens the spread).
    TargetingComputer {
        tracking_mult: f32,
        spread_mult: f32,
    },
    /// Multiplies the seek range of guided missiles the ship launches.
    SensorArray { seek_range_mult: f32 },
    /// Jams hostile guided missiles within `radius`: their steering turn rate
    /// is cut by `turn_penalty` (0 none, 1 blind) and each may lose its lock.
    EcmSuite {
        radius: f32,
        turn_penalty: f32,
        /// Chance per second inside the radius that a missile loses its lock
        /// for good.
        #[serde(default)]
        lock_break: f32,
    },
    /// Multiplies the spin enemy fire adds to the ship (below 1 steadies it)
    /// and the thrust of its turn thrusters.
    GyroStabiliser { hit_spin_mult: f32, turn_mult: f32 },
    /// Adds to the boost multiplier of the main drive.
    Afterburner { boost_bonus: f32 },
    /// Adds to the angular drag, so the ship stops spinning sooner.
    InertialDampers { angular_drag_add: f32 },
    /// Adds cargo volume to the ship.
    Cargo { capacity: f32 },
    /// Improves what the fleet gets out of wreckage. `bonus` (between 0 and 1)
    /// is one source's share; several sources combine with diminishing
    /// returns, so stacking them never passes the campaign's cap. A rig also
    /// pulls free ore towards its ship: `pull_range` is the distance it adds,
    /// and the ranges of a ship's working rigs add up.
    Salvage {
        bonus: f32,
        #[serde(default)]
        pull_range: f32,
    },
    /// Cuts the strength of a map hazard's effect on this ship by `reduction`
    /// (0 none, 1 immune). `hazard: None` covers every hazard. Several
    /// protections multiply what is left, so two halves never make an immunity.
    HazardProtection {
        #[serde(default)]
        hazard: Option<HazardId>,
        reduction: f32,
    },
}

impl UtilityEffect {
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            UtilityEffect::CrewQuarters { .. } => "crew quarters",
            UtilityEffect::NanitePlating { .. } => "nanite plating",
            UtilityEffect::SurgeProtector { .. } => "surge protector",
            UtilityEffect::ShieldBooster { .. } => "shield booster",
            UtilityEffect::TargetingComputer { .. } => "targeting computer",
            UtilityEffect::SensorArray { .. } => "sensor array",
            UtilityEffect::EcmSuite { .. } => "ecm suite",
            UtilityEffect::GyroStabiliser { .. } => "gyro stabiliser",
            UtilityEffect::Afterburner { .. } => "afterburner",
            UtilityEffect::InertialDampers { .. } => "inertial dampers",
            UtilityEffect::Cargo { .. } => "cargo hold",
            UtilityEffect::Salvage { .. } => "salvage rig",
            UtilityEffect::HazardProtection { .. } => "hazard protection",
        }
    }
}

fn default_shield_recharge_delay() -> f32 {
    4.0
}

impl ModuleKind {
    #[must_use]
    pub fn mount_kind(&self) -> MountKind {
        match self {
            ModuleKind::Weapon { .. } => MountKind::Weapon,
            ModuleKind::Armor { .. } => MountKind::Armor,
            ModuleKind::Thruster { .. } => MountKind::Thruster,
            ModuleKind::Shield { .. }
            | ModuleKind::Reactor { .. }
            | ModuleKind::Battery { .. }
            | ModuleKind::Utility { .. } => MountKind::System,
        }
    }

    #[must_use]
    pub fn weapon(&self) -> Option<&WeaponId> {
        match self {
            ModuleKind::Weapon { weapon } => Some(weapon),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactionDef {
    pub id: FactionId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// RGB, used for hull and HUD colours.
    #[serde(default = "default_faction_color")]
    pub color: [u8; 3],
    #[serde(default)]
    pub relation: Relation,
    #[serde(default)]
    pub hail: HailDef,
}

/// One ingredient of a module or hull recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Ingredient {
    /// A specific good: `Good(good: "base.good.metal", qty: 6)`.
    Good { good: GoodId, qty: u32 },
    /// Any good of a family at `min_grade` or better; the cheaper one on offer
    /// is used: `Family(family: "ship_parts", min_grade: 2, qty: 3)`.
    Family {
        family: String,
        min_grade: u8,
        qty: u32,
    },
}

impl Ingredient {
    #[must_use]
    pub fn qty(&self) -> u32 {
        match self {
            Ingredient::Good { qty, .. } | Ingredient::Family { qty, .. } => *qty,
        }
    }
}

/// A tradable commodity. Item prices (modules, hulls) derive from goods.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodDef {
    pub id: GoodId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Price at balanced supply, in credits per unit.
    pub base_value: f32,
    /// Cargo space per unit.
    #[serde(default = "default_volume")]
    pub volume: f32,
    /// Free metadata for generation and filtering.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Goods of one family are grades of the same thing (electronics and
    /// advanced electronics). A higher grade can stand in for a lower one.
    #[serde(default)]
    pub family: Option<String>,
    /// Quality within the family, 1 is the plainest.
    #[serde(default = "default_grade")]
    pub grade: u8,
}

fn default_grade() -> u8 {
    1
}

fn default_volume() -> f32 {
    1.0
}

/// A kind of station. System generation picks archetypes by `weight` among
/// those whose `site_tags` match the host body's tags.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StationArchetypeDef {
    pub id: StationArchetypeId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Relative chance of being picked for a matching site.
    #[serde(default = "default_weight")]
    pub weight: f32,
    /// Body tags that make a body a fitting host. Empty fits any body.
    #[serde(default)]
    pub site_tags: Vec<String>,
    /// Goods made per game day.
    #[serde(default)]
    pub produces: Vec<GoodFlow>,
    /// Goods used per game day (inputs, plus the station's own needs).
    #[serde(default)]
    pub consumes: Vec<GoodFlow>,
    /// Sells hulls and modules.
    #[serde(default)]
    pub shipyard: bool,
    /// Deals in every good, not only those it makes or uses.
    #[serde(default)]
    pub exchange: bool,
    /// Range of the station's size, a multiplier on all its flows. Generation
    /// draws log-uniformly inside it.
    #[serde(default = "default_size_range")]
    pub size: [f32; 2],
    /// Never picked by the random fill; placed by `core_chance` instead.
    #[serde(default)]
    pub core: bool,
}

fn default_size_range() -> [f32; 2] {
    [1.0, 1.0]
}

fn default_weight() -> f32 {
    1.0
}

/// A good moving through a station at a steady rate.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoodFlow {
    pub good: GoodId,
    /// Units per game day.
    pub rate: f32,
}

/// Parameters for generating a star system. Distances are in system units
/// (compressed, not realistic); times are in game days. Orbits are laid out
/// outward from `inner_orbit`, each at `orbit_ratio` times the previous one.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemGenDef {
    pub id: SystemGenId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Names the star (and so its planets and stations) is drawn from.
    pub star_names: Vec<String>,
    pub star_classes: Vec<StarClassDef>,
    /// Inclusive range of orbit slots (planets and belts).
    pub planet_count: [u32; 2],
    /// Chance that an orbit slot is an asteroid belt instead of a planet.
    pub belt_chance: f32,
    /// What belts are made of: a weighted list of raw goods. An empty list
    /// leaves belts without ore.
    #[serde(default)]
    pub belt_ores: Vec<BeltOreDef>,
    /// Chance that an orbit slot that is not a belt holds an anomaly (a
    /// derelict field) instead of a planet.
    #[serde(default)]
    pub anomaly_chance: f32,
    /// Hazard zones scattered through the system, besides the star's corona.
    #[serde(default)]
    pub hazards: Vec<HazardSpawnDef>,
    /// Range of a belt's richness, the density of its rocks. 1.0 is average.
    #[serde(default = "default_belt_richness")]
    pub belt_richness: [f32; 2],
    /// Chance that a planet has moons, and the most it can have.
    pub moon_chance: f32,
    pub max_moons: u32,
    /// Radius of the innermost orbit slot.
    pub inner_orbit: f32,
    /// Range of the radius ratio between neighbouring orbit slots.
    pub orbit_ratio: [f32; 2],
    /// Planet orbits get an eccentricity in `[0, max_eccentricity]`.
    pub max_eccentricity: f32,
    /// Period of an orbit at `inner_orbit`; others follow Kepler's third law.
    pub inner_period_days: f32,
    /// Period of a satellite orbiting at one body radius.
    pub satellite_period_days: f32,
    /// Moons stay within this fraction of their planet's orbit radius.
    pub moon_zone_fraction: f32,
    pub rocky_radius: [f32; 2],
    pub giant_radius: [f32; 2],
    /// Inclusive range of stations placed before missing supplies are added.
    pub station_count: [u32; 2],
    /// The outer shell sits at this multiple of the farthest reach.
    pub edge_factor: [f32; 2],
    /// Beyond the shell the background fades to black over this fraction of the
    /// shell radius.
    pub darkening_fraction: f32,
    /// Chance that the system has a core world.
    #[serde(default)]
    pub core_chance: f32,
    /// Chance that a station belongs to a hostile faction.
    #[serde(default)]
    pub hostile_station_chance: f32,
    /// Volume of goods a system's stations use up per game day, once producers
    /// are sized against demand; every size is scaled alike to reach it. What
    /// the system's traders can carry bounds it. Zero leaves sizes as drawn.
    #[serde(default)]
    pub flow: f32,
    /// Inclusive ranges of NPC fleets placed at the start of a campaign.
    #[serde(default)]
    pub traders: [u32; 2],
    #[serde(default)]
    pub patrols: [u32; 2],
    #[serde(default)]
    pub pirates: [u32; 2],
    /// How the galaxy of systems is laid out (DECISIONS 0037).
    #[serde(default)]
    pub galaxy: GalaxyDef,
}

/// One kind of ore a belt can hold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeltOreDef {
    pub good: GoodId,
    pub weight: f32,
}

/// Where a hazard rule puts its zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneSite {
    /// A disc around a gas giant, moving with it.
    Giants,
    /// A disc around an asteroid belt's marker, moving with it.
    Belts,
    /// A disc fixed in open space between the orbits.
    Free,
}

/// A rule that scatters zones of one hazard through generated systems. A zone
/// that routing avoids is only placed where it covers no station's orbit and
/// meets no other avoided zone; otherwise it is skipped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HazardSpawnDef {
    pub hazard: HazardId,
    /// Chance per site (per system for `free`).
    pub chance: f32,
    pub site: ZoneSite,
    /// Range of the zone's radius.
    pub radius: [f32; 2],
}

fn default_belt_richness() -> [f32; 2] {
    [0.5, 1.5]
}

/// The galaxy: how many systems, and the slow galactic orbits they move on.
/// Different periods make the distances between systems rise and fall, which
/// opens and closes launch windows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GalaxyDef {
    /// Inclusive range of star systems.
    pub systems: [u32; 2],
    /// Range of the systems' distance from the galactic core, in system units.
    pub radius: [f32; 2],
    /// Galactic orbit period at the inner and outer radius, in game days;
    /// between them it follows Kepler's third law.
    pub inner_period_days: f32,
    /// A fleet this close to a system's marker on the interstellar map can
    /// enter it.
    pub entry_radius: f32,
    /// Multiplier on cruise speed between the systems.
    pub interstellar_speed: f32,
}

impl Default for GalaxyDef {
    fn default() -> Self {
        Self {
            systems: [15, 30],
            radius: [8_000.0, 40_000.0],
            inner_period_days: 200.0,
            entry_radius: 800.0,
            interstellar_speed: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StarClassDef {
    pub id: String,
    pub name: String,
    pub weight: f32,
    /// RGB of the star.
    pub color: [u8; 3],
    /// Drawn radius.
    pub radius: f32,
    /// Orbits beyond this radius tend to be gas giants.
    pub frost_line: f32,
    /// Orbit radii where rocky planets can be habitable.
    pub habitable_zone: [f32; 2],
    /// The hazard disc around the star; `None` leaves the star harmless.
    #[serde(default)]
    pub corona: Option<CoronaDef>,
}

/// A danger in a region of a star system (a star's corona, a radiation belt).
/// Zones in the system say where it is; this says what it does.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HazardDef {
    pub id: HazardId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub effect: HazardEffect,
    /// Whether routing steers fleets around the zone.
    #[serde(default)]
    pub avoid: bool,
}

/// What a hazard does to a fleet inside its zone.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HazardEffect {
    /// Wears each ship's structure by this share of its maximum per game day,
    /// so a bigger hull loses more points and the same share.
    Damage { structure_fraction_per_day: f32 },
    /// Multiplies the fleet's cruise speed (below 1 slows it).
    Slow { factor: f32 },
}

/// A star's corona: a hazard disc around the well. Its radius is in system
/// units and must stay inside the innermost orbit.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoronaDef {
    pub hazard: HazardId,
    pub radius: f32,
}

/// What an NPC fleet does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FleetRole {
    /// Buys goods where they are cheap and sells them where they are dear.
    Trader,
    /// Loops between its faction's stations.
    Patrol,
    /// Waits at an asteroid belt.
    Pirate,
}

/// A kind of NPC fleet that system generation can place.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FleetTemplateDef {
    pub id: FleetTemplateId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub role: FleetRole,
    /// The fleet's ships. Positions and AI orders are ignored.
    pub ships: Vec<ShipSpawn>,
    /// Cruise speed in system units per game day.
    pub speed: f32,
    /// Relative chance of being picked among the templates of its role.
    #[serde(default = "default_weight")]
    pub weight: f32,
    /// A trader that also hauls between star systems. The others stay in the
    /// system they are placed in, so every system keeps its own traders.
    #[serde(default)]
    pub interstellar: bool,
}

/// A premade fit for a hull, offered in the refit screen's FITS panel beside
/// the player's own.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefitDef {
    pub id: PrefitId,
    pub name: String,
    pub ship: ShipId,
    pub loadout: Vec<MountFitting>,
    #[serde(default)]
    pub group_settings: Vec<GroupSettingDef>,
}

/// What a faction's fleets say when they hail the player: by how their fleet
/// measures up against the player's, then by their attitude (the player's
/// standing with the faction). An empty line falls back to a default.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HailDef {
    /// Their fleet is clearly the weaker one.
    #[serde(default)]
    pub weaker: HailText,
    #[serde(default)]
    pub even: HailText,
    /// Their fleet is clearly the stronger one.
    #[serde(default)]
    pub stronger: HailText,
}

/// One line per attitude.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HailText {
    #[serde(default)]
    pub hostile: String,
    #[serde(default)]
    pub neutral: String,
    #[serde(default)]
    pub friendly: String,
}

/// How a new campaign begins.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignStartDef {
    pub id: CampaignStartId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub credits: i64,
    /// The player's fleet. Positions and AI orders are ignored.
    pub ships: Vec<ShipSpawn>,
    /// Spare modules in the hold.
    #[serde(default)]
    pub modules: Vec<ModuleStack>,
}

/// A number of the same module.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleStack {
    pub module: ModuleId,
    pub count: u32,
}

/// Economy tuning. Rates and sizes live on goods and station archetypes; this
/// holds the rules that apply to every market. See `docs/ECONOMY.md`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EconomyDef {
    pub id: EconomyId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The good whose supply decides a station's population.
    pub food: GoodId,
    /// A market's target stock is this many days of its throughput.
    pub target_days: f32,
    /// Target stock, per unit of size, of goods an exchange does not move.
    pub exchange_target: f32,
    /// Gap between the buy and sell price, as a fraction of the mid price.
    pub spread: f32,
    /// Bounds of the price multiplier `2^(1 - stock / target)`.
    pub price_range: [f32; 2],
    /// Production slows from full at `stock / target = throttle[0]` to a halt
    /// at `throttle[1]`; the stock cannot be pushed above `throttle[1]` either.
    pub throttle: [f32; 2],
    /// Population growth per day when food stock is at or above `fed_ratio`.
    pub growth_per_day: f32,
    /// Population loss per day when food stock is below `starving_ratio`.
    pub decline_per_day: f32,
    pub fed_ratio: f32,
    pub starving_ratio: f32,
    /// A station whose population fraction falls below this is abandoned.
    pub abandon_below: f32,
    /// Share of the ingredient cost a shipyard adds to an item's price.
    #[serde(default = "default_build_fee")]
    pub build_fee: f32,
    /// Multiplier on the spread at stations owned by a friendly faction.
    #[serde(default = "default_friendly_spread")]
    pub friendly_spread: f32,
    /// How the player's standing with each faction starts, moves and is banded
    /// (DECISIONS 0036). Placeholders.
    #[serde(default)]
    pub standing: StandingDef,
    /// How stations post contracts (deliveries and bounties). Placeholders.
    #[serde(default)]
    pub contracts: ContractsDef,
    /// How shipyards keep their shelves of modules and hulls.
    #[serde(default)]
    pub yards: YardsDef,
}

/// A shipyard's shelf: the modules and hulls it has on hand to sell. It builds
/// them from its own goods, buys some from the player, and takes in a few
/// stray parts from elsewhere; what sits there long enough is taken apart.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct YardsDef {
    /// Items a yard keeps on its shelf per unit of size times population.
    pub stock_per_size: f32,
    /// Daily chance, per item the shelf is short of, that one more arrives.
    pub arrival_chance: f32,
    /// Share of the arrivals that are stray parts from elsewhere (any item,
    /// using no goods) instead of the yard's own build.
    pub stray_share: f32,
    /// Daily chance that each item on the shelf is taken apart.
    pub dismantle_chance: f32,
    /// Share of its recipe's goods a dismantled item gives back.
    pub dismantle_return: f32,
    /// Share of an item's price a yard pays the player for it.
    pub resale: f32,
    /// Most of one item a yard keeps; it buys no more of it beyond that.
    pub max_each: u32,
}

impl Default for YardsDef {
    fn default() -> Self {
        Self {
            stock_per_size: 3.0,
            arrival_chance: 0.2,
            stray_share: 0.1,
            dismantle_chance: 1.0 / 60.0,
            dismantle_return: 0.5,
            resale: 0.5,
            max_each: 3,
        }
    }
}

/// Contracts stations post for the player (DECISIONS 0036 stage 2, C9).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ContractsDef {
    /// Most offers one faction's board in a system shows at a time; every
    /// station of the faction there shows the same board.
    pub offers_per_board: u32,
    /// Most contracts the player can hold at once.
    pub max_active: u32,
    /// A station asks for a good it consumes once its stock ratio falls below
    /// this.
    pub short_ratio: f32,
    /// Smallest and largest delivery asked for, in units.
    pub delivery_qty: [u32; 2],
    /// Game days allowed for a delivery on top of the trip: the flight to the
    /// nearest station that has the goods and back, times `delivery_slack`.
    pub delivery_days: f32,
    pub delivery_slack: f32,
    /// A delivery pays the goods' base value times
    /// `1 + delivery_premium + premium_per_1000 * distance / 1000`, where the
    /// distance is how far the nearest other station that has the goods is, in
    /// the galaxy, as a flight at cruise speed.
    pub delivery_premium: f32,
    pub premium_per_1000: f32,
    /// A station posts a bounty on a fleet hostile to the player within this
    /// distance.
    pub bounty_radius: f32,
    /// Game days to complete a bounty.
    pub bounty_days: f32,
    /// A bounty pays this share of the fleet's hull ingredient value.
    pub bounty_share: f32,
    /// Standing gained with the issuer's faction for a completed contract.
    pub standing_reward: f32,
    /// Standing lost with it for a contract that runs out.
    pub fail_penalty: f32,
}

impl Default for ContractsDef {
    fn default() -> Self {
        Self {
            offers_per_board: 6,
            max_active: 5,
            short_ratio: 0.5,
            delivery_qty: [10, 80],
            delivery_days: 5.0,
            delivery_slack: 1.5,
            delivery_premium: 0.3,
            premium_per_1000: 0.25,
            bounty_radius: 800.0,
            bounty_days: 20.0,
            bounty_share: 0.15,
            standing_reward: 3.0,
            fail_penalty: 5.0,
        }
    }
}

/// Per-faction standing of the player: where it starts, what moves it, and the
/// bands that decide docking, interception, spread and the item tier gate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StandingDef {
    /// Starting standing with factions whose relation is hostile, neutral and
    /// friendly.
    pub start: [f32; 3],
    /// Below this the faction is hostile.
    pub hostile_below: f32,
    /// From this on the faction is friendly.
    pub friendly_from: f32,
    /// Standing gained per credit traded at a faction's stations.
    pub per_credit_traded: f32,
    /// Most standing trade can earn with one faction in a game day.
    pub trade_cap_per_day: f32,
    /// Lost at once for attacking a fleet of a faction that is not hostile.
    pub attack_penalty: f32,
    /// Lost per ship destroyed of a faction that is not hostile.
    pub kill_penalty: f32,
    /// Gained with every faction that is not hostile, per ship destroyed of a
    /// hostile faction.
    pub kill_reward: f32,
}

impl Default for StandingDef {
    fn default() -> Self {
        Self {
            start: [-50.0, 0.0, 30.0],
            hostile_below: -20.0,
            friendly_from: 25.0,
            per_credit_traded: 0.001,
            trade_cap_per_day: 2.0,
            attack_penalty: 15.0,
            kill_penalty: 10.0,
            kill_reward: 1.0,
        }
    }
}

fn default_build_fee() -> f32 {
    0.25
}

fn default_friendly_spread() -> f32 {
    0.7
}

pub const DEFAULT_FACTION_COLOR: [u8; 3] = [200, 200, 200];

fn default_faction_color() -> [u8; 3] {
    DEFAULT_FACTION_COLOR
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Hostile,
    #[default]
    Neutral,
    Friendly,
}

/// Rough difficulty label for the scenario picker/menu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    Easy,
    #[default]
    Normal,
    Hard,
}

impl Difficulty {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Difficulty::Easy => "Easy",
            Difficulty::Normal => "Normal",
            Difficulty::Hard => "Hard",
        }
    }
}

/// A combat encounter. Scenarios are listed by ID in the picker; mods can add
/// their own by using a `base.*`-prefixed ID.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioDef {
    pub id: ScenarioId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub difficulty: Difficulty,
    /// The ship the player flies directly. Fleet scenarios will grow this into
    /// a list of player-controlled ships; keep single-ship content working.
    pub player: ShipSpawn,
    /// Friendly AI ships under the player's command.
    #[serde(default)]
    pub allies: Vec<ShipSpawn>,
    /// Ships flown by the hostile AI.
    #[serde(default)]
    pub hostiles: Vec<ShipSpawn>,
    /// Full size of the rectangular arena, centred on the origin. The border
    /// pushes ships back gradually instead of bouncing them off a wall.
    #[serde(default)]
    pub arena: Option<Vec2>,
    /// A field of asteroids drifting in the arena.
    #[serde(default)]
    pub asteroids: Option<AsteroidFieldDef>,
}

/// How many asteroids a scenario starts with, and how big.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AsteroidFieldDef {
    pub count: u32,
    /// Range of the rocks' radius.
    pub radius: [f32; 2],
    /// Velocity of the stream the rocks drift in, in units per second. Rocks
    /// leave the arena downstream and new ones come in upstream, so the field
    /// keeps about `count` rocks.
    #[serde(default = "default_flow")]
    pub flow: [f32; 2],
}

fn default_flow() -> [f32; 2] {
    [-20.0, 0.0]
}

/// Global combat tuning. A content set may provide one; the lowest ID is used
/// when several are present, so a mod can override `base.combat.default` by
/// reusing that ID.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CombatDef {
    pub id: CombatId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub damage_types: DamageTypeTableDef,
    #[serde(default = "default_impulse_gain")]
    pub impulse_gain: f32,
    /// Largest change in speed a single hit may cause.
    #[serde(default = "default_max_hit_delta_v")]
    pub max_hit_delta_v: f32,
    /// Largest change in angular speed (rad/s) a single hit or ship collision
    /// may cause.
    #[serde(default = "default_max_hit_spin")]
    pub max_hit_spin: f32,
    /// Largest change in angular speed one hit or shot's recoil may cause, as
    /// a share of the target's own turn rate (and never above `max_hit_spin`).
    #[serde(default = "default_max_hit_spin_share")]
    pub max_hit_spin_share: f32,
    /// Collision damage per unit of impulse above `collision_min_impulse`.
    #[serde(default = "default_collision_damage_scale")]
    pub collision_damage_scale: f32,
    /// Collision impulse below which ships only bump.
    #[serde(default = "default_collision_min_impulse")]
    pub collision_min_impulse: f32,
    #[serde(default = "default_beam_pulse_interval")]
    pub beam_pulse_interval: f32,
    /// Seconds from switching a shield on until it absorbs hits.
    #[serde(default = "default_shield_chargeup_time")]
    pub shield_chargeup_time: f32,
    /// Seconds a shield stays locked out after a breach, before any overflow
    /// is added.
    #[serde(default = "default_shield_overload_base")]
    pub shield_overload_base: f32,
    /// Extra lockout seconds per point of overflow (damage beyond what the
    /// shield still held).
    #[serde(default = "default_shield_overload_per_damage")]
    pub shield_overload_per_damage: f32,
    /// Longest lockout one breach can cause, in seconds.
    #[serde(default = "default_shield_overload_max")]
    pub shield_overload_max: f32,
    /// Share of its capacity a breached shield must recharge, after the
    /// lockout, before it comes back up.
    #[serde(default = "default_shield_restart_fraction")]
    pub shield_restart_fraction: f32,
    /// Longest time a breach takes out a system that depends completely on the
    /// energy grid, in seconds. Less dependent systems are out for a share of
    /// it, and a weaker breach shortens it too.
    #[serde(default = "default_shield_disruption_time")]
    pub shield_disruption_time: f32,
    /// Share of internal damage that reaches modules behind an intact armour
    /// region; it rises to 1 as the region wears down.
    #[serde(default = "default_module_min_exposure")]
    pub module_min_exposure: f32,
    /// Radius over which internal damage spreads across modules, as a share of
    /// the hull radius (before the damage type's own spread multiplier).
    #[serde(default = "default_module_spread_radius")]
    pub module_spread_radius: f32,
    /// Share of its armour value a stripped region keeps.
    #[serde(default = "default_stripped_armor_floor")]
    pub stripped_armor_floor: f32,
    /// Hit size, in damage, at which armour damage is unscaled.
    #[serde(default = "default_armor_size_ref")]
    pub armor_size_ref: f32,
    /// How steeply armour damage grows with hit size:
    /// `(damage / armor_size_ref) ^ armor_size_exponent`.
    #[serde(default = "default_armor_size_exponent")]
    pub armor_size_exponent: f32,
    /// Lower and upper bound of that factor.
    #[serde(default = "default_armor_size_min")]
    pub armor_size_min: f32,
    #[serde(default = "default_armor_size_max")]
    pub armor_size_max: f32,
    /// Share of the damage that gets through a region that is lost before it
    /// meets the next region on the shot's path.
    #[serde(default = "default_armor_depth_loss")]
    pub armor_depth_loss: f32,
    /// Most armour regions one shot can cross.
    #[serde(default = "default_armor_max_layers")]
    pub armor_max_layers: u8,
    /// Share of a module's max health the crew repairs per second, assuming a
    /// full crew. The crew works on one module at a time.
    #[serde(default = "default_module_repair_rate")]
    pub module_repair_rate: f32,
    /// Share of max health at which a disabled module comes back online.
    #[serde(default = "default_module_online_fraction")]
    pub module_online_fraction: f32,
    /// Rules of campaign encounters: fleeing, the stun after an escape, and
    /// fatigue (DECISIONS 0036). Placeholders.
    #[serde(default)]
    pub encounter: EncounterRulesDef,
    /// Rules of mining runs: the arena, the rocks and how run time maps to
    /// game time. Placeholders.
    #[serde(default)]
    pub mining: MiningRulesDef,
}

/// How a mining run is set up and how its rocks behave.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MiningRulesDef {
    /// Game days that pass per second of a run.
    pub days_per_second: f32,
    /// Size of the run's arena.
    pub arena: [f32; 2],
    /// Rocks in the arena at a belt of richness 1.
    pub rocks: u32,
    /// Range of the rocks' radius.
    pub rock_radius: [f32; 2],
    /// Velocity of the stream the rocks drift in, in units per second.
    pub flow: [f32; 2],
    /// Hit points per unit of a rock's area.
    pub health_per_area: f32,
    /// Ore units per unit of a rock's area.
    pub ore_per_area: f32,
    /// A rock this small drops its ore instead of breaking.
    pub chunk_area: f32,
    /// From this area up, rocks only lose small splinters.
    pub big_area: f32,
    /// Share of its area a breaking rock loses: `[biggest, smallest]` rocks.
    pub break_share: [f32; 2],
    /// Speed pieces fly apart at.
    pub scatter_speed: f32,
    /// Mass of a rock per unit of area, for collisions with ships.
    pub rock_density: f32,
    /// Speed a pulled ore chunk heads for the ship at the edge of the pull
    /// range, and how quickly its velocity turns to the pull, per second.
    pub pull_speed: f32,
    pub pull_ease: f32,
}

impl Default for MiningRulesDef {
    fn default() -> Self {
        Self {
            days_per_second: 1.0 / 24.0,
            arena: [3600.0, 2400.0],
            rocks: 40,
            rock_radius: [22.0, 60.0],
            flow: [-20.0, 0.0],
            health_per_area: 0.05,
            ore_per_area: 0.01,
            chunk_area: 450.0,
            big_area: 6000.0,
            break_share: [0.12, 0.5],
            scatter_speed: 25.0,
            rock_density: 0.05,
            pull_speed: 140.0,
            pull_ease: 4.0,
        }
    }
}

/// How fleeing and fatigue work in campaign encounters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EncounterRulesDef {
    /// Chance to get away when the fleeing side's slowest ship is as fast as
    /// the pursuer's fastest; it scales with that speed ratio.
    pub flee_base: f32,
    /// Bounds of the chance to get away.
    pub flee_range: [f32; 2],
    /// Taken off the chance to get away per fatigue level of the fleeing side.
    pub flee_fatigue_penalty: f32,
    /// Share of thrust, weapon recharge and shield regeneration lost per
    /// fatigue level.
    pub fatigue_malus: f32,
    /// The lowest those can fall to, as a share of normal.
    pub fatigue_floor: f32,
    /// Fatigue levels that wear off per game day.
    pub fatigue_decay_per_day: f32,
    /// Game days the pursuer cannot move after the other side got away.
    pub stun_days: f32,
}

impl Default for EncounterRulesDef {
    fn default() -> Self {
        Self {
            flee_base: 0.6,
            flee_range: [0.1, 0.9],
            flee_fatigue_penalty: 0.1,
            fatigue_malus: 0.08,
            fatigue_floor: 0.5,
            fatigue_decay_per_day: 0.5,
            // A few seconds at x1 (one game hour per second).
            stun_days: 0.15,
        }
    }
}

fn default_impulse_gain() -> f32 {
    1.0
}
fn default_max_hit_delta_v() -> f32 {
    60.0
}
fn default_max_hit_spin() -> f32 {
    2.0
}
fn default_max_hit_spin_share() -> f32 {
    0.3
}
// Two Kestrels meeting head on start taking damage at about 40 u/s closing
// speed and take about 0.5 per u/s above that; heavier ships hit harder.
fn default_collision_damage_scale() -> f32 {
    0.013
}
fn default_collision_min_impulse() -> f32 {
    1550.0
}
fn default_beam_pulse_interval() -> f32 {
    0.1
}
fn default_shield_chargeup_time() -> f32 {
    0.5
}
fn default_shield_overload_base() -> f32 {
    3.0
}
fn default_shield_overload_per_damage() -> f32 {
    0.05
}
fn default_shield_restart_fraction() -> f32 {
    1.0
}
fn default_shield_overload_max() -> f32 {
    12.0
}
fn default_shield_disruption_time() -> f32 {
    6.0
}
fn default_module_min_exposure() -> f32 {
    0.4
}
fn default_module_spread_radius() -> f32 {
    0.4
}
fn default_stripped_armor_floor() -> f32 {
    0.08
}
fn default_armor_size_ref() -> f32 {
    15.0
}
fn default_armor_size_exponent() -> f32 {
    1.5
}
fn default_armor_size_min() -> f32 {
    0.1
}
fn default_armor_size_max() -> f32 {
    4.0
}
fn default_armor_depth_loss() -> f32 {
    0.15
}
fn default_armor_max_layers() -> u8 {
    3
}
fn default_module_repair_rate() -> f32 {
    0.05
}
fn default_module_online_fraction() -> f32 {
    0.5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamageTypeTableDef {
    #[serde(default = "default_kinetic_profile")]
    pub kinetic: DamageProfileDef,
    #[serde(default = "default_thermal_profile")]
    pub thermal: DamageProfileDef,
    #[serde(default = "default_explosive_profile")]
    pub explosive: DamageProfileDef,
    #[serde(default = "default_ion_profile")]
    pub ion: DamageProfileDef,
}

impl Default for DamageTypeTableDef {
    fn default() -> Self {
        Self {
            kinetic: default_kinetic_profile(),
            thermal: default_thermal_profile(),
            explosive: default_explosive_profile(),
            ion: default_ion_profile(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamageProfileDef {
    pub armor_resistance: f32,
    pub armor_damage: f32,
    pub structure_damage: f32,
    pub shield_damage: f32,
    pub impulse: f32,
    pub module_damage: f32,
    pub projectile_damage: f32,
    /// Share of the damage that gets through armour that hurts the hull
    /// structure; the rest is internal damage to modules.
    #[serde(default = "default_hull_share")]
    pub hull_share: f32,
    /// Multiplier on the radius over which internal damage spreads.
    #[serde(default = "default_spread")]
    pub spread: f32,
    /// How much a shield breach by this type counts for (lockout and grid
    /// timeouts).
    #[serde(default = "default_overflow_factor")]
    pub overflow_factor: f32,
}

fn default_hull_share() -> f32 {
    0.65
}
fn default_spread() -> f32 {
    1.0
}
fn default_overflow_factor() -> f32 {
    1.0
}

fn default_kinetic_profile() -> DamageProfileDef {
    DamageProfileDef {
        armor_resistance: 1.0,
        armor_damage: 0.8,
        structure_damage: 1.75,
        shield_damage: 0.5,
        impulse: 1.0,
        module_damage: 1.0,
        projectile_damage: 1.0,
        hull_share: 0.65,
        spread: 1.0,
        overflow_factor: 1.0,
    }
}
fn default_thermal_profile() -> DamageProfileDef {
    DamageProfileDef {
        armor_resistance: 0.7,
        armor_damage: 1.1,
        structure_damage: 1.6,
        shield_damage: 1.0,
        impulse: 0.1,
        module_damage: 1.2,
        projectile_damage: 1.2,
        hull_share: 0.5,
        spread: 1.0,
        overflow_factor: 1.0,
    }
}
fn default_explosive_profile() -> DamageProfileDef {
    DamageProfileDef {
        armor_resistance: 1.1,
        armor_damage: 1.5,
        structure_damage: 2.4,
        shield_damage: 0.7,
        impulse: 1.6,
        module_damage: 1.4,
        projectile_damage: 1.5,
        hull_share: 0.45,
        spread: 1.5,
        overflow_factor: 1.0,
    }
}
fn default_ion_profile() -> DamageProfileDef {
    DamageProfileDef {
        armor_resistance: 0.4,
        armor_damage: 0.2,
        structure_damage: 0.25,
        shield_damage: 1.6,
        impulse: 0.2,
        module_damage: 1.8,
        projectile_damage: 0.3,
        hull_share: 0.1,
        spread: 1.2,
        overflow_factor: 2.0,
    }
}

/// A ship plus the modules fitted to it and where it starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShipSpawn {
    pub ship: ShipId,
    /// Optional name of this individual ship, e.g. `Wayfarer`. The refit screen
    /// falls back to a role-based name when a scenario omits it.
    #[serde(default)]
    pub name: Option<String>,
    /// `(mount: "nose", module: "base.module.pulse_laser")`
    #[serde(default)]
    pub loadout: Vec<MountFitting>,
    #[serde(default)]
    pub position: Vec2,
    #[serde(default)]
    pub heading: f32,
    #[serde(default)]
    pub faction: Option<FactionId>,
    #[serde(default)]
    pub ai: Option<AiOrder>,
    /// Optional per-group autofire priorities.
    #[serde(default)]
    pub group_settings: Vec<GroupSettingDef>,
    /// Damage the ship carries from earlier fights; `None` is undamaged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<ShipCondition>,
}

/// What is left of a ship after a fight, as shares of each part's maximum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShipCondition {
    /// Hull structure, `0.0..=1.0`.
    pub structure: f32,
    #[serde(default)]
    pub armor: Vec<RegionCondition>,
    /// Only the modules that are not at full health.
    #[serde(default)]
    pub modules: Vec<ModuleCondition>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionCondition {
    pub region: String,
    /// Share of the region's maximum health, `0.0..=1.0`.
    pub health: f32,
    pub stripped: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleCondition {
    pub mount: String,
    /// The module the damage belongs to; it no longer applies once another
    /// module is fitted to the mount.
    pub module: ModuleId,
    /// Share of the module's maximum health, `0.0..=1.0`.
    pub health: f32,
    pub offline: bool,
}

impl ShipCondition {
    /// The damage on the module fitted to `mount`, if it is that module.
    #[must_use]
    pub fn module(&self, mount: &str, module: &ModuleId) -> Option<&ModuleCondition> {
        self.modules
            .iter()
            .find(|condition| condition.mount == mount && &condition.module == module)
    }

    /// Share of the hull and its armour that is missing, `0.0..=1.0`: the
    /// structure and every armour region weigh the same.
    #[must_use]
    pub fn hull_damage(&self) -> f32 {
        let parts = 1 + self.armor.len();
        let left = self.structure + self.armor.iter().map(|region| region.health).sum::<f32>();
        #[allow(clippy::cast_precision_loss)]
        let share = 1.0 - left / parts as f32;
        share.clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MountFitting {
    pub mount: String,
    pub module: ModuleId,
    /// Weapon group 1-5. Defaults to 1.
    #[serde(default)]
    pub group: Option<u8>,
    /// Autofire default for this weapon. Player default is off; AI default on.
    #[serde(default)]
    pub autofire: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutofirePriority {
    #[default]
    Target,
    Nearest,
    PointDefence,
    PointDefenceThenTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupSettingDef {
    pub group: u8,
    pub priority: AutofirePriority,
    #[serde(default)]
    pub autofire: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiOrder {
    /// Fly towards the player and fire when lined up.
    #[default]
    Chase,
    /// Keep station at the spawn point and fire at anything in range.
    Hold,
    /// No thrust, no fire: a target drone.
    Drift,
    /// Fall back to its own edge of the arena, where a campaign ship leaves.
    Retreat,
}

/// Manifest at the root of every mod directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModManifest {
    pub id: crate::id::ModId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub authors: Vec<String>,
    /// Content API the mod was written against.
    #[serde(default = "default_api")]
    pub api_version: u32,
    /// Mods that must load (and therefore be present) before this one.
    #[serde(default)]
    pub depends_on: Vec<crate::id::ModId>,
    /// Softer ordering constraint: load after these if present.
    #[serde(default)]
    pub load_after: Vec<crate::id::ModId>,
    /// Whether the mod is enabled by default (a future mod menu uses this).
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mount(mount_type: MountType, angle: f32) -> MountDef {
        MountDef {
            id: "m".into(),
            offset: Vec2::ZERO,
            angle,
            size: MountSize::Small,
            kind: MountKind::Weapon,
            weapon_class: None,
            armor_region: None,
            mount_type,
            arc: None,
            tracking_mult: None,
            damage_mult: None,
            blind: Vec::new(),
        }
    }

    #[test]
    fn mount_types_set_arc_tracking_and_damage_defaults() {
        let broadside = mount(MountType::Broadside, 1.57);
        assert_eq!(broadside.arc(), 0.9);
        assert_eq!(broadside.tracking(), 0.6);
        let fixed = mount(MountType::Fixed, 0.0);
        assert!(fixed.arc() < 0.02 && fixed.damage() > 1.0);
        let mut turret = mount(MountType::Turret, 0.0);
        assert_eq!((turret.tracking(), turret.damage()), (1.0, 1.0));
        turret.tracking_mult = Some(0.5);
        assert_eq!(turret.tracking(), 0.5);
    }

    #[test]
    fn aim_is_clamped_to_the_arc_and_out_of_blind_sectors() {
        let mut turret = mount(MountType::Turret, 0.0);
        turret.arc = Some(3.0);
        // Blind straight astern (about 150 to 210 degrees).
        turret.blind = vec![(2.6, 3.68)];
        assert!(turret.is_blind(std::f32::consts::PI));
        assert!(!turret.is_blind(1.0));
        assert!((turret.clamp_aim(1.0) - 1.0).abs() < 1e-5);
        let aimed = turret.clamp_aim(std::f32::consts::PI);
        assert!((aimed - 2.6).abs() < 1e-4 || wrap(aimed - 3.68).abs() < 1e-4);

        let broadside = mount(MountType::Broadside, std::f32::consts::FRAC_PI_2);
        let clamped = broadside.clamp_aim(0.0);
        assert!((clamped - (std::f32::consts::FRAC_PI_2 - 0.9)).abs() < 1e-4);
    }

    const SHIP: &str = r#"(
        kind: "ship",
        id: "test.ship.kestrel",
        name: "Kestrel",
        hull: 90.0,
        mass: 8.0,
        handling: (linear_drag: 0.3, angular_drag: 0.5),
        mounts: [
            (id: "nose", offset: (8.0, 0.0), kind: weapon, size: small),
        ],
    )"#;

    #[test]
    fn a_ship_definition_round_trips() {
        let def: Definition = ron::from_str(SHIP).expect("ship should parse");
        let Definition::Ship(ship) = &def else {
            panic!("expected ship, got {def:?}");
        };
        assert_eq!(ship.id.as_str(), "test.ship.kestrel");
        assert_eq!(ship.mounts.len(), 1);
        assert_eq!(ship.mounts[0].kind, MountKind::Weapon);
        assert_eq!(ship.mounts[0].offset, Vec2::new(8.0, 0.0));

        let text = ron::ser::to_string(&def).unwrap();
        let again: Definition = ron::from_str(&text).unwrap();
        assert_eq!(again.key(), def.key());
    }

    #[test]
    fn weapons_require_turn_rate_and_reject_mounts() {
        let base = r#"(
            kind: "weapon",
            id: "test.weapon.repeater",
            name: "Repeater",
            class: ballistic,
            damage: 1.0,
            cooldown: 1.0,
            projectile_speed: 100.0,
            projectile_lifetime: 1.0,
            projectile_radius: 2.0,
            turn_rate: 2.0,
        )"#;
        let Definition::Weapon(weapon) = ron::from_str(base).expect("weapon parses") else {
            panic!("expected a weapon");
        };
        assert_eq!(weapon.turn_rate, 2.0);

        let without_turn_rate = base.replace("            turn_rate: 2.0,\n", "");
        let err = ron::from_str::<Definition>(&without_turn_rate).unwrap_err();
        assert!(err.to_string().contains("turn_rate"), "{err}");

        let with_mounts = base.replace(
            "            turn_rate: 2.0,",
            "            turn_rate: 2.0,\n            mounts: [hardpoint],",
        );
        let err = ron::from_str::<Definition>(&with_mounts).unwrap_err();
        assert!(err.to_string().contains("mounts"), "{err}");
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let bad = SHIP.replace("name: \"Kestrel\",", "name: \"Kestrel\", hack: true,");
        let err = ron::from_str::<Definition>(&bad).unwrap_err();
        assert!(err.to_string().contains("hack"), "{err}");
    }

    #[test]
    fn modules_serialise_their_kind_inline() {
        let text = r#"(
            kind: "module",
            id: "test.module.pulse",
            name: "Pulse",
            size: small,
            effect: (type: "weapon", weapon: "test.weapon.pulse"),
        )"#;
        let def: Definition = ron::from_str(text).unwrap();
        let Definition::Module(module) = &def else {
            panic!("expected module, got {def:?}");
        };
        assert_eq!(module.size, MountSize::Small);
        assert_eq!(
            module.effect.weapon().map(WeaponId::as_str),
            Some("test.weapon.pulse")
        );
    }

    #[test]
    fn mount_sizes_are_monotonic() {
        assert!(MountSize::Large.fits(MountSize::Small));
        assert!(MountSize::Small.fits(MountSize::Small));
        assert!(!MountSize::Small.fits(MountSize::Medium));
    }
}
