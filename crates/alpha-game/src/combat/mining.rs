//! Asteroids in the arena: rocks that weapons crack, and the ore they drop.
//!
//! The rules are in [`alpha_sim::asteroid`]. This module holds them in
//! entities. Projectile and beam sweeps report a hit on a rock as a
//! [`RockImpact`]; [`apply_rock_impacts`] applies them in shot order, and a
//! rock that breaks becomes smaller rocks or an ore chunk. A player-side ship
//! that flies over a chunk collects it into the [`OreHaul`].

use alpha_content::defs::{AsteroidFieldDef, MiningRulesDef};
use alpha_sim::asteroid::{Asteroid, AsteroidRules, Broken, Chunk};
use alpha_sim::rng::Rng;
use bevy::prelude::*;

use super::SimRng;
use crate::content::CombatRules;
use crate::ship::arena::Arena;
use crate::ship::{ShipBody, ShipSystems, Team};

/// Radius a chunk is drawn and picked up with.
const CHUNK_RADIUS: f32 = 6.0;
/// Rocks start at least this far from the arena's centre, where the player
/// starts.
const CLEAR_START: f32 = 300.0;
/// How far past the arena's edge a rock goes before it is dropped, and (half
/// of it) how far outside it a new one appears.
const STREAM_MARGIN: f32 = 200.0;
/// A rock's speed varies by this share around the stream's, and a little
/// sideways.
const SPEED_SPREAD: f32 = 0.15;
const SIDEWAYS_SPREAD: f32 = 3.0;

/// The rock rules the simulation core takes, from the content's.
#[must_use]
pub fn asteroid_rules(rules: &MiningRulesDef) -> AsteroidRules {
    AsteroidRules {
        health_per_area: rules.health_per_area,
        ore_per_area: rules.ore_per_area,
        chunk_area: rules.chunk_area,
        big_area: rules.big_area,
        break_share: rules.break_share,
        scatter_speed: rules.scatter_speed,
    }
}

fn mining_rules(rules: Option<&CombatRules>) -> MiningRulesDef {
    rules.map_or_else(MiningRulesDef::default, |rules| rules.mining)
}

#[derive(Component, Debug)]
pub struct Rock(pub Asteroid);

#[derive(Component, Debug)]
pub struct OreChunk(pub Chunk);

/// The ore the player's side has collected in this fight.
#[derive(Resource, Debug, Default)]
pub struct OreHaul {
    pub ore: f32,
}

/// The stream of rocks through the arena: where it comes from and how dense
/// it is.
#[derive(Resource, Debug, Clone, Copy)]
pub struct RockStream {
    field: AsteroidFieldDef,
    arena: Vec2,
    rules: AsteroidRules,
}

/// A weapon hit on a rock.
#[derive(Message, Debug, Clone)]
pub struct RockImpact {
    /// The shot's id; impacts are applied in this order.
    pub order: u64,
    pub target: Entity,
    /// World position of the hit.
    pub point: Vec2,
    pub damage: f32,
    /// The weapon's mining efficiency.
    pub efficiency: f32,
}

/// The first rock the segment enters, as (fraction along it, rock, point).
/// `inflate` is the projectile's radius.
pub(super) fn earliest_rock_hit<'a>(
    from: Vec2,
    to: Vec2,
    inflate: f32,
    rocks: impl Iterator<Item = (Entity, &'a Rock)>,
) -> Option<(f32, Entity, Vec2)> {
    let mut best: Option<(f32, Entity, Vec2)> = None;
    for (entity, rock) in rocks {
        let Some((t, point)) = rock.0.segment_entry(from, to, inflate) else {
            continue;
        };
        let replace = best.is_none_or(|(best_t, best_entity, _)| {
            t < best_t - 1e-6
                || ((t - best_t).abs() <= 1e-6 && entity.to_bits() < best_entity.to_bits())
        });
        if replace {
            best = Some((t, entity, point));
        }
    }
    best
}

fn spawn_rock(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    asteroid: Asteroid,
    shade: f32,
) {
    commands.spawn((
        Name::new("rock"),
        Mesh2d(meshes.add(crate::ship::polygon_mesh(std::slice::from_ref(
            &asteroid.shape,
        )))),
        MeshMaterial2d(materials.add(Color::srgb(0.42 * shade, 0.38 * shade, 0.34 * shade))),
        rock_transform(&asteroid),
        Rock(asteroid),
        DespawnOnExit(crate::state::AppState::Combat),
    ));
}

