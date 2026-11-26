//! 2D flight from actual thrust sources.
//!
//! A ship owns a list of [`Thruster`]s. Each one sits at an offset from the
//! centre of mass, points in a local direction, has a maximum force and is
//! fired by the pilot channels that suit its position and direction (see
//! [`crate::thrust`]). Every tick:
//!
//! * each active thruster adds a force at its position,
//! * the sum of forces accelerates the ship (`F = m·a`),
//! * the sum of their moments spins it (`τ = r × F`, `α = τ / I`).
//!
//! Turning is therefore physical: a ship with thrusters far from its centre of
//! mass turns faster, and losing one of two main engines produces yaw. Different
//! engine layouts produce genuinely different handling without special-case
//! code. Moments of inertia are computed from the hull and module masses in
//! `alpha-content`.
//!
//! Drag is a small arcade concession (space has none) that gives ships a
//! terminal speed and makes braking possible; hulls tune it in `handling`.
//! There is no hard speed cap.

use crate::math::wrap_angle;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// What the pilot (or AI) wants this tick. Components are in `[-1, 1]`;
/// keyboard and gamepad input are mapped into this before the fixed step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ControlInput {
    /// Forward (+) / reverse (−) thrust.
    pub throttle: f32,
    /// Strafe right (+) / left (−).
    pub strafe: f32,
    /// Turn counter-clockwise (+) / clockwise (−).
    pub turn: f32,
    /// Boost, multiplies main-engine thrust. Costs nothing yet.
    pub boost: bool,
}

impl ControlInput {
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            throttle: self.throttle.clamp(-1.0, 1.0),
            strafe: self.strafe.clamp(-1.0, 1.0),
            turn: self.turn.clamp(-1.0, 1.0),
            boost: self.boost,
        }
    }

    #[must_use]
    pub fn is_idle(self) -> bool {
        self.throttle == 0.0 && self.strafe == 0.0 && self.turn == 0.0 && !self.boost
    }
}

/// One of the six pilot channels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThrusterControl {
    /// Forward throttle, multiplied by boost.
    #[default]
    Main,
    /// Reverse throttle (braking).
    Retro,
    StrafeLeft,
    StrafeRight,
    TurnLeft,
    TurnRight,
}

impl ThrusterControl {
    pub const ALL: [ThrusterControl; 6] = [
        ThrusterControl::Main,
        ThrusterControl::Retro,
        ThrusterControl::StrafeLeft,
        ThrusterControl::StrafeRight,
        ThrusterControl::TurnLeft,
        ThrusterControl::TurnRight,
    ];

    /// Position in [`Self::ALL`] and in [`Thruster::weights`].
    #[must_use]
    pub fn index(self) -> usize {
        self as usize
    }

    /// The motion this channel asks for, as `(x, y, torque)` axes: +X forward,
    /// +Y to the left, counter-clockwise torque positive.
    #[must_use]
    pub fn axis(self) -> Vec3 {
        match self {
            ThrusterControl::Main => Vec3::X,
            ThrusterControl::Retro => Vec3::NEG_X,
            ThrusterControl::StrafeLeft => Vec3::Y,
            ThrusterControl::StrafeRight => Vec3::NEG_Y,
            ThrusterControl::TurnLeft => Vec3::Z,
            ThrusterControl::TurnRight => Vec3::NEG_Z,
        }
    }

    /// How hard this channel is firing for the given input, in `[0, 1]`.
    #[must_use]
    pub fn amount(self, input: ControlInput) -> f32 {
        match self {
            ThrusterControl::Main => input.throttle.max(0.0),
            ThrusterControl::Retro => (-input.throttle).max(0.0),
            ThrusterControl::StrafeLeft => (-input.strafe).max(0.0),
            ThrusterControl::StrafeRight => input.strafe.max(0.0),
            ThrusterControl::TurnLeft => input.turn.max(0.0),
            ThrusterControl::TurnRight => (-input.turn).max(0.0),
        }
    }

    #[must_use]
    pub fn is_turn(self) -> bool {
        matches!(self, ThrusterControl::TurnLeft | ThrusterControl::TurnRight)
    }
}

