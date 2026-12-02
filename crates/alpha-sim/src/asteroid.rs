//! Asteroids: angular rocks that break apart under fire and give up ore.
//!
//! A rock is a convex polygon with hit points and a store of ore, both
//! proportional to its area. Taking enough damage breaks a piece off: the
//! rock is cut by a line near where it was hit, so the pieces are exact parts
//! of the original. A big rock only loses a small splinter at a time, a
//! middling one breaks nearer to halves. A rock already as small as a chunk
//! drops its ore instead.
//!
//! Every hit adds to what the rock has taken and to what the weapon would let
//! survive of its ore (damage times the weapon's mining efficiency). Pieces
//! inherit a share of that history, so the ore a chunk holds is its store
//! times the damage-weighted mean efficiency of everything that cracked its
//! lineage: a cannon (efficiency 0) leaves dust and a cutter leaves most.

use crate::rng::Rng;
use glam::Vec2;
use std::f32::consts::TAU;

/// The numbers that shape rocks. Placeholders until mining is tuned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AsteroidRules {
    /// Hit points per unit of area.
    pub health_per_area: f32,
    /// Ore units per unit of area.
    pub ore_per_area: f32,
    /// A rock this small drops its ore instead of breaking.
    pub chunk_area: f32,
    /// From this area up, rocks lose only the smallest splinters.
    pub big_area: f32,
    /// Share of its area a breaking rock loses, as `[biggest, smallest]`: a
    /// rock of `big_area` or more loses the first, one near `chunk_area` the
    /// second.
    pub break_share: [f32; 2],
    /// Speed pieces fly apart at.
    pub scatter_speed: f32,
}

impl Default for AsteroidRules {
    fn default() -> Self {
        Self {
            health_per_area: 0.05,
            ore_per_area: 0.01,
            chunk_area: 450.0,
            big_area: 6000.0,
            break_share: [0.12, 0.5],
            scatter_speed: 25.0,
        }
    }
}

/// Ore floating free, ready to be picked up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chunk {
    pub pos: Vec2,
    pub vel: Vec2,
    pub ore: f32,
}

/// What a rock became when it took enough damage.
#[derive(Debug, Clone, PartialEq)]
pub enum Broken {
    /// A piece broke off: what is left of the rock, and the piece.
    Split {
        remnant: Box<Asteroid>,
        splinter: Box<Asteroid>,
    },
    Chunk(Chunk),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Asteroid {
    pub pos: Vec2,
    pub vel: Vec2,
    pub angle: f32,
    pub spin: f32,
    /// Convex outline, counter-clockwise, centred on the rock's centroid.
    pub shape: Vec<Vec2>,
    pub area: f32,
    /// Distance from the centre to the farthest corner.
    pub bound: f32,
    /// Damage until the next break.
    pub health: f32,
    /// Share of the area the next break takes off.
    cut: f32,
    /// Ore the rock holds, before anything is lost to the weapons.
    pub ore: f32,
    /// Damage this rock and its ancestors took, and the share of it that
    /// spared ore (damage times efficiency).
    taken: f32,
    kept: f32,
}

/// Convex hull, counter-clockwise (Andrew's monotone chain).
/// <https://en.wikipedia.org/wiki/Convex_hull_algorithms#Algorithms>
fn convex_hull(mut points: Vec<Vec2>) -> Vec<Vec2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    let mut hull: Vec<Vec2> = Vec::new();
    for pass in 0..2 {
        let start = hull.len();
        for &point in &points {
            while hull.len() >= start + 2
                && cross(hull[hull.len() - 2], hull[hull.len() - 1], point) <= 0.0
            {
                hull.pop();
            }
            hull.push(point);
        }
        hull.pop();
        if pass == 0 {
            points.reverse();
        }
    }
    hull
}