fn rock_transform(asteroid: &Asteroid) -> Transform {
    Transform {
        translation: asteroid.pos.extend(1.0),
        rotation: Quat::from_rotation_z(asteroid.angle),
        ..default()
    }
}

fn spawn_chunk(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    chunk: Chunk,
) {
    commands.spawn((
        Name::new("ore chunk"),
        Mesh2d(meshes.add(Circle::new(CHUNK_RADIUS))),
        MeshMaterial2d(materials.add(Color::srgb(0.95, 0.78, 0.3))),
        Transform::from_translation(chunk.pos.extend(1.5)),
        OreChunk(chunk),
        DespawnOnExit(crate::state::AppState::Combat),
    ));
}

/// A rock drifting with the stream at `pos`.
fn stream_rock(
    rng: &mut Rng,
    field: &AsteroidFieldDef,
    rules: &AsteroidRules,
    pos: Vec2,
) -> Asteroid {
    let flow = Vec2::from(field.flow);
    let sideways = flow.perp().normalize_or_zero();
    let vel = flow * rng.range(1.0 - SPEED_SPREAD, 1.0 + SPEED_SPREAD)
        + sideways * rng.symmetric(SIDEWAYS_SPREAD);
    let radius = rng.range(field.radius[0], field.radius[1]);
    Asteroid::random(pos, vel, radius, rules, rng)
}

/// Fill the arena with a scenario's asteroid field, away from the start, and
/// start the stream that keeps it filled.
pub fn spawn_field(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    rng: &mut Rng,
    arena: Vec2,
    field: &AsteroidFieldDef,
    rules: &AsteroidRules,
) {
    commands.insert_resource(RockStream {
        field: *field,
        arena,
        rules: *rules,
    });
    let half = arena * 0.5;
    for _ in 0..field.count {
        let pos = loop {
            let pos = Vec2::new(rng.symmetric(half.x), rng.symmetric(half.y));
            if pos.length() > CLEAR_START {
                break pos;
            }
        };
        let rock = stream_rock(rng, field, rules, pos);
        let shade = rng.range(0.8, 1.2);
        spawn_rock(commands, meshes, materials, rock, shade);
    }
}

/// New rocks come in upstream, at the rate that keeps the field's density: the
/// number of rocks over the length they cross, times their speed.
pub(super) fn feed_stream(
    mut commands: Commands,
    stream: Option<Res<RockStream>>,
    mut rng: ResMut<SimRng>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let Some(stream) = stream else {
        return;
    };
    let field = &stream.field;
    let flow = Vec2::from(field.flow);
    let along_x = flow.x.abs() >= flow.y.abs();
    let (length, speed) = if along_x {
        (stream.arena.x + 2.0 * STREAM_MARGIN, flow.x.abs())
    } else {
        (stream.arena.y + 2.0 * STREAM_MARGIN, flow.y.abs())
    };
    #[allow(clippy::cast_precision_loss)]
    let rate = field.count as f32 * speed / length;
    if !rng.0.chance(rate * alpha_sim::FIXED_DT) {
        return;
    }
    let half = stream.arena * 0.5;
    let edge = STREAM_MARGIN * 0.5;
    let pos = if along_x {
        Vec2::new(-flow.x.signum() * (half.x + edge), rng.0.symmetric(half.y))
    } else {
        Vec2::new(rng.0.symmetric(half.x), -flow.y.signum() * (half.y + edge))
    };
    let rock = stream_rock(&mut rng.0, field, &stream.rules, pos);
    let shade = rng.0.range(0.8, 1.2);
    spawn_rock(&mut commands, &mut meshes, &mut materials, rock, shade);
}

