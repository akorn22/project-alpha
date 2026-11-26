//! Hull shapes: the polygons of a hull's armour regions, and meshes for them.

use alpha_content::defs::ShipDef;
use alpha_sim::collision::HullShape;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

/// How far a shield bubble reaches beyond the farthest point of the hull, as a
/// multiple of it. Shots meet the bubble, and the bubble is drawn at this size.
pub const SHIELD_MARGIN: f32 = 1.12;

/// Radius of the shield bubble around a hull.
#[must_use]
pub fn shield_radius(hull: &HullShape) -> f32 {
    hull.bound() * SHIELD_MARGIN
}

/// The hull's shape in hull-local units (+X forward): its armour regions, or
/// for a hull without regions a triangle of its length and width.
pub fn hull_polygons(hull: &ShipDef) -> Vec<Vec<Vec2>> {
    if hull.armor_regions.is_empty() {
        let half_width = hull.width.unwrap_or(hull.length * 0.64) * 0.5;
        let back = -hull.length * 0.5;
        return vec![vec![
            Vec2::new(hull.length * 0.5, 0.0),
            Vec2::new(back, half_width),
            Vec2::new(back, -half_width),
        ]];
    }
    hull.armor_regions
        .iter()
        .map(|region| region.polygon.clone())
        .collect()
}

/// A filled mesh of [`hull_polygons`].
#[cfg(test)]
pub fn hull_mesh(hull: &ShipDef) -> Mesh {
    polygon_mesh(&hull_polygons(hull))
}

/// A filled mesh of convex polygons; each is a triangle fan from its first
/// vertex (armour regions are validated convex).
pub fn polygon_mesh(polygons: &[Vec<Vec2>]) -> Mesh {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for polygon in polygons {
        let base = u32::try_from(positions.len()).unwrap_or(u32::MAX);
        positions.extend(polygon.iter().map(|point| [point.x, point.y, 0.0]));
        for corner in 1..u32::try_from(polygon.len()).unwrap_or(0).saturating_sub(1) {
            indices.extend([base, base + corner, base + corner + 1]);
        }
    }
    let count = positions.len();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; count])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 0.0]; count])
    .with_inserted_indices(Indices::U32(indices))
}
