//! Small angle helpers shared by flight, AI and rendering.
//!
//! Headings are radians, measured counter-clockwise from +X, which matches
//! Bevy's 2D `Transform::rotation` around +Z. Angles are kept in `[-π, π)` so
//! that interpolation and comparisons never spin the long way round.

use std::f32::consts::{PI, TAU};

/// Wrap an angle into `[-π, π)`.
pub fn wrap_angle(angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    let wrapped = (angle + PI).rem_euclid(TAU) - PI;
    if wrapped >= PI { -PI } else { wrapped }
}

/// Shortest signed rotation that takes `from` to `to`.
pub fn angle_difference(from: f32, to: f32) -> f32 {
    wrap_angle(to - from)
}

/// Interpolate along the shortest arc.
pub fn lerp_angle(from: f32, to: f32, t: f32) -> f32 {
    wrap_angle(from + angle_difference(from, to) * t.clamp(0.0, 1.0))
}

/// Turn `current` towards `target` by at most `max_step` radians.
pub fn turn_towards(current: f32, target: f32, max_step: f32) -> f32 {
    let delta = angle_difference(current, target);
    if delta.abs() <= max_step {
        wrap_angle(target)
    } else {
        wrap_angle(current + delta.signum() * max_step)
    }
}

/// Frame-rate independent exponential smoothing.
///
/// `rate` is in 1/s: after `1/rate` seconds about 63% of the gap is closed.
pub fn damp(current: f32, target: f32, rate: f32, dt: f32) -> f32 {
    target + (current - target) * (-rate * dt).exp()
}

/// Vector version of [`damp`].
pub fn damp_vec2(current: glam::Vec2, target: glam::Vec2, rate: f32, dt: f32) -> glam::Vec2 {
    let factor = (-rate * dt).exp();
    target + (current - target) * factor
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn wrapping_stays_in_range() {
        for angle in [
            0.0,
            PI - 0.01,
            PI,
            -PI,
            TAU * 3.0,
            -TAU * 3.0 + 0.1,
            100.0,
            -100.0,
        ] {
            let wrapped = wrap_angle(angle);
            assert!((-PI..PI).contains(&wrapped), "{angle} wrapped to {wrapped}");
        }
        assert!((wrap_angle(PI) + PI).abs() < 1e-6);
        assert!((wrap_angle(TAU + 0.25) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn differences_take_the_short_way() {
        let from = FRAC_PI_2 - 0.1;
        let to = -FRAC_PI_2 + 0.1;
        let delta = angle_difference(from, to);
        assert!(delta < 0.0, "expected clockwise, got {delta}");
        assert!((delta.abs() - (PI - 0.2)).abs() < 1e-5);
    }

    #[test]
    fn lerping_across_the_seam_does_not_spin() {
        let a = PI - 0.1;
        let b = -PI + 0.1;
        let middle = lerp_angle(a, b, 0.5);
        assert!(middle.abs() > PI - 0.2, "expected ~±π, got {middle}");
    }

    #[test]
    fn turning_is_step_limited() {
        let current = 0.0;
        let target = 1.0;
        assert!((turn_towards(current, target, 0.25) - 0.25).abs() < 1e-6);
        assert!((turn_towards(current, target, 2.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn damping_closes_the_gap_monotonically() {
        let mut value = 0.0;
        let mut last_gap = 10.0f32;
        for _ in 0..60 {
            value = damp(value, 10.0, 5.0, 1.0 / 60.0);
            let gap = 10.0 - value;
            assert!(gap <= last_gap);
            last_gap = gap;
        }
        assert!(last_gap < 0.1);
    }
}
