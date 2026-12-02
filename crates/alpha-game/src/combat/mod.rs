//! Firing, projectile flight, swept collision and damage application.
//!
//! Hits use a swept segment test from the projectile's previous position, so a
//! fast shot cannot tunnel through a hull at 60 Hz. Projectiles hit every ship
//! except their owner, including allies. A hit is queued as a
//! [`ProjectileImpact`] and applied in deterministic spawn order.
//!
//! * [`fire`] — fire control (what to shoot and when) and weapon firing.
//! * [`projectiles`] — projectile guidance, the swept step and impact damage.
//! * [`outcome`] — the death and victory checks.
//! * [`collisions`] — ship-vs-ship contacts.
//!
//! The targeting geometry in this module ([`hull_targets`],
//! [`earliest_ship_hit`]) is shared by firing and projectile stepping.

use alpha_sim::collision::{HullShape, segment_circle_entry, segment_hull_entry};
use alpha_sim::combat::{Projectile, ProjectileSpec};
use alpha_sim::damage::DamageType;
use alpha_sim::rng::Rng;
use bevy::prelude::*;

use crate::ship::{Health, ShipBody, Team};
use crate::state::playing;

pub mod collisions;
mod fire;
pub mod mining;
mod outcome;
mod projectiles;

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SimRng>()
            .init_resource::<ProjectileIds>()
            .init_resource::<mining::OreHaul>()
            .add_message::<mining::RockImpact>()
            .add_message::<ProjectileImpact>()
            .add_systems(
                FixedUpdate,
                (
                    crate::combat::collisions::ship_collisions
                        .after(crate::ship::flight::step_ships),
                    fire::fire_control,
                    fire::fire_weapons,
                    fire::resolve_hitscans,
                    projectiles::step_bullets,
                    projectiles::apply_impacts,
                    mining::apply_rock_impacts,
                    mining::feed_stream,
                    mining::pull_chunks,
                    mining::drift,
                    mining::collect_chunks,
                    outcome::check_outcome,
                )
                    .chain()
                    .run_if(playing),
            )
            .add_systems(
                RunFixedMainLoop,
                projectiles::interpolate_bullets
                    .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
            );
    }
}

/// Seeded once per arena spawn (see `ship::arena::spawn_arena`). Keeping it in a
/// resource rather than using thread-local randomness keeps the sim replayable.
#[derive(Resource)]
pub struct SimRng(pub Rng);

impl Default for SimRng {
    fn default() -> Self {
        Self(Rng::new(0xA1FA_51A1))
    }
}

#[derive(Resource, Default)]
struct ProjectileIds(u64);

impl ProjectileIds {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(1);
        self.0
    }
}

#[derive(Component, Debug)]
pub struct Bullet {
    pub projectile: Projectile,
    pub prev: Vec2,
    pub owner: Entity,
    pub team: Team,
    pub order: u64,
    pub selected_target: Option<Entity>,
    pub target: Option<Entity>,
    pub seeker_failed: bool,
}

#[derive(Component, Debug)]
struct Hitscan {
    owner: Entity,
    team: Team,
    from: Vec2,
    direction: Vec2,
    range: f32,
    damage: f32,
    damage_type: DamageType,
    projectile: ProjectileSpec,
    order: u64,
}

#[derive(Message, Debug, Clone)]
pub struct ProjectileImpact {
    /// Monotonic shot id. Impacts are applied in this order.
    pub order: u64,
    pub target: Entity,
    pub point: Vec2,
    pub damage: f32,
    pub damage_type: DamageType,
    pub impulse: Vec2,
    /// World-space direction the hit travels in, for crossing the armour
    /// regions behind the struck one. Zero for a hit with no path.
    pub direction: Vec2,
    /// Armour penetration multiplier of this hit.
    pub penetration: f32,
}

type ShipQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ShipBody,
        &'static Team,
        Option<&'static Health>,
    ),
    Without<crate::ship::Shrouded>,
>;

