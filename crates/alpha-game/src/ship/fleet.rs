//! Fleet command and the tactical overview.
//!
//! The player flies one ship directly and commands friendly AI ships. `Tab`
//! opens a paused, zoomed-out view of the whole arena: click a hostile to order
//! an attack, right-click to set a rally point, or use the hotkeys.
//!
//! This is the single-player foundation for fleet combat. Selection of
//! individual ships, formations and richer orders come next; the order model is
//! deliberately one global command today so it is easy to extend into
//! per-ship/per-flight orders.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::ship::flight::cursor_world;
use crate::ship::{PlayerShip, ShipBody, Team};
use crate::state::{AppState, Paused};

pub struct FleetPlugin;

impl Plugin for FleetPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FleetCommand>()
            .init_resource::<Tactical>()
            .add_systems(OnEnter(AppState::Combat), reset_orders)
            .add_systems(OnExit(AppState::Combat), close_tactical)
            .add_systems(
                Update,
                (
                    issue_orders.run_if(tactical_active),
                    draw_orders.run_if(in_state(AppState::Combat)),
                )
                    .chain(),
            );
    }
}

/// The whole fleet obeys one order for now.
#[derive(Resource, Debug)]
pub struct FleetCommand {
    pub order: FleetOrder,
}

impl Default for FleetCommand {
    fn default() -> Self {
        Self {
            order: FleetOrder::EngageNearest,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FleetOrder {
    /// Allies pick the nearest hostile themselves.
    EngageNearest,
    /// Focus a specific hostile.
    Attack(Entity),
    /// Fly to a point and hold there.
    Rally(Vec2),
    /// Fall back to our own edge of the arena (and leave a campaign fight there).
    Retreat,
    /// Hold position and fire at whatever is in range.
    Hold,
}

impl FleetOrder {
    pub fn label(self) -> &'static str {
        match self {
            FleetOrder::EngageNearest => "engage nearest",
            FleetOrder::Attack(_) => "attack target",
            FleetOrder::Rally(_) => "rally point",
            FleetOrder::Retreat => "retreat to our edge",
            FleetOrder::Hold => "hold position",
        }
    }
}

/// `Tab` overview: paused and zoomed out to the whole arena.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct Tactical {
    pub active: bool,
}

fn tactical_active(tactical: Res<Tactical>) -> bool {
    tactical.active
}

pub(crate) fn reset_orders(mut command: ResMut<FleetCommand>) {
    command.order = FleetOrder::EngageNearest;
}

fn close_tactical(
    mut tactical: ResMut<Tactical>,
    paused: Res<Paused>,
    mut virtual_time: ResMut<Time<Virtual>>,
) {
    tactical.active = false;
    if !paused.0 {
        virtual_time.unpause();
    }
}

/// Click enemies, click ground, press hotkeys. Runs only while the overview is
/// open (and therefore paused).
fn issue_orders(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform, &Projection), With<Camera2d>>,
    ships: Query<(Entity, &ShipBody, &Team)>,
    mut command: ResMut<FleetCommand>,
) {
    let (Ok(window), Ok((camera, camera_transform, projection))) =
        (window.single(), camera.single())
    else {
        return;
    };
    let Some(cursor) = cursor_world(window, camera, camera_transform) else {
        return;
    };
    let pick_radius = match projection {
        Projection::Orthographic(ortho) => 26.0 * ortho.scale.max(1.0),
        _ => 80.0,
    };

    if mouse.just_pressed(MouseButton::Left) {
        let picked = ships
            .iter()
            .filter(|(_, _, team)| **team == Team::Hostile)
            .map(|(entity, body, _)| (entity, body.state.pos.distance(cursor)))
            .filter(|(_, distance)| *distance <= pick_radius)
            .min_by(|(entity_a, distance_a), (entity_b, distance_b)| {
                distance_a
                    .total_cmp(distance_b)
                    .then_with(|| entity_a.to_bits().cmp(&entity_b.to_bits()))
            });
        if let Some((target, _)) = picked {
            command.order = FleetOrder::Attack(target);
            info!(?target, "fleet order: attack");
        }
    }

    if mouse.just_pressed(MouseButton::Right) {
        command.order = FleetOrder::Rally(cursor);
        info!(?cursor, "fleet order: rally");
    }

    if keys.just_pressed(KeyCode::KeyH) {
        command.order = FleetOrder::Hold;
        info!("fleet order: hold");
    }
    if keys.just_pressed(KeyCode::KeyG) {
        command.order = FleetOrder::EngageNearest;
        info!("fleet order: engage nearest");
    }
    if keys.just_pressed(KeyCode::KeyY) {
        command.order = FleetOrder::Retreat;
        info!("fleet order: retreat");
    }
}

/// Draw the current order in the world: target ring, rally marker and lines
/// from every allied ship. Uses gizmos, so it works while paused.
fn draw_orders(
    command: Res<FleetCommand>,
    tactical: Res<Tactical>,
    ships: Query<(Entity, &ShipBody, &Team, Option<&PlayerShip>)>,
    mut gizmos: Gizmos,
) {
    // Markers must stay readable when the camera is zoomed out to the arena.
    let marker = if tactical.active { 3.0 } else { 1.0 };
    let allies: Vec<&ShipBody> = ships
        .iter()
        .filter(|(_, _, team, player)| **team == Team::Player && player.is_none())
        .map(|(_, body, _, _)| body)
        .collect();

    match command.order {
        FleetOrder::Attack(target) => {
            let target = ships
                .iter()
                .find(|(entity, _, _, _)| *entity == target)
                .map(|(_, body, _, _)| body.state.pos);
            if let Some(target) = target {
                gizmos.circle_2d(target, 26.0 * marker, Color::srgba(1.0, 0.35, 0.25, 0.8));
                gizmos.cross_2d(target, 10.0 * marker, Color::srgba(1.0, 0.55, 0.35, 0.8));
                for ally in &allies {
                    gizmos.line_2d(ally.state.pos, target, Color::srgba(1.0, 0.35, 0.25, 0.12));
                }
            }
        }
        FleetOrder::Rally(point) => {
            gizmos.circle_2d(point, 20.0 * marker, Color::srgba(0.35, 0.85, 1.0, 0.85));
            gizmos.cross_2d(point, 12.0 * marker, Color::srgba(0.35, 0.85, 1.0, 0.85));
            for ally in &allies {
                gizmos.line_2d(ally.state.pos, point, Color::srgba(0.35, 0.85, 1.0, 0.12));
            }
        }
        FleetOrder::Retreat => {
            for ally in &allies {
                gizmos.circle_2d(ally.state.pos, 16.0, Color::srgba(1.0, 0.65, 0.2, 0.5));
            }
        }
        FleetOrder::Hold => {
            for ally in &allies {
                gizmos.circle_2d(ally.state.pos, 14.0, Color::srgba(0.5, 1.0, 0.6, 0.4));
            }
        }
        FleetOrder::EngageNearest => {}
    }
}
