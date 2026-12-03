//! `alpha-content`: the data-driven side of Project Alpha.
//!
//! * [`defs`] is the mod-authoring data model (ships, weapons, modules,
//!   factions, scenarios) plus the [`defs::ModManifest`].
//! * [`mods`] discovers mod directories under a root, sorts them by dependency
//!   and parses every `.ron` file.
//! * [`registry`] indexes the result by typed IDs and resolves spawns into
//!   concrete [`registry::ShipBuild`]s.
//! * [`validate`] runs the cross-file checks.
//!
//! Nothing here depends on Bevy, so the same loader works in the game, in
//! tests, and in a future headless server or mod-validator CLI.
//!
//! # Content API
//!
//! Mods declare the content API they were written against in their manifest.
//! Bump [`CONTENT_API_VERSION`] when a change would break existing data files
//! (removing or renaming a field, changing units). Additive, defaulted fields
//! do not need a bump.

pub mod defs;
pub mod error;
pub mod fixtures;
pub mod id;
pub mod mods;
pub mod registry;
pub mod validate;

pub use defs::DefinitionKey;
pub use error::ContentError;
pub use mods::{LoadReport, MANIFEST_FILE, load_mods};
pub use registry::{
    BuildError, ContentDb, ContentStats, FittedModule, ModInfo, ShipBuild, Sourced,
};

/// Bump on breaking changes to the RON data model.
pub const CONTENT_API_VERSION: u32 = 4;

/// Oldest content API this build still accepts. Equals the current version
/// after a breaking change; additive changes keep it as-is.
pub const MIN_CONTENT_API_VERSION: u32 = 4;

/// The names most users of this crate want.
pub mod prelude {
    pub use crate::defs::*;
    pub use crate::error::ContentError;
    pub use crate::id::{
        CampaignStartId, CombatId, EconomyId, FactionId, FleetTemplateId, GoodId, HazardId,
        IdError, ModId, ModuleId, PrefitId, ScenarioId, ShipId, StationArchetypeId, SystemGenId,
        WeaponId, validate_id,
    };
    pub use crate::mods::{LoadReport, load_mods};
    pub use crate::registry::{
        BuildError, ContentDb, ContentStats, FittedModule, ModInfo, ShipBuild, Sourced,
    };
}
