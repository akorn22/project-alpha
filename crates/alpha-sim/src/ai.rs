//! A deliberately small AI pilot.
//!
//! This is a placeholder with one job: give the player something that moves
//! and shoots back, so the combat loop can be felt early. It is a pure function
//! of the ship state and its target, which keeps it deterministic and easy to
//! test. Faction-level AI, formations and tactical behaviour belong in a later
//! `alpha-ai` crate, but they should keep this property: AI produces
//! [`ControlInput`]s and fire decisions, nothing else.

use crate::flight::{ControlInput, ShipState};
use crate::math::angle_difference;
use glam::Vec2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AiParams {
    /// Starts shooting inside this distance.
    pub engage_range: f32,
    /// Tries to keep this distance; backs off if closer.
    pub standoff: f32,
    /// Maximum angle between heading and target at which it shoots.
    pub fire_cone: f32,
    /// Used to lead the target.
    pub projectile_speed: f32,
    /// Turn input per radian of error.
    pub turn_gain: f32,
    /// Counter-steering per rad/s of angular velocity, so heavy ships do not
    /// oscillate around the target heading.
    pub turn_damping: f32,
}

impl Default for AiParams {
    fn default() -> Self {
        Self {
            engage_range: 520.0,
            standoff: 220.0,
            fire_cone: 0.22,
            projectile_speed: 600.0,
            turn_gain: 2.0,
            turn_damping: 1.5,
        }
    }
}

/// What an AI decides for one tick.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AiControl {
    pub input: ControlInput,
    pub fire: bool,
}

/// Fly towards the target's future position and fire when lined up.
pub fn pursue(
    state: &ShipState,
    target_pos: Vec2,
    target_vel: Vec2,
    params: &AiParams,
) -> AiControl {
    let delta = target_pos - state.pos;
    let distance = delta.length();
    let lead_time = if params.projectile_speed > 1.0 {
        distance / params.projectile_speed
    } else {
        0.0
    };
    let aim_point = target_pos + target_vel * lead_time;
    let desired = (aim_point - state.pos).to_angle();
    let error = angle_difference(state.heading, desired);

    let turn = if error.abs() < 0.02 {
        0.0
    } else {
        (error * params.turn_gain - state.angular_vel * params.turn_damping).clamp(-1.0, 1.0)
    };
    // Heavy ships need real braking, not just a little reverse thrust.
    let throttle = if distance > params.engage_range {
        1.0
    } else if distance < params.standoff {
        -1.0
    } else {
        0.0
    };
    let aligned = error.abs() < 0.35;

    AiControl {
        input: ControlInput {
            throttle,
            strafe: 0.0,
            turn,
            boost: distance > params.engage_range * 1.5 && aligned,
        },
        fire: distance < params.engage_range && error.abs() < params.fire_cone,
    }
}

/// Emergency steering away from a nearby ship.
///
/// The AI adds this to its normal control: strafe away from the obstacle and
/// brake if it is directly ahead. It intentionally does not touch the turn
/// channel, so firing/aiming logic stays predictable.
pub fn avoid(
    state: &ShipState,
    obstacle_pos: Vec2,
    obstacle_vel: Vec2,
    obstacle_radius: f32,
) -> ControlInput {
    let clearance = 280.0 + obstacle_radius.max(0.0);
    let relative = obstacle_pos - state.pos;
    let distance = relative.length();
    if distance > clearance || distance < 1.0 {
        return ControlInput::default();
    }

    let forward = state.forward();
    let ahead = relative.dot(forward);
    if ahead < -obstacle_radius.max(0.0) {
        return ControlInput::default();
    }

    let right = state.right();
    let lateral = relative.dot(right);
    let urgency = (1.0 - distance / clearance).clamp(0.0, 1.0);
    let closing = (state.vel - obstacle_vel).dot(relative / distance);
    let closing_factor = (closing / 140.0).clamp(0.0, 1.0);
    let steer = if lateral.abs() < 1.0 {
        -1.0
    } else {
        -lateral.signum()
    };
    let strafe = steer * urgency * (0.55 + 0.45 * closing_factor);

    let throttle = if ahead > 0.0 && distance < 110.0 + obstacle_radius {
        -0.6 * urgency
    } else {
        0.0
    };

    ControlInput {
        throttle,
        strafe,
        turn: 0.0,
        boost: false,
    }
}