/// Apply the rock hits of this tick in shot order. A rock that breaks is
/// replaced by what is left of it and the piece that came away, or by a chunk.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_rock_impacts(
    mut commands: Commands,
    mut impacts: MessageReader<RockImpact>,
    mut rocks: Query<&mut Rock>,
    mut rng: ResMut<SimRng>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    rules: Option<Res<CombatRules>>,
) {
    let rules = asteroid_rules(&mining_rules(rules.as_deref()));
    let mut ordered: Vec<RockImpact> = impacts.read().cloned().collect();
    ordered.sort_by_key(|impact| (impact.order, impact.target.to_bits()));
    // A despawn is deferred, so a rock broken earlier this tick is still in the
    // query; skip it so a second shot cannot break it twice.
    let mut broken_now: Vec<Entity> = Vec::new();
    for impact in ordered {
        if broken_now.contains(&impact.target) {
            continue;
        }
        let Ok(mut rock) = rocks.get_mut(impact.target) else {
            continue;
        };
        let Some(broken) = rock.0.hit(
            impact.damage,
            impact.efficiency,
            impact.point,
            &rules,
            &mut rng.0,
        ) else {
            continue;
        };
        broken_now.push(impact.target);
        commands.entity(impact.target).try_despawn();
        match broken {
            Broken::Split { remnant, splinter } => {
                for piece in [*remnant, *splinter] {
                    let shade = rng.0.range(0.8, 1.2);
                    spawn_rock(&mut commands, &mut meshes, &mut materials, piece, shade);
                }
            }
            Broken::Chunk(chunk) => {
                if chunk.ore > 0.0 {
                    spawn_chunk(&mut commands, &mut meshes, &mut materials, chunk);
                }
            }
        }
    }
}

/// Rocks and chunks drift. Rocks that have left the arena downstream are
/// dropped; chunks that leave it are lost.
pub(super) fn drift(
    mut commands: Commands,
    arena: Option<Res<Arena>>,
    mut rocks: Query<(Entity, &mut Rock, &mut Transform), Without<OreChunk>>,
    mut chunks: Query<(Entity, &mut OreChunk, &mut Transform), Without<Rock>>,
) {
    let dt = alpha_sim::FIXED_DT;
    for (entity, mut rock, mut transform) in &mut rocks {
        rock.0.step(dt);
        *transform = rock_transform(&rock.0);
        if let Some(arena) = &arena {
            let reach = rock.0.bound + STREAM_MARGIN;
            let half = arena.0.half_extents;
            if rock.0.pos.x.abs() > half.x + reach || rock.0.pos.y.abs() > half.y + reach {
                commands.entity(entity).try_despawn();
            }
        }
    }
    for (entity, mut chunk, mut transform) in &mut chunks {
        let vel = chunk.0.vel;
        chunk.0.pos += vel * dt;
        transform.translation = chunk.0.pos.extend(1.5);
        if arena
            .as_ref()
            .is_some_and(|arena| !arena.0.contains(chunk.0.pos, 0.0))
        {
            commands.entity(entity).try_despawn();
        }
    }
}