/// A ship as a projectile target: entity, position, heading, hull, velocity,
/// whether it is already destroyed, and the radius of its shield while that is
/// up. A raised shield is what a shot meets first, not the hull behind it.
type HullTarget<'a> = (Entity, Vec2, f32, &'a HullShape, Vec2, bool, Option<f32>);

fn hull_targets<'a>(ships: &'a ShipQuery) -> impl Iterator<Item = HullTarget<'a>> + 'a {
    ships.iter().map(|(entity, body, _, health)| {
        (
            entity,
            body.state.pos,
            body.state.heading,
            &body.hull,
            body.state.vel,
            health.is_some_and(|health| health.is_destroyed()),
            health
                .and_then(|health| health.shield.as_ref())
                .filter(|shield| shield.is_up())
                .map(|_| crate::ship::shield_radius(&body.hull)),
        )
    })
}

/// The point of a circle closest to `point`: `point` itself when it is inside.
fn circle_closest_point(point: Vec2, center: Vec2, radius: f32) -> Vec2 {
    let offset = point - center;
    if offset.length_squared() <= radius * radius {
        point
    } else {
        center + offset.normalize_or_zero() * radius
    }
}

/// The first hull (or raised shield) the segment enters, skipping its owner.
/// `inflate` is the projectile's radius.
fn earliest_ship_hit<'a>(
    from: Vec2,
    to: Vec2,
    owner: Entity,
    inflate: f32,
    ships: impl Iterator<Item = HullTarget<'a>>,
) -> Option<(f32, Entity, Vec2, Vec2)> {
    let mut best: Option<(f32, Entity, Vec2, Vec2)> = None;
    for (entity, position, heading, hull, velocity, destroyed, shield) in ships {
        if entity == owner || destroyed {
            continue;
        }
        let entry = match shield {
            Some(radius) => segment_circle_entry(from, to, position, radius + inflate),
            None => segment_hull_entry(from, to, position, heading, hull, inflate),
        };
        let Some((t, point)) = entry else {
            continue;
        };
        let replace = best.is_none_or(|(best_t, best_entity, _, _)| {
            t < best_t - 1e-6
                || ((t - best_t).abs() <= 1e-6 && entity.to_bits() < best_entity.to_bits())
        });
        if replace {
            best = Some((t, entity, point, velocity));
        }
    }
    best
}

fn earliest_rocket_hit(
    from: Vec2,
    to: Vec2,
    owner_team: Team,
    extra_radius: f32,
    rockets: impl Iterator<Item = (Entity, Vec2, f32, Team)>,
) -> Option<(f32, Entity)> {
    let mut best: Option<(f32, Entity)> = None;
    for (entity, position, radius, team) in rockets {
        if team == owner_team {
            continue;
        }
        let Some((t, _)) = segment_circle_entry(from, to, position, radius + extra_radius) else {
            continue;
        };
        let replace = best.is_none_or(|(best_t, best_entity)| {
            t < best_t - 1e-6
                || ((t - best_t).abs() <= 1e-6 && entity.to_bits() < best_entity.to_bits())
        });
        if replace {
            best = Some((t, entity));
        }
    }
    best
}

