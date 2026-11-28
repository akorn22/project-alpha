//! Ship entities and the bridge from content to simulation values.
//!
//! A ship entity owns:
//! * [`ShipBody`] — simulation state, previous tick for interpolation, and the
//!   resolved thrusters/mass/inertia.
//! * [`ShipSystems`] — every fitted module with its own health and status.
//!   Weapons and engines stop working when their module is destroyed.
//! * [`Health`] — hull points.
//! * either [`PlayerShip`] or [`AiPilot`], plus a [`Team`].
//!
//! The visual is a vector triangle scaled to the hull length; hand-drawn sprites
//! are planned (see docs/ART.md).
//!
//! Submodules:
//! * [`build`] — content (`ShipBuild`) to simulation values (`FlightParams`,
//!   [`ShipSystems`], weapon specs).
//! * [`geometry`] — hull polygons and meshes.
//! * [`health`] — hull/armour/shield damage and module bonuses.
//! * [`systems`] — the fitted module list: damage sharing, repair, disruption.
//! * [`spawn`] — spawning the entity from a scenario entry, interpolation.
//! * [`arena`], [`fleet`], [`flight`] — the arena, fleet orders and piloting.

use alpha_content::defs::{AiOrder, AutofirePriority, ModuleDef, MountDef};
use alpha_sim::ai::AiParams;
use alpha_sim::collision::HullShape;
use alpha_sim::combat::{WeaponSpec, WeaponState};
use alpha_sim::energy::EnergyState;
use alpha_sim::flight::{ControlInput, FlightParams, ShipState};
use bevy::prelude::*;

pub mod arena;
mod build;
pub mod fleet;
pub mod flight;
mod geometry;
mod health;
mod spawn;
mod systems;

#[cfg(test)]
pub(crate) mod tests;

pub(crate) use build::group_defaults;
pub use build::{thruster_preview, weapon_spec};
#[cfg(test)]
pub use geometry::hull_mesh;
pub use geometry::{hull_polygons, polygon_mesh, shield_radius};
pub use health::{Health, apply_condition, apply_internal_damage, condition_of, set_module_online};
pub use spawn::spawn_ship;
pub use systems::{Jamming, ShipSystems};

pub struct ShipPlugin;

/// A ship flying into or out of a campaign round: it cannot be hit, collide,
/// fire, be targeted or be steered until it is through.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Shrouded;

/// A ship left the fight without being destroyed (a campaign retreat). Sent
/// as its entity is despawned, so the HUD does not report it as destroyed.
#[derive(Message, Debug, Clone, Copy)]
pub struct ShipLeft(pub Entity);

impl Plugin for ShipPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ShipLeft>().add_systems(
            RunFixedMainLoop,
            spawn::interpolate_ships.in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
    }
}

/// The simulated part of a ship.
#[derive(Component, Debug)]
pub struct ShipBody {
    pub state: ShipState,
    /// State at the previous fixed tick; rendering interpolates between them.
    pub prev: ShipState,
    pub params: FlightParams,
    /// Collision shape: the hull's armour regions.
    pub hull: HullShape,
    /// Control filled in by the player or AI systems, consumed by the step.
    pub control: ControlInput,
}

impl ShipBody {
    /// Bounding radius of the hull, for broad checks such as AI spacing,
    /// target picking and placing UI next to the ship.
    pub fn radius(&self) -> f32 {
        self.hull.bound()
    }

    /// Largest spin one hit or recoil may add: a share of this ship's own turn
    /// rate, so a hit twists every hull in proportion to how well it can turn,
    /// and never more than `ceiling`. Ships that cannot turn are measured
    /// against a small reference rate instead of being immune.
    #[must_use]
    pub fn hit_spin_cap(&self, ceiling: f32, share: f32) -> f32 {
        const MIN_REFERENCE_TURN_RATE: f32 = 0.5;
        ceiling.min(share * self.params.turn_rate().max(MIN_REFERENCE_TURN_RATE))
    }

    /// Apply a world-space impulse at a hull-local point. Uses the ship's mass
    /// and inertia, so off-centre hits spin as well as push. The change in
    /// speed is capped at `max_delta_v` and the change in angular speed at
    /// `max_spin`, so a heavy hit shoves a small ship without launching it.
    pub fn apply_impulse(
        &mut self,
        local_point: Vec2,
        impulse: Vec2,
        max_delta_v: f32,
        max_spin: f32,
    ) {
        let inverse_mass = 1.0 / self.params.mass.max(f32::EPSILON);
        self.state.vel += (impulse * inverse_mass).clamp_length_max(max_delta_v.max(0.0));
        let local_impulse = impulse.rotate(Vec2::from_angle(-self.state.heading));
        let inverse_inertia = 1.0 / self.params.inertia.max(f32::EPSILON);
        let spin = local_point.perp_dot(local_impulse) * inverse_inertia;
        let max_spin = max_spin.max(0.0);
        self.state.angular_vel += spin.clamp(-max_spin, max_spin);
    }
}

