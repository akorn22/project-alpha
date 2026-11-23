//! Player input, AI input, and advancing every ship by one fixed tick.
//!
//! Input is sampled once per rendered frame in `RunFixedMainLoop`, before the
//! fixed step loop, and stored in [`PilotInput`]. The fixed systems then consume
//! it, which keeps the simulation independent of how many ticks run in a frame.
//!
//! Controls:
//!
//! | Input | Action |
//! |---|---|
//! | mouse | aim the ship |
//! | W / S (↑ / ↓) | thrust forward / reverse |
//! | A / D (← / →) | strafe left / right |
//! | Shift | boost |
//! | left mouse / Space | fire |
//! | Tab | tactical view (pauses, shows fleet orders) |
//! | Esc | pause (or close tactical view) |
//! | R | restart scenario |
//! | F5 | reload mods |
//!
//! Keyboard-only fallback: if no cursor is available, Q/E turn the ship.

use alpha_content::defs::AiOrder;
use alpha_sim::ai;
use alpha_sim::flight::{ControlInput, ShipState};
use alpha_sim::math::angle_difference;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::arena::Arena;
use crate::fleet::{FleetCommand, FleetOrder, Tactical};
use crate::ship::{
    AiAvoid, AiPilot, AiTarget, FireRequest, PlayerShip, ShipBody, ShipSystems, Team,
};
use crate::state::{AppState, Paused, playing};

pub struct FlightPlugin;

impl Plugin for FlightPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PilotInput>()
            .init_resource::<AutoStabilize>()
            .add_systems(
                RunFixedMainLoop,
                read_pilot_input.before(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                FixedUpdate,
                (
                    apply_player_input,
                    select_ai_targets,
                    apply_ai_input,
                    step_ships,
                )
                    .chain()
                    .run_if(playing),
            );
    }
}

/// How hard the ship turns towards the mouse, and how much it damps its own
/// angular velocity. Tuned against the base hulls; keep this a controller
/// constant, not hull data, so all ships feel consistent.
const AIM_TURN_GAIN: f32 = 5.0;
const AIM_TURN_DAMPING: f32 = 2.5;
/// Inside this distance the cursor is too close to define a heading.
const AIM_DEADZONE: f32 = 24.0;
/// Linear flight assist: only velocity is cancelled; angular control stays
/// fully manual.
const STABILIZE: alpha_sim::flight::StabilizeConfig = alpha_sim::flight::StabilizeConfig {
    linear_gain: 1.6,
    deadzone: 0.5,
};

/// Toggle with `Z`. Default on: releasing W/A/S/D brings the ship to rest.
#[derive(Resource, Debug, Clone, Copy)]
pub struct AutoStabilize(pub bool);

impl Default for AutoStabilize {
    fn default() -> Self {
        Self(true)
    }
}

#[derive(Resource, Default, Debug)]
pub struct PilotInput {
    pub control: ControlInput,
    pub fire: bool,
    /// Cursor in world space, for the reticle and camera look-ahead.
    pub cursor: Option<Vec2>,
}

/// Convert a window cursor position to world space through a 2D camera.
pub fn cursor_world(
    window: &Window,
    camera: &Camera,
    camera_transform: &GlobalTransform,
) -> Option<Vec2> {
    let cursor = window.cursor_position()?;
    camera.viewport_to_world_2d(camera_transform, cursor).ok()
}

#[allow(clippy::too_many_arguments)]
fn read_pilot_input(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera2d>>,
    player: Query<&ShipBody, With<PlayerShip>>,
    state: Res<State<AppState>>,
    paused: Res<Paused>,
    tactical: Res<Tactical>,
    mut pilot: ResMut<PilotInput>,
) {
    if *state.get() != AppState::Combat || paused.0 || tactical.active {
        *pilot = PilotInput::default();
        return;
    }

    let axis = |positive: KeyCode, negative: KeyCode| {
        let positive = keys.pressed(positive) as i32;
        let negative = keys.pressed(negative) as i32;
        (positive - negative) as f32
    };

    let mut control = ControlInput {
        throttle: axis(KeyCode::KeyW, KeyCode::KeyS) + axis(KeyCode::ArrowUp, KeyCode::ArrowDown),
        strafe: axis(KeyCode::KeyD, KeyCode::KeyA) + axis(KeyCode::ArrowRight, KeyCode::ArrowLeft),
        turn: 0.0,
        boost: keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight),
    };

    let cursor = match (window.single(), camera.single()) {
        (Ok(window), Ok((camera, transform))) => cursor_world(window, camera, transform),
        _ => None,
    };
    pilot.cursor = cursor;

    if let Some(cursor) = cursor {
        if let Ok(body) = player.single()
            && (cursor - body.state.pos).length() > AIM_DEADZONE
        {
            let turn =
                alpha_sim::flight::aim_turn(&body.state, cursor, AIM_TURN_GAIN, AIM_TURN_DAMPING);
            control.turn = if turn.abs() < 0.01 { 0.0 } else { turn };
        }
    } else {
        // No cursor (e.g. window lost focus): keep a keyboard turn fallback.
        control.turn = axis(KeyCode::KeyQ, KeyCode::KeyE);
    }

    // Keyboard turn is an explicit override (useful for testing/accessibility).
    let keyboard_turn = axis(KeyCode::KeyQ, KeyCode::KeyE);
    if keyboard_turn != 0.0 {
        control.turn = keyboard_turn;
    }

    pilot.control = control.clamped();
    pilot.fire = keys.pressed(KeyCode::Space) || mouse.pressed(MouseButton::Left);
}

