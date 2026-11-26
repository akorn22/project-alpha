//! Collision geometry: ship hulls as convex polygons, rockets as circles.
//!
//! A ship's [`HullShape`] is a set of convex parts in hull-local coordinates
//! (+X forward); in the game these are its armour regions. Fast projectiles
//! move further per tick than a hull is wide, so hits sweep the projectile's
//! path: [`segment_hull_entry`] clips the segment against each part
//! (Cyrus–Beck) and [`segment_circle_entry`] does the same for round targets.
//!
//! Ship-vs-ship impacts use [`hull_contact`] (separating-axis test over every
//! pair of parts, keeping the deepest overlap) and [`resolve_contact`], which
//! separates the hulls and applies a restitution impulse at the contact point,
//! so off-centre impacts spin the ships as well as push them.

use glam::Vec2;

/// A hull's collision shape: convex counter-clockwise parts in hull-local
/// coordinates, plus a bounding radius for cheap rejection.
#[derive(Debug, Clone, PartialEq)]
pub struct HullShape {
    parts: Vec<Vec<Vec2>>,
    bound: f32,
}

impl HullShape {
    /// Parts with fewer than three vertices are dropped.
    #[must_use]
    pub fn new(parts: Vec<Vec<Vec2>>) -> Self {
        let parts: Vec<Vec<Vec2>> = parts.into_iter().filter(|part| part.len() >= 3).collect();
        let bound = parts
            .iter()
            .flatten()
            .map(|point| point.length())
            .fold(0.0, f32::max);
        Self { parts, bound }
    }

    /// Distance from the hull origin to its farthest vertex.
    #[must_use]
    pub fn bound(&self) -> f32 {
        self.bound
    }

    #[must_use]
    pub fn parts(&self) -> &[Vec<Vec2>] {
        &self.parts
    }

    /// The parts placed in the world at `pos`, rotated by `heading`.
    fn world_parts(&self, pos: Vec2, heading: f32) -> impl Iterator<Item = Vec<Vec2>> + '_ {
        let rotation = Vec2::from_angle(heading);
        self.parts.iter().map(move |part| {
            part.iter()
                .map(|point| pos + rotation.rotate(*point))
                .collect()
        })
    }
}

/// Closest point to `point` on the segment `from → to`.
#[must_use]
pub fn closest_point_on_segment(from: Vec2, to: Vec2, point: Vec2) -> Vec2 {
    let delta = to - from;
    let length_sq = delta.length_squared();
    if length_sq <= f32::EPSILON {
        return from;
    }
    let t = ((point - from).dot(delta) / length_sq).clamp(0.0, 1.0);
    from + delta * t
}

/// First entry of the segment `from → to` into a circle.
///
/// Returns the parameter in `[0, 1]` and the world-space entry point. A segment
/// that starts inside the circle returns `(0, from)`.
#[must_use]
pub fn segment_circle_entry(
    from: Vec2,
    to: Vec2,
    center: Vec2,
    radius: f32,
) -> Option<(f32, Vec2)> {
    let radius = radius.max(0.0);
    let offset = from - center;
    if offset.length_squared() <= radius * radius {
        return Some((0.0, from));
    }

    let delta = to - from;
    let a = delta.length_squared();
    if a <= f32::EPSILON {
        return None;
    }
    let b = 2.0 * offset.dot(delta);
    let c = offset.length_squared() - radius * radius;
    let discriminant = b * b - 4.0 * a * c;
    if discriminant < 0.0 {
        return None;
    }
    let root = discriminant.sqrt();
    let t = (-b - root) / (2.0 * a);
    if !(0.0..=1.0).contains(&t) {
        return None;
    }
    Some((t, from + delta * t))
}

/// Parameter at which the segment `from → to` enters a convex CCW polygon
/// grown by `inflate` along each edge normal (Cyrus–Beck clipping). A segment
/// starting inside returns 0.
fn segment_polygon_entry(from: Vec2, to: Vec2, polygon: &[Vec2], inflate: f32) -> Option<f32> {
    segment_polygon_span(from, to, polygon, inflate).map(|(enter, _)| enter)
}

