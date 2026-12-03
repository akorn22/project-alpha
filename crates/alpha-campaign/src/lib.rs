//! Deterministic, Bevy-free campaign simulation: system generation, orbits,
//! markets and NPC fleets. See `docs/CAMPAIGN_PLAN.md` and DECISIONS 0034.
//!
//! Time is measured in game days since the campaign started (`f64`). Positions
//! are `f64` in compressed system units, with the star at the origin.

pub mod campaign;
pub mod contracts;
pub mod deal;
pub mod dock;
pub mod economy;
pub mod encounter;
pub mod fleets;
pub mod galaxy;
pub mod generate;
pub mod hazard;
pub mod hold;
pub mod intel;
pub mod jump;
pub mod log;
pub mod mining;
pub mod orbit;
pub mod region;
pub mod salvage;
pub mod snapshot;
pub mod standing;
pub mod state;
pub mod system;
mod trade;
mod zones;

pub use campaign::{
    CRUISE_SPEED, Campaign, Fleet, STATION_RADIUS, Target, TimeSpeed, fleet_radius,
};
pub use deal::{Deal, DealError, Line, Settlement};
pub use dock::{Dock, DockError, ItemError, ItemRow, MarketRow, Player, TradeError};
pub use economy::{Buyer, Economy, EconomyError, Item, ItemQuote, ItemRefusal, Refusal};
pub use encounter::{
    Aftermath, BattleResult, Encounter, EncounterState, EngageError, Fate, FightStart, Hail,
    HailOption, PreBattle, Rebuild, Round, RoundResult, Side, Status,
};
pub use fleets::{FleetId, NpcFleet, Plan, Presence};
pub use galaxy::{Galaxy, generate_galaxy};
pub use generate::{GenError, generate};
pub use intel::MAX_PINS;
pub use jump::JumpError;
pub use log::{LogEntry, LogKind, Subject};
pub use mining::{
    MiningAftermath, MiningError, MiningOutcome, MiningRun, MiningState, Ready, Running,
};
pub use orbit::Orbit;
pub use region::Region;
pub use salvage::{Lot, Wreckage};
pub use snapshot::{RestoreError, Snapshot, StationSnapshot};
pub use standing::Band;
pub use state::SystemState;
pub use system::{
    BeltOre, Body, BodyId, BodyKind, Location, Station, StationId, System, SystemId, Well,
};