/// Fly towards a world position, slowing down as it arrives.
///
/// Used for rally points and future fleet orders. Firing is decided by the
/// caller, which usually combines this with [`hold`]'s target check.
pub fn goto(state: &ShipState, point: Vec2, params: &AiParams) -> ControlInput {
    let delta = point - state.pos;
    let distance = delta.length();
    if distance < 4.0 {
        return ControlInput {
            throttle: -0.2,
            ..Default::default()
        };
    }

    let desired = delta.to_angle();
    let error = angle_difference(state.heading, desired);
    let turn = if error.abs() < 0.02 {
        0.0
    } else {
        (error * params.turn_gain - state.angular_vel * params.turn_damping).clamp(-1.0, 1.0)
    };
    let throttle = if distance > 160.0 {
        1.0
    } else if distance > 50.0 {
        0.3
    } else {
        -1.0
    };

    ControlInput {
        throttle,
        turn,
        boost: distance > 450.0 && error.abs() < 0.4,
        ..Default::default()
    }
}

/// Run away from a threat, boosting when possible.
pub fn retreat(state: &ShipState, threat: Vec2, params: &AiParams) -> ControlInput {
    let away = state.pos - threat;
    let desired = if away.length_squared() > 1.0 {
        away.to_angle()
    } else {
        state.heading
    };
    let error = angle_difference(state.heading, desired);
    let turn = if error.abs() < 0.02 {
        0.0
    } else {
        (error * params.turn_gain - state.angular_vel * params.turn_damping).clamp(-1.0, 1.0)
    };
    ControlInput {
        throttle: 1.0,
        turn,
        boost: error.abs() < 0.5,
        ..Default::default()
    }
}

