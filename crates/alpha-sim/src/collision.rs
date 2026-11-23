//! Circle collision helpers.
//!
//! Fast projectiles move further per tick than a ship is wide, so point-in-
//! circle tests would tunnel. [`segment_hits_circle`] sweeps the projectile's
//! path instead. Ships are circles for now; polygons can replace this once
//! hulls get real silhouettes.

use glam::Vec2;

pub fn circles_overlap(a_pos: Vec2, a_radius: f32, b_pos: Vec2, b_radius: f32) -> bool {
    let radii = a_radius + b_radius;
    a_pos.distance_squared(b_pos) <= radii * radii
}

/// Whether the segment `from → to` comes within `radius` of `center`.
pub fn segment_hits_circle(from: Vec2, to: Vec2, center: Vec2, radius: f32) -> bool {
    let delta = to - from;
    let length_sq = delta.length_squared();
    let closest = if length_sq <= f32::EPSILON {
        from
    } else {
        let t = ((center - from).dot(delta) / length_sq).clamp(0.0, 1.0);
        from + delta * t
    };
    closest.distance_squared(center) <= radius * radius
}

/// Keep a body inside a circular arena, reflecting its velocity off the wall.
///
/// Returns `true` if the body was pushed back in, so the caller can play a
/// sound or spawn an effect.
pub fn keep_inside_circle(pos: &mut Vec2, vel: &mut Vec2, radius: f32, restitution: f32) -> bool {
    if radius <= 0.0 {
        return false;
    }
    let distance = pos.length();
    if distance <= radius {
        return false;
    }
    let normal = if distance > 0.0 {
        *pos / distance
    } else {
        Vec2::X
    };
    *pos = normal * radius;
    let into_wall = vel.dot(normal);
    if into_wall > 0.0 {
        *vel -= normal * (1.0 + restitution.clamp(0.0, 1.0)) * into_wall;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circles_touch_exactly_at_the_edge() {
        assert!(circles_overlap(Vec2::ZERO, 5.0, Vec2::new(9.0, 0.0), 4.0));
        assert!(!circles_overlap(Vec2::ZERO, 5.0, Vec2::new(9.1, 0.0), 4.0));
    }

    #[test]
    fn sweeping_catches_fast_projectiles() {
        let from = Vec2::new(-100.0, 0.0);
        let to = Vec2::new(100.0, 0.0);
        assert!(segment_hits_circle(from, to, Vec2::ZERO, 5.0));
        assert!(!segment_hits_circle(from, to, Vec2::new(0.0, 50.0), 5.0));
    }

    #[test]
    fn zero_length_segments_still_hit() {
        let point = Vec2::new(3.0, 4.0);
        assert!(segment_hits_circle(point, point, Vec2::ZERO, 5.0));
        assert!(!segment_hits_circle(point, point, Vec2::ZERO, 4.9));
    }

    #[test]
    fn arena_walls_push_back_and_bounce() {
        let mut pos = Vec2::new(120.0, 0.0);
        let mut vel = Vec2::new(50.0, 10.0);
        assert!(keep_inside_circle(&mut pos, &mut vel, 100.0, 0.5));
        assert!((pos.length() - 100.0).abs() < 1e-4);
        assert!(vel.x < 0.0, "velocity should bounce: {vel:?}");

        let mut inside = Vec2::new(10.0, 10.0);
        let mut vel = Vec2::new(1.0, 1.0);
        assert!(!keep_inside_circle(&mut inside, &mut vel, 100.0, 0.5));
        assert_eq!(vel, Vec2::new(1.0, 1.0));
    }
}
