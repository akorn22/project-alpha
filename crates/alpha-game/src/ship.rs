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

use alpha_content::defs::{
    AiOrder, AutofirePriority, DamageType as ContentDamageType, EngineControl, ModuleDef,
    ModuleKind, MountDef, ShipDef, ShipSpawn,
};
use alpha_content::{ContentDb, ShipBuild};
use alpha_sim::ai::AiParams;
use alpha_sim::collision::HullShape;
use alpha_sim::combat::{
    AmmoSpec, FiringSpec, FuelSpec, GuidanceSpec, ProjectileKind, ProjectileSpec, WeaponSpec,
    WeaponState,
};
use alpha_sim::damage::{ArmorRegion, DamageType, ShipHealth, Structure};
use alpha_sim::energy::EnergyState;
use alpha_sim::flight::{ControlInput, FlightParams, ShipState, Thruster, ThrusterControl};
use alpha_sim::math::lerp_angle;
use alpha_sim::shield::{DEFAULT_CHARGEUP_TIME, ShieldState};
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::state::AppState;

pub struct ShipPlugin;

impl Plugin for ShipPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            RunFixedMainLoop,
            interpolate_ships.in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
    }
}

/// How far a shield bubble reaches beyond the farthest point of the hull, as a
/// multiple of it. Shots meet the bubble, and the bubble is drawn at this size.
pub const SHIELD_MARGIN: f32 = 1.12;

/// Radius of the shield bubble around a hull.
#[must_use]
pub fn shield_radius(hull: &HullShape) -> f32 {
    hull.bound() * SHIELD_MARGIN
}

/// The hull's shape in hull-local units (+X forward): its armour regions, or
/// for a hull without regions a triangle of its length and width.
pub fn hull_polygons(hull: &ShipDef) -> Vec<Vec<Vec2>> {
    if hull.armor_regions.is_empty() {
        let half_width = hull.width.unwrap_or(hull.length * 0.64) * 0.5;
        let back = -hull.length * 0.5;
        return vec![vec![
            Vec2::new(hull.length * 0.5, 0.0),
            Vec2::new(back, half_width),
            Vec2::new(back, -half_width),
        ]];
    }
    hull.armor_regions
        .iter()
        .map(|region| region.polygon.clone())
        .collect()
}

/// A filled mesh of [`hull_polygons`].
pub fn hull_mesh(hull: &ShipDef) -> Mesh {
    polygon_mesh(&hull_polygons(hull))
}

/// A filled mesh of convex polygons; each is a triangle fan from its first
/// vertex (armour regions are validated convex).
pub fn polygon_mesh(polygons: &[Vec<Vec2>]) -> Mesh {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for polygon in polygons {
        let base = u32::try_from(positions.len()).unwrap_or(u32::MAX);
        positions.extend(polygon.iter().map(|point| [point.x, point.y, 0.0]));
        for corner in 1..u32::try_from(polygon.len()).unwrap_or(0).saturating_sub(1) {
            indices.extend([base, base + corner, base + corner + 1]);
        }
    }
    let count = positions.len();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; count])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 0.0]; count])
    .with_inserted_indices(Indices::U32(indices))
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
            current: build.shield,
            max: build.shield,
            regen: build.shield_regen,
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
            _ => {}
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
/// tick by `flight::select_ai_targets`, so it never holds a stale entity.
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
    pub class: &'static str,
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

#[derive(Component, Debug)]
pub struct ShipSystems {
    pub modules: Vec<ModuleRuntime>,
    pub selected_groups: u8,
    pub autofire_groups: u8,
    pub group_priorities: [AutofirePriority; 5],
    /// The module the crew is repairing, if any.
    pub repair_target: Option<usize>,
}

impl Default for ShipSystems {
    fn default() -> Self {
        Self {
            modules: Vec::new(),
            selected_groups: 1,
            autofire_groups: 0,
            group_priorities: [AutofirePriority::Target; 5],
            repair_target: None,
        }
    }
}

impl ShipSystems {
    /// How internal damage around a hull-local impact point is shared among
    /// the working modules: `(module index, damage)` pairs adding up to
    /// `amount`. Weights fall off with distance over `radius` (always wide
    /// enough that the nearest module takes part), so the nearest module takes
    /// the most and its neighbours the rest. Armour plating is not a target,
    /// and offline modules are skipped so later hits go to something working.
    /// Empty when no module can take damage.
    pub fn spread_damage(&self, local: Vec2, amount: f32, radius: f32) -> Vec<(usize, f32)> {
        let targets: Vec<(usize, f32)> = self
            .modules
            .iter()
            .enumerate()
            .filter(|(_, module)| {
                module.operational && !matches!(module.module.effect, ModuleKind::Armor { .. })
            })
            .map(|(index, module)| (index, module.mount.offset.distance(local)))
            .collect();
        let Some(nearest) = targets
            .iter()
            .map(|(_, distance)| *distance)
            .reduce(f32::min)
        else {
            return Vec::new();
        };
        let reach = radius.max(nearest * 1.25).max(f32::EPSILON);
        let weights: Vec<(usize, f32)> = targets
            .iter()
            .map(|&(index, distance)| (index, (1.0 - distance / reach).max(0.0).powi(2)))
            .filter(|(_, weight)| *weight > 0.0)
            .collect();
        let total: f32 = weights.iter().map(|(_, weight)| weight).sum();
        weights
            .into_iter()
            .map(|(index, weight)| (index, amount * weight / total))
            .collect()
    }

