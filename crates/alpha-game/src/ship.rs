//! Ship entities and the bridge from content to simulation values.
//!
//! A ship entity owns:
//! * [`ShipBody`] — the simulation state (position, velocity, heading) and a
//!   copy of the previous tick for render interpolation.
//! * [`Health`] — hull points, using `alpha_sim::combat::Hull`.
//! * [`Weapons`] — fitted mounts with their resolved [`WeaponSpec`].
//! * either [`PlayerShip`] or [`AiPilot`], plus a [`Team`].
//!
//! The visual is a vector triangle scaled to the hull's length, so the
//! prototype needs no art. A `sprite` path in a ship definition is reserved for
//! when textured hulls land.

use alpha_content::ContentDb;
use alpha_content::defs::{AiOrder, HandlingDef, ShipSpawn};
use alpha_sim::ai::AiParams;
use alpha_sim::combat::{Hull, WeaponSpec, WeaponState};
use alpha_sim::flight::{FlightParams, ShipState};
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
    pub control: alpha_sim::flight::ControlInput,
}

#[derive(Component, Debug, Clone, Copy)]
pub struct Health {
    pub hull: Hull,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Team {
    Player,
    Hostile,
}

impl Team {
    pub fn is_hostile_to(self, other: Team) -> bool {
        self != other
    }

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

/// The contact an AI ship is currently flying against. Recomputed every fixed
/// tick by `flight::select_ai_targets`, so it never holds a stale entity.
#[derive(Component, Debug, Clone, Copy)]
pub struct AiTarget {
    pub entity: Option<Entity>,
    pub position: Vec2,
    pub velocity: Vec2,
    /// Distance at selection time; `f32::INFINITY` when there is no target.
    pub distance: f32,
}

impl Default for AiTarget {
    fn default() -> Self {
        Self {
            entity: None,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            distance: f32::INFINITY,
        }
    }
}

/// Set by the pilot systems each tick and cleared by the firing system.
#[derive(Component, Default, Debug)]
pub struct FireRequest(pub bool);

#[derive(Component, Debug)]
pub struct ShipInfo {
    pub name: String,
    pub class: &'static str,
}

/// One fitted weapon mount.
#[derive(Debug, Clone)]
pub struct MountWeapon {
    pub mount_id: String,
    /// Offset from the hull centre, in hull-local coordinates.
    pub offset: Vec2,
    /// Extra angle relative to the hull heading.
    pub angle: f32,
    pub spec: WeaponSpec,
    pub state: WeaponState,
}

#[derive(Component, Debug, Default)]
pub struct Weapons(pub Vec<MountWeapon>);

pub fn flight_params(handling: &HandlingDef) -> FlightParams {
    FlightParams {
        thrust: handling.thrust,
        reverse_thrust: handling.reverse_thrust,
        strafe_thrust: handling.strafe_thrust,
        torque: handling.torque,
        linear_drag: handling.linear_drag,
        angular_drag: handling.angular_drag,
        max_speed: handling.max_speed,
        boost_multiplier: handling.boost_multiplier,
    }
}

pub fn weapon_spec(def: &alpha_content::defs::WeaponDef) -> WeaponSpec {
    WeaponSpec {
        damage: def.damage,
        cooldown: def.cooldown,
        projectile_speed: def.projectile_speed,
        spread: def.spread,
        projectile_lifetime: def.projectile_lifetime,
        projectile_radius: def.projectile_radius,
        energy_cost: def.energy_cost,
    }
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

    let mut entity = commands.spawn((
        Name::new(build.name.clone()),
        ShipBody {
            state,
            prev: state,
            params: flight_params(&build.handling),
            radius: build.radius,
            control: Default::default(),
        },
        Health {
            hull: Hull::new(build.hull),
        },
        Weapons(
            build
                .weapons
                .iter()
                .map(|fitted| MountWeapon {
                    mount_id: fitted.mount.id.clone(),
                    offset: fitted.mount.offset,
                    angle: fitted.mount.angle,
                    spec: weapon_spec(&fitted.weapon),
                    state: WeaponState::default(),
                })
                .collect(),
        ),
        ShipInfo {
            name: build.name.clone(),
            class: build.class.label(),
        },
        team,
        FireRequest::default(),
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
            .weapons
            .first()
            .map(|weapon| weapon.weapon.projectile_speed)
            .unwrap_or(700.0);
        entity.insert((
            AiPilot {
                order,
                params: AiParams {
                    projectile_speed,
                    ..Default::default()
                },
            },
            AiTarget::default(),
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
    use alpha_content::defs::HandlingDef;

    #[test]
    fn handling_maps_one_to_one() {
        let handling = HandlingDef {
            thrust: 1.0,
            reverse_thrust: 2.0,
            strafe_thrust: 3.0,
            torque: 4.0,
            linear_drag: 5.0,
            angular_drag: 6.0,
            max_speed: 7.0,
            boost_multiplier: 8.0,
        };
        let params = flight_params(&handling);
        assert_eq!(params.thrust, 1.0);
        assert_eq!(params.reverse_thrust, 2.0);
        assert_eq!(params.strafe_thrust, 3.0);
        assert_eq!(params.torque, 4.0);
        assert_eq!(params.linear_drag, 5.0);
        assert_eq!(params.angular_drag, 6.0);
        assert_eq!(params.max_speed, 7.0);
        assert_eq!(params.boost_multiplier, 8.0);
    }

    #[test]
    fn teams_are_hostile_only_to_each_other() {
        assert!(Team::Player.is_hostile_to(Team::Hostile));
        assert!(Team::Hostile.is_hostile_to(Team::Player));
        assert!(!Team::Player.is_hostile_to(Team::Player));
    }
}