/// Parameters `(enter, exit)` in `[0, 1]` between which the segment `from → to`
/// is inside a convex CCW polygon grown by `inflate`, or `None` if it misses.
/// A segment starting inside enters at 0.
#[must_use]
pub fn segment_polygon_span(
    from: Vec2,
    to: Vec2,
    polygon: &[Vec2],
    inflate: f32,
) -> Option<(f32, f32)> {
    let delta = to - from;
    let mut enter = 0.0_f32;
    let mut exit = 1.0_f32;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let edge = b - a;
        // Outward normal of a counter-clockwise edge.
        let normal = Vec2::new(edge.y, -edge.x).normalize_or_zero();
        // Inside this edge's half-plane: normal · (p − a) ≤ inflate.
        let room = inflate - normal.dot(from - a);
        let rate = normal.dot(delta);
        if rate.abs() <= f32::EPSILON {
            if room < 0.0 {
                return None;
            }
            continue;
        }
        let t = room / rate;
        if rate < 0.0 {
            enter = enter.max(t);
        } else {
            exit = exit.min(t);
        }
        if enter > exit {
            return None;
        }
    }
    Some((enter, exit))
}

/// First entry of the segment `from → to` into a hull placed at `pos` with
/// `heading`. `inflate` grows the hull by the projectile's radius. Returns the
/// parameter in `[0, 1]` and the world-space entry point.
#[must_use]
pub fn segment_hull_entry(
    from: Vec2,
    to: Vec2,
    pos: Vec2,
    heading: f32,
    hull: &HullShape,
    inflate: f32,
) -> Option<(f32, Vec2)> {
    let reach = hull.bound + inflate.max(0.0);
    if closest_point_on_segment(from, to, pos).distance_squared(pos) > reach * reach {
        return None;
    }
    let to_local = Vec2::from_angle(-heading);
    let local_from = to_local.rotate(from - pos);
    let local_to = to_local.rotate(to - pos);
    let t = hull
        .parts
        .iter()
        .filter_map(|part| segment_polygon_entry(local_from, local_to, part, inflate.max(0.0)))
        .fold(None, |best: Option<f32>, t| {
            Some(best.map_or(t, |best| best.min(t)))
        })?;
    Some((t, from + (to - from) * t))
}

/// The point of a placed hull closest to `point`: `point` itself when it is
/// inside, otherwise the nearest point on a part's border.
#[must_use]
pub fn hull_closest_point(point: Vec2, pos: Vec2, heading: f32, hull: &HullShape) -> Vec2 {
    let local = Vec2::from_angle(-heading).rotate(point - pos);
    let mut best = Vec2::ZERO;
    let mut best_distance = f32::INFINITY;
    for part in &hull.parts {
        if convex_contains(part, local) {
            return point;
        }
        for index in 0..part.len() {
            let candidate =
                closest_point_on_segment(part[index], part[(index + 1) % part.len()], local);
            let distance = candidate.distance_squared(local);
            if distance < best_distance {
                best_distance = distance;
                best = candidate;
            }
        }
    }
    if best_distance.is_infinite() {
        return pos;
    }
    pos + Vec2::from_angle(heading).rotate(best)
}

/// Overlap of two placed hulls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    /// Unit vector pointing from hull `a` towards hull `b`.
    pub normal: Vec2,
    /// How far the hulls overlap along `normal`.
    pub depth: f32,
    /// World-space point where they touch.
    pub point: Vec2,
}

fn project(polygon: &[Vec2], axis: Vec2) -> (f32, f32) {
    polygon
        .iter()
        .map(|point| point.dot(axis))
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
            (low.min(value), high.max(value))
        })
}

fn convex_contains(polygon: &[Vec2], point: Vec2) -> bool {
    (0..polygon.len()).all(|index| {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        (b - a).perp_dot(point - a) >= -1e-4
    })
}

#[allow(clippy::cast_precision_loss)] // vertex counts are tiny
fn centroid(polygon: &[Vec2]) -> Vec2 {
    polygon.iter().copied().sum::<Vec2>() / polygon.len().max(1) as f32
}