/// One engine/thruster instance. The game owns the enabled flag and turns it
/// off when the fitted module is destroyed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Thruster {
    /// Position relative to the hull centre, in hull-local coordinates (+X
    /// forward).
    pub offset: Vec2,
    /// Unit direction of the force in hull-local coordinates.
    pub direction: Vec2,
    /// Maximum force at full input.
    pub thrust: f32,
    /// Energy drawn per unit of actual thrust, per second. Default 0 keeps
    /// legacy engines free.
    pub energy_per_thrust: f32,
    /// Firing level per pilot channel, indexed by [`ThrusterControl::index`].
    /// Set by [`FlightParams::allocate`] from the enabled thrusters.
    pub weights: [f32; 6],
    pub enabled: bool,
}

impl Thruster {
    #[must_use]
    pub fn new(offset: Vec2, direction: Vec2, thrust: f32) -> Self {
        Self {
            offset,
            direction: direction.normalize_or_zero(),
            thrust,
            energy_per_thrust: 0.0,
            weights: [0.0; 6],
            enabled: true,
        }
    }

    /// Firing level for this input, before boost: the weighted channels,
    /// capped at 1, plus the turn bonus (`turn_thrust` above 1) on the turn
    /// share.
    #[must_use]
    pub fn level(&self, input: ControlInput, turn_thrust: f32) -> f32 {
        let (mut turn, mut other) = (0.0, 0.0);
        for channel in ThrusterControl::ALL {
            let share = channel.amount(input) * self.weights[channel.index()];
            if channel.is_turn() {
                turn += share;
            } else {
                other += share;
            }
        }
        let base = (turn + other).min(1.0);
        base + (turn_thrust - 1.0) * turn.min(base)
    }

    /// Whether boost multiplies this thruster: it pushes mostly forward.
    #[must_use]
    pub fn boosts(&self) -> bool {
        self.direction.x > 0.5
    }
}

/// Continuous energy demand for one tick's thrust, in energy units.
///
/// Uses the same input scaling as [`step_with_power`] so the demand matches the
/// force the thrusters are about to produce.
#[must_use]
pub fn thruster_energy_demand(params: &FlightParams, input: ControlInput, dt: f32) -> f32 {
    let input = input.clamped();
    let boost = if input.boost {
        params.boost_factor()
    } else {
        1.0
    };
    let mut demand = 0.0;
    for thruster in &params.thrusters {
        if !thruster.enabled || thruster.energy_per_thrust <= 0.0 {
            continue;
        }
        let mut amount = thruster.level(input, params.bonus.turn_thrust);
        if amount <= 0.0 {
            continue;
        }
        if input.boost && thruster.boosts() {
            amount *= boost;
        }
        demand += thruster.thrust * amount * thruster.energy_per_thrust;
    }
    demand * dt.max(0.0)
}

/// Everything the flight step needs, resolved from content at spawn time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlightParams {
    /// Total mass: hull plus fitted modules.
    pub mass: f32,
    /// Moment of inertia from hull size/mass and module placement.
    pub inertia: f32,
    pub linear_drag: f32,
    pub angular_drag: f32,
    pub boost_multiplier: f32,
    /// Live additions from support modules, set by the game each tick.
    pub bonus: FlightBonus,
    pub thrusters: Vec<Thruster>,
}

/// Flight changes from working support modules.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlightBonus {
    /// Added to the boost multiplier.
    pub boost: f32,
    /// Added to the angular drag.
    pub angular_drag: f32,
    /// Multiplies the thrust of turn thrusters.
    pub turn_thrust: f32,
}

impl Default for FlightBonus {
    fn default() -> Self {
        Self {
            boost: 0.0,
            angular_drag: 0.0,
            turn_thrust: 1.0,
        }
    }
}

impl FlightParams {
    fn boost_factor(&self) -> f32 {
        (self.boost_multiplier + self.bonus.boost).max(1.0)
    }

    fn angular_drag_total(&self) -> f32 {
        (self.angular_drag + self.bonus.angular_drag).max(0.0)
    }
}

impl Default for FlightParams {
    fn default() -> Self {
        Self {
            mass: 10.0,
            inertia: 100.0,
            linear_drag: 0.3,
            angular_drag: 0.5,
            boost_multiplier: 1.5,
            bonus: FlightBonus::default(),
            thrusters: Vec::new(),
        }
    }
}

impl FlightParams {
    /// Work out which thrusters fire for which channel. Call after building
    /// the thruster list and whenever a thruster is enabled or disabled.
    pub fn allocate(&mut self) {
        crate::thrust::allocate(&mut self.thrusters);
    }

