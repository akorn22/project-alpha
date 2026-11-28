//! Spawning a ship entity from a scenario entry, and interpolating it.

use alpha_content::ContentDb;
use alpha_content::defs::{AiOrder, ModuleKind, ShipSpawn};
use alpha_sim::collision::HullShape;
use alpha_sim::energy::EnergyState;
use alpha_sim::flight::{ControlInput, ShipState};
use alpha_sim::math::lerp_angle;
use alpha_sim::shield::DEFAULT_CHARGEUP_TIME;
use bevy::prelude::*;

use super::build::{ai_params_for_build, build_systems};
use super::geometry::hull_polygons;
use super::health::Health;
use super::{
    AiAvoid, AiPilot, AiTarget, FireRequest, PlayerShip, SelectedTarget, ShipBody, ShipEnergy,
    ShipInfo, Team,
};
use crate::state::AppState;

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
    let (params, mut systems) = build_systems(&build, player);
    let powered = build.fitted.iter().any(|fitted| {
        matches!(
            fitted.module.effect,
            ModuleKind::Reactor { .. } | ModuleKind::Battery { .. }
        )
    });
    let mut energy = EnergyState::new(build.battery_capacity, build.reactor_output, powered);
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
    if let Some(condition) = &spawn.condition {
        super::apply_condition(condition, &mut health, &mut systems, Some(&mut energy));
    }
    debug!(
        ship = %build.name,
        mass = params.mass,
        inertia = params.inertia,
        thrusters = params.thrusters.len(),
        modules = systems.modules.len(),
        "resolved ship"
    );

    let classes: Vec<_> = build
        .fitted
        .iter()
        .map(|fitted| fitted.weapon.as_ref().map(|weapon| weapon.class))
        .collect();
    let looks = crate::render::hull_visuals::module_looks(&systems.modules, &classes);
    let plating = crate::render::hull_visuals::plating_tiers(hull_def, &build);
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
            length: build.length,
        },
        team,
        FireRequest::default(),
        SelectedTarget::default(),
        Transform::from_xyz(state.pos.x, state.pos.y, crate::render::style::z::SHIP)
            .with_rotation(Quat::from_rotation_z(state.heading)),
        DespawnOnExit(AppState::Combat),
    ));
    crate::render::hull_visuals::spawn_hull_visuals(
        &mut entity,
        hull_def,
        &looks,
        &plating,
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
            .extend(crate::render::style::z::SHIP);
        transform.rotation =
            Quat::from_rotation_z(lerp_angle(body.prev.heading, body.state.heading, alpha));
    }
}
