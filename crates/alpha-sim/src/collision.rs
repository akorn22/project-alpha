//! Circle collision helpers.
//!
//! Fast projectiles move further per tick than a ship is wide, so point-in-
//! circle tests would tunnel. [`segment_hits_circle`] sweeps the projectile's
//! path instead. Ships are circles for now; polygons can replace this once
//! hulls get real silhouettes.
//!
//! [`collide_circles`] resolves ship-vs-ship impacts: separation, a restitution
//! impulse and the closing speed the game turns into hull/module damage.

use glam::Vec2;

pub fn circles_overlap(a_pos: Vec2, a_radius: f32, b_pos: Vec2, b_radius: f32) -> bool {
    let radii = a_radius + b_radius;
    a_pos.distance_squared(b_pos) <= radii * radii
}

/// A ship or obstacle for collision response.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CircleBody {
    pub pos: Vec2,
    pub vel: Vec2,
    pub radius: f32,
    pub mass: f32,
}

/// Result of a resolved circle collision.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionImpact {
    /// Unit vector from `a` to `b`.
    pub normal: Vec2,
    /// How deep the circles overlapped before separation.
    pub penetration: f32,
    /// Closing speed along the normal; `0` if they were already moving apart.
    pub closing_speed: f32,
    pub point: Vec2,
}

/// Separate two overlapping circles and apply an impulse.
///
/// `restitution` 0 is a dead stop, 1 is perfectly elastic. The returned impact
/// is what the caller uses for damage/effects; if the circles were not touching
/// it returns `None`.
pub fn collide_circles(
    a: &mut CircleBody,
    b: &mut CircleBody,
    restitution: f32,
) -> Option<CollisionImpact> {
    let delta = b.pos - a.pos;
    let distance = delta.length();
    let radii = a.radius.max(0.0) + b.radius.max(0.0);
    if distance >= radii {
        return None;
    }

    let normal = if distance > 1e-4 {
        delta / distance
    } else {
        Vec2::X
    };
    let penetration = radii - distance;
    let inv_a = 1.0 / a.mass.max(f32::EPSILON);
    let inv_b = 1.0 / b.mass.max(f32::EPSILON);
    let inv_sum = inv_a + inv_b;

    // Positional correction, weighted by inverse mass.
    a.pos -= normal * (penetration * inv_a / inv_sum);
    b.pos += normal * (penetration * inv_b / inv_sum);

    let relative = b.vel - a.vel;
    let closing_speed = (-relative.dot(normal)).max(0.0);
    if closing_speed > 0.0 {
        let impulse = (1.0 + restitution.clamp(0.0, 1.0)) * closing_speed / inv_sum;
        a.vel -= normal * (impulse * inv_a);
        b.vel += normal * (impulse * inv_b);
    }

    Some(CollisionImpact {
        normal,
        penetration,
        closing_speed,
        point: (a.pos + b.pos) * 0.5,
    })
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
    fn colliding_circles_separate_and_bounce() {
        let mut a = CircleBody {
            pos: Vec2::ZERO,
            vel: Vec2::new(100.0, 0.0),
            radius: 10.0,
            mass: 10.0,
        };
        let mut b = CircleBody {
            pos: Vec2::new(15.0, 0.0),
            vel: Vec2::new(-100.0, 0.0),
            radius: 10.0,
            mass: 10.0,
        };
        let impact = collide_circles(&mut a, &mut b, 0.5).expect("overlapping");
        assert!((a.pos.distance(b.pos) - 20.0).abs() < 1e-4);
        assert!((impact.closing_speed - 200.0).abs() < 1e-4);
        assert!(a.vel.x < 0.0, "a should be pushed back: {:?}", a.vel);
        assert!(b.vel.x > 0.0, "b should be pushed back: {:?}", b.vel);
    }

    #[test]
    fn separated_circles_do_not_collide() {
        let mut a = CircleBody {
            pos: Vec2::ZERO,
            vel: Vec2::ZERO,
            radius: 10.0,
            mass: 10.0,
        };
        let mut b = CircleBody {
            pos: Vec2::new(21.0, 0.0),
            vel: Vec2::ZERO,
            radius: 10.0,
            mass: 10.0,
        };
        assert!(collide_circles(&mut a, &mut b, 0.5).is_none());
    }

    #[test]
    fn a_heavy_ship_moves_less_than_a_light_one() {
        let mut light = CircleBody {
            pos: Vec2::ZERO,
            vel: Vec2::new(100.0, 0.0),
            radius: 10.0,
            mass: 10.0,
        };
        let mut heavy = CircleBody {
            pos: Vec2::new(15.0, 0.0),
            vel: Vec2::new(-100.0, 0.0),
            radius: 10.0,
            mass: 90.0,
        };
        collide_circles(&mut light, &mut heavy, 0.5).unwrap();
        assert!(
            light.vel.x < heavy.vel.x,
            "light {:?} heavy {:?}",
            light.vel,
            heavy.vel
        );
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