    /// Damage a module. Returns `true` if this hit took it offline.
    pub fn damage_module(&mut self, index: usize, amount: f32) -> bool {
        let Some(module) = self.modules.get_mut(index) else {
            return false;
        };
        if !module.operational || amount <= 0.0 {
            return false;
        }
        module.health = (module.health - amount).max(0.0);
        if module.health <= 0.0 {
            module.operational = false;
            true
        } else {
            false
        }
    }

    pub fn operational(&self) -> usize {
        self.modules
            .iter()
            .filter(|module| module.operational)
            .count()
    }

    /// The module the crew should work on: an offline module first (the one
    /// already in progress, else the first in fitting order), then a damaged
    /// working one, again keeping the current one. Armour plating cannot be
    /// repaired in combat.
    fn pick_repair_target(&self) -> Option<usize> {
        let current = self
            .repair_target
            .filter(|index| self.modules.get(*index).is_some());
        let repairable =
            |index: &usize| !matches!(self.modules[*index].module.effect, ModuleKind::Armor { .. });
        let offline = |index: &usize| repairable(index) && !self.modules[*index].operational;
        let damaged = |index: &usize| {
            let module = &self.modules[*index];
            repairable(index) && module.health < module.max_health
        };
        current
            .filter(offline)
            .or_else(|| (0..self.modules.len()).find(offline))
            .or_else(|| current.filter(damaged))
            .or_else(|| (0..self.modules.len()).find(damaged))
    }

    /// Let the crew repair one module for `dt`. `rate` is the share of max
    /// health repaired per second. Returns the module that came back online,
    /// so the caller can restore its effects.
    pub fn repair(&mut self, dt: f32, rate: f32, online_fraction: f32) -> Option<usize> {
        self.repair_target = self.pick_repair_target();
        let index = self.repair_target?;
        let module = &mut self.modules[index];
        module.health =
            (module.health + module.max_health * rate.max(0.0) * dt).min(module.max_health);
        if !module.operational
            && module.health >= module.max_health * online_fraction.clamp(0.0, 1.0)
        {
            module.operational = true;
            return Some(index);
        }
        None
    }

    /// Advance disruption timers. Disrupted modules keep their health.
    pub fn update_disruption(&mut self, dt: f32) {
        for module in &mut self.modules {
            module.disrupted = (module.disrupted - dt).max(0.0);
        }
    }

    /// Knock out the working modules that depend on the energy grid after a
    /// shield breach. A module is out for `severity * dependence *
    /// max_timeout` seconds (never more than `max_timeout`), so a weak breach
    /// only takes the most grid-bound systems, briefly, and a hard one takes
    /// most of them for longer. No health is lost, and a longer timeout already
    /// running is kept. Returns the modules whose timeout grew.
    pub fn disrupt_by_grid(&mut self, severity: f32, max_timeout: f32) -> Vec<usize> {
        let max_timeout = max_timeout.max(0.0);
        let mut affected = Vec::new();
        for (index, module) in self.modules.iter_mut().enumerate() {
            if !module.operational || module.grid_dependence <= 0.0 {
                continue;
            }
            let timeout = (severity * module.grid_dependence * max_timeout).clamp(0.0, max_timeout);
            if timeout > module.disrupted {
                module.disrupted = timeout;
                affected.push(index);
            }
        }
        affected
    }

    /// Names of modules currently disrupted by a shield collapse.
    pub fn disrupted_names(&self) -> Vec<&str> {
        self.modules
            .iter()
            .filter(|module| module.operational && module.disrupted > 0.0)
            .map(|module| module.module.name.as_str())
            .collect()
    }

    pub fn total(&self) -> usize {
        self.modules.len()
    }

    /// Names of offline modules, for the HUD and the result screen.
    pub fn offline_names(&self) -> Vec<&str> {
        self.modules
            .iter()
            .filter(|module| !module.operational)
            .map(|module| module.module.name.as_str())
            .collect()
    }
}

pub fn weapon_spec(def: &alpha_content::defs::WeaponDef) -> WeaponSpec {
    let projectile = def.projectile.as_ref().map_or_else(
        || ProjectileSpec {
            kind: ProjectileKind::Ballistic,
            speed: def.projectile_speed,
            mass: 0.02,
            radius: def.projectile_radius,
            lifetime: def.projectile_lifetime,
            ..Default::default()
        },
        |projectile| ProjectileSpec {
            kind: projectile_kind(projectile.kind),
            speed: projectile.speed.unwrap_or(def.projectile_speed),
            mass: projectile.mass,
            radius: projectile.radius.unwrap_or(def.projectile_radius),
            lifetime: projectile.lifetime.unwrap_or(def.projectile_lifetime),
            drag: projectile.drag,
            thrust: projectile.thrust.map(|fuel| FuelSpec {
                accel: fuel.accel,
                fuel_time: fuel.fuel_time,
            }),
            damage_distance: projectile.damage_distance,
            falloff_fraction: projectile.falloff_fraction,
            blast_radius: projectile.blast_radius,
            health: projectile.health,
            anti_projectile: projectile.anti_projectile,
            penetration: projectile.penetration,
            blast_penetration: projectile.blast_penetration,
            guidance: projectile.guidance.as_ref().map(|guidance| GuidanceSpec {
                blind_fire: guidance
                    .blind_fire
                    .map_or(0.0, |blind_fire| blind_fire.time.max(0.0)),
                turn_rate: guidance.aiming.turn_rate.max(0.0),
                seek_range: guidance.aiming.seek_range.max(0.0),
                seek_cone: guidance.aiming.seek_cone.max(0.0),
            }),
        },
    );
    let firing = def.firing.as_ref().map_or(
        FiringSpec {
            burst: 1,
            interval: 0.0,
            cooldown: def.cooldown,
        },
        |firing| FiringSpec {
            burst: firing.burst.max(1),
            interval: firing.interval.max(0.0),
            cooldown: firing.cooldown.unwrap_or(def.cooldown),
        },
    );
    let ammo = def.ammo.as_ref().map(|ammo| AmmoSpec {
        capacity: ammo.capacity.max(1),
        reload_time: ammo.reload_time.max(0.0),
        reload_amount: ammo
            .reload_amount
            .unwrap_or(ammo.capacity)
            .min(ammo.capacity),
        max_reloads: ammo.max_reloads,
    });
    WeaponSpec {
        damage: def.damage,
        damage_type: damage_type(def.damage_type),
        firing,
        ammo,
        spread: def.spread,
        projectile,
        beam_dps: def.beam_dps,
        energy_per_shot: def.energy.map_or(0.0, |energy| energy.per_shot),
        energy_per_second: def.energy.map_or(0.0, |energy| energy.per_second),
        turn_rate: def.turn_rate,
    }
}

