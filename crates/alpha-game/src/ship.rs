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
    ModuleKind, MountDef, ShipSpawn,
};
use alpha_content::{ContentDb, ShipBuild};
use alpha_sim::ai::AiParams;
use alpha_sim::combat::{
    AmmoSpec, FiringSpec, FuelSpec, GuidanceSpec, ProjectileKind, ProjectileSpec, WeaponSpec,
    WeaponState,
};
use alpha_sim::damage::{ArmorRegion, DamageRules, DamageType, ShipHealth, Structure};
use alpha_sim::flight::{ControlInput, FlightParams, ShipState, Thruster, ThrusterControl};
use alpha_sim::math::lerp_angle;
use bevy::prelude::*;

use crate::state::AppState;

pub struct ShipPlugin;

impl Plugin for ShipPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup_ship_assets).add_systems(
            RunFixedMainLoop,
            interpolate_ships.in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
    }
}

/// A unit triangle pointing along +X, scaled by the hull length.
#[derive(Resource)]
pub struct ShipAssets {
    pub hull: Handle<Mesh>,
}

fn setup_ship_assets(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    let hull = meshes.add(Triangle2d::new(
        Vec2::new(0.5, 0.0),
        Vec2::new(-0.5, 0.32),
        Vec2::new(-0.5, -0.32),
    ));
    commands.insert_resource(ShipAssets { hull });
}

/// The simulated part of a ship.
#[derive(Component, Debug)]
pub struct ShipBody {
    pub state: ShipState,
    /// State at the previous fixed tick; rendering interpolates between them.
    pub prev: ShipState,
    pub params: FlightParams,
    pub radius: f32,
    /// Control filled in by the player or AI systems, consumed by the step.
    pub control: ControlInput,
}

impl ShipBody {
    /// Apply a world-space impulse at a hull-local point. Uses the ship's mass
    /// and inertia, so off-centre hits spin as well as push.
    pub fn apply_impulse(&mut self, local_point: Vec2, impulse: Vec2) {
        let inverse_mass = 1.0 / self.params.mass.max(f32::EPSILON);
        self.state.vel += impulse * inverse_mass;
        let local_impulse = impulse.rotate(Vec2::from_angle(-self.state.heading));
        let inverse_inertia = 1.0 / self.params.inertia.max(f32::EPSILON);
        self.state.angular_vel += local_point.perp_dot(local_impulse) * inverse_inertia;
    }
}