/// Bevy component wrapper around the simulation energy state.
#[derive(Component, Debug, Clone, Copy)]
pub struct ShipEnergy(pub EnergyState);

impl std::ops::Deref for ShipEnergy {
    type Target = EnergyState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for ShipEnergy {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Colour of a weapon fire group, shared by the refit screen and the combat HUD.
pub fn group_color(group: u8) -> Color {
    match group {
        1 => Color::srgba(1.0, 0.78, 0.32, 0.95),
        2 => Color::srgba(0.4, 0.85, 1.0, 0.95),
        3 => Color::srgba(0.5, 1.0, 0.6, 0.95),
        4 => Color::srgba(0.85, 0.6, 1.0, 0.95),
        _ => Color::srgba(1.0, 0.5, 0.5, 0.95),
    }
}

/// Short label of a fire group's auto-fire priority.
pub fn priority_label(priority: AutofirePriority) -> &'static str {
    match priority {
        AutofirePriority::Target => "TARGET",
        AutofirePriority::Nearest => "NEAR",
        AutofirePriority::PointDefence => "PD",
        AutofirePriority::PointDefenceThenTarget => "PD>T",
    }
}
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Team {
    Player,
    Hostile,
}

impl Team {
    pub fn bullet_color(self) -> Color {
        match self {
            Team::Player => Color::srgb(0.45, 0.95, 1.0),
            Team::Hostile => Color::srgb(1.0, 0.45, 0.25),
        }
    }
}

#[derive(Component)]
pub struct PlayerShip;

#[derive(Component, Debug)]
pub struct AiPilot {
    pub order: AiOrder,
    pub params: AiParams,
}

/// Nearest ship to steer away from. Recomputed with [`AiTarget`] every tick.
#[derive(Component, Debug, Clone, Copy)]
pub struct AiAvoid {
    pub position: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
}

impl Default for AiAvoid {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            radius: 0.0,
        }
    }
}

/// The contact an AI ship is currently flying against. Recomputed every fixed
/// tick by `ship::flight::select_ai_targets`, so it never holds a stale entity.
#[derive(Component, Debug, Clone, Copy)]
pub struct AiTarget {
    pub entity: Option<Entity>,
    pub position: Vec2,
    pub velocity: Vec2,
}

impl Default for AiTarget {
    fn default() -> Self {
        Self {
            entity: None,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
        }
    }
}
/// Set by the pilot systems each tick and cleared by the firing system.
#[derive(Component, Default, Debug)]
pub struct FireRequest {
    pub trigger: bool,
    /// World-space aim point for turrets and arc checks.
    pub aim: Option<Vec2>,
    /// Player trigger: hardpoints fire on their mount axis even if the aim
    /// point is outside the arc. AI/autofire must keep the target in arc.
    pub manual: bool,
    pub selected_groups: u8,
    pub autofire_groups: u8,
    pub alpha_strike: bool,
    /// Per-group autofire target. A group with none does not autofire.
    pub autofire_targets: [Option<AutofireTarget>; 5],
}

/// What an autofire group shoots at. Each weapon leads it with its own
/// projectile speed; guided projectiles home on `entity`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutofireTarget {
    pub entity: Entity,
    pub position: Vec2,
    pub velocity: Vec2,
}

#[derive(Component, Default, Debug, Clone, Copy)]
pub struct SelectedTarget {
    pub entity: Option<Entity>,
}

#[derive(Component, Debug)]
pub struct ShipInfo {
    pub name: String,
    /// Hull length, for drawing the ship schematic.
    pub length: f32,
}

/// A fitted weapon, with its own cadence.
#[derive(Debug, Clone)]
pub struct WeaponRuntime {
    pub spec: WeaponSpec,
    pub state: WeaponState,
    /// Hull-local angle of a turret. Hardpoints keep their mount angle.
    pub current_angle: f32,
    /// Countdown to the next beam damage pulse.
    pub beam_timer: f32,
    /// Set by the firing system while this beam is actually firing; drives the
    /// continuous energy demand next tick.
    pub beam_active: bool,
    pub group: u8,
}

/// One fitted module instance. The mount keeps the position/facing, the module
/// keeps the stats, and `health` is per-ship so two ships with the same fitting
/// can take different damage.
#[derive(Debug, Clone)]
pub struct ModuleRuntime {
    pub mount: MountDef,
    pub module: ModuleDef,
    pub health: f32,
    pub max_health: f32,
    pub operational: bool,
    /// Seconds left on a shield-breach timeout. A disrupted module keeps its
    /// health but behaves as disabled until the timer runs out.
    pub disrupted: f32,
    /// How much this module relies on the energy grid, `0.0..=1.0`: the longer
    /// a shield breach knocks it out, the closer to 1.
    pub grid_dependence: f32,
    /// Index into `ShipBody::params.thrusters`, if this module is an engine.
    pub thruster: Option<usize>,
    /// Weapon cadence/state, if this module is a weapon.
    pub weapon: Option<WeaponRuntime>,
}
