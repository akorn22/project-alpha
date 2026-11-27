//! Deterministic, Bevy-free campaign simulation: system generation, orbits,
//! markets and NPC fleets. See `docs/CAMPAIGN_PLAN.md` and DECISIONS 0034.
//!
//! Time is measured in game days since the campaign started (`f64`). Positions
//! are `f64` in compressed system units, with the star at the origin.

pub mod campaign;
pub mod generate;
pub mod orbit;
pub mod system;

pub use campaign::{CRUISE_SPEED, Campaign, Fleet, TimeSpeed};
pub use generate::{GenError, generate};
pub use orbit::Orbit;
pub use system::{Body, BodyId, BodyKind, Station, StationId, System, Well};
