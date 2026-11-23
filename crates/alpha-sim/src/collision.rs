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

/// Closest point to `point` on the segment `from → to`.
pub fn closest_point_on_segment(from: Vec2, to: Vec2, point: Vec2) -> Vec2 {
    let delta = to - from;
    let length_sq = delta.length_squared();
    if length_sq <= f32::EPSILON {
        return from;
    }
    let t = ((point - from).dot(delta) / length_sq).clamp(0.0, 1.0);
    from + delta * t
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
    fn closest_point_is_clamped_to_the_segment() {
        assert_eq!(
            closest_point_on_segment(Vec2::ZERO, Vec2::X * 10.0, Vec2::new(5.0, 3.0)),
            Vec2::new(5.0, 0.0)
        );
        assert_eq!(
            closest_point_on_segment(Vec2::ZERO, Vec2::X * 10.0, Vec2::new(-5.0, 3.0)),
            Vec2::ZERO
        );
        assert_eq!(
            closest_point_on_segment(Vec2::ZERO, Vec2::X * 10.0, Vec2::new(15.0, 3.0)),
            Vec2::X * 10.0
        );
    }

    #[test]
    fn zero_length_segments_still_hit() {
        let point = Vec2::new(3.0, 4.0);
        assert!(segment_hits_circle(point, point, Vec2::ZERO, 5.0));
        assert!(!segment_hits_circle(point, point, Vec2::ZERO, 4.9));
    }
}