fn apply_player_input(
    pilot: Res<PilotInput>,
    assist: Res<AutoStabilize>,
    mut player: Query<(&mut ShipBody, &mut FireRequest), With<PlayerShip>>,
) {
    let translating = pilot.control.throttle != 0.0 || pilot.control.strafe != 0.0;
    for (mut body, mut fire) in &mut player {
        body.control = pilot.control;
        if assist.0 && !translating {
            // Cancel drift, but never touch turn: mouse aiming stays manual.
            let correction =
                alpha_sim::flight::stabilize_linear(&body.state, &body.params, &STABILIZE);
            body.control.throttle = correction.throttle;
            body.control.strafe = correction.strafe;
        }
        fire.0 = pilot.fire;
    }
}

#[derive(Debug, Clone, Copy)]
struct Contact {
    entity: Entity,
    position: Vec2,
    velocity: Vec2,
    team: Team,
    radius: f32,
}

/// Pick a target for every AI ship once per fixed tick.
///
/// Hostiles pick the nearest ship on the player's team. Allies obey the fleet
/// command: an explicit attack target if valid, otherwise the nearest hostile.
/// Storing position/velocity alongside the entity keeps the control system free
/// of cross-entity queries and avoids stale references after a death.
#[allow(clippy::type_complexity)]
fn select_ai_targets(
    command: Res<FleetCommand>,
    ships: Query<(Entity, &ShipBody, &Team)>,
    mut ai: Query<
        (
            Entity,
            &ShipBody,
            &Team,
            &AiPilot,
            &mut AiTarget,
            &mut AiAvoid,
        ),
        Without<PlayerShip>,
    >,
) {
    let contacts: Vec<Contact> = ships
        .iter()
        .map(|(entity, body, team)| Contact {
            entity,
            position: body.state.pos,
            velocity: body.state.vel,
            team: *team,
            radius: body.radius,
        })
        .collect();

    for (entity, body, team, _pilot, mut target, mut avoid) in &mut ai {
        let preferred = if *team == Team::Player {
            match command.order {
                FleetOrder::Attack(target) => Some(target),
                _ => None,
            }
        } else {
            None
        };

        let chosen = preferred
            .and_then(|preferred| {
                contacts
                    .iter()
                    .find(|contact| contact.entity == preferred && contact.team != *team)
            })
            .copied()
            .or_else(|| {
                contacts
                    .iter()
                    .filter(|contact| contact.entity != entity && contact.team != *team)
                    .min_by(|a, b| {
                        let da = a.position.distance_squared(body.state.pos);
                        let db = b.position.distance_squared(body.state.pos);
                        da.total_cmp(&db)
                            .then_with(|| a.entity.to_bits().cmp(&b.entity.to_bits()))
                    })
                    .copied()
            });

        match chosen {
            Some(contact) => {
                target.entity = Some(contact.entity);
                target.position = contact.position;
                target.velocity = contact.velocity;
                target.distance = contact.position.distance(body.state.pos);
            }
            None => {
                target.entity = None;
                target.position = body.state.pos;
                target.velocity = Vec2::ZERO;
                target.distance = f32::INFINITY;
            }
        }

        let nearest = contacts
            .iter()
            .filter(|contact| contact.entity != entity)
            .min_by(|a, b| {
                let da = a.position.distance_squared(body.state.pos);
                let db = b.position.distance_squared(body.state.pos);
                da.total_cmp(&db)
                    .then_with(|| a.entity.to_bits().cmp(&b.entity.to_bits()))
            })
            .copied();
        match nearest {
            Some(contact) => {
                avoid.position = contact.position;
                avoid.velocity = contact.velocity;
                avoid.radius = contact.radius;
                avoid.distance = contact.position.distance(body.state.pos);
            }
            None => *avoid = AiAvoid::default(),
        }
    }
}