/// Chunks inside a player-side ship's pull range are drawn towards it: they
/// ease to a speed that rises as they get closer. The nearest ship that
/// reaches a chunk pulls it.
pub(super) fn pull_chunks(
    mut chunks: Query<&mut OreChunk>,
    ships: Query<(&ShipBody, &Team, &ShipSystems)>,
    rules: Option<Res<CombatRules>>,
) {
    let rules = mining_rules(rules.as_deref());
    let pullers: Vec<(Vec2, f32)> = ships
        .iter()
        .filter(|(_, team, _)| **team == Team::Player)
        .map(|(body, _, systems)| (body.state.pos, body.radius() + systems.ore_pull_range()))
        .filter(|(_, reach)| *reach > 0.0)
        .collect();
    if pullers.is_empty() {
        return;
    }
    for mut chunk in &mut chunks {
        let nearest = pullers
            .iter()
            .map(|(pos, reach)| (pos.distance(chunk.0.pos), *pos, *reach))
            .filter(|(distance, _, reach)| distance <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((distance, pos, reach)) = nearest else {
            continue;
        };
        let speed = rules.pull_speed * (1.0 - 0.5 * distance / reach);
        let wanted = (pos - chunk.0.pos).normalize_or_zero() * speed;
        let blend = (rules.pull_ease * alpha_sim::FIXED_DT).min(1.0);
        let vel = chunk.0.vel;
        chunk.0.vel = vel + (wanted - vel) * blend;
    }
}

/// A player-side ship that touches a chunk collects its ore.
pub(super) fn collect_chunks(
    mut commands: Commands,
    mut haul: ResMut<OreHaul>,
    chunks: Query<(Entity, &OreChunk)>,
    ships: Query<(&ShipBody, &Team)>,
) {
    for (entity, chunk) in &chunks {
        let touched = ships.iter().any(|(body, team)| {
            *team == Team::Player
                && body.state.pos.distance(chunk.0.pos) <= body.radius() + CHUNK_RADIUS
        });
        if touched {
            haul.ore += chunk.0.ore;
            info!(
                "collected {:.2} ore ({:.2} in the hold)",
                chunk.0.ore, haul.ore
            );
            commands.entity(entity).try_despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::ShipSystems;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<ColorMaterial>>()
            .init_resource::<SimRng>()
            .init_resource::<OreHaul>()
            .add_message::<RockImpact>()
            .add_systems(
                Update,
                (
                    apply_rock_impacts,
                    feed_stream,
                    pull_chunks,
                    collect_chunks,
                    drift,
                )
                    .chain(),
            );
        app
    }

    fn rock_at(x: f32, radius: f32, seed: u64) -> Asteroid {
        let mut rng = Rng::new(seed);
        Asteroid::random(
            Vec2::new(x, 0.0),
            Vec2::ZERO,
            radius,
            &AsteroidRules::default(),
            &mut rng,
        )
    }

    fn ore_of_chunks(app: &mut App) -> Vec<f32> {
        app.world_mut()
            .query::<&OreChunk>()
            .iter(app.world())
            .map(|chunk| chunk.0.ore)
            .collect()
    }

    fn rocks(app: &mut App) -> Vec<Asteroid> {
        app.world_mut()
            .query::<&Rock>()
            .iter(app.world())
            .map(|rock| rock.0.clone())
            .collect()
    }

    #[test]
    fn a_cutter_and_a_cannon_crack_the_same_rock_and_only_the_cutter_leaves_ore() {
        let mut app = app();
        let cut = rock_at(500.0, 8.0, 1);
        let shot = rock_at(700.0, 8.0, 2);
        let total = cut.ore;
        let mut targets = Vec::new();
        for (asteroid, efficiency, order) in [(cut, 0.85, 1), (shot, 0.0, 2)] {
            let point = asteroid.pos;
            let target = app.world_mut().spawn(Rock(asteroid)).id();
            app.world_mut().write_message(RockImpact {
                order,
                target,
                point,
                damage: 1.0e6,
                efficiency,
            });
            targets.push(target);
        }
        app.update();
        assert!(targets.iter().all(|t| app.world().get_entity(*t).is_err()));
        let ore = ore_of_chunks(&mut app);
        assert_eq!(ore.len(), 1, "the cannon left dust: {ore:?}");
        assert!((ore[0] - 0.85 * total).abs() < 1e-4);
    }

    #[test]
    fn a_big_rock_is_replaced_by_a_remnant_and_a_splinter_that_are_parts_of_it() {
        let mut app = app();
        let big = rock_at(0.0, 60.0, 3);
        let (area, ore, point) = (big.area, big.ore, big.pos + Vec2::new(30.0, 0.0));
        let health = big.health;
        let target = app.world_mut().spawn(Rock(big)).id();
        app.world_mut().write_message(RockImpact {
            order: 1,
            target,
            point,
            damage: health,
            efficiency: 1.0,
        });
        app.update();
        assert!(app.world().get_entity(target).is_err());
        let pieces = rocks(&mut app);
        assert_eq!(pieces.len(), 2);
        let (total_area, total_ore) = pieces
            .iter()
            .fold((0.0, 0.0), |(a, o), piece| (a + piece.area, o + piece.ore));
        assert!((total_area - area).abs() < 0.01 * area);
        assert!((total_ore - ore).abs() < 1e-3 * ore);
        let (big_piece, small_piece) = if pieces[0].area > pieces[1].area {
            (&pieces[0], &pieces[1])
        } else {
            (&pieces[1], &pieces[0])
        };
        assert!(
            small_piece.area < 0.3 * big_piece.area,
            "a big rock only loses a splinter: {} against {}",
            small_piece.area,
            big_piece.area
        );
    }

    #[test]
    fn a_ship_collects_the_chunk_it_flies_over_and_an_enemy_does_not() {
        let mut app = app();
        let chunk = |app: &mut App| {
            app.world_mut().spawn(OreChunk(Chunk {
                pos: Vec2::new(500.0, 0.0),
                vel: Vec2::ZERO,
                ore: 3.0,
            }));
        };
        let ship = |app: &mut App, team: Team, x: f32| {
            app.world_mut().spawn((
                ShipBody {
                    state: alpha_sim::flight::ShipState {
                        pos: Vec2::new(x, 0.0),
                        ..Default::default()
                    },
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    hull: crate::ship::tests::square_hull(10.0),
                    control: alpha_sim::flight::ControlInput::default(),
                },
                team,
            ));
        };
        chunk(&mut app);
        ship(&mut app, Team::Hostile, 500.0);
        app.update();
        assert_eq!(app.world().resource::<OreHaul>().ore, 0.0);
        ship(&mut app, Team::Player, 500.0);
        app.update();
        assert_eq!(app.world().resource::<OreHaul>().ore, 3.0);
        assert_eq!(ore_of_chunks(&mut app), Vec::<f32>::new());
    }

    #[test]
    fn a_salvage_rig_pulls_chunks_in_range_to_the_ship_and_leaves_the_rest() {
        use alpha_content::defs::UtilityEffect::Salvage;
        let mut app = app();
        let chunk_at = |app: &mut App, x: f32| {
            app.world_mut()
                .spawn((
                    OreChunk(Chunk {
                        pos: Vec2::new(x, 0.0),
                        vel: Vec2::ZERO,
                        ore: 1.0,
                    }),
                    Transform::default(),
                ))
                .id()
        };
        let near = chunk_at(&mut app, 200.0);
        let far = chunk_at(&mut app, 900.0);
        let ship = |app: &mut App, pull_range: f32| {
            let systems = ShipSystems {
                modules: vec![crate::ship::tests::utility(
                    "rig",
                    Salvage {
                        bonus: 0.1,
                        pull_range,
                    },
                )],
                ..ShipSystems::default()
            };
            app.world_mut().spawn((
                ShipBody {
                    state: alpha_sim::flight::ShipState::default(),
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    hull: crate::ship::tests::square_hull(10.0),
                    control: alpha_sim::flight::ControlInput::default(),
                },
                Team::Player,
                systems,
            ));
        };
        // Without a rig nothing moves.
        ship(&mut app, 0.0);
        for _ in 0..60 {
            app.update();
        }
        assert_eq!(app.world().get::<OreChunk>(near).unwrap().0.pos.x, 200.0);
        // With one, the chunk in range arrives and is collected; the far one
        // stays where it was.
        ship(&mut app, 300.0);
        for _ in 0..600 {
            app.update();
        }
        assert!(app.world().get_entity(near).is_err(), "collected");
        assert_eq!(app.world().resource::<OreHaul>().ore, 1.0);
        assert_eq!(app.world().get::<OreChunk>(far).unwrap().0.pos.x, 900.0);
    }

    #[test]
    fn the_first_rock_on_the_line_is_the_one_hit() {
        let mut app = app();
        let near = app.world_mut().spawn(Rock(rock_at(100.0, 10.0, 4))).id();
        app.world_mut().spawn(Rock(rock_at(200.0, 10.0, 5)));
        let rocks: Vec<(Entity, &Rock)> = app
            .world_mut()
            .query::<(Entity, &Rock)>()
            .iter(app.world())
            .collect();
        let hit = earliest_rock_hit(Vec2::ZERO, Vec2::new(400.0, 0.0), 0.0, rocks.into_iter())
            .expect("the line crosses rocks");
        assert_eq!(hit.1, near);
        assert!(hit.2.x > 80.0 && hit.2.x < 100.0, "{}", hit.2);
    }

    #[test]
    fn rocks_stream_through_the_arena_in_one_direction() {
        let mut app = app();
        app.insert_resource(Arena(alpha_sim::arena::ArenaBounds {
            half_extents: Vec2::new(1800.0, 1200.0),
            margin: 180.0,
            push: 90.0,
        }));
        let field = AsteroidFieldDef {
            count: 40,
            radius: [22.0, 60.0],
            flow: [-100.0, 0.0],
        };
        app.insert_resource(RockStream {
            field,
            arena: Vec2::new(3600.0, 2400.0),
            rules: AsteroidRules::default(),
        });
        let mut entered_upstream = false;
        let mut crossed = false;
        for _ in 0..4000 {
            app.update();
            for rock in rocks(&mut app) {
                // Nothing lingers past the margin, and all drift downstream.
                assert!(rock.pos.x.abs() <= 1800.0 + rock.bound + STREAM_MARGIN + 5.0);
                assert!(rock.vel.x < -70.0, "{}", rock.vel);
                entered_upstream |= rock.pos.x > 1800.0;
                crossed |= entered_upstream && rock.pos.x < 0.0;
            }
        }
        assert!(entered_upstream, "new rocks come in upstream");
        assert!(crossed, "and cross the arena");
        let count = rocks(&mut app).len();
        assert!((15..=80).contains(&count), "about 40 rocks, got {count}");
    }
}