/// Separating-axis test for two convex polygons. The contact point is the
/// average of the vertices of each polygon inside the other, or the midpoint
/// between their deepest points when only edges cross.
#[allow(clippy::cast_precision_loss)] // vertex counts are tiny
fn polygon_contact(a: &[Vec2], b: &[Vec2]) -> Option<Contact> {
    let mut best: Option<(f32, Vec2)> = None;
    for polygon in [a, b] {
        for index in 0..polygon.len() {
            let edge = polygon[(index + 1) % polygon.len()] - polygon[index];
            let axis = Vec2::new(edge.y, -edge.x).normalize_or_zero();
            if axis == Vec2::ZERO {
                continue;
            }
            let (a_low, a_high) = project(a, axis);
            let (b_low, b_high) = project(b, axis);
            let overlap = (a_high - b_low).min(b_high - a_low);
            if overlap <= 0.0 {
                return None;
            }
            if best.is_none_or(|(depth, _)| overlap < depth) {
                best = Some((overlap, axis));
            }
        }
    }
    let (depth, mut normal) = best?;
    if (centroid(b) - centroid(a)).dot(normal) < 0.0 {
        normal = -normal;
    }

    let inside: Vec<Vec2> = b
        .iter()
        .copied()
        .filter(|point| convex_contains(a, *point))
        .chain(a.iter().copied().filter(|point| convex_contains(b, *point)))
        .collect();
    let point = if inside.is_empty() {
        let deepest = |polygon: &[Vec2], direction: Vec2| {
            polygon
                .iter()
                .copied()
                .max_by(|p, q| p.dot(direction).total_cmp(&q.dot(direction)))
                .unwrap_or_default()
        };
        (deepest(a, normal) + deepest(b, -normal)) * 0.5
    } else {
        inside.iter().copied().sum::<Vec2>() / inside.len() as f32
    };
    Some(Contact {
        normal,
        depth,
        point,
    })
}

/// The deepest overlap between two placed hulls, or `None` when they do not
/// touch.
#[must_use]
pub fn hull_contact(
    a_pos: Vec2,
    a_heading: f32,
    a: &HullShape,
    b_pos: Vec2,
    b_heading: f32,
    b: &HullShape,
) -> Option<Contact> {
    if a_pos.distance(b_pos) >= a.bound + b.bound {
        return None;
    }
    let b_parts: Vec<Vec<Vec2>> = b.world_parts(b_pos, b_heading).collect();
    let mut best: Option<Contact> = None;
    for a_part in a.world_parts(a_pos, a_heading) {
        for b_part in &b_parts {
            if let Some(contact) = polygon_contact(&a_part, b_part)
                && best.is_none_or(|best| contact.depth > best.depth)
            {
                best = Some(contact);
            }
        }
    }
    best
}

/// The parts of a ship that collision response moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigidBody {
    pub pos: Vec2,
    pub vel: Vec2,
    pub angular_vel: f32,
    pub mass: f32,
    pub inertia: f32,
}

/// What a resolved contact did.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContactResponse {
    /// Closing speed at the contact point; 0 if already moving apart.
    pub closing_speed: f32,
    /// Magnitude of the impulse applied to each body (equal and opposite).
    pub impulse: f32,
}