#[allow(clippy::type_complexity)]
fn apply_ai_input(
    command: Res<FleetCommand>,
    mut pilots: Query<
        (
            &mut ShipBody,
            &AiPilot,
            &AiTarget,
            &AiAvoid,
            &Team,
            &mut FireRequest,
        ),
        Without<PlayerShip>,
    >,
) {
    for (mut body, pilot, target, avoid, team, mut fire) in &mut pilots {
        let has_target = target.entity.is_some();
        let mut fire_wanted = false;

        let control = if *team == Team::Player {
            // Allies follow the player's fleet order.
            match command.order {
                FleetOrder::EngageNearest | FleetOrder::Attack(_) => {
                    if has_target {
                        let decision = ai::pursue(
                            &body.state,
                            target.position,
                            target.velocity,
                            &pilot.params,
                        );
                        fire_wanted = decision.fire;
                        decision.input
                    } else {
                        ControlInput::default()
                    }
                }
                FleetOrder::Rally(point) => {
                    fire_wanted = can_fire(&body.state, target, &pilot.params);
                    ai::goto(&body.state, point, &pilot.params)
                }
                FleetOrder::Retreat => {
                    if has_target {
                        ai::retreat(&body.state, target.position, &pilot.params)
                    } else {
                        ControlInput::default()
                    }
                }
                FleetOrder::Hold => {
                    if has_target {
                        let decision = ai::hold(&body.state, target.position, &pilot.params);
                        fire_wanted = decision.fire;
                        decision.input
                    } else {
                        ControlInput::default()
                    }
                }
            }
        } else {
            // Hostiles ignore the player's command and use their scenario order.
            match pilot.order {
                AiOrder::Chase if has_target => {
                    let decision =
                        ai::pursue(&body.state, target.position, target.velocity, &pilot.params);
                    fire_wanted = decision.fire;
                    decision.input
                }
                AiOrder::Hold if has_target => {
                    let decision = ai::hold(&body.state, target.position, &pilot.params);
                    fire_wanted = decision.fire;
                    decision.input
                }
                AiOrder::Chase | AiOrder::Hold | AiOrder::Drift => ControlInput::default(),
            }
        };

        // Collision avoidance is additive on strafe and can brake, but never
        // overrides the turn/aim channel.
        let mut control = control;
        let avoidance = ai::avoid(&body.state, avoid.position, avoid.velocity, avoid.radius);
        if avoidance.strafe != 0.0 {
            control.strafe = (control.strafe + avoidance.strafe).clamp(-1.0, 1.0);
        }
        if avoidance.throttle < 0.0 {
            control.throttle = avoidance.throttle;
        }

        body.control = control;
        fire.0 = fire_wanted;
    }
}

fn can_fire(state: &ShipState, target: &AiTarget, params: &ai::AiParams) -> bool {
    target.entity.is_some()
        && target.distance < params.engage_range
        && angle_difference(state.heading, (target.position - state.pos).to_angle()).abs()
            < params.fire_cone
}

pub(crate) fn step_ships(
    arena: Option<Res<Arena>>,
    mut ships: Query<(&mut ShipBody, &mut ShipSystems)>,
) {
    let bounds = arena.as_ref().map(|arena| arena.0);
    for (mut body, mut systems) in &mut ships {
        let control = body.control;

        // Sync thruster enable flags and weapon cooldowns from module state.
        for module in &mut systems.modules {
            if let Some(index) = module.thruster
                && let Some(thruster) = body.params.thrusters.get_mut(index)
            {
                thruster.enabled = module.operational;
            }
            if let Some(weapon) = &mut module.weapon {
                weapon.state.update(alpha_sim::FIXED_DT);
            }
        }

        let ShipBody {
            state,
            prev,
            params,
            ..
        } = &mut *body;
        *prev = *state;
        alpha_sim::flight::step(state, control, params, alpha_sim::FIXED_DT);

        if let Some(bounds) = &bounds {
            alpha_sim::arena::apply_border(state, bounds, alpha_sim::FIXED_DT);
        }
    }
}
