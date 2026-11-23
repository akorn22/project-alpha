//! Player input, AI input, and advancing every ship by one fixed tick.
//!
//! Input is sampled once per rendered frame in `RunFixedMainLoop`, before the
//! fixed step loop, and stored in [`PilotInput`]. The fixed systems then consume
//! it, which keeps the simulation independent of how many ticks run in a frame.
//!
//! Controls:
//!
//! | Key | Action |
//! |---|---|
//! | W / S (↑ / ↓) | throttle forward / reverse |
//! | A / D (← / →) | turn left / right |
//! | Q / E | strafe left / right |
//! | Shift | boost |
//! | Space | fire all ready weapons |
//! | Esc | pause |
//! | R | restart scenario |
//! | F5 | reload mods |

use alpha_content::defs::AiOrder;
use alpha_sim::ai;
use alpha_sim::collision::keep_inside_circle;
use alpha_sim::flight::ControlInput;
use bevy::prelude::*;

use crate::arena::Arena;
use crate::ship::{AiPilot, FireRequest, PlayerShip, ShipBody, Weapons};
use crate::state::{AppState, playing};

pub struct FlightPlugin;

impl Plugin for FlightPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PilotInput>()
            .add_systems(
                RunFixedMainLoop,
                read_pilot_input.before(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                FixedUpdate,
                (apply_player_input, apply_ai_input, step_ships)
                    .chain()
                    .run_if(playing),
            );
    }
}

#[derive(Resource, Default, Debug)]
pub struct PilotInput {
    pub control: ControlInput,
    pub fire: bool,
}

fn read_pilot_input(
    keys: Res<ButtonInput<KeyCode>>,
    state: Res<State<AppState>>,
    paused: Res<crate::state::Paused>,
    mut pilot: ResMut<PilotInput>,
) {
    if *state.get() != AppState::Combat || paused.0 {
        *pilot = PilotInput::default();
        return;
    }

    let axis = |positive: KeyCode, negative: KeyCode| {
        let positive = keys.pressed(positive) as i32;
        let negative = keys.pressed(negative) as i32;
        (positive - negative) as f32
    };

    pilot.control = ControlInput {
        throttle: axis(KeyCode::KeyW, KeyCode::KeyS) + axis(KeyCode::ArrowUp, KeyCode::ArrowDown),
        strafe: axis(KeyCode::KeyE, KeyCode::KeyQ),
        turn: axis(KeyCode::KeyA, KeyCode::KeyD) + axis(KeyCode::ArrowLeft, KeyCode::ArrowRight),
        boost: keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight),
    };
    pilot.control = pilot.control.clamped();
    pilot.fire = keys.pressed(KeyCode::Space);
}

fn apply_player_input(
    pilot: Res<PilotInput>,
    mut player: Query<(&mut ShipBody, &mut FireRequest), With<PlayerShip>>,
) {
    for (mut body, mut fire) in &mut player {
        body.control = pilot.control;
        fire.0 = pilot.fire;
    }
}

fn apply_ai_input(
    player: Query<&ShipBody, (With<PlayerShip>, Without<AiPilot>)>,
    mut pilots: Query<(&mut ShipBody, &AiPilot, &mut FireRequest), Without<PlayerShip>>,
) {
    let Ok(target) = player.single() else {
        for (mut body, _, mut fire) in &mut pilots {
            body.control = ControlInput::default();
            fire.0 = false;
        }
        return;
    };

    for (mut body, pilot, mut fire) in &mut pilots {
        let decision = match pilot.order {
            AiOrder::Chase => ai::pursue(
                &body.state,
                target.state.pos,
                target.state.vel,
                &pilot.params,
            ),
            AiOrder::Hold => ai::hold(&body.state, target.state.pos, &pilot.params),
            AiOrder::Drift => ai::AiControl::default(),
        };
        body.control = decision.input;
        fire.0 = decision.fire;
    }
}

fn step_ships(arena: Option<Res<Arena>>, mut ships: Query<(&mut ShipBody, &mut Weapons)>) {
    for (mut body, mut weapons) in &mut ships {
        body.prev = body.state;
        let control = body.control;
        let params = body.params;
        alpha_sim::flight::step(&mut body.state, control, &params, alpha_sim::FIXED_DT);

        if let Some(arena) = &arena {
            let mut pos = body.state.pos;
            let mut vel = body.state.vel;
            keep_inside_circle(&mut pos, &mut vel, arena.radius, 0.35);
            body.state.pos = pos;
            body.state.vel = vel;
        }
        for mount in &mut weapons.0 {
            mount.state.update(alpha_sim::FIXED_DT);
        }
    }
}
