//! `alpha-sim`: the game's simulation core, with no Bevy in it.
//!
//! The design rule for this crate is simple: **no ECS, no rendering, no
//! input**. It contains pure functions and plain data that can be unit tested,
//! replayed and (later) run on a headless server. Bevy owns entities and
//! visuals; it calls into here for the rules.
//!
//! Modules:
//!
//! * [`flight`] — thrust, drag, turning, boost.
//! * [`combat`] — weapon cadence, projectiles, legacy hull helpers.
//! * [`damage`] — structure, regional armour and damage resolution.
//! * [`energy`] — reactor/battery budgets and brownout grants.
//! * [`shield`] — the global shield pool, overload and regeneration.
//! * [`arena`] — rectangular bounds with a soft inward push at the edges.
//! * [`asteroid`] — rocks that crack under fire and give up ore.
//! * [`collision`] — circle overlap and swept projectile hits.
//! * [`ai`] — a small placeholder pilot.
//! * [`rng`] — deterministic `SplitMix64` for spread and future generation.
//! * [`math`] — angle helpers.
//!
//! # Determinism
//!
//! The game advances this at [`FIXED_HZ`]. Keep gameplay math in this crate
//! (or in systems that only transform these values) so a future replay, test
//! or network lockstep sees the same numbers. Avoid `rand`, `HashMap` iteration
//! order and `Time::delta_secs()` inside the simulation; use the fixed delta.

pub mod ai;
pub mod arena;
pub mod asteroid;
pub mod collision;
pub mod combat;
pub mod damage;
pub mod energy;
pub mod flight;
pub mod math;
pub mod rng;
pub mod shield;
pub mod thrust;

/// Simulation ticks per second.
pub const FIXED_HZ: u32 = 60;

/// Seconds per simulation tick.
#[allow(clippy::cast_precision_loss)] // 60 is exact in f32
pub const FIXED_DT: f32 = 1.0 / FIXED_HZ as f32;
