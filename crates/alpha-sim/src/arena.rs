//! Rectangular arena with a soft border.
//!
//! There is no bounce and no hard circular wall. Inside the last `margin` units
//! of each edge, a force pushes the ship back towards the centre; it grows
//! smoothly with penetration, so the player is nudged rather than teleported or
//! reflected. A hard stop just outside the nominal edge is a safety net for
//! extreme thrust, not something normal flight should reach.

use crate::flight::ShipState;
use glam::Vec2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArenaBounds {
    /// Half the nominal width/height, centred on the origin.
    pub half_extents: Vec2,
    /// Width of the soft border zone, in world units.
    pub margin: f32,
    /// Inward acceleration at the very edge, in units/s².
    pub push: f32,
}

impl Default for ArenaBounds {
    fn default() -> Self {
        Self {
            half_extents: Vec2::new(1600.0, 1000.0),
            margin: 160.0,
            push: 80.0,
        }
    }
}

impl ArenaBounds {
    /// Point inside the arena (including the soft zone).
    #[must_use]
    pub fn contains(&self, point: Vec2, extra: f32) -> bool {
        point.x.abs() <= self.half_extents.x + extra && point.y.abs() <= self.half_extents.y + extra
    }
}

/// Apply the soft border. Returns `true` if the ship was inside a border zone.
pub fn apply_border(state: &mut ShipState, bounds: &ArenaBounds, dt: f32) -> bool {
    let mut touched = false;
    touched |= push_axis(
        &mut state.pos.x,
        &mut state.vel.x,
        bounds.half_extents.x,
        bounds.margin,
        bounds.push,
        dt,
    );
    touched |= push_axis(
        &mut state.pos.y,
        &mut state.vel.y,
        bounds.half_extents.y,
        bounds.margin,
        bounds.push,
        dt,
    );
    touched
}

fn push_axis(pos: &mut f32, vel: &mut f32, limit: f32, margin: f32, push: f32, dt: f32) -> bool {
    let limit = limit.max(1.0);
    let margin = margin.clamp(1.0, limit);
    let soft = limit - margin;
    let distance = pos.abs();
    if distance <= soft {
        return false;
    }

    // 0 at the start of the soft zone, 1 at the nominal edge; keep growing very
    // slowly beyond it so the hard stop is rarely the thing the player feels.
    let over = ((distance - soft) / margin).clamp(0.0, 1.5);
    let inward = -pos.signum();
    *vel += inward * push * over * over * dt;

    // Safety net: never let a ship escape the arena entirely.
    if distance > limit {
        *pos = pos.signum() * limit;
        if *vel * pos.signum() > 0.0 {
            *vel = 0.0;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ship_at(pos: Vec2) -> ShipState {
        ShipState {
            pos,
            ..Default::default()
        }
    }

    #[test]
    fn centre_is_unaffected() {
        let bounds = ArenaBounds::default();
        let mut state = ship_at(Vec2::ZERO);
        state.vel = Vec2::new(120.0, -30.0);
        assert!(!apply_border(&mut state, &bounds, 1.0 / 60.0));
        assert_eq!(state.vel, Vec2::new(120.0, -30.0));
    }

    #[test]
    fn the_soft_zone_pushes_inward() {
        let bounds = ArenaBounds::default();
        let mut state = ship_at(Vec2::new(bounds.half_extents.x - 40.0, 0.0));
        state.vel = Vec2::ZERO;
        assert!(apply_border(&mut state, &bounds, 1.0 / 60.0));
        assert!(state.vel.x < 0.0, "pushed left: {:?}", state.vel);
    }

    #[test]
    fn the_push_grows_towards_the_edge() {
        let bounds = ArenaBounds::default();
        let mut shallow = ship_at(Vec2::new(bounds.half_extents.x - bounds.margin + 10.0, 0.0));
        let mut deep = ship_at(Vec2::new(bounds.half_extents.x - 10.0, 0.0));
        apply_border(&mut shallow, &bounds, 1.0 / 60.0);
        apply_border(&mut deep, &bounds, 1.0 / 60.0);
        assert!(deep.vel.x.abs() > shallow.vel.x.abs());
    }

    #[test]
    fn a_ship_cannot_escape_the_hard_edge() {
        let bounds = ArenaBounds::default();
        let mut state = ship_at(Vec2::new(
            bounds.half_extents.x + 500.0,
            -bounds.half_extents.y - 500.0,
        ));
        state.vel = Vec2::new(100.0, -100.0);
        apply_border(&mut state, &bounds, 1.0 / 60.0);
        assert!(state.pos.x <= bounds.half_extents.x);
        assert!(state.pos.y >= -bounds.half_extents.y);
        assert!(state.vel.x <= 0.0);
        assert!(state.vel.y >= 0.0);
    }

    #[test]
    fn contains_respects_a_margin() {
        let bounds = ArenaBounds::default();
        assert!(bounds.contains(Vec2::new(1600.0, -1000.0), 0.0));
        assert!(!bounds.contains(Vec2::new(1601.0, 0.0), 0.0));
        assert!(bounds.contains(Vec2::new(1601.0, 0.0), 10.0));
    }
}