/// No friendly hull other than the shooter's lies on the line before `to`.
fn line_is_clear(entity: Entity, team: Team, from: Vec2, to: Vec2, ships: &ShipQuery) -> bool {
    ships
        .iter()
        .filter(|(other, _, other_team, health)| {
            *other != entity
                && **other_team == team
                && health.is_none_or(|health| !health.is_destroyed())
        })
        .all(|(_, body, _, _)| {
            segment_hull_entry(
                from,
                to,
                body.state.pos,
                body.state.heading,
                &body.hull,
                0.0,
            )
            .is_none_or(|(t, _)| t >= 1.0 - 1e-4)
        })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friendly_fire_hits_the_nearest_ship_except_the_owner() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let owner = app.world_mut().spawn_empty().id();
        let ally = app.world_mut().spawn_empty().id();
        let enemy = app.world_mut().spawn_empty().id();
        let hull = crate::ship::tests::square_hull(4.0);
        let ships = vec![
            (owner, Vec2::ZERO, 0.0, &hull, Vec2::ZERO, false, None),
            (
                ally,
                Vec2::new(10.0, 0.0),
                0.0,
                &hull,
                Vec2::ZERO,
                false,
                None,
            ),
            (
                enemy,
                Vec2::new(20.0, 0.0),
                0.0,
                &hull,
                Vec2::ZERO,
                false,
                None,
            ),
        ];
        let hit = earliest_ship_hit(
            Vec2::new(-10.0, 0.0),
            Vec2::new(30.0, 0.0),
            owner,
            0.0,
            ships.into_iter(),
        )
        .expect("the ray hits something");
        assert_eq!(hit.1, ally, "friendly fire should hit the nearest ally");
    }

    #[test]
    fn a_raised_shield_is_hit_before_the_hull_and_a_lowered_one_is_not() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let target = app.world_mut().spawn_empty().id();
        let hull = crate::ship::tests::square_hull(10.0);
        let radius = crate::ship::shield_radius(&hull);
        let hit = |shield: Option<f32>| {
            earliest_ship_hit(
                Vec2::new(-100.0, 0.0),
                Vec2::new(100.0, 0.0),
                Entity::PLACEHOLDER,
                0.0,
                std::iter::once((target, Vec2::ZERO, 0.0, &hull, Vec2::ZERO, false, shield)),
            )
            .expect("the ray crosses the ship")
        };
        let (_, _, point, _) = hit(Some(radius));
        // The bubble reaches past the corner of the hull, so the ray meets it
        // at its own radius, not at the hull's edge.
        assert!((point.x + radius).abs() < 1e-3, "{point}");
        let (_, _, point, _) = hit(None);
        assert!((point.x + 10.0).abs() < 1e-3, "{point}");
        assert!(radius > hull.bound());
    }

    #[test]
    fn a_blast_outside_a_shield_reaches_its_surface_and_one_inside_stays_put() {
        let center = Vec2::new(10.0, 0.0);
        let outside = circle_closest_point(Vec2::new(60.0, 0.0), center, 20.0);
        assert!(outside.distance(Vec2::new(30.0, 0.0)) < 1e-4);
        let inside = Vec2::new(15.0, 2.0);
        assert_eq!(circle_closest_point(inside, center, 20.0), inside);
    }

    #[test]
    fn hitscan_pd_picks_the_earliest_hostile_rocket() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let friendly = app.world_mut().spawn_empty().id();
        let near = app.world_mut().spawn_empty().id();
        let far = app.world_mut().spawn_empty().id();
        let rockets = vec![
            (friendly, Vec2::new(10.0, 0.0), 2.0, Team::Player),
            (far, Vec2::new(80.0, 0.0), 2.0, Team::Hostile),
            (near, Vec2::new(40.0, 0.0), 2.0, Team::Hostile),
        ];
        let hit = earliest_rocket_hit(
            Vec2::ZERO,
            Vec2::new(200.0, 0.0),
            Team::Player,
            0.0,
            rockets.into_iter(),
        )
        .expect("a hostile rocket is on the line");
        assert_eq!(hit.1, near, "nearest hostile rocket wins");
    }

    #[test]
    #[ignore = "manual performance budget check"]
    fn projectile_sweep_benchmark() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        let hull = crate::ship::tests::square_hull(8.0);
        let mut ships = Vec::new();
        for index in 0_u16..40 {
            let entity = app.world_mut().spawn_empty().id();
            let x = f32::from(index % 8) * 100.0;
            let y = f32::from(index / 8) * 100.0;
            ships.push((entity, Vec2::new(x, y), 0.3, &hull, Vec2::ZERO, false, None));
        }
        let start = std::time::Instant::now();
        let mut hits = 0;
        for index in 0_u16..500 {
            let from = Vec2::new(f32::from(index % 20) * 20.0, -100.0);
            let to = from + Vec2::new(0.0, 1200.0);
            if earliest_ship_hit(from, to, Entity::PLACEHOLDER, 0.0, ships.iter().copied())
                .is_some()
            {
                hits += 1;
            }
        }
        println!(
            "projectile sweep benchmark: 500 rays x 40 ships in {:?} ({hits} hits)",
            start.elapsed()
        );
    }
}