/// Area and centroid of a simple polygon.
fn area_and_centroid(polygon: &[Vec2]) -> (f32, Vec2) {
    let mut area = 0.0;
    let mut centroid = Vec2::ZERO;
    for (index, &a) in polygon.iter().enumerate() {
        let b = polygon[(index + 1) % polygon.len()];
        let cross = a.perp_dot(b);
        area += cross;
        centroid += (a + b) * cross;
    }
    if area.abs() <= f32::EPSILON {
        return (0.0, polygon.first().copied().unwrap_or(Vec2::ZERO));
    }
    (area * 0.5, centroid / (3.0 * area))
}

/// The part of a convex polygon on one side of the line `normal . p = offset`:
/// the side where `normal . p >= offset` when `above`, else the other.
fn clip(polygon: &[Vec2], normal: Vec2, offset: f32, above: bool) -> Vec<Vec2> {
    let side = |p: Vec2| {
        let value = normal.dot(p) - offset;
        if above { value } else { -value }
    };
    let mut out = Vec::new();
    for (index, &a) in polygon.iter().enumerate() {
        let b = polygon[(index + 1) % polygon.len()];
        let (sa, sb) = (side(a), side(b));
        if sa >= 0.0 {
            out.push(a);
        }
        if (sa >= 0.0) != (sb >= 0.0) {
            out.push(a + (b - a) * (sa / (sa - sb)));
        }
    }
    out
}

impl Asteroid {
    /// A rock of about `radius`, an irregular convex shape.
    #[must_use]
    pub fn random(pos: Vec2, vel: Vec2, radius: f32, rules: &AsteroidRules, rng: &mut Rng) -> Self {
        let stretch = rng.range(0.75, 1.3);
        let points = (0..10)
            .map(|_| {
                let direction = Vec2::from_angle(rng.f32() * TAU);
                direction * rng.range(0.55, 1.0) * radius * Vec2::new(stretch, 1.0 / stretch)
            })
            .collect();
        let shape = convex_hull(points);
        let (area, centroid) = area_and_centroid(&shape);
        let shape: Vec<Vec2> = shape.iter().map(|point| *point - centroid).collect();
        Self::from_shape(
            pos + centroid,
            vel,
            rng.f32() * TAU,
            rng.symmetric(0.3),
            shape,
            area * rules.ore_per_area,
            (0.0, 0.0),
            rules,
            rng,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_shape(
        pos: Vec2,
        vel: Vec2,
        angle: f32,
        spin: f32,
        shape: Vec<Vec2>,
        ore: f32,
        (taken, kept): (f32, f32),
        rules: &AsteroidRules,
        rng: &mut Rng,
    ) -> Self {
        let (area, _) = area_and_centroid(&shape);
        let bound = shape.iter().map(|point| point.length()).fold(0.0, f32::max);
        // Rocks as small as a chunk are not cut any more: breaking one drops
        // its ore, and all of it counts.
        let cut = if area <= rules.chunk_area {
            1.0
        } else {
            let big = ((area - rules.chunk_area) / (rules.big_area - rules.chunk_area).max(1.0))
                .clamp(0.0, 1.0);
            let [biggest, smallest] = rules.break_share;
            ((smallest + (biggest - smallest) * big) * rng.range(0.7, 1.3)).clamp(0.04, 0.6)
        };
        Self {
            pos,
            vel,
            angle,
            spin,
            shape,
            area,
            bound,
            health: area * cut * rules.health_per_area,
            cut,
            ore,
            taken,
            kept,
        }
    }

    /// Mass at `density` per unit of area, and the moment of inertia of a disc
    /// of that mass and the rock's bounding radius.
    #[must_use]
    pub fn mass_and_inertia(&self, density: f32) -> (f32, f32) {
        let mass = self.area * density;
        (mass, 0.5 * mass * self.bound * self.bound)
    }

    /// Move and turn for `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        self.pos += self.vel * dt;
        self.angle += self.spin * dt;
    }

    /// The outline in world space.
    pub fn world_shape(&self) -> impl Iterator<Item = Vec2> + '_ {
        let turn = Vec2::from_angle(self.angle);
        self.shape
            .iter()
            .map(move |point| self.pos + turn.rotate(*point))
    }

