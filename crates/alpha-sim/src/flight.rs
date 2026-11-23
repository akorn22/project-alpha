//! The flight model: a 2D "arcade Newtonian" ship.
//!
//! Thrust changes velocity, drag brings it down, and the heading integrates
//! angular velocity from torque. `max_speed` caps the *forward* component of
//! velocity; lateral drift is not capped, so turning at full speed bleeds speed
//! instead of stopping instantly. Boost raises the cap and thrust.
//!
//! Everything is in world units and seconds. The game runs this at a fixed
//! [`crate::FIXED_HZ`] so the result is deterministic and independent of frame
//! rate. `step` is a pure function of its inputs: put the same state, input and
//! parameters in and you get the same state out, which is what makes replays
//! and (future) lockstep multiplayer possible.

use crate::math::wrap_angle;
use glam::Vec2;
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
    /// Boost, costs nothing yet.
    pub boost: bool,
}

impl ControlInput {
    pub fn clamped(self) -> Self {
        Self {
            throttle: self.throttle.clamp(-1.0, 1.0),
            strafe: self.strafe.clamp(-1.0, 1.0),
            turn: self.turn.clamp(-1.0, 1.0),
            boost: self.boost,
        }
    }

    pub fn is_idle(self) -> bool {
        self.throttle == 0.0 && self.strafe == 0.0 && self.turn == 0.0 && !self.boost
    }
}

/// Per-hull handling numbers, resolved from content (modules included).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlightParams {
    pub thrust: f32,
    pub reverse_thrust: f32,
    pub strafe_thrust: f32,
    pub torque: f32,
    pub linear_drag: f32,
    pub angular_drag: f32,
    pub max_speed: f32,
    pub boost_multiplier: f32,
}

impl Default for FlightParams {
    fn default() -> Self {
        Self {
            thrust: 220.0,
            reverse_thrust: 90.0,
            strafe_thrust: 120.0,
            torque: 10.0,
            linear_drag: 0.45,
            angular_drag: 5.0,
            max_speed: 380.0,
            boost_multiplier: 1.5,
        }
    }
}

