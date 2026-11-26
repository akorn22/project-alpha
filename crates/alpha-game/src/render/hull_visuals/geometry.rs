//! Mesh builders for hull visuals: region fills, seams, cracks and the small
//! turret, nozzle and plume shapes shared by every hull.

use alpha_sim::damage::polygon_contains;
use alpha_sim::rng::Rng;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

pub(super) const SEAM_WIDTH: f32 = 0.8;
pub(super) const TRIM_WIDTH: f32 = 1.5;
/// Edges closer than this to the same line count as collinear.
const COLLINEAR_EPS: f32 = 0.25;

/// The average of the polygon's vertices; the middle of a convex region.
#[must_use]
pub(super) fn polygon_centroid(polygon: &[Vec2]) -> Vec2 {
    if polygon.is_empty() {
        return Vec2::ZERO;
    }
    #[allow(clippy::cast_precision_loss)]
    let count = polygon.len() as f32;
    polygon.iter().copied().sum::<Vec2>() / count
}

pub(crate) fn mesh_from(
    positions: Vec<[f32; 3]>,
    colors: Option<Vec<[f32; 4]>>,
    indices: Vec<u32>,
) -> Mesh {
    let count = positions.len();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; count])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 0.0]; count])
    .with_inserted_indices(Indices::U32(indices));
    if let Some(colors) = colors {
        mesh = mesh.with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    }
    mesh
}

/// A convex counter-clockwise polygon as a fan from its middle, shaded from
/// `center` to `edge`.
#[must_use]
pub(super) fn fill_mesh(polygon: &[Vec2], center: Color, edge: Color) -> Mesh {
    let middle = polygon_centroid(polygon);
    let mut positions = vec![[middle.x, middle.y, 0.0]];
    let mut colors = vec![center.to_linear().to_f32_array()];
    for point in polygon {
        positions.push([point.x, point.y, 0.0]);
        colors.push(edge.to_linear().to_f32_array());
    }
    let count = u32::try_from(polygon.len()).unwrap_or(0);
    let mut indices = Vec::new();
    for corner in 0..count {
        indices.extend([0, 1 + corner, 1 + (corner + 1) % count]);
    }
    mesh_from(positions, Some(colors), indices)
}

/// Thin quads along `segments`, each a little longer at both ends so
/// neighbouring strips join without a gap.
#[must_use]
pub fn strip_mesh(segments: &[(Vec2, Vec2)], width: f32) -> Mesh {
    let half = width * 0.5;
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for &(a, b) in segments {
        let direction = (b - a).normalize_or_zero();
        if direction == Vec2::ZERO {
            continue;
        }
        let side = direction.perp() * half;
        let (a, b) = (a - direction * half, b + direction * half);
        let base = u32::try_from(positions.len()).unwrap_or(0);
        for corner in [a - side, b - side, b + side, a + side] {
            positions.push([corner.x, corner.y, 0.0]);
        }
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    mesh_from(positions, None, indices)
}

/// One region's edges, split into the parts on the outside of the hull and the
/// parts shared with a neighbouring region.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct EdgeSplit {
    pub outer: Vec<(Vec2, Vec2)>,
    pub seams: Vec<(Vec2, Vec2)>,
}