    /// Share of the ore that survives what hit this lineage so far; 0 before
    /// any hit.
    #[must_use]
    pub fn retention(&self) -> f32 {
        if self.taken > 0.0 {
            self.kept / self.taken
        } else {
            0.0
        }
    }

    /// The first entry of the segment `from -> to` into the rock grown by
    /// `inflate`, as the fraction along it and the point. A segment that
    /// starts inside gives `(0, from)`.
    #[must_use]
    pub fn segment_entry(&self, from: Vec2, to: Vec2, inflate: f32) -> Option<(f32, Vec2)> {
        let turn = Vec2::from_angle(-self.angle);
        let start = turn.rotate(from - self.pos);
        let delta = turn.rotate(to - self.pos) - start;
        // Cyrus-Beck clipping against the outline's half-planes.
        // <https://en.wikipedia.org/wiki/Cyrus%E2%80%93Beck_algorithm>
        let (mut enter, mut leave) = (0.0_f32, 1.0_f32);
        for (index, &a) in self.shape.iter().enumerate() {
            let b = self.shape[(index + 1) % self.shape.len()];
            let edge = b - a;
            let normal = Vec2::new(edge.y, -edge.x).normalize_or_zero();
            let distance = normal.dot(start - a) - inflate;
            let speed = normal.dot(delta);
            if speed.abs() <= f32::EPSILON {
                if distance > 0.0 {
                    return None;
                }
            } else {
                let t = -distance / speed;
                if speed < 0.0 {
                    enter = enter.max(t);
                } else {
                    leave = leave.min(t);
                }
                if enter > leave {
                    return None;
                }
            }
        }
        Some((enter, from + (to - from) * enter))
    }