impl FlightParams {
    pub fn max_speed_with(&self, boost: bool) -> f32 {
        if boost {
            self.max_speed * self.boost_multiplier
        } else {
            self.max_speed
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
    pub fn forward(&self) -> Vec2 {
        Vec2::from_angle(self.heading)
    }

    /// Unit vector to the ship's right (looking along `forward`).
    pub fn right(&self) -> Vec2 {
        -self.forward().perp()
    }

    pub fn speed(&self) -> f32 {
        self.vel.length()
    }

    pub fn angular_speed(&self) -> f32 {
        self.angular_vel.abs()
    }
}

/// Turn input that aims a ship at a world point.
///
/// A PD controller: proportional to the heading error, damped by the current
/// angular velocity. This is how mouse aiming works, and putting it here keeps
/// the feel deterministic and unit-testable. `gain` and `damping` are input
/// feel, not hull stats; hull torque still limits how fast the ship can turn.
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
/// Semi-implicit Euler with drag applied as `1 / (1 + drag·dt)` instead of
/// `vel -= vel·drag·dt`: the former can never overshoot to a negative velocity
/// at large `dt`, so a long frame cannot make a ship fly backwards.
pub fn step(state: &mut ShipState, input: ControlInput, params: &FlightParams, dt: f32) {
    let input = input.clamped();
    let forward = state.forward();
    let right = state.right();
    let boost = if input.boost {
        params.boost_multiplier.max(1.0)
    } else {
        1.0
    };

    // Forward/reverse thrust and strafing.
    let forward_accel = if input.throttle >= 0.0 {
        input.throttle * params.thrust * boost
    } else {
        input.throttle * params.reverse_thrust
    };
    let strafe_accel = input.strafe * params.strafe_thrust * boost;
    let accel = forward * forward_accel + right * strafe_accel;

    state.vel += accel * dt;
    state.vel /= 1.0 + params.linear_drag.max(0.0) * dt;

    // Cap only the forward component. Strafe and drift keep their momentum,
    // and turning at top speed bleeds speed instead of clipping the vector.
    let along = state.vel.dot(forward);
    let cap = params.max_speed_with(input.boost);
    if along > cap {
        state.vel -= forward * (along - cap);
    }

    state.pos += state.vel * dt;

    state.angular_vel += input.turn * params.torque * dt;
    state.angular_vel /= 1.0 + params.angular_drag.max(0.0) * dt;
    state.heading = wrap_angle(state.heading + state.angular_vel * dt);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::angle_difference;
    use std::f32::consts::FRAC_PI_2;

    const DT: f32 = 1.0 / 60.0;

    fn ship(heading: f32) -> ShipState {
        ShipState {
            heading,
            ..Default::default()
        }
    }

    #[test]
    fn thrust_goes_along_the_heading() {
        let params = FlightParams::default();
        let mut state = ship(FRAC_PI_2);
        for _ in 0..30 {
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
        assert!(state.vel.x.abs() < 1e-3);
        assert!(state.pos.y > 0.0);
    }

    #[test]
    fn idle_ship_slows_down_and_stops() {
        let params = FlightParams::default();
        let mut state = ship(0.0);
        state.vel = Vec2::new(200.0, -50.0);
        let start = state.speed();
        for _ in 0..60 * 20 {
            step(&mut state, ControlInput::default(), &params, DT);
        }
        assert!(state.speed() < start * 0.01, "speed {}", state.speed());
        // No residual creep: drag must not reverse the velocity. It is
        // asymptotic, so allow a small residue after 20 s.
        assert!(state.vel.length() < 0.1, "velocity {:?}", state.vel);
    }

    #[test]
    fn drag_never_reverses_velocity() {
        let params = FlightParams {
            linear_drag: 1000.0,
            ..Default::default()
        };
        let mut state = ship(0.0);
        state.vel = Vec2::X * 5.0;
        step(&mut state, ControlInput::default(), &params, 1.0);
        assert!(state.vel.x >= 0.0, "velocity flipped: {:?}", state.vel);
    }

    #[test]
    fn turning_integrates_and_wraps() {
        let params = FlightParams::default();
        let mut state = ship(0.0);
        for _ in 0..60 {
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
        assert!(state.heading > 0.4, "heading {}", state.heading);
        assert!(state.angular_speed() > 0.0);
        assert!((-std::f32::consts::PI..std::f32::consts::PI).contains(&state.heading));
    }

    #[test]
    fn top_speed_is_approached_but_not_exceeded() {
        let params = FlightParams::default();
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
        assert!(
            state.speed() <= params.max_speed + 1e-2,
            "speed {} exceeded the cap",
            state.speed()
        );
        assert!(
            state.speed() > params.max_speed * 0.95,
            "ship never got up to speed: {}",
            state.speed()
        );
    }

    #[test]
    fn strafing_moves_perpendicular_to_the_heading() {
        let params = FlightParams::default();
        let mut state = ship(0.0);
        for _ in 0..30 {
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
        // Heading 0 is +X, so "right" is -Y in Bevy's +Y-up space.
        assert!(state.vel.y < -1.0, "expected -Y, got {:?}", state.vel);
    }

    #[test]
    fn mouse_aiming_converges_without_oscillating() {
        // A heavy hull: slow torque, long angular spool, low linear drag.
        let params = FlightParams {
            thrust: 85.0,
            reverse_thrust: 40.0,
            strafe_thrust: 60.0,
            torque: 1.0,
            linear_drag: 0.20,
            angular_drag: 0.9,
            max_speed: 280.0,
            boost_multiplier: 1.55,
        };
        let mut state = ship(0.0);
        let target = Vec2::from_angle(1.0) * 250.0;
        let mut max_error_after_settle: f32 = 0.0;
        for tick in 0..60 * 6 {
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
            if tick > 60 * 4 {
                max_error_after_settle =
                    max_error_after_settle.max(angle_difference(state.heading, 1.0).abs());
            }
        }
        assert!(
            max_error_after_settle < 0.05,
            "aim did not settle, error {max_error_after_settle}"
        );
        assert!(
            state.angular_vel.abs() < 0.1,
            "ship still spinning at {} rad/s",
            state.angular_vel
        );
    }

    #[test]
    fn boost_raises_the_cap() {
        let params = FlightParams::default();
        let mut state = ship(0.0);
        for _ in 0..600 {
            step(
                &mut state,
                ControlInput {
                    throttle: 1.0,
                    boost: true,
                    ..Default::default()
                },
                &params,
                DT,
            );
        }
        assert!(
            state.speed() > params.max_speed,
            "boost did not go faster: {}",
            state.speed()
        );
    }
}