fn projectile_kind(kind: alpha_content::defs::ProjectileKind) -> ProjectileKind {
    match kind {
        alpha_content::defs::ProjectileKind::Ballistic => ProjectileKind::Ballistic,
        alpha_content::defs::ProjectileKind::Hitscan => ProjectileKind::Hitscan,
        alpha_content::defs::ProjectileKind::Rocket => ProjectileKind::Rocket,
        alpha_content::defs::ProjectileKind::Beam => ProjectileKind::Beam,
    }
}

fn damage_type(damage_type: ContentDamageType) -> DamageType {
    match damage_type {
        ContentDamageType::Kinetic => DamageType::Kinetic,
        ContentDamageType::Thermal => DamageType::Thermal,
        ContentDamageType::Explosive => DamageType::Explosive,
        ContentDamageType::Ion => DamageType::Ion,
    }
}

fn thruster_control(control: EngineControl) -> ThrusterControl {
    match control {
        EngineControl::Main => ThrusterControl::Main,
        EngineControl::Retro => ThrusterControl::Retro,
        EngineControl::StrafeLeft => ThrusterControl::StrafeLeft,
        EngineControl::StrafeRight => ThrusterControl::StrafeRight,
        EngineControl::TurnLeft => ThrusterControl::TurnLeft,
        EngineControl::TurnRight => ThrusterControl::TurnRight,
    }
}

/// Autofire and priority a fire group falls back to when content does not set
/// them. A group is point defence when more than half its weapons are.
#[must_use]
pub(crate) fn group_defaults(build: &ShipBuild, group: u8) -> (bool, AutofirePriority) {
    let mut weapons = 0_usize;
    let mut point_defence = 0_usize;
    for fitted in &build.fitted {
        if fitted.group != group {
            continue;
        }
        if let Some(weapon) = &fitted.weapon {
            weapons += 1;
            if weapon
                .projectile
                .as_ref()
                .is_some_and(|projectile| projectile.anti_projectile)
            {
                point_defence += 1;
            }
        }
    }
    let point_defence = point_defence * 2 > weapons;
    (
        point_defence,
        if point_defence {
            AutofirePriority::PointDefence
        } else {
            AutofirePriority::Target
        },
    )
}

/// Resolve fitted content into simulation thrusters and damageable modules.
#[allow(clippy::too_many_lines)]
fn build_systems(build: &ShipBuild, player: bool) -> (FlightParams, ShipSystems) {
    let mut thrusters = Vec::new();
    let mut modules = Vec::with_capacity(build.fitted.len());
    let mut autofire_groups = 0_u8;
    let mut group_priorities = [AutofirePriority::Target; 5];
    for group in 1..=5 {
        group_priorities[usize::from(group - 1)] = group_defaults(build, group).1;
    }
    for setting in &build.group_settings {
        if let Some(slot) = group_priorities.get_mut(usize::from(setting.group.saturating_sub(1))) {
            *slot = setting.priority;
        }
    }

    for fitted in &build.fitted {
        let mount = fitted.mount.clone();
        let module = fitted.module.clone();
        let mut thruster = None;
        let mut weapon = None;

        match &module.effect {
            ModuleKind::Engine {
                thrust,
                control,
                energy_per_thrust,
            } => {
                let index = thrusters.len();
                thrusters.push(Thruster {
                    offset: mount.offset,
                    direction: Vec2::from_angle(mount.angle).normalize_or_zero(),
                    thrust: *thrust,
                    energy_per_thrust: *energy_per_thrust,
                    control: thruster_control(*control),
                    enabled: true,
                });
                thruster = Some(index);
            }
            ModuleKind::Weapon { .. } => {
                if let Some(def) = &fitted.weapon {
                    let spec = weapon_spec(def);
                    let bit = 1_u8 << (fitted.group.saturating_sub(1).min(7));
                    let group_autofire = build
                        .group_settings
                        .iter()
                        .find(|setting| setting.group == fitted.group)
                        .and_then(|setting| setting.autofire)
                        .or(fitted.autofire)
                        .unwrap_or(!player || group_defaults(build, fitted.group).0);
                    if group_autofire {
                        autofire_groups |= bit;
                    }
                    weapon = Some(WeaponRuntime {
                        state: WeaponState::from_spec(&spec),
                        spec,
                        current_angle: mount.angle,
                        beam_timer: 0.0,
                        beam_active: false,
                        group: fitted.group,
                    });
                }
            }
            ModuleKind::Armor { .. }
            | ModuleKind::Shield { .. }
            | ModuleKind::Reactor { .. }
            | ModuleKind::Battery { .. }
            | ModuleKind::Utility => {}
        }

        modules.push(ModuleRuntime {
            max_health: module.health.max(1.0),
            health: module.health.max(1.0),
            operational: true,
            disrupted: 0.0,
            grid_dependence: module.grid_dependence(fitted.weapon.as_ref()),
            thruster,
            weapon,
            mount,
            module,
        });
    }

    let params = FlightParams {
        mass: build.mass,
        inertia: build.inertia,
        linear_drag: build.handling.linear_drag,
        angular_drag: build.handling.angular_drag,
        boost_multiplier: build.handling.boost_multiplier,
        thrusters,
    };

    (
        params,
        ShipSystems {
            modules,
            selected_groups: u8::from(player),
            autofire_groups,
            group_priorities,
            repair_target: None,
        },
    )
}