/// Separate two bodies along the contact normal (weighted by inverse mass) and
/// apply a restitution impulse at the contact point, including its spin.
/// `restitution` 0 is a dead stop, 1 is perfectly elastic.
pub fn resolve_contact(
    a: &mut RigidBody,
    b: &mut RigidBody,
    contact: &Contact,
    restitution: f32,
) -> ContactResponse {
    let inv_mass_a = 1.0 / a.mass.max(f32::EPSILON);
    let inv_mass_b = 1.0 / b.mass.max(f32::EPSILON);
    let inv_inertia_a = 1.0 / a.inertia.max(f32::EPSILON);
    let inv_inertia_b = 1.0 / b.inertia.max(f32::EPSILON);
    let normal = contact.normal;

    let share = contact.depth / (inv_mass_a + inv_mass_b);
    a.pos -= normal * share * inv_mass_a;
    b.pos += normal * share * inv_mass_b;

    let arm_a = contact.point - a.pos;
    let arm_b = contact.point - b.pos;
    let point_vel_a = a.vel + arm_a.perp() * a.angular_vel;
    let point_vel_b = b.vel + arm_b.perp() * b.angular_vel;
    let approach = (point_vel_b - point_vel_a).dot(normal);
    if approach >= 0.0 {
        return ContactResponse::default();
    }

    let turn_a = arm_a.perp_dot(normal);
    let turn_b = arm_b.perp_dot(normal);
    let resistance =
        inv_mass_a + inv_mass_b + turn_a * turn_a * inv_inertia_a + turn_b * turn_b * inv_inertia_b;
    let magnitude = -(1.0 + restitution.clamp(0.0, 1.0)) * approach / resistance;
    let impulse = normal * magnitude;
    a.vel -= impulse * inv_mass_a;
    a.angular_vel -= arm_a.perp_dot(impulse) * inv_inertia_a;
    b.vel += impulse * inv_mass_b;
    b.angular_vel += arm_b.perp_dot(impulse) * inv_inertia_b;
    ContactResponse {
        closing_speed: -approach,
        impulse: magnitude,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(half: f32) -> HullShape {
        HullShape::new(vec![vec![
            Vec2::new(-half, -half),
            Vec2::new(half, -half),
            Vec2::new(half, half),
            Vec2::new(-half, half),
        ]])
    }

    fn body(pos: Vec2, vel: Vec2, mass: f32) -> RigidBody {
        RigidBody {
            pos,
            vel,
            angular_vel: 0.0,
            mass,
            inertia: mass * 100.0,
        }
    }

    #[test]
    fn the_bound_reaches_the_farthest_vertex() {
        assert!((square(3.0).bound() - 18.0_f32.sqrt()).abs() < 1e-5);
    }

    #[test]
    fn a_segment_enters_the_hull_at_its_edge() {
        let (t, point) = segment_hull_entry(
            Vec2::new(-20.0, 0.0),
            Vec2::new(20.0, 0.0),
            Vec2::ZERO,
            0.0,
            &square(5.0),
            0.0,
        )
        .expect("crosses the hull");
        assert!((t - 0.375).abs() < 1e-5, "t={t}");
        assert!(point.distance(Vec2::new(-5.0, 0.0)) < 1e-4);
    }

    #[test]
    fn the_hull_is_rotated_by_its_heading() {
        // A long thin hull pointing along +X is missed by a shot passing above
        // its middle, but hit once it is turned to point along +Y.
        let needle = HullShape::new(vec![vec![
            Vec2::new(-20.0, -2.0),
            Vec2::new(20.0, -2.0),
            Vec2::new(20.0, 2.0),
            Vec2::new(-20.0, 2.0),
        ]]);
        let (from, to) = (Vec2::new(-30.0, 10.0), Vec2::new(30.0, 10.0));
        assert!(segment_hull_entry(from, to, Vec2::ZERO, 0.0, &needle, 0.0).is_none());
        assert!(
            segment_hull_entry(
                from,
                to,
                Vec2::ZERO,
                std::f32::consts::FRAC_PI_2,
                &needle,
                0.0
            )
            .is_some()
        );
    }

    #[test]
    fn inflation_lets_a_round_projectile_graze_the_hull() {
        let (from, to) = (Vec2::new(-20.0, 6.0), Vec2::new(20.0, 6.0));
        assert!(segment_hull_entry(from, to, Vec2::ZERO, 0.0, &square(5.0), 0.0).is_none());
        assert!(segment_hull_entry(from, to, Vec2::ZERO, 0.0, &square(5.0), 2.0).is_some());
    }

    #[test]
    fn a_segment_starting_inside_hits_at_once() {
        let start = Vec2::new(1.0, 1.0);
        let (t, point) = segment_hull_entry(
            start,
            Vec2::new(30.0, 1.0),
            Vec2::ZERO,
            0.0,
            &square(5.0),
            0.0,
        )
        .unwrap();
        assert_eq!(t, 0.0);
        assert_eq!(point, start);
    }

    #[test]
    fn the_closest_hull_point_is_on_the_rotated_border() {
        let shape = square(5.0);
        let outside = hull_closest_point(Vec2::new(20.0, 0.0), Vec2::ZERO, 0.0, &shape);
        assert!(outside.distance(Vec2::new(5.0, 0.0)) < 1e-4);
        let inside = Vec2::new(1.0, 2.0);
        assert_eq!(hull_closest_point(inside, Vec2::ZERO, 0.0, &shape), inside);
        let quarter = std::f32::consts::FRAC_PI_4;
        let corner = hull_closest_point(Vec2::new(20.0, 0.0), Vec2::ZERO, quarter, &shape);
        assert!((corner.x - 50.0_f32.sqrt()).abs() < 1e-3, "{corner:?}");
    }

    #[test]
    fn overlapping_hulls_report_the_shallowest_axis() {
        let contact = hull_contact(
            Vec2::ZERO,
            0.0,
            &square(5.0),
            Vec2::new(8.0, 1.0),
            0.0,
            &square(5.0),
        )
        .expect("overlap");
        assert!((contact.normal - Vec2::X).length() < 1e-5);
        assert!((contact.depth - 2.0).abs() < 1e-4);
        assert!(contact.point.x > 2.9 && contact.point.x < 5.1);
    }

    #[test]
    fn hulls_inside_each_others_bound_can_still_miss() {
        let thin = HullShape::new(vec![vec![
            Vec2::new(-10.0, -1.0),
            Vec2::new(10.0, -1.0),
            Vec2::new(10.0, 1.0),
            Vec2::new(-10.0, 1.0),
        ]]);
        assert!(hull_contact(Vec2::ZERO, 0.0, &thin, Vec2::new(0.0, 5.0), 0.0, &thin).is_none());
    }

    #[test]
    fn a_head_on_contact_separates_and_bounces_without_spin() {
        let shape = square(5.0);
        let mut a = body(Vec2::ZERO, Vec2::new(100.0, 0.0), 10.0);
        let mut b = body(Vec2::new(8.0, 0.0), Vec2::new(-100.0, 0.0), 10.0);
        let contact = hull_contact(a.pos, 0.0, &shape, b.pos, 0.0, &shape).unwrap();
        let response = resolve_contact(&mut a, &mut b, &contact, 0.5);
        assert!((response.closing_speed - 200.0).abs() < 1e-3);
        // Equal masses, head on: (1 + e) · closing / (1/m + 1/m).
        assert!((response.impulse - 1.5 * 200.0 / 0.2).abs() < 1e-2);
        assert!((b.pos.x - a.pos.x - 10.0).abs() < 1e-4, "separated");
        assert!(a.vel.x < 0.0 && b.vel.x > 0.0, "bounced");
        assert!(a.angular_vel.abs() < 1e-5 && b.angular_vel.abs() < 1e-5);
    }

    #[test]
    fn an_off_centre_hit_spins_the_ship() {
        let mut ship = body(Vec2::ZERO, Vec2::ZERO, 10.0);
        let mut ram = body(Vec2::new(-20.0, 8.0), Vec2::new(100.0, 0.0), 10.0);
        let contact = Contact {
            normal: -Vec2::X,
            depth: 0.5,
            point: Vec2::new(-5.0, 8.0),
        };
        resolve_contact(&mut ship, &mut ram, &contact, 0.5);
        assert!(ship.vel.x > 0.0, "pushed forward");
        assert!(
            ship.angular_vel < 0.0,
            "a push above the centre turns it clockwise"
        );
    }

    #[test]
    fn a_heavy_ship_moves_less_than_a_light_one() {
        let shape = square(5.0);
        let mut light = body(Vec2::ZERO, Vec2::new(100.0, 0.0), 10.0);
        let mut heavy = body(Vec2::new(8.0, 0.0), Vec2::new(-100.0, 0.0), 90.0);
        let contact = hull_contact(light.pos, 0.0, &shape, heavy.pos, 0.0, &shape).unwrap();
        resolve_contact(&mut light, &mut heavy, &contact, 0.5);
        assert!(light.vel.x < heavy.vel.x);
        assert!(light.vel.x.abs() > heavy.vel.x.abs());
    }

    #[test]
    fn circle_entry_returns_the_first_contact() {
        let (t, point) =
            segment_circle_entry(Vec2::new(-10.0, 0.0), Vec2::new(10.0, 0.0), Vec2::ZERO, 5.0)
                .expect("segment crosses the circle");
        assert!((t - 0.25).abs() < 1e-5, "t={t}");
        assert!((point - Vec2::new(-5.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn circle_entry_handles_a_start_inside() {
        let start = Vec2::new(1.0, 0.0);
        let (t, point) =
            segment_circle_entry(start, Vec2::new(20.0, 0.0), Vec2::ZERO, 5.0).unwrap();
        assert_eq!(t, 0.0);
        assert_eq!(point, start);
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
    }
}
