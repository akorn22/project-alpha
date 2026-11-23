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

use crate::id::{FactionId, ModuleId, ScenarioId, ShipId, WeaponId};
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
}

impl Definition {
    /// Stable key used for duplicate detection and error messages.
    pub fn key(&self) -> DefinitionKey {
        match self {
            Definition::Ship(def) => DefinitionKey::Ship(def.id.clone()),
            Definition::Weapon(def) => DefinitionKey::Weapon(def.id.clone()),
            Definition::Module(def) => DefinitionKey::Module(def.id.clone()),
            Definition::Faction(def) => DefinitionKey::Faction(def.id.clone()),
            Definition::Scenario(def) => DefinitionKey::Scenario(def.id.clone()),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Definition::Ship(_) => "ship",
            Definition::Weapon(_) => "weapon",
            Definition::Module(_) => "module",
            Definition::Faction(_) => "faction",
            Definition::Scenario(_) => "scenario",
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
}

impl std::fmt::Display for DefinitionKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DefinitionKey::Ship(id) => write!(f, "ship `{id}`"),
            DefinitionKey::Weapon(id) => write!(f, "weapon `{id}`"),
            DefinitionKey::Module(id) => write!(f, "module `{id}`"),
            DefinitionKey::Faction(id) => write!(f, "faction `{id}`"),
            DefinitionKey::Scenario(id) => write!(f, "scenario `{id}`"),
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
    /// Collision radius in world units.
    #[serde(default = "default_radius")]
    pub radius: f32,
    /// Length of the hull mesh in world units.
    #[serde(default = "default_length")]
    pub length: f32,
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
}

impl ShipClass {
    pub fn label(self) -> &'static str {
        match self {
            ShipClass::Interceptor => "Interceptor",
            ShipClass::Fighter => "Fighter",
            ShipClass::Corvette => "Corvette",
            ShipClass::Frigate => "Frigate",
            ShipClass::Cruiser => "Cruiser",
        }
    }
}

/// The numbers the flight model consumes, in world units and seconds.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandlingDef {
    /// Forward acceleration with full throttle.
    #[serde(default)]
    pub thrust: f32,
    /// Acceleration when reversing.
    #[serde(default)]
    pub reverse_thrust: f32,
    /// Sideways acceleration for strafing.
    #[serde(default)]
    pub strafe_thrust: f32,
    /// Angular acceleration with full turn input, in rad/s².
    #[serde(default)]
    pub torque: f32,
    /// Linear drag coefficient (1/s). Higher stops the ship faster.
    #[serde(default)]
    pub linear_drag: f32,
    /// Angular drag coefficient (1/s).
    #[serde(default)]
    pub angular_drag: f32,
    /// Soft speed cap in units/s.
    #[serde(default)]
    pub max_speed: f32,
    /// Multiplier for thrust, strafe and the speed cap while boosting.
    #[serde(default = "default_boost")]
    pub boost_multiplier: f32,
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
    /// Fitting tags this mount accepts, e.g. `["laser"]` or `["missile",
    /// "torpedo"]`. Empty means any module of the right kind and size fits.
    /// A module must carry at least one of these tags (OR semantics).
    #[serde(default)]
    pub accepts: Vec<String>,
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
    pub fn fits(self, module: MountSize) -> bool {
        self >= module
    }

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
    Engine,
    Armor,
    Shield,
    Reactor,
    Utility,
}

impl std::fmt::Display for MountKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl MountKind {
    pub fn label(self) -> &'static str {
        match self {
            MountKind::Weapon => "weapon",
            MountKind::Engine => "engine",
            MountKind::Armor => "armor",
            MountKind::Shield => "shield",
            MountKind::Reactor => "reactor",
            MountKind::Utility => "utility",
        }
    }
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
    /// Reserved for the energy system; not simulated yet.
    #[serde(default)]
    pub energy_cost: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleDef {
    pub id: ModuleId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub size: MountSize,
    #[serde(default)]
    pub mass: f32,
    /// Fitting tags, matched against a mount's `accepts` list. Keep them short
    /// and lowercase (`laser`, `kinetic`, `missile`, `support`, …). Mods may
    /// invent tags; unknown tags simply never match.
    #[serde(default)]
    pub tags: Vec<String>,
    pub effect: ModuleKind,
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
        hull_bonus: f32,
    },
    Shield {
        capacity: f32,
        regen: f32,
    },
    Engine {
        thrust_bonus: f32,
        torque_bonus: f32,
    },
    Reactor {
        power: f32,
    },
    Utility,
}

impl ModuleKind {
    pub fn mount_kind(&self) -> MountKind {
        match self {
            ModuleKind::Weapon { .. } => MountKind::Weapon,
            ModuleKind::Armor { .. } => MountKind::Armor,
            ModuleKind::Shield { .. } => MountKind::Shield,
            ModuleKind::Engine { .. } => MountKind::Engine,
            ModuleKind::Reactor { .. } => MountKind::Reactor,
            ModuleKind::Utility => MountKind::Utility,
        }
    }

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

/// A combat encounter. The first scenario in a content set is the one the
/// game starts, so mods can add their own by using a `base.*`-prefixed ID.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioDef {
    pub id: ScenarioId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The ship the player flies directly. Fleet scenarios will grow this into
    /// a list of player-controlled ships; keep single-ship content working.
    pub player: ShipSpawn,
    /// Friendly AI ships under the player's command.
    #[serde(default)]
    pub allies: Vec<ShipSpawn>,
    /// Ships flown by the hostile AI.
    #[serde(default)]
    pub hostiles: Vec<ShipSpawn>,
    /// Radius of the circular combat area; ships are kept inside it.
    #[serde(default)]
    pub arena_radius: Option<f32>,
}

/// A ship plus the modules fitted to it and where it starts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShipSpawn {
    pub ship: ShipId,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MountFitting {
    pub mount: String,
    pub module: ModuleId,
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

    const SHIP: &str = r#"(
        kind: "ship",
        id: "test.ship.kestrel",
        name: "Kestrel",
        hull: 90.0,
        mass: 8.0,
        radius: 7.0,
        handling: (thrust: 220.0, torque: 8.0, linear_drag: 0.5, angular_drag: 6.0, max_speed: 380.0),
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