/// Structure plus regional armour. The actual resolver lives in `alpha-sim`.
#[derive(Component, Debug, Clone)]
pub struct Health {
    pub structure: Structure,
    pub armor: Vec<ArmorRegion>,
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
        Self {
            structure: Structure::new(build.hull),
            armor,
        }
    }

    #[must_use]
    pub fn is_destroyed(&self) -> bool {
        self.structure.is_destroyed()
    }

    pub fn resolve_hit_with_rules(
        &mut self,
        local_point: Vec2,
        damage: f32,
        damage_type: DamageType,
        rules: &DamageRules,
    ) -> alpha_sim::damage::HitResult {
        let mut state = ShipHealth::new(self.structure, std::mem::take(&mut self.armor));
        let result = state.resolve_hit_with_rules(local_point, damage, damage_type, rules);
        self.structure = state.structure;
        self.armor = state.armor;
        result
    }

    /// Apply the effect of a module reaching zero health.
    ///
    /// Only armour has a runtime effect so far; shields/reactors/batteries are
    /// added with their simulation milestones.
    pub fn apply_disabled_module(&mut self, module: &ModuleDef) {
        if let ModuleKind::Armor {
            region: Some(region),
            armor_bonus,
            health_bonus,
            ..
        } = &module.effect
        {
            self.remove_armor_bonus(region, *armor_bonus, *health_bonus);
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
    /// Per-group target points computed for autofire.
    pub autofire_aims: [Option<Vec2>; 5],
    /// Per-group target entities for guided projectiles.
    pub autofire_targets: [Option<Entity>; 5],
}

#[derive(Component, Default, Debug, Clone, Copy)]
pub struct SelectedTarget {
    pub entity: Option<Entity>,
}

#[derive(Component, Debug)]
pub struct ShipInfo {
    pub name: String,
    pub class: &'static str,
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
}

impl Default for ShipSystems {
    fn default() -> Self {
        Self {
            modules: Vec::new(),
            selected_groups: 1,
            autofire_groups: 0,
            group_priorities: [AutofirePriority::Target; 5],
        }
    }
}

impl ShipSystems {
    /// Nearest module to a hull-local impact point, within `max_distance`.
    /// Destroyed modules are ignored so later hits go to something alive.
    pub fn nearest_module(&self, local: Vec2, max_distance: f32) -> Option<usize> {
        self.modules
            .iter()
            .enumerate()
            .filter(|(_, module)| module.operational)
            .map(|(index, module)| (index, module.mount.offset.distance_squared(local)))
            .filter(|(_, distance)| *distance <= max_distance * max_distance)
            .min_by(|(index_a, distance_a), (index_b, distance_b)| {
                distance_a
                    .total_cmp(distance_b)
                    .then_with(|| index_a.cmp(index_b))
            })
            .map(|(index, _)| index)
    }

    /// Damage a module. Returns `true` if this hit destroyed it.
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

    pub fn total(&self) -> usize {
        self.modules.len()
    }

    /// Names of destroyed modules, for the HUD.
    pub fn destroyed_names(&self) -> Vec<&str> {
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
        cooldown: firing.cooldown,
        firing,
        ammo,
        spread: def.spread,
        projectile,
        beam_dps: def.beam_dps,
        energy_cost: def.energy_cost,
        turret_turn_rate: def.turn_rate,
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

/// Resolve fitted content into simulation thrusters and damageable modules.
#[allow(clippy::too_many_lines)]
fn build_systems(build: &ShipBuild, player: bool) -> (FlightParams, ShipSystems) {
    let mut thrusters = Vec::new();
    let mut modules = Vec::with_capacity(build.fitted.len());
    let mut autofire_groups = 0_u8;
    let mut group_priorities = [AutofirePriority::Target; 5];
    let mut explicit_priorities = [false; 5];
    let mut group_weapons = [0_u8; 5];
    let mut group_pd = [0_u8; 5];
    for setting in &build.group_settings {
        if let Some(slot) = group_priorities.get_mut(usize::from(setting.group.saturating_sub(1))) {
            *slot = setting.priority;
            explicit_priorities[usize::from(setting.group.saturating_sub(1))] = true;
        }
    }
    for fitted in &build.fitted {
        if let Some(weapon) = &fitted.weapon {
            let index = usize::from(fitted.group.saturating_sub(1).min(4));
            group_weapons[index] = group_weapons[index].saturating_add(1);
            if weapon
                .projectile
                .as_ref()
                .is_some_and(|projectile| projectile.anti_projectile)
            {
                group_pd[index] = group_pd[index].saturating_add(1);
            }
        }
    }
    for index in 0..5 {
        if !explicit_priorities[index] && group_pd[index] * 2 > group_weapons[index] {
            group_priorities[index] = AutofirePriority::PointDefence;
        }
    }

    for fitted in &build.fitted {
        let mount = fitted.mount.clone();
        let module = fitted.module.clone();
        let mut thruster = None;
        let mut weapon = None;

        match &module.effect {
            ModuleKind::Engine { thrust, control } => {
                let index = thrusters.len();
                thrusters.push(Thruster {
                    offset: mount.offset,
                    direction: Vec2::from_angle(mount.angle).normalize_or_zero(),
                    thrust: *thrust,
                    control: thruster_control(*control),
                    enabled: true,
                });
                thruster = Some(index);
            }
            ModuleKind::Weapon { .. } => {
                if let Some(def) = &fitted.weapon {
                    let spec = weapon_spec(def);
                    let bit = 1_u8 << (fitted.group.saturating_sub(1).min(7));
                    let group_index = usize::from(fitted.group.saturating_sub(1).min(4));
                    let group_autofire = build
                        .group_settings
                        .iter()
                        .find(|setting| setting.group == fitted.group)
                        .and_then(|setting| setting.autofire)
                        .or(fitted.autofire)
                        .unwrap_or(
                            !player || group_pd[group_index] * 2 > group_weapons[group_index],
                        );
                    if group_autofire {
                        autofire_groups |= bit;
                    }
                    weapon = Some(WeaponRuntime {
                        state: WeaponState::from_spec(&spec),
                        spec,
                        current_angle: mount.angle,
                        beam_timer: 0.0,
                        group: fitted.group,
                    });
                }
            }
            ModuleKind::Armor { .. }
            | ModuleKind::Shield { .. }
            | ModuleKind::Reactor { .. }
            | ModuleKind::Utility => {}
        }

        modules.push(ModuleRuntime {
            max_health: module.health.max(1.0),
            health: module.health.max(1.0),
            operational: true,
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
        },
    )
}

/// Spawn one ship from a scenario entry.
///
/// Returns `None` (and logs) if the content cannot be resolved; the rest of the
/// scenario still spawns, which is friendlier while iterating on data.
#[allow(clippy::too_many_arguments)]
pub fn spawn_ship(
    commands: &mut Commands,
    db: &ContentDb,
    assets: &ShipAssets,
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
    debug!(
        ship = %build.name,
        mass = params.mass,
        inertia = params.inertia,
        thrusters = params.thrusters.len(),
        modules = systems.modules.len(),
        "resolved ship"
    );

    let mut entity = commands.spawn((
        Name::new(build.name.clone()),
        ShipBody {
            state,
            prev: state,
            params,
            radius: build.radius,
            control: ControlInput::default(),
        },
        Health::from_build(&build),
        systems,
        ShipInfo {
            name: build.name.clone(),
            class: build.class.label(),
        },
        team,
        FireRequest::default(),
        SelectedTarget::default(),
        Transform::from_xyz(state.pos.x, state.pos.y, 1.0)
            .with_rotation(Quat::from_rotation_z(state.heading))
            .with_scale(Vec3::new(build.length, build.length, 1.0)),
        Mesh2d(assets.hull.clone()),
        MeshMaterial2d(materials.add(tint)),
        DespawnOnExit(AppState::Combat),
    ));

    if player {
        entity.insert(PlayerShip);
    } else {
        let order = spawn.ai.unwrap_or(AiOrder::Chase);
        let projectile_speed = build
            .fitted
            .iter()
            .find_map(|fitted| fitted.weapon.as_ref())
            .map_or(700.0, |weapon| weapon.projectile_speed);
        entity.insert((
            AiPilot {
                order,
                params: AiParams {
                    projectile_speed,
                    ..Default::default()
                },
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
        transform.translation = body.prev.pos.lerp(body.state.pos, alpha).extend(1.0);
        transform.rotation =
            Quat::from_rotation_z(lerp_angle(body.prev.heading, body.state.heading, alpha));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_content::defs::{MountKind, MountSize};
    use alpha_content::id::ModuleId;

    fn module(name: &str, offset: Vec2, health: f32) -> ModuleRuntime {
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
                effect: ModuleKind::Utility,
            },
            health,
            max_health: health,
            operational: true,
            thruster: None,
            weapon: None,
        }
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
            radius: 10.0,
            control: ControlInput::default(),
        };
        body.apply_impulse(Vec2::new(0.0, 10.0), Vec2::new(10.0, 0.0));
        assert!((body.state.vel.x - 1.0).abs() < 1e-5);
        assert!(body.state.angular_vel < 0.0, "off-centre hit should spin");
    }

    #[test]
    fn the_nearest_module_to_an_impact_takes_the_hit() {
        let systems = ShipSystems {
            modules: vec![
                module("nose", Vec2::new(28.0, 0.0), 20.0),
                module("engine", Vec2::new(-24.0, 0.0), 20.0),
            ],
            ..ShipSystems::default()
        };
        assert_eq!(systems.nearest_module(Vec2::new(24.0, 3.0), 40.0), Some(0));
        assert_eq!(systems.nearest_module(Vec2::new(-20.0, 2.0), 40.0), Some(1));
        assert_eq!(systems.nearest_module(Vec2::new(0.0, 200.0), 40.0), None);
    }

    #[test]
    fn disabling_an_armour_plate_removes_its_bonus() {
        let mut health = Health {
            structure: Structure::new(100.0),
            armor: vec![ArmorRegion::new(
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
        };
        let module = ModuleDef {
            id: ModuleId::new("test.module.plate").unwrap(),
            name: "plate".into(),
            description: String::new(),
            size: MountSize::Small,
            mass: 1.0,
            health: 1.0,
            tags: Vec::new(),
            effect: ModuleKind::Armor {
                region: Some("core".into()),
                armor_bonus: 3.0,
                health_bonus: 30.0,
                structure_bonus: 0.0,
            },
        };
        health.apply_disabled_module(&module);
        assert_eq!(health.armor[0].armor, 5.0);
        assert_eq!(health.armor[0].max_health, 70.0);
        assert!(health.armor[0].health <= 70.0);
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
        assert_eq!(systems.destroyed_names(), vec!["nose"]);
        assert_eq!(systems.nearest_module(Vec2::new(25.0, 0.0), 40.0), Some(1));
    }
}
