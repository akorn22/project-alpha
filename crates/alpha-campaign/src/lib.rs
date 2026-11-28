//! Deterministic, Bevy-free campaign simulation: system generation, orbits,
//! markets and NPC fleets. See `docs/CAMPAIGN_PLAN.md` and DECISIONS 0034.
//!
//! Time is measured in game days since the campaign started (`f64`). Positions
//! are `f64` in compressed system units, with the star at the origin.

pub mod campaign;
pub mod contracts;
pub mod dock;
pub mod economy;
pub mod encounter;
pub mod fleets;
pub mod galaxy;
pub mod generate;
pub mod jump;
pub mod orbit;
pub mod snapshot;
pub mod standing;
pub mod state;
pub mod system;
mod trade;

pub use campaign::{CRUISE_SPEED, Campaign, Fleet, TimeSpeed};
pub use dock::{DOCK_RADIUS, Dock, DockError, ItemError, ItemRow, MarketRow, Player, TradeError};
pub use economy::{Buyer, Economy, EconomyError, Item, ItemQuote, ItemRefusal, Refusal};
pub use encounter::{
    Aftermath, BattleResult, CONTACT_RADIUS, ENGAGE_RADIUS, Encounter, EncounterState, EngageError,
    Fate, FightStart, PreBattle, Rebuild, Round, RoundResult, Side, Status,
};
pub use fleets::{FleetId, NpcFleet, Plan, Presence};
pub use galaxy::{Galaxy, generate_galaxy};
pub use generate::{GenError, generate};
pub use jump::{JumpError, JumpTarget, Window};
pub use orbit::Orbit;
pub use snapshot::{RestoreError, Snapshot, StationSnapshot};
pub use standing::Band;
pub use state::SystemState;
pub use system::{Body, BodyId, BodyKind, Location, Station, StationId, System, SystemId, Well};