fn ai_params_for_build(build: &ShipBuild) -> AiParams {
    let mut weighted_range = 0.0_f32;
    let mut total_weight = 0.0_f32;
    let mut projectile_speed = None;
    for fitted in &build.fitted {
        let Some(weapon) = &fitted.weapon else {
            continue;
        };
        let spec = weapon_spec(weapon);
        let weight = spec.sustained_dps().max(0.1);
        weighted_range += spec.projectile.nominal_range() * weight;
        total_weight += weight;
        if projectile_speed.is_none() && !spec.projectile.anti_projectile {
            projectile_speed = Some(spec.projectile.speed);
        }
    }
    let defaults = AiParams::default();
    if total_weight <= f32::EPSILON {
        return defaults;
    }
    let engage_range = weighted_range / total_weight;
    let standoff_limit = engage_range * 0.8;
    AiParams {
        engage_range,
        standoff: (engage_range * 0.45).clamp(80.0_f32.min(standoff_limit), standoff_limit),
        projectile_speed: projectile_speed.unwrap_or(defaults.projectile_speed),
        ..defaults
    }
}

/// Spawn one ship from a scenario entry.
///
/// Returns `None` (and logs) if the content cannot be resolved; the rest of the
/// scenario still spawns, which is friendlier while iterating on data.
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_lines)]
pub fn spawn_ship(
    commands: &mut Commands,
    db: &ContentDb,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    spawn: &ShipSpawn,
    team: Team,
    player: bool,
    scenario_id: &str,
) -> Option<Entity> {
    let build = match db.build_ship(spawn) {
        Ok(build) => build,
        Err(error) => {
            error!("scenario `{scenario_id}`: {error}");
            return None;
        }
    };
    let hull_def = db.ship(&spawn.ship)?;

    let color = db.faction_color(spawn.faction.as_ref());
    let tint = if player {
        Color::srgb_u8(color[0], color[1], color[2])
    } else {
        // Slightly brighter hostiles, so teams read at a glance.
        Color::srgb_u8(
            color[0].saturating_add(40),
            color[1].saturating_add(40),
            color[2].saturating_add(40),
        )
    };

    let state = ShipState {
        pos: spawn.position,
        heading: spawn.heading,
        ..Default::default()
    };
    let (params, systems) = build_systems(&build, player);
    let powered = build.fitted.iter().any(|fitted| {
        matches!(
            fitted.module.effect,
            ModuleKind::Reactor { .. } | ModuleKind::Battery { .. }
        )
    });
    let energy = EnergyState::new(build.battery_capacity, build.reactor_output, powered);
    let mut health = Health::from_build(&build);
    if let Some(shield) = &mut health.shield {
        shield.chargeup_time = db
            .combat()
            .map_or(DEFAULT_CHARGEUP_TIME, |combat| combat.shield_chargeup_time);
        if let Some(combat) = db.combat() {
            shield.overload_base = combat.shield_overload_base;
            shield.overload_per_damage = combat.shield_overload_per_damage;
            shield.overload_max = combat.shield_overload_max;
            shield.restart_fraction = combat.shield_restart_fraction;
        }
    }
    debug!(
        ship = %build.name,
        mass = params.mass,
        inertia = params.inertia,
        thrusters = params.thrusters.len(),
        modules = systems.modules.len(),
        "resolved ship"
    );

    let looks = crate::hull_visuals::module_looks(&systems.modules);
    let mut entity = commands.spawn((
        Name::new(build.name.clone()),
        ShipBody {
            state,
            prev: state,
            params,
            hull: HullShape::new(hull_polygons(hull_def)),
            control: ControlInput::default(),
        },
        health,
        ShipEnergy(energy),
        systems,
        ShipInfo {
            name: spawn.name.clone().unwrap_or_else(|| build.name.clone()),
            class: build.class.label(),
            length: build.length,
        },
        team,
        FireRequest::default(),
        SelectedTarget::default(),
        Transform::from_xyz(state.pos.x, state.pos.y, crate::style::z::SHIP)
            .with_rotation(Quat::from_rotation_z(state.heading)),
        DespawnOnExit(AppState::Combat),
    ));
    crate::hull_visuals::spawn_hull_visuals(
        &mut entity,
        hull_def,
        &looks,
        tint,
        team,
        meshes,
        materials,
    );

    if player {
        entity.insert(PlayerShip);
    } else {
        let order = spawn.ai.unwrap_or(AiOrder::Chase);
        entity.insert((
            AiPilot {
                order,
                params: ai_params_for_build(&build),
            },
            AiTarget::default(),
            AiAvoid::default(),
        ));
    }

    Some(entity.id())
}