/// Intervals `(from, to)` of the edge `a -> b`, as shares of its length, that
/// lie along an edge of another region.
fn covered_intervals(a: Vec2, b: Vec2, others: &[(Vec2, Vec2)]) -> Vec<(f32, f32)> {
    let length = a.distance(b);
    if length < 1e-4 {
        return Vec::new();
    }
    let direction = (b - a) / length;
    let mut found: Vec<(f32, f32)> = others
        .iter()
        .filter_map(|&(c, d)| {
            let near = |point: Vec2| direction.perp_dot(point - a).abs() <= COLLINEAR_EPS;
            if !near(c) || !near(d) {
                return None;
            }
            let (tc, td) = (direction.dot(c - a) / length, direction.dot(d - a) / length);
            let (from, to) = (tc.min(td).max(0.0), tc.max(td).min(1.0));
            (to - from > 1e-4).then_some((from, to))
        })
        .collect();
    found.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (from, to) in found {
        match merged.last_mut() {
            Some(last) if from <= last.1 + 1e-4 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    merged
}

/// Split every polygon's edges into outer and seam pieces.
#[must_use]
pub(super) fn split_edges(polygons: &[Vec<Vec2>]) -> Vec<EdgeSplit> {
    let edges = |polygon: &[Vec2]| -> Vec<(Vec2, Vec2)> {
        (0..polygon.len())
            .map(|index| (polygon[index], polygon[(index + 1) % polygon.len()]))
            .collect()
    };
    polygons
        .iter()
        .enumerate()
        .map(|(index, polygon)| {
            let others: Vec<(Vec2, Vec2)> = polygons
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .flat_map(|(_, other)| edges(other))
                .collect();
            let mut split = EdgeSplit::default();
            for (a, b) in edges(polygon) {
                let covered = covered_intervals(a, b, &others);
                let at = |t: f32| a + (b - a) * t;
                let mut cursor = 0.0_f32;
                for (from, to) in covered {
                    if from - cursor > 1e-3 {
                        split.outer.push((at(cursor), at(from)));
                    }
                    split.seams.push((at(from), at(to)));
                    cursor = to;
                }
                if 1.0 - cursor > 1e-3 {
                    split.outer.push((at(cursor), b));
                }
            }
            split
        })
        .collect()
}

/// Jagged cracks that run outwards from the middle of a region and stay inside
/// it. Deterministic in `seed`.
#[must_use]
pub(super) fn crack_segments(polygon: &[Vec2], seed: u64, count: usize) -> Vec<(Vec2, Vec2)> {
    let middle = polygon_centroid(polygon);
    let reach = polygon
        .iter()
        .map(|point| point.distance(middle))
        .fold(0.0_f32, f32::max);
    let mut rng = Rng::new(seed);
    let mut segments = Vec::new();
    for _ in 0..count {
        let mut heading = rng.range(0.0, std::f32::consts::TAU);
        let mut point = middle + Vec2::from_angle(heading) * reach * rng.range(0.0, 0.35);
        for _ in 0..4 {
            heading += rng.range(-0.7, 0.7);
            let next = point + Vec2::from_angle(heading) * reach * rng.range(0.15, 0.3);
            if !polygon_contains(polygon, next) {
                break;
            }
            segments.push((point, next));
            point = next;
        }
    }
    segments
}

/// A unit disc, scaled by the caller.
pub(super) fn unit_disc() -> Mesh {
    let sides = 16_u32;
    let mut positions = vec![[0.0, 0.0, 0.0]];
    for corner in 0..sides {
        #[allow(clippy::cast_precision_loss)]
        let angle = corner as f32 / sides as f32 * std::f32::consts::TAU;
        positions.push([angle.cos(), angle.sin(), 0.0]);
    }
    let mut indices = Vec::new();
    for corner in 0..sides {
        indices.extend([0, 1 + corner, 1 + (corner + 1) % sides]);
    }
    mesh_from(positions, None, indices)
}

/// A unit barrel: `x` from 0 to 1, `y` from -0.5 to 0.5.
pub(super) fn unit_barrel() -> Mesh {
    mesh_from(
        vec![
            [0.0, -0.5, 0.0],
            [1.0, -0.5, 0.0],
            [1.0, 0.5, 0.0],
            [0.0, 0.5, 0.0],
        ],
        None,
        vec![0, 1, 2, 0, 2, 3],
    )
}

/// A unit nozzle: `x` from -1 to 0, narrow at the front and flared at the
/// exit (`x = -1`).
pub(super) fn unit_nozzle() -> Mesh {
    mesh_from(
        vec![
            [-1.0, -0.5, 0.0],
            [0.0, -0.3, 0.0],
            [0.0, 0.3, 0.0],
            [-1.0, 0.5, 0.0],
        ],
        None,
        vec![0, 1, 2, 0, 2, 3],
    )
}

/// A unit exhaust plume: `x` from 0 at the nozzle to 1 at the tip, tapering,
/// opaque white at the nozzle and fading to nothing at the tip.
pub(super) fn unit_plume() -> Mesh {
    mesh_from(
        vec![
            [0.0, -0.5, 0.0],
            [1.0, -0.12, 0.0],
            [1.0, 0.12, 0.0],
            [0.0, 0.5, 0.0],
        ],
        Some(vec![
            [1.0, 1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 0.0],
            [1.0, 1.0, 1.0, 0.0],
            [1.0, 1.0, 1.0, 1.0],
        ]),
        vec![0, 1, 2, 0, 2, 3],
    )
}

// --------------------------------------------------------------------------
// Components
// --------------------------------------------------------------------------

/// The exhaust of one engine, along the nozzle's exit direction. Its length
#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![
            Vec2::new(x0, y0),
            Vec2::new(x1, y0),
            Vec2::new(x1, y1),
            Vec2::new(x0, y1),
        ]
    }

    fn total_length(segments: &[(Vec2, Vec2)]) -> f32 {
        segments.iter().map(|(a, b)| a.distance(*b)).sum()
    }
    #[test]
    fn a_fill_mesh_has_a_vertex_per_corner_and_one_in_the_middle() {
        let mesh = fill_mesh(&rect(0.0, 0.0, 10.0, 6.0), Color::WHITE, Color::BLACK);
        assert_eq!(mesh.count_vertices(), 5);
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!("indexed mesh");
        };
        assert_eq!(indices.len(), 12, "a triangle per edge");
        assert!(mesh.attribute(Mesh::ATTRIBUTE_COLOR).is_some());
    }

    #[test]
    fn adjacent_regions_share_a_seam_and_the_rest_is_outer() {
        // Two rectangles side by side, sharing the edge x = 10.
        let polygons = vec![rect(0.0, 0.0, 10.0, 10.0), rect(10.0, 0.0, 20.0, 10.0)];
        let splits = split_edges(&polygons);
        for split in &splits {
            assert!((total_length(&split.seams) - 10.0).abs() < 1e-3);
            assert!((total_length(&split.outer) - 30.0).abs() < 1e-3);
        }
    }

    #[test]
    fn partly_shared_edges_split_into_a_seam_and_an_outer_part() {
        // The small rectangle sits on part of the big one's top edge.
        let polygons = vec![rect(0.0, 0.0, 30.0, 10.0), rect(10.0, 10.0, 20.0, 20.0)];
        let splits = split_edges(&polygons);
        assert!((total_length(&splits[0].seams) - 10.0).abs() < 1e-3);
        assert!((total_length(&splits[0].outer) - (80.0 - 10.0)).abs() < 1e-3);
        assert!((total_length(&splits[1].seams) - 10.0).abs() < 1e-3);
    }

    #[test]
    fn a_lone_region_is_all_outer() {
        let splits = split_edges(&[rect(0.0, 0.0, 4.0, 4.0)]);
        assert_eq!(splits[0].seams.len(), 0);
        assert!((total_length(&splits[0].outer) - 16.0).abs() < 1e-3);
    }

    #[test]
    fn a_strip_mesh_has_a_quad_per_segment() {
        let mesh = strip_mesh(
            &[
                (Vec2::ZERO, Vec2::new(5.0, 0.0)),
                (Vec2::new(5.0, 0.0), Vec2::new(5.0, 5.0)),
                (Vec2::ONE, Vec2::ONE),
            ],
            1.0,
        );
        assert_eq!(mesh.count_vertices(), 8, "the empty segment is skipped");
    }

    #[test]
    fn cracks_stay_inside_their_region_and_repeat_for_a_seed() {
        let polygon = rect(-10.0, -6.0, 10.0, 6.0);
        let cracks = crack_segments(&polygon, 7, 5);
        assert!(cracks.len() > 3);
        for (a, b) in &cracks {
            assert!(polygon_contains(&polygon, *a) && polygon_contains(&polygon, *b));
        }
        assert_eq!(cracks, crack_segments(&polygon, 7, 5));
        assert_ne!(cracks, crack_segments(&polygon, 8, 5));
    }
    #[test]
    fn the_centroid_of_a_rectangle_is_its_middle() {
        assert!(polygon_centroid(&rect(0.0, 0.0, 10.0, 4.0)).distance(Vec2::new(5.0, 2.0)) < 1e-5);
    }
}