    /// Net force (hull-local) and torque of one channel at full input.
    #[must_use]
    pub fn channel_effect(&self, channel: ThrusterControl) -> (Vec2, f32) {
        let (mut force, mut torque) = (Vec2::ZERO, 0.0);
        for thruster in self.thrusters.iter().filter(|thruster| thruster.enabled) {
            let pushed = thruster.direction
                * thruster.thrust
                * thruster.weights[channel.index()].clamp(0.0, 1.0);
            force += pushed;
            torque += thruster.offset.perp_dot(pushed);
        }
        (force, torque)
    }

    /// Turn rate in rad/s the enabled thrusters hold against angular drag.
    #[must_use]
    pub fn turn_rate(&self) -> f32 {
        let left = self.channel_effect(ThrusterControl::TurnLeft).1;
        let right = -self.channel_effect(ThrusterControl::TurnRight).1;
        let resistance = self.inertia * self.angular_drag_total();
        if resistance > f32::EPSILON {
            left.max(right).max(0.0) / resistance
        } else {
            0.0
        }
    }
}

/// The part of a ship the flight model owns. Rendering interpolates between
/// the previous and current value, so keep both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ShipState {
    pub pos: Vec2,
    pub vel: Vec2,
    /// Radians, counter-clockwise from +X.
    pub heading: f32,
    /// Radians per second.
    pub angular_vel: f32,
}

impl ShipState {
    #[must_use]
    pub fn forward(&self) -> Vec2 {
        Vec2::from_angle(self.heading)
    }

    /// Unit vector to the ship's right (looking along `forward`).
    #[must_use]
    pub fn right(&self) -> Vec2 {
        -self.forward().perp()
    }

    #[must_use]
    pub fn speed(&self) -> f32 {
        self.vel.length()
    }
}

/// Share of the available counter-torque the linear assist may use up with
/// lopsided thrust, leaving the rest for aiming.
pub const STABILIZE_TORQUE_SHARE: f32 = 0.5;
/// Spin in rad/s below which the angular assist leaves the ship alone.
const ANGULAR_DEADZONE: f32 = 0.02;

/// Settings for the optional linear flight assist.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StabilizeConfig {
    /// How aggressively to cancel velocity, in 1/s.
    pub linear_gain: f32,
    /// Speeds below this are considered stopped.
    pub deadzone: f32,
}

impl Default for StabilizeConfig {
    fn default() -> Self {
        Self {
            linear_gain: 1.6,
            deadzone: 0.5,
        }
    }
}