    /// Take a hit of `damage` at the world `point` from a weapon of mining
    /// `efficiency` (0 to 1). Returns what the rock became if the hit broke
    /// it.
    pub fn hit(
        &mut self,
        damage: f32,
        efficiency: f32,
        point: Vec2,
        rules: &AsteroidRules,
        rng: &mut Rng,
    ) -> Option<Broken> {
        let damage = damage.max(0.0);
        self.taken += damage;
        self.kept += damage * efficiency.clamp(0.0, 1.0);
        self.health -= damage;
        if self.health > 0.0 {
            return None;
        }
        if self.area <= rules.chunk_area {
            let away = Vec2::from_angle(rng.f32() * TAU) * rules.scatter_speed * 0.5;
            return Some(Broken::Chunk(Chunk {
                pos: self.pos,
                vel: self.vel + away,
                ore: self.ore * self.retention(),
            }));
        }

        // Cut near where it was hit, with the line a little askew, so the
        // piece that comes away is a corner or an edge of the rock.
        let local = Vec2::from_angle(-self.angle).rotate(point - self.pos);
        let toward = if local.length_squared() > 1e-4 {
            local.normalize()
        } else {
            Vec2::from_angle(rng.f32() * TAU)
        };
        let normal = Vec2::from_angle(rng.symmetric(0.35)).rotate(toward);
        let target = self.area * self.cut;
        let projections = self.shape.iter().map(|corner| normal.dot(*corner));
        let (mut low, mut high) = projections.fold((f32::MAX, f32::MIN), |(low, high), value| {
            (low.min(value), high.max(value))
        });
        for _ in 0..32 {
            let middle = low.midpoint(high);
            let (above, _) = area_and_centroid(&clip(&self.shape, normal, middle, true));
            if above > target {
                low = middle;
            } else {
                high = middle;
            }
        }
        let offset = low.midpoint(high);
        let cap = clip(&self.shape, normal, offset, true);
        let rest = clip(&self.shape, normal, offset, false);
        if cap.len() < 3 || rest.len() < 3 {
            // A degenerate cut: the rock just crumbles to ore, as a chunk does.
            return Some(Broken::Chunk(Chunk {
                pos: self.pos,
                vel: self.vel,
                ore: self.ore * self.retention(),
            }));
        }

        let turn = Vec2::from_angle(self.angle);
        let piece = |polygon: Vec<Vec2>, push: Vec2, rng: &mut Rng| {
            let (area, centroid) = area_and_centroid(&polygon);
            let share = area / self.area;
            let outline = polygon.iter().map(|corner| *corner - centroid).collect();
            Self::from_shape(
                self.pos + turn.rotate(centroid),
                self.vel + push,
                self.angle,
                self.spin + rng.symmetric(0.3),
                outline,
                self.ore * share,
                (self.taken * share, self.kept * share),
                rules,
                rng,
            )
        };
        let away = turn.rotate(normal);
        let splinter = piece(cap, away * rules.scatter_speed, rng);
        let remnant = piece(rest, -away * rules.scatter_speed * 0.15, rng);
        Some(Broken::Split {
            remnant: Box::new(remnant),
            splinter: Box::new(splinter),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rock(radius: f32, rules: &AsteroidRules, rng: &mut Rng) -> Asteroid {
        Asteroid::random(Vec2::new(100.0, 50.0), Vec2::ZERO, radius, rules, rng)
    }

    /// Whether `point` is inside, or within `slack` of, a convex polygon.
    fn inside(polygon: &[Vec2], point: Vec2, slack: f32) -> bool {
        (0..polygon.len()).all(|index| {
            let (a, b) = (polygon[index], polygon[(index + 1) % polygon.len()]);
            (b - a).perp_dot(point - a) >= -slack * (b - a).length()
        })
    }

    /// Shoot `rock` with hits of `damage` and `efficiency` until nothing is
    /// left, returning the ore in all chunks.
    fn crack(rock: Asteroid, damage: f32, efficiency: f32, rules: &AsteroidRules) -> f32 {
        let mut rng = Rng::new(3);
        let mut rocks = vec![rock];
        let mut ore = 0.0;
        while let Some(mut rock) = rocks.pop() {
            let at = rock.pos;
            match rock.hit(damage, efficiency, at, rules, &mut rng) {
                None => rocks.push(rock),
                Some(Broken::Split { remnant, splinter }) => {
                    rocks.push(*remnant);
                    rocks.push(*splinter);
                }
                Some(Broken::Chunk(chunk)) => ore += chunk.ore,
            }
        }
        ore
    }

    #[test]
    fn rocks_are_angular_convex_shapes() {
        let rules = AsteroidRules::default();
        let mut rng = Rng::new(5);
        for _ in 0..50 {
            let rock = rock(40.0, &rules, &mut rng);
            assert!((3..=10).contains(&rock.shape.len()), "{}", rock.shape.len());
            assert!(rock.area > 0.0 && rock.bound > 0.0);
            let corners: Vec<Vec2> = rock.shape.clone();
            assert!(
                (0..corners.len()).all(|i| {
                    let (a, b, c) = (
                        corners[i],
                        corners[(i + 1) % corners.len()],
                        corners[(i + 2) % corners.len()],
                    );
                    (b - a).perp_dot(c - b) > 0.0
                }),
                "not strictly convex and counter-clockwise"
            );
        }
    }

    #[test]
    fn a_broken_piece_is_part_of_the_original_and_nothing_is_lost() {
        let rules = AsteroidRules::default();
        let mut rng = Rng::new(9);
        for _ in 0..50 {
            let mut big = rock(55.0, &rules, &mut rng);
            let outline: Vec<Vec2> = big.world_shape().collect();
            let (area, ore) = (big.area, big.ore);
            let at = big.pos + Vec2::new(20.0, 5.0);
            let Some(Broken::Split { remnant, splinter }) =
                big.hit(big.health, 1.0, at, &rules, &mut rng)
            else {
                panic!("a big rock breaks into pieces");
            };
            for piece in [&remnant, &splinter] {
                assert!(
                    piece
                        .world_shape()
                        .all(|corner| inside(&outline, corner, 0.01)),
                    "a piece sticks out of the rock it came from"
                );
            }
            assert!((remnant.area + splinter.area - area).abs() < 0.01 * area);
            assert!((remnant.ore + splinter.ore - ore).abs() < 1e-3 * ore.max(1.0));
        }
    }

    #[test]
    fn a_big_rock_loses_a_small_splinter_and_a_middling_one_nearer_to_half() {
        let rules = AsteroidRules::default();
        let mut rng = Rng::new(11);
        let mean_share = |radius: f32, rng: &mut Rng| {
            let mut total = 0.0;
            for _ in 0..100 {
                let mut rock = rock(radius, &rules, rng);
                let at = rock.pos + Vec2::new(radius * 0.5, 0.0);
                let Some(Broken::Split { splinter, .. }) =
                    rock.hit(rock.health, 1.0, at, &rules, rng)
                else {
                    panic!("breaks");
                };
                total += splinter.area / rock.area;
            }
            total / 100.0
        };
        let big = mean_share(70.0, &mut rng);
        let middling = mean_share(32.0, &mut rng);
        assert!(big < 0.2, "a big rock lost {big:.2} of itself");
        assert!(middling > 0.3, "a middling rock lost only {middling:.2}");
    }

    #[test]
    fn a_cutter_keeps_more_ore_than_a_cannon_and_a_cannon_keeps_none() {
        let rules = AsteroidRules::default();
        let mut rng = Rng::new(2);
        let make = |rng: &mut Rng| rock(45.0, &rules, rng);
        let start = make(&mut rng);
        let total = start.ore;
        let cutter = crack(start.clone(), 1.0e6, 0.8, &rules);
        let mixed = crack(start.clone(), 1.0e6, 0.4, &rules);
        let cannon = crack(start, 1.0e6, 0.0, &rules);
        assert!(
            (cutter - 0.8 * total).abs() < 1e-3 * total,
            "{cutter} of {total}"
        );
        assert!((mixed - 0.4 * total).abs() < 1e-3 * total);
        assert_eq!(cannon, 0.0);
    }

    #[test]
    fn a_rock_shot_half_by_each_weapon_keeps_the_mean_of_the_two() {
        let rules = AsteroidRules::default();
        let mut rng = Rng::new(1);
        let mut small = rock(10.0, &rules, &mut rng);
        assert!(small.area <= rules.chunk_area);
        let (half, at) = (small.health / 2.0, small.pos);
        assert!(small.hit(half, 0.8, at, &rules, &mut rng).is_none());
        let Some(Broken::Chunk(chunk)) = small.hit(half + 0.01, 0.0, at, &rules, &mut rng) else {
            panic!("a small rock drops a chunk");
        };
        assert!(
            (chunk.ore - small.ore * 0.4).abs() < 0.01 * small.ore,
            "{}",
            chunk.ore
        );
    }

    #[test]
    fn a_segment_enters_the_outline_not_the_bounding_circle() {
        let rules = AsteroidRules::default();
        let mut rng = Rng::new(4);
        let mut rock = rock(40.0, &rules, &mut rng);
        rock.pos = Vec2::ZERO;
        rock.angle = 0.0;
        // Straight at the centre from far away: it enters at the outline.
        let (t, point) = rock
            .segment_entry(Vec2::new(-200.0, 0.0), Vec2::new(0.0, 0.0), 0.0)
            .expect("hits");
        assert!(t > 0.0 && t < 1.0);
        assert!(point.x > -rock.bound - 1e-3 && point.x < 0.0, "{point}");
        // A line well clear of it misses, and one that starts inside is at 0.
        assert!(
            rock.segment_entry(Vec2::new(-200.0, 300.0), Vec2::new(200.0, 300.0), 0.0)
                .is_none()
        );
        assert_eq!(
            rock.segment_entry(Vec2::ZERO, Vec2::X, 0.0)
                .map(|hit| hit.0),
            Some(0.0)
        );
        // Growing it by the projectile's radius catches a near miss.
        let miss = Vec2::new(-200.0, rock.bound + 1.0);
        let past = Vec2::new(200.0, rock.bound + 1.0);
        assert!(rock.segment_entry(miss, past, 0.0).is_none());
        assert!(rock.segment_entry(miss, past, 5.0).is_some());
    }
}