/// Interpolate the rendered transform between the last two fixed ticks.
pub fn interpolate_ships(fixed: Res<Time<Fixed>>, mut ships: Query<(&ShipBody, &mut Transform)>) {
    let alpha = fixed.overstep_fraction();
    for (body, mut transform) in &mut ships {
        transform.translation = body
            .prev
            .pos
            .lerp(body.state.pos, alpha)
            .extend(crate::style::z::SHIP);
        transform.rotation =
            Quat::from_rotation_z(lerp_angle(body.prev.heading, body.state.heading, alpha));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use alpha_content::defs::{MountKind, MountSize};
    use alpha_content::id::ModuleId;

    /// A square hull of half-size `half`, for tests.
    pub(crate) fn square_hull(half: f32) -> HullShape {
        HullShape::new(vec![vec![
            Vec2::new(-half, -half),
            Vec2::new(half, -half),
            Vec2::new(half, half),
            Vec2::new(-half, half),
        ]])
    }

    pub(crate) fn module(name: &str, offset: Vec2, health: f32) -> ModuleRuntime {
        ModuleRuntime {
            mount: MountDef {
                id: name.into(),
                offset,
                angle: 0.0,
                size: MountSize::Small,
                kind: MountKind::Utility,
                accepts: Vec::new(),
                armor_region: None,
                mount_type: alpha_content::defs::MountType::Hardpoint,
                arc: None,
            },
            module: ModuleDef {
                id: ModuleId::new(format!("test.module.{name}")).unwrap(),
                name: name.into(),
                description: String::new(),
                size: MountSize::Small,
                mass: 1.0,
                health,
                tags: Vec::new(),
                grid_dependence: None,
                effect: ModuleKind::Utility,
            },
            health,
            max_health: health,
            operational: true,
            disrupted: 0.0,
            grid_dependence: 0.0,
            thruster: None,
            weapon: None,
        }
    }

    /// Hits a fresh, unshielded ship takes at `point` before its first module
    /// goes offline, and before the hull dies.
    fn hits_until_module_off_and_dead(
        spawn: &ShipSpawn,
        point: Vec2,
        damage: f32,
    ) -> (usize, usize) {
        use alpha_content::load_mods;
        use alpha_sim::damage::{DamageRules, DamageType};
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let report = load_mods(&root);
        let build = report.db.build_ship(spawn).expect("ship builds");
        let hull = report.db.ship(&spawn.ship).expect("hull");
        let radius = HullShape::new(hull_polygons(hull)).bound();
        let rules = DamageRules::default();
        let (_, mut systems) = build_systems(&build, true);
        let mut health = Health::from_build(&build);
        health.shield = None;
        let total = systems.modules.len();
        let (mut first_off, mut hits) = (None, 0);
        while !health.is_destroyed() && hits < 5000 {
            hits += 1;
            // The shot travels towards the centre of the hull.
            let result =
                health.resolve_hit_along(point, -point, damage, DamageType::Kinetic, 1.0, &rules);
            let outcome = apply_internal_damage(
                &mut systems,
                &mut health,
                None,
                result.internal_point,
                result.internal_damage,
                radius * 0.4 * result.spread,
            );
            health.structure.damage(outcome.unabsorbed);
            if first_off.is_none() && systems.operational() < total {
                first_off = Some(hits);
            }
        }
        (first_off.unwrap_or(usize::MAX), hits)
    }

    #[test]
    fn a_big_shot_through_the_bastions_bow_reaches_its_enclosed_sections() {
        use alpha_content::load_mods;
        use alpha_sim::damage::{DamageRules, DamageType};
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let report = load_mods(&root);
        let scenario = report
            .db
            .scenario(&"base.scenario.taskforce".parse().unwrap())
            .expect("taskforce");
        let build = report.db.build_ship(&scenario.player).expect("cruiser");
        let mut health = Health::from_build(&build);
        health.shield = None;
        let rules = DamageRules::default();
        let before: Vec<f32> = health.armor.iter().map(|region| region.health).collect();
        // A spinal slug straight down the keel, nose first.
        let nose = Vec2::new(105.0, 0.0);
        health.resolve_hit_along(nose, -Vec2::X, 95.0, DamageType::Kinetic, 1.0, &rules);
        let hurt = |id: &str| {
            let index = health
                .armor
                .iter()
                .position(|region| region.id == id)
                .unwrap();
            health.armor[index].health < before[index]
        };
        assert!(hurt("bow"), "the struck region");
        assert!(hurt("fore"), "the enclosed section behind it");
        assert!(hurt("core"), "and the one behind that");
        assert!(
            !hurt("port") && !hurt("starboard"),
            "the flanks are off the path"
        );

        // A small round from the same spot only scratches the bow plating.
        let mut health = Health::from_build(&build);
        health.shield = None;
        health.resolve_hit_along(nose, -Vec2::X, 8.0, DamageType::Kinetic, 1.0, &rules);
        let index = health
            .armor
            .iter()
            .position(|region| region.id == "core")
            .unwrap();
        assert!((health.armor[index].health - before[index]).abs() < 1e-3);
    }

    #[test]
    fn modules_survive_a_decent_number_of_hits_before_the_hull_gives_out() {
        use alpha_content::load_mods;
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let report = load_mods(&root);
        let scenario = report
            .db
            .scenario(&"base.scenario.taskforce".parse().unwrap())
            .expect("taskforce");
        // Autocannon-sized rounds into the nose of the cruiser and a fighter.
        let (cruiser_off, cruiser_dead) =
            hits_until_module_off_and_dead(&scenario.player, Vec2::new(95.0, 0.0), 20.0);
        let (fighter_off, fighter_dead) =
            hits_until_module_off_and_dead(&scenario.allies[0], Vec2::new(23.0, 0.0), 20.0);
        assert!(
            cruiser_off >= 40,
            "cruiser module off after {cruiser_off} hits"
        );
        assert!(
            fighter_off >= 8,
            "fighter module off after {fighter_off} hits"
        );
        assert!(
            cruiser_off < cruiser_dead && fighter_off < fighter_dead,
            "modules still give out before the ship does"
        );
    }

    #[test]
    fn ai_range_comes_from_the_fitted_weapons() {
        use alpha_content::load_mods;
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let report = load_mods(&root);
        let scenario = report
            .db
            .scenario(&"base.scenario.skirmish".parse().unwrap())
            .expect("base skirmish");
        let build = report
            .db
            .build_ship(&scenario.player)
            .expect("Kestrel builds");
        let params = ai_params_for_build(&build);
        assert!(
            (params.engage_range - 630.0).abs() < 1.0,
            "pulse laser range should drive engagement, got {}",
            params.engage_range
        );
        assert!(params.standoff < params.engage_range);
        assert!(params.projectile_speed > 0.0);
    }

    #[test]
    fn the_hull_mesh_is_the_armour_regions() {
        use alpha_content::load_mods;
        use bevy::mesh::VertexAttributeValues;
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let report = load_mods(&root);
        let kestrel = report
            .db
            .ship(&"base.ship.kestrel".parse().unwrap())
            .expect("kestrel");
        let mesh = hull_mesh(kestrel);

        let triangles: usize = kestrel
            .armor_regions
            .iter()
            .map(|region| region.polygon.len() - 2)
            .sum();
        assert_eq!(mesh.indices().map(Indices::len), Some(triangles * 3));
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("hull mesh has positions");
        };
        let corners: Vec<Vec2> = kestrel
            .armor_regions
            .iter()
            .flat_map(|region| region.polygon.iter().copied())
            .collect();
        assert!(
            positions
                .iter()
                .all(|[x, y, _]| corners.contains(&Vec2::new(*x, *y)))
        );
    }

    #[test]
    fn short_range_weapons_keep_the_standoff_inside_the_engage_range() {
        use alpha_content::load_mods;
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let report = load_mods(&root);
        let scenario = report
            .db
            .scenario(&"base.scenario.skirmish".parse().unwrap())
            .expect("base skirmish");
        let mut build = report
            .db
            .build_ship(&scenario.player)
            .expect("Kestrel builds");
        let index = build
            .fitted
            .iter()
            .position(|fitted| fitted.weapon.is_some())
            .expect("the Kestrel carries a weapon");
        let mut fitted = build.fitted.remove(index);
        let weapon = fitted.weapon.as_mut().expect("a fitted weapon");
        weapon.projectile = None;
        weapon.projectile_speed = 50.0;
        weapon.projectile_lifetime = 1.0;
        build.fitted.clear();
        build.fitted.push(fitted);

        let params = ai_params_for_build(&build);
        assert!((params.engage_range - 50.0).abs() < 1e-4);
        assert!(params.standoff <= params.engage_range);
    }

    #[test]
    fn player_point_defence_groups_autofire_in_the_refit_and_at_spawn() {
        use crate::hangar::FleetRefit;
        use alpha_content::load_mods;
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let report = load_mods(&root);
        let scenario = report
            .db
            .scenario(&"base.scenario.torpedo_run".parse().unwrap())
            .expect("torpedo run");
        let refit = FleetRefit::from_scenario(&report.db, scenario);
        assert!(
            refit.group_autofire(&report.db, 2),
            "the player's point-defence group should report auto-fire on"
        );

        let build = report
            .db
            .build_ship(&scenario.player)
            .expect("the Mauler builds");
        let (_, systems) = build_systems(&build, true);
        assert_ne!(
            systems.autofire_groups & (1 << 1),
            0,
            "group 2 should launch with auto-fire on"
        );
    }

    #[test]
    fn an_off_centre_impulse_pushes_and_spins() {
        let mut body = ShipBody {
            state: ShipState::default(),
            prev: ShipState::default(),
            params: FlightParams {
                mass: 10.0,
                inertia: 100.0,
                ..Default::default()
            },
            hull: crate::ship::tests::square_hull(10.0),
            control: ControlInput::default(),
        };
        body.apply_impulse(Vec2::new(0.0, 10.0), Vec2::new(10.0, 0.0), 60.0, 2.0);
        assert!((body.state.vel.x - 1.0).abs() < 1e-5);
        assert!(body.state.angular_vel < 0.0, "off-centre hit should spin");
    }

    #[test]
    fn a_heavy_hit_is_capped_in_shove_and_spin() {
        let mut body = ShipBody {
            state: ShipState::default(),
            prev: ShipState::default(),
            params: FlightParams {
                mass: 10.0,
                inertia: 100.0,
                ..Default::default()
            },
            hull: crate::ship::tests::square_hull(10.0),
            control: ControlInput::default(),
        };
        // Uncapped this would be 500 u/s and -500 rad/s.
        body.apply_impulse(Vec2::new(0.0, 10.0), Vec2::new(5000.0, 0.0), 60.0, 2.0);
        assert!((body.state.vel.length() - 60.0).abs() < 1e-3);
        assert!(body.state.vel.x > 0.0, "the shove keeps its direction");
        assert!((body.state.angular_vel + 2.0).abs() < 1e-5);
    }

    #[test]
    fn hit_spin_is_a_share_of_the_ships_own_turn_rate() {
        use alpha_sim::flight::{Thruster, ThrusterControl};
        let mut params = FlightParams {
            inertia: 100.0,
            angular_drag: 0.5,
            thrusters: vec![Thruster::new(
                Vec2::new(0.0, 10.0),
                Vec2::new(-1.0, 0.0),
                50.0,
                ThrusterControl::TurnLeft,
            )],
            ..Default::default()
        };
        // Torque 500 over inertia x drag 50: it holds 10 rad/s.
        assert!((params.turn_rate() - 10.0).abs() < 1e-4);
        let body = |params| ShipBody {
            state: ShipState::default(),
            prev: ShipState::default(),
            params,
            hull: crate::ship::tests::square_hull(10.0),
            control: ControlInput::default(),
        };
        assert!((body(params.clone()).hit_spin_cap(100.0, 0.3) - 3.0).abs() < 1e-4);
        assert!((body(params.clone()).hit_spin_cap(2.0, 0.3) - 2.0).abs() < 1e-4);
        // Without working turn thrusters a hit still spins the ship a little.
        params.thrusters[0].enabled = false;
        assert!((body(params).hit_spin_cap(2.0, 0.3) - 0.15).abs() < 1e-4);
    }

    #[test]
    fn internal_damage_is_shared_with_the_nearest_module_taking_the_most() {
        let systems = ShipSystems {
            modules: vec![
                module("nose", Vec2::new(28.0, 0.0), 20.0),
                module("mid", Vec2::new(10.0, 0.0), 20.0),
                module("engine", Vec2::new(-24.0, 0.0), 20.0),
            ],
            ..ShipSystems::default()
        };
        let shares = systems.spread_damage(Vec2::new(24.0, 3.0), 10.0, 30.0);
        let total: f32 = shares.iter().map(|(_, damage)| damage).sum();
        assert!(
            (total - 10.0).abs() < 1e-4,
            "the shares add up to the damage"
        );
        let share = |index: usize| {
            shares
                .iter()
                .find(|(i, _)| *i == index)
                .map_or(0.0, |(_, damage)| *damage)
        };
        assert!(share(0) > share(1), "nearest takes the most");
        assert!(share(1) > 0.0, "a neighbour takes part");
        assert_eq!(share(2), 0.0, "a module out of reach is spared");
    }

    #[test]
    fn a_distant_impact_still_lands_on_the_nearest_module() {
        let systems = ShipSystems {
            modules: vec![module("nose", Vec2::new(28.0, 0.0), 20.0)],
            ..ShipSystems::default()
        };
        let shares = systems.spread_damage(Vec2::new(0.0, 200.0), 5.0, 10.0);
        assert_eq!(shares.len(), 1);
        assert!((shares[0].1 - 5.0).abs() < 1e-4);
    }

    #[test]
    fn armour_plating_is_not_a_target_for_internal_damage() {
        let mut systems = ShipSystems {
            modules: vec![
                module("plating", Vec2::new(0.0, 0.0), 80.0),
                module("weapon", Vec2::new(30.0, 0.0), 20.0),
            ],
            ..ShipSystems::default()
        };
        systems.modules[0].module.effect = ModuleKind::Armor {
            region: None,
            armor_bonus: 1.0,
            health_bonus: 1.0,
            structure_bonus: 0.0,
        };
        let shares = systems.spread_damage(Vec2::ZERO, 4.0, 50.0);
        assert_eq!(shares.len(), 1);
        assert_eq!(shares[0].0, 1);
    }

    #[test]
    fn a_plate_on_a_region_mount_loses_its_bonus_when_disabled() {
        let mut health = Health(ShipHealth::new(
            Structure::new(100.0),
            vec![ArmorRegion::new(
                "core",
                vec![
                    Vec2::new(-10.0, -10.0),
                    Vec2::new(10.0, -10.0),
                    Vec2::new(10.0, 10.0),
                    Vec2::new(-10.0, 10.0),
                ],
                8.0,
                100.0,
            )],
        ));
        // The plate names no region; it reinforces its mount's.
        let mut module = module("plate", Vec2::ZERO, 1.0);
        module.module.effect = ModuleKind::Armor {
            region: None,
            armor_bonus: 3.0,
            health_bonus: 30.0,
            structure_bonus: 0.0,
        };
        module.mount.armor_region = Some("core".into());
        set_module_online(&mut health, None, &module, false);
        assert_eq!(health.armor[0].armor, 5.0);
        assert_eq!(health.armor[0].max_health, 70.0);
        assert!(health.armor[0].health <= 70.0);
    }

    #[test]
    fn the_crew_does_not_repair_armour_plating() {
        let mut plate = module("plate", Vec2::ZERO, 10.0);
        plate.module.effect = ModuleKind::Armor {
            region: None,
            armor_bonus: 3.0,
            health_bonus: 30.0,
            structure_bonus: 0.0,
        };
        let mut systems = ShipSystems {
            modules: vec![plate, module("engine", Vec2::ZERO, 10.0)],
            ..ShipSystems::default()
        };
        systems.damage_module(0, 10.0);
        systems.damage_module(1, 4.0);

        for _ in 0..3000 {
            systems.repair(alpha_sim::FIXED_DT, 0.1, 0.5);
        }
        assert!(!systems.modules[0].operational, "plating stays offline");
        assert_eq!(systems.modules[0].health, 0.0);
        assert!((systems.modules[1].health - 10.0).abs() < 1e-4);
        assert_eq!(systems.repair_target, None);
    }

    #[test]
    fn a_repaired_reactor_gives_its_output_back() {
        let mut reactor = module("reactor", Vec2::ZERO, 10.0);
        reactor.module.effect = ModuleKind::Reactor { power: 6.0 };
        let mut health = Health(ShipHealth::new(Structure::new(100.0), Vec::new()));
        let mut energy = EnergyState::new(10.0, 6.0, true);
        set_module_online(&mut health, Some(&mut energy), &reactor, false);
        assert!(energy.output.abs() < 1e-5);
        set_module_online(&mut health, Some(&mut energy), &reactor, true);
        assert!((energy.output - 6.0).abs() < 1e-5);
    }

    #[test]
    fn the_crew_repairs_offline_modules_first_one_at_a_time() {
        let mut systems = ShipSystems {
            modules: vec![
                module("damaged", Vec2::ZERO, 10.0),
                module("first", Vec2::ZERO, 10.0),
                module("second", Vec2::ZERO, 10.0),
            ],
            ..ShipSystems::default()
        };
        systems.damage_module(0, 5.0);
        systems.damage_module(2, 10.0);
        systems.damage_module(1, 10.0);

        // 10% per second, online at half health: five seconds per module.
        let mut online = Vec::new();
        for _ in 0..600 {
            if let Some(index) = systems.repair(alpha_sim::FIXED_DT, 0.1, 0.5) {
                online.push((index, systems.modules[0].health));
            }
        }
        assert_eq!(online.len(), 2);
        assert_eq!(online[0].0, 1, "offline modules go in fitting order");
        assert_eq!(online[1].0, 2);
        assert!(
            (online[1].1 - 5.0).abs() < 1e-4,
            "the damaged working module waits until nothing is offline"
        );
        assert!(systems.modules[2].operational);
        assert!((systems.modules[2].health - 5.0).abs() < 0.1);

        // Then everything is patched up to full, one module at a time.
        for _ in 0..3000 {
            systems.repair(alpha_sim::FIXED_DT, 0.1, 0.5);
        }
        assert!(
            systems
                .modules
                .iter()
                .all(|module| (module.health - module.max_health).abs() < 1e-4)
        );
        assert_eq!(systems.repair_target, None);
    }

    #[test]
    fn the_crew_finishes_the_offline_module_it_started() {
        let mut systems = ShipSystems {
            modules: vec![module("a", Vec2::ZERO, 10.0), module("b", Vec2::ZERO, 10.0)],
            ..ShipSystems::default()
        };
        systems.damage_module(1, 10.0);
        systems.repair(1.0, 0.1, 0.5);
        assert_eq!(systems.repair_target, Some(1));
        systems.damage_module(0, 10.0);
        systems.repair(1.0, 0.1, 0.5);
        assert_eq!(
            systems.repair_target,
            Some(1),
            "the crew finishes the offline module it started"
        );
    }

    #[test]
    fn a_breach_times_out_modules_by_grid_dependence_without_hurting_them() {
        let mut systems = ShipSystems {
            modules: vec![
                module("beam", Vec2::new(10.0, 0.0), 20.0),
                module("cannon", Vec2::new(-10.0, 0.0), 20.0),
                module("reactor", Vec2::new(0.0, 10.0), 20.0),
            ],
            ..ShipSystems::default()
        };
        systems.modules[0].grid_dependence = 1.0;
        systems.modules[1].grid_dependence = 0.3;
        systems.modules[2].grid_dependence = 0.0;

        // A breach as big as the shield, 6 s for a fully grid-bound system.
        let affected = systems.disrupt_by_grid(1.0, 6.0);
        assert_eq!(
            affected,
            vec![0, 1],
            "the reactor does not depend on the grid"
        );
        assert!((systems.modules[0].disrupted - 6.0).abs() < 1e-5);
        assert!((systems.modules[1].disrupted - 1.8).abs() < 1e-5);
        assert_eq!(systems.modules[2].disrupted, 0.0);
        assert!(
            systems
                .modules
                .iter()
                .all(|module| (module.health - 20.0).abs() < 1e-5)
        );
        assert_eq!(systems.disrupted_names().len(), 2);

        // A weaker breach leaves the longer timeouts alone and never shortens.
        assert_eq!(systems.disrupt_by_grid(0.1, 6.0), Vec::<usize>::new());
        assert!((systems.modules[0].disrupted - 6.0).abs() < 1e-5);
        // The timeout is capped however hard the breach was.
        let mut other = ShipSystems {
            modules: vec![module("beam", Vec2::ZERO, 20.0)],
            ..ShipSystems::default()
        };
        other.modules[0].grid_dependence = 1.0;
        other.disrupt_by_grid(5.0, 6.0);
        assert!((other.modules[0].disrupted - 6.0).abs() < 1e-5);

        systems.update_disruption(6.0);
        assert_eq!(systems.disrupted_names().len(), 0);
    }

    #[test]
    fn damage_disables_a_module_and_hits_skip_it() {
        let mut systems = ShipSystems {
            modules: vec![
                module("nose", Vec2::new(28.0, 0.0), 10.0),
                module("plating", Vec2::ZERO, 30.0),
            ],
            ..ShipSystems::default()
        };
        assert!(systems.damage_module(0, 10.0));
        assert!(!systems.modules[0].operational);
        assert_eq!(systems.operational(), 1);
        assert_eq!(systems.offline_names(), vec!["nose"]);
        let shares = systems.spread_damage(Vec2::new(25.0, 0.0), 1.0, 40.0);
        assert_eq!(shares.len(), 1, "an offline module takes no more damage");
        assert_eq!(shares[0].0, 1);
    }
}