/// Hold position: face the target, shoot when possible, do not move.
pub fn hold(state: &ShipState, target_pos: Vec2, params: &AiParams) -> AiControl {
    let desired = (target_pos - state.pos).to_angle();
    let error = angle_difference(state.heading, desired);
    let turn = if error.abs() < 0.02 {
        0.0
    } else {
        (error * params.turn_gain - state.angular_vel * params.turn_damping).clamp(-1.0, 1.0)
    };
    let distance = (target_pos - state.pos).length();
    AiControl {
        input: ControlInput {
            turn,
            ..Default::default()
        },
        fire: distance < params.engage_range && error.abs() < params.fire_cone,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn state_at(pos: Vec2, heading: f32) -> ShipState {
        ShipState {
            pos,
            heading,
            ..Default::default()
        }
    }

    #[test]
    fn turns_towards_a_target_to_the_side() {
        let state = state_at(Vec2::ZERO, 0.0);
        let control = pursue(
            &state,
            Vec2::new(0.0, 200.0),
            Vec2::ZERO,
            &AiParams::default(),
        );
        assert!(control.input.turn > 0.0, "expected a left turn");
        assert!(!control.fire, "should not shoot before aiming");
    }

    #[test]
    fn fires_when_lined_up_and_close() {
        let state = state_at(Vec2::ZERO, 0.0);
        let control = pursue(
            &state,
            Vec2::new(150.0, 0.0),
            Vec2::ZERO,
            &AiParams::default(),
        );
        assert!(control.fire);
        assert!(control.input.turn.abs() < 1e-6);
    }

    #[test]
    fn does_not_fire_out_of_range() {
        let state = state_at(Vec2::ZERO, 0.0);
        let control = pursue(
            &state,
            Vec2::new(1000.0, 0.0),
            Vec2::ZERO,
            &AiParams::default(),
        );
        assert!(!control.fire);
        assert!(control.input.throttle > 0.0);
        assert!(control.input.boost);
    }

    #[test]
    fn backs_off_when_too_close() {
        let state = state_at(Vec2::ZERO, 0.0);
        let control = pursue(
            &state,
            Vec2::new(20.0, 0.0),
            Vec2::ZERO,
            &AiParams::default(),
        );
        assert!(control.input.throttle < 0.0);
    }

    #[test]
    fn avoidance_steers_away_from_a_ship_ahead() {
        let state = state_at(Vec2::ZERO, 0.0);
        // Ahead and above (to the ship's left): steer right.
        let control = avoid(&state, Vec2::new(80.0, 20.0), Vec2::ZERO, 16.0);
        assert!(control.strafe > 0.0, "should strafe right: {:?}", control);
        assert!(control.throttle < 0.0, "should brake: {:?}", control);
        assert_eq!(control.turn, 0.0);
    }

    #[test]
    fn avoidance_ignores_far_or_trailing_ships() {
        let state = state_at(Vec2::ZERO, 0.0);
        assert!(avoid(&state, Vec2::new(1000.0, 0.0), Vec2::ZERO, 16.0).is_idle());
        assert!(avoid(&state, Vec2::new(-100.0, 0.0), Vec2::ZERO, 16.0).is_idle());
    }

    #[test]
    fn avoidance_does_not_steer_into_a_ship_below() {
        let state = state_at(Vec2::ZERO, 0.0);
        // Obstacle below (negative Y) means strafe up/left, i.e. negative
        // strafe? Right is -Y, so obstacle to the right -> strafe left.
        let control = avoid(&state, Vec2::new(80.0, -20.0), Vec2::ZERO, 16.0);
        assert!(control.strafe < 0.0, "should strafe left: {:?}", control);
    }

    #[test]
    fn goto_closes_the_distance_and_brakes() {
        let state = state_at(Vec2::ZERO, 0.0);
        let params = AiParams::default();
        let control = goto(&state, Vec2::new(300.0, 0.0), &params);
        assert!(control.throttle > 0.0);
        assert!(control.turn.abs() < 1e-6);

        let close = goto(&state, Vec2::new(10.0, 0.0), &params);
        assert!(close.throttle < 0.0, "should brake on arrival");
    }

    #[test]
    fn goto_turns_towards_the_point() {
        let state = state_at(Vec2::ZERO, 0.0);
        let params = AiParams::default();
        let control = goto(&state, Vec2::new(0.0, 100.0), &params);
        assert!(control.turn > 0.0, "expected a left turn");
    }

    #[test]
    fn retreat_heads_away_and_boosts() {
        let params = AiParams::default();
        // Already facing away from the threat: full throttle and boost.
        let facing_away = state_at(Vec2::ZERO, PI);
        let control = retreat(&facing_away, Vec2::new(100.0, 0.0), &params);
        assert!(control.throttle > 0.0);
        assert!(control.turn.abs() < 1e-6);
        assert!(control.boost);

        // Facing the threat: it turns around without boosting yet.
        let facing_threat = state_at(Vec2::ZERO, 0.0);
        let control = retreat(&facing_threat, Vec2::new(100.0, 0.0), &params);
        assert!(control.turn.abs() > 0.0);
        assert!(control.throttle > 0.0);
    }

    #[test]
    fn turning_the_long_way_is_avoided() {
        // Target is just across the -X seam, below the nose: the short way is
        // a small counter-clockwise turn, not almost a full circle.
        let state = state_at(Vec2::ZERO, PI - 0.05);
        let control = pursue(
            &state,
            Vec2::new(-100.0, -5.0),
            Vec2::ZERO,
            &AiParams::default(),
        );
        assert!(
            control.input.turn > 0.0,
            "expected a counter-clockwise turn"
        );
        assert!(
            control.input.turn < 0.5,
            "turn was not the short way: {}",
            control.input.turn
        );
    }
}