/// Thrust inputs that cancel the ship's current velocity, for use when the
/// pilot is not pressing a translation control.
///
/// This deliberately ignores angular motion: the mouse/turn channel stays
/// fully manual. It only fires main/retro/strafe channels; the turn channels
/// are not used, so aiming does not get overridden.
///
/// With thrusters knocked out, the surviving ones of a channel may no longer
/// balance each other. The braking is then scaled down so the torque it adds
/// stays within [`STABILIZE_TORQUE_SHARE`] of what the turn thrusters can
/// counter; otherwise the assist would spin the ship faster than it can turn
/// back.
#[must_use]
pub fn stabilize_linear(
    state: &ShipState,
    params: &FlightParams,
    config: &StabilizeConfig,
) -> ControlInput {
    let mut input = ControlInput::default();
    if state.speed() <= config.deadzone {
        return input;
    }

    let desired_world = -state.vel * params.mass * config.linear_gain;
    let desired_local = desired_world.rotate(Vec2::from_angle(-state.heading));

    // Total available force per translation channel, in hull-local space,
    // the torque each adds at full input, and the torque the turn channels
    // can add counter-clockwise and clockwise.
    let (main, main_torque) = params.channel_effect(ThrusterControl::Main);
    let (retro, retro_torque) = params.channel_effect(ThrusterControl::Retro);
    let (strafe_left, strafe_left_torque) = params.channel_effect(ThrusterControl::StrafeLeft);
    let (strafe_right, strafe_right_torque) = params.channel_effect(ThrusterControl::StrafeRight);
    let authority_left = params.channel_effect(ThrusterControl::TurnLeft).1.max(0.0);
    let authority_right = (-params.channel_effect(ThrusterControl::TurnRight).1).max(0.0);

    let project = |force: Vec2| {
        if force.length_squared() > 1e-6 {
            (desired_local.dot(force) / force.length_squared()).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };

    let main_amount = project(main);
    let retro_amount = project(retro);
    if main_amount >= retro_amount {
        input.throttle = main_amount;
    } else {
        input.throttle = -retro_amount;
    }

    let left_amount = project(strafe_left);
    let right_amount = project(strafe_right);
    if left_amount >= right_amount {
        // Strafe is positive to the right, so a left-channel correction is
        // negative input.
        input.strafe = -left_amount;
    } else {
        input.strafe = right_amount;
    }

    let drive_torque = if input.throttle >= 0.0 {
        input.throttle * main_torque
    } else {
        -input.throttle * retro_torque
    } + if input.strafe <= 0.0 {
        -input.strafe * strafe_left_torque
    } else {
        input.strafe * strafe_right_torque
    };
    // A counter-clockwise disturbance is cancelled by clockwise turn thrust.
    let counter = if drive_torque > 0.0 {
        authority_right
    } else {
        authority_left
    };
    let allowed = counter * STABILIZE_TORQUE_SHARE;
    if drive_torque.abs() > allowed {
        let scale = allowed / drive_torque.abs();
        input.throttle *= scale;
        input.strafe *= scale;
    }

    input
}

/// Turn input that cancels the ship's rotation, for use when the pilot is not
/// steering. Proportional to the spin with the given `damping`, like the
/// damping term of [`aim_turn`].
#[must_use]
pub fn stabilize_angular(state: &ShipState, damping: f32) -> f32 {
    if state.angular_vel.abs() < ANGULAR_DEADZONE {
        0.0
    } else {
        (-state.angular_vel * damping).clamp(-1.0, 1.0)
    }
}

/// Turn input that aims a ship at a world point.
///
/// A PD controller: proportional to the heading error, damped by the current
/// angular velocity. This is how mouse aiming works, and putting it here keeps
/// the feel deterministic and unit-testable. `gain` and `damping` are input
/// feel; the ship's thrusters and inertia decide how quickly it responds.
#[must_use]
pub fn aim_turn(state: &ShipState, point: Vec2, gain: f32, damping: f32) -> f32 {
    let delta = point - state.pos;
    if delta.length_squared() < 1.0 {
        return 0.0;
    }
    let error = crate::math::angle_difference(state.heading, delta.to_angle());
    (error * gain - state.angular_vel * damping).clamp(-1.0, 1.0)
}

/// Advance a ship by one fixed tick.
///
/// Semi-implicit Euler. Drag is applied as `1 / (1 + drag·dt)` instead of
/// `vel -= vel·drag·dt`, so a long frame cannot make a ship reverse.
pub fn step(state: &mut ShipState, input: ControlInput, params: &FlightParams, dt: f32) {
    step_with_power(state, input, params, dt, 1.0);
}

/// Advance a ship, scaling thruster force by the energy grant for the thruster
/// class (`0.0` = no power, `1.0` = full thrust).
pub fn step_with_power(
    state: &mut ShipState,
    input: ControlInput,
    params: &FlightParams,
    dt: f32,
    power_factor: f32,
) {
    let input = input.clamped();
    let rotation = Vec2::from_angle(state.heading);
    let power = power_factor.clamp(0.0, 1.0);
    let boost = if input.boost {
        params.boost_factor()
    } else {
        1.0
    };

    let mut force = Vec2::ZERO;
    let mut torque = 0.0;
    for thruster in &params.thrusters {
        if !thruster.enabled {
            continue;
        }
        let mut amount = thruster.level(input, params.bonus.turn_thrust);
        if amount <= 0.0 {
            continue;
        }
        if input.boost && thruster.boosts() {
            amount *= boost;
        }

        let direction = thruster.direction.rotate(rotation);
        let force_at_thruster = direction * thruster.thrust * amount * power;
        force += force_at_thruster;

        let offset = thruster.offset.rotate(rotation);
        torque += offset.perp_dot(force_at_thruster);
    }

    let inverse_mass = 1.0 / params.mass.max(f32::EPSILON);
    state.vel += force * inverse_mass * dt;
    state.vel /= 1.0 + params.linear_drag.max(0.0) * dt;

    let inverse_inertia = 1.0 / params.inertia.max(f32::EPSILON);
    state.angular_vel += torque * inverse_inertia * dt;
    state.angular_vel /= 1.0 + params.angular_drag_total() * dt;

    state.heading = wrap_angle(state.heading + state.angular_vel * dt);
    state.pos += state.vel * dt;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::angle_difference;
    use std::f32::consts::{FRAC_PI_2, PI};

    const DT: f32 = 1.0 / 60.0;

    fn ship(heading: f32) -> ShipState {
        ShipState {
            heading,
            ..Default::default()
        }
    }

    /// A Kestrel-like heavy hull with symmetric main drives and turn thrusters.
    fn heavy_params() -> FlightParams {
        let mut params = FlightParams {
            mass: 45.0,
            inertia: 990.0,
            linear_drag: 0.3,
            angular_drag: 0.5,
            bonus: FlightBonus::default(),
            boost_multiplier: 1.55,
            thrusters: vec![
                Thruster::new(Vec2::new(-24.0, 7.0), Vec2::X, 1250.0),
                Thruster::new(Vec2::new(-24.0, -7.0), Vec2::X, 1250.0),
                Thruster::new(Vec2::new(22.0, 15.0), Vec2::Y, 28.0),
                Thruster::new(Vec2::new(22.0, -15.0), -Vec2::Y, 28.0),
                Thruster::new(Vec2::new(0.0, 19.0), Vec2::Y, 450.0),
                Thruster::new(Vec2::new(0.0, -19.0), -Vec2::Y, 450.0),
                Thruster::new(Vec2::new(26.0, 6.0), -Vec2::X, 550.0),
                Thruster::new(Vec2::new(26.0, -6.0), -Vec2::X, 550.0),
            ],
        };
        params.allocate();
        params
    }

    #[test]
    fn symmetric_main_thrust_moves_along_the_heading_without_turning() {
        let params = heavy_params();
        let mut state = ship(FRAC_PI_2);
        for _ in 0..120 {
            step(
                &mut state,
                ControlInput {
                    throttle: 1.0,
                    ..Default::default()
                },
                &params,
                DT,
            );
        }
        assert!(state.vel.y > 1.0, "expected +Y motion, got {:?}", state.vel);
        assert!(
            state.vel.x.abs() < 0.5,
            "unexpected X drift: {:?}",
            state.vel
        );
        assert!(
            (state.heading - FRAC_PI_2).abs() < 1e-3,
            "ship should not rotate: heading {}",
            state.heading
        );
    }

    #[test]
    fn a_side_engine_produces_yaw() {
        let mut params = heavy_params();
        // Disable the right main drive: the left one now yaws the ship.
        params.thrusters[1].enabled = false;
        let mut state = ship(0.0);
        for _ in 0..60 {
            step(
                &mut state,
                ControlInput {
                    throttle: 1.0,
                    ..Default::default()
                },
                &params,
                DT,
            );
        }
        assert!(state.vel.x > 1.0, "still accelerates forward");
        assert!(state.angular_vel < 0.0, "one rear drive should yaw");
        assert!(
            state.heading.abs() > 0.1,
            "heading should have changed: {}",
            state.heading
        );
    }

    #[test]
    fn disabled_thrusters_do_nothing() {
        let mut params = heavy_params();
        for thruster in &mut params.thrusters {
            thruster.enabled = false;
        }
        let mut state = ship(0.0);
        for _ in 0..60 {
            step(
                &mut state,
                ControlInput {
                    throttle: 1.0,
                    turn: 1.0,
                    strafe: 1.0,
                    ..Default::default()
                },
                &params,
                DT,
            );
        }
        assert_eq!(state.vel, Vec2::ZERO);
        assert_eq!(state.angular_vel, 0.0);
    }

    #[test]
    fn idle_ship_coasts_and_slows_down() {
        let params = heavy_params();
        let mut state = ship(0.0);
        state.vel = Vec2::new(200.0, -50.0);
        let start = state.speed();
        for _ in 0..60 * 20 {
            step(&mut state, ControlInput::default(), &params, DT);
        }
        assert!(state.speed() < start * 0.05, "speed {}", state.speed());
        assert!(state.vel.length() < 20.0, "velocity {:?}", state.vel);
    }

    #[test]
    fn terminal_speed_balances_thrust_and_drag() {
        let mut params = heavy_params();
        params.linear_drag = 0.2;
        let mut state = ship(0.0);
        for _ in 0..60 * 30 {
            step(
                &mut state,
                ControlInput {
                    throttle: 1.0,
                    ..Default::default()
                },
                &params,
                DT,
            );
        }
        let expected = 2500.0 / (45.0 * 0.2); // total thrust / (mass * drag)
        assert!(
            (state.speed() - expected).abs() < expected * 0.05,
            "speed {} vs terminal {expected}",
            state.speed()
        );
    }

    #[test]
    fn turn_thrusters_rotate_the_ship() {
        let params = heavy_params();
        let mut state = ship(0.0);
        for _ in 0..120 {
            step(
                &mut state,
                ControlInput {
                    turn: 1.0,
                    ..Default::default()
                },
                &params,
                DT,
            );
        }
        assert!(state.heading > 0.3, "heading {}", state.heading);
        assert!(state.angular_vel > 0.0);
        assert!((-PI..PI).contains(&state.heading));
    }

    #[test]
    fn strafing_moves_perpendicular_to_the_heading() {
        let params = heavy_params();
        let mut state = ship(0.0);
        for _ in 0..120 {
            step(
                &mut state,
                ControlInput {
                    strafe: 1.0,
                    ..Default::default()
                },
                &params,
                DT,
            );
        }
        // Heading 0 is +X, so right is -Y and the side thrusters are placed so
        // that strafing produces no yaw.
        assert!(state.vel.y < -1.0, "expected -Y, got {:?}", state.vel);
        assert!(
            state.heading.abs() < 1e-3,
            "strafe should not turn: {}",
            state.heading
        );
    }

    #[test]
    fn boost_increases_main_thrust_but_not_turn_thrust() {
        let params = heavy_params();
        let mut boosted = ship(0.0);
        let mut normal = ship(0.0);
        for _ in 0..60 {
            step(
                &mut boosted,
                ControlInput {
                    throttle: 1.0,
                    boost: true,
                    ..Default::default()
                },
                &params,
                DT,
            );
            step(
                &mut normal,
                ControlInput {
                    throttle: 1.0,
                    ..Default::default()
                },
                &params,
                DT,
            );
        }
        assert!(boosted.speed() > normal.speed());
    }

    #[test]
    fn mouse_aiming_converges_with_heavy_hulls() {
        let params = heavy_params();
        let mut state = ship(0.0);
        let target = Vec2::from_angle(1.0) * 250.0;
        let mut max_error_after_settle: f32 = 0.0;
        for tick in 0..60 * 8 {
            let turn = aim_turn(&state, target, 5.0, 2.5);
            step(
                &mut state,
                ControlInput {
                    turn,
                    ..Default::default()
                },
                &params,
                DT,
            );
            if tick > 60 * 6 {
                max_error_after_settle =
                    max_error_after_settle.max(angle_difference(state.heading, 1.0).abs());
            }
        }
        assert!(
            max_error_after_settle < 0.08,
            "aim did not settle, error {max_error_after_settle}"
        );
    }

    #[test]
    fn stabilizer_cancels_velocity_but_leaves_rotation_alone() {
        let mut params = heavy_params();
        // Remove angular drag so we can assert rotation is untouched.
        params.angular_drag = 0.0;
        let config = StabilizeConfig::default();
        let mut state = ship(0.0);
        state.vel = Vec2::new(120.0, -80.0);
        state.angular_vel = 1.0;

        let first = stabilize_linear(&state, &params, &config);
        assert_eq!(first.turn, 0.0, "stabilizer must not touch turn");

        for _ in 0..60 * 5 {
            let input = stabilize_linear(&state, &params, &config);
            step(&mut state, input, &params, DT);
        }
        assert!(state.speed() < 1.0, "speed {}", state.speed());
        assert!(
            (state.angular_vel - 1.0).abs() < 1e-4,
            "rotation changed: {}",
            state.angular_vel
        );
    }

    fn net_torque(params: &FlightParams, input: ControlInput) -> f32 {
        let mut state = ship(0.0);
        let mut still = params.clone();
        still.angular_drag = 0.0;
        step(&mut state, input, &still, 1.0);
        state.angular_vel * params.inertia
    }

    #[test]
    fn the_stabilizer_does_not_spin_a_ship_with_lost_strafe_thrusters() {
        // The left channel has thrusters at the middle and both ends, so it
        // balances; losing one end leaves a lopsided push.
        let mut params = heavy_params();
        params
            .thrusters
            .push(Thruster::new(Vec2::new(30.0, 19.0), Vec2::Y, 450.0));
        params
            .thrusters
            .push(Thruster::new(Vec2::new(-30.0, 19.0), Vec2::Y, 450.0));
        params
            .thrusters
            .push(Thruster::new(Vec2::new(30.0, -19.0), -Vec2::Y, 450.0));
        params.allocate();
        let config = StabilizeConfig::default();
        // Moving right (-Y), so the left strafe channel brakes.
        let mut state = ship(0.0);
        state.vel = Vec2::new(0.0, -80.0);

        let balanced = stabilize_linear(&state, &params, &config);
        assert!(balanced.strafe.abs() > 0.9, "full braking when balanced");

        // Lose the rear one: the remaining left thrusters push one-sided.
        let lost = params
            .thrusters
            .iter()
            .position(|thruster| thruster.offset == Vec2::new(-30.0, 19.0))
            .unwrap();
        params.thrusters[lost].enabled = false;
        params.allocate();
        let lopsided = stabilize_linear(&state, &params, &config);
        let force = |params: &FlightParams| {
            params
                .channel_effect(ThrusterControl::StrafeLeft)
                .0
                .length()
        };
        assert!(
            force(&params) < 0.5 * 1350.0,
            "the surviving thrusters only fire as a balanced set"
        );
        let torque = net_torque(&params, lopsided);
        let turn_cw = -params.channel_effect(ThrusterControl::TurnRight).1;
        assert!(
            torque.abs() <= turn_cw * STABILIZE_TORQUE_SHARE + 1e-3,
            "torque {torque} exceeds the turn authority {turn_cw}"
        );
    }

    #[test]
    fn angular_stabilizer_opposes_spin_and_ignores_slow_drift() {
        let mut state = ship(0.0);
        state.angular_vel = 0.8;
        assert!(stabilize_angular(&state, 2.5) < 0.0);
        state.angular_vel = -0.8;
        assert!(stabilize_angular(&state, 2.5) > 0.0);
        state.angular_vel = 0.01;
        assert_eq!(stabilize_angular(&state, 2.5), 0.0);
    }

    #[test]
    fn stabilizer_does_nothing_below_its_deadzone() {
        let params = heavy_params();
        let config = StabilizeConfig::default();
        let mut state = ship(0.0);
        state.vel = Vec2::new(config.deadzone * 0.5, 0.0);
        let input = stabilize_linear(&state, &params, &config);
        assert!(input.is_idle());
    }

    #[test]
    fn drag_never_reverses_velocity() {
        let params = FlightParams {
            linear_drag: 1000.0,
            ..heavy_params()
        };
        let mut state = ship(0.0);
        state.vel = Vec2::X * 5.0;
        step(&mut state, ControlInput::default(), &params, 1.0);
        assert!(state.vel.x >= 0.0, "velocity flipped: {:?}", state.vel);
    }

    #[test]
    fn flight_bonuses_boost_dampen_and_turn() {
        let run = |bonus: FlightBonus, input: ControlInput| {
            let mut params = heavy_params();
            params.bonus = bonus;
            let mut state = ShipState::default();
            for _ in 0..120 {
                step(&mut state, input, &params, 1.0 / 60.0);
            }
            state
        };
        let boost = ControlInput {
            throttle: 1.0,
            boost: true,
            ..Default::default()
        };
        let plain = run(FlightBonus::default(), boost);
        let burner = run(
            FlightBonus {
                boost: 1.0,
                ..Default::default()
            },
            boost,
        );
        assert!(burner.vel.length() > plain.vel.length());

        let turn = ControlInput {
            turn: 1.0,
            ..Default::default()
        };
        let plain = run(FlightBonus::default(), turn);
        let damped = run(
            FlightBonus {
                angular_drag: 1.0,
                ..Default::default()
            },
            turn,
        );
        assert!(
            damped.angular_vel < plain.angular_vel,
            "more drag, lower top turn rate"
        );
        let strong = run(
            FlightBonus {
                turn_thrust: 1.5,
                ..Default::default()
            },
            turn,
        );
        assert!(strong.angular_vel > plain.angular_vel);
    }
}
