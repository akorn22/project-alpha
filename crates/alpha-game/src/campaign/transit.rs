//! Ships flying into and out of a campaign round (DECISIONS 0036). A ship that
//! enters (at the start of a round or as a reinforcement) appears beyond its
//! side's own edge and flies to its place with engines on full; a ship that
//! retreats flies out past its edge. Meanwhile it is [`Shrouded`]: it cannot
//! be hit, fire or be steered, and a ring marks it. The motion is scripted, so
//! the arena border and collisions cannot push it off its course. Ships the
//! scenario places ahead of a breakaway run start in place.

use bevy::prelude::*;

use super::battle::CampaignBattle;
use crate::ship::arena::{Arena, SpawnSlot};
use crate::ship::{ShipBody, ShipLeft, Shrouded, Team};
use crate::state::{AppState, playing};
use alpha_campaign::Side;
use alpha_sim::flight::ControlInput;

/// How far outside its place a ship starts flying in, along its side's axis.
const ENTRY_DISTANCE: f32 = 2000.0;
/// Units per second while in transit.
const SPEED: f32 = 700.0;
/// How far beyond the arena edge a retreating ship flies before it is gone.
const EXIT_MARGIN: f32 = 400.0;
/// Share of the transit speed a ship keeps when it takes over its own flight.
const ARRIVAL_SPEED_SHARE: f32 = 0.4;

/// A ship on a scripted path into or out of the round.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct Transit {
    from: Vec2,
    to: Vec2,
    elapsed: f32,
    duration: f32,
    /// Flying out: the ship leaves the round when it gets there.
    pub leaving: bool,
}

impl Transit {
    fn new(from: Vec2, to: Vec2, leaving: bool) -> Self {
        Self {
            from,
            to,
            elapsed: 0.0,
            duration: from.distance(to) / SPEED,
            leaving,
        }
    }

    fn direction(&self) -> Vec2 {
        (self.to - self.from).normalize_or(Vec2::X)
    }

    /// Where the ship is after `elapsed` seconds, and whether it has arrived.
    fn position(&self) -> (Vec2, bool) {
        let t = if self.duration > 0.0 {
            (self.elapsed / self.duration).min(1.0)
        } else {
            1.0
        };
        (self.from.lerp(self.to, t), t >= 1.0)
    }
}

/// The x direction of a side's own edge.
fn outward(team: Team) -> f32 {
    match team {
        Team::Player => -1.0,
        Team::Hostile => 1.0,
    }
}

/// The path out of the arena for a ship of `team` at `position`.
pub(super) fn exit(arena: &Arena, team: Team, position: Vec2) -> Transit {
    let x = outward(team) * (arena.0.half_extents.x + EXIT_MARGIN);
    Transit::new(position, Vec2::new(x, position.y), true)
}

pub(super) struct TransitPlugin;

impl Plugin for TransitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (fly_in, draw_shrouds)
                .run_if(in_state(AppState::Combat))
                .run_if(resource_exists::<CampaignBattle>),
        )
        .add_systems(
            FixedUpdate,
            step_transit
                .after(crate::ship::flight::step_ships)
                .run_if(playing)
                .run_if(resource_exists::<CampaignBattle>),
        );
    }
}

/// Every ship entering the round starts beyond its own edge, except the
/// fleeing side of a breakaway round, which starts in place.
fn fly_in(
    mut commands: Commands,
    battle: Res<CampaignBattle>,
    mut ships: Query<(Entity, &SpawnSlot, &mut ShipBody), Added<SpawnSlot>>,
) {
    for (entity, slot, mut body) in &mut ships {
        let side = match slot.team {
            Team::Player => Side::Player,
            Team::Hostile => Side::Enemy,
        };
        if battle.breakaway == Some(side) {
            continue;
        }
        let to = body.state.pos;
        let from = to + Vec2::new(outward(slot.team) * ENTRY_DISTANCE, 0.0);
        let transit = Transit::new(from, to, false);
        body.state.pos = from;
        body.state.heading = transit.direction().to_angle();
        body.state.vel = transit.direction() * SPEED;
        body.prev = body.state;
        commands.entity(entity).insert((transit, Shrouded));
    }
}

/// Move ships in transit along their paths, engines on full, after the flight
/// step, so nothing else moves them.
fn step_transit(
    mut commands: Commands,
    mut left: MessageWriter<ShipLeft>,
    mut ships: Query<(Entity, &mut Transit, &mut ShipBody)>,
) {
    for (entity, mut transit, mut body) in &mut ships {
        transit.elapsed += alpha_sim::FIXED_DT;
        let (position, arrived) = transit.position();
        let direction = transit.direction();
        body.state.pos = position;
        body.state.vel = direction * SPEED;
        body.state.heading = direction.to_angle();
        body.state.angular_vel = 0.0;
        body.control = ControlInput {
            throttle: 1.0,
            ..ControlInput::default()
        };
        if !arrived {
            continue;
        }
        if transit.leaving {
            left.write(ShipLeft(entity));
            commands.entity(entity).despawn();
        } else {
            body.state.vel = direction * SPEED * ARRIVAL_SPEED_SHARE;
            body.control = ControlInput::default();
            commands.entity(entity).remove::<(Transit, Shrouded)>();
        }
    }
}

/// A pulsing ring around every ship in transit.
fn draw_shrouds(time: Res<Time>, ships: Query<&ShipBody, With<Shrouded>>, mut gizmos: Gizmos) {
    let pulse = 0.35 + 0.25 * (time.elapsed_secs() * 6.0).sin();
    for body in &ships {
        let radius = body.radius() * 1.35;
        gizmos.circle_2d(body.state.pos, radius, Color::srgba(0.55, 0.85, 1.0, pulse));
        gizmos.circle_2d(
            body.state.pos,
            radius * 1.12,
            Color::srgba(0.55, 0.85, 1.0, pulse * 0.4),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transit_moves_at_its_speed_and_arrives() {
        let mut transit = Transit::new(Vec2::new(-3000.0, 50.0), Vec2::new(-1000.0, 50.0), false);
        assert!((transit.duration - 2000.0 / SPEED).abs() < 1e-4);
        transit.elapsed = transit.duration * 0.5;
        let (half, arrived) = transit.position();
        assert!(!arrived && (half.x + 2000.0).abs() < 1e-3);
        transit.elapsed = transit.duration + 1.0;
        assert_eq!(transit.position(), (Vec2::new(-1000.0, 50.0), true));
        assert!(transit.direction().x > 0.99, "flying in from the left");
    }
}
