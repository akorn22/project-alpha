//! Small raster icons of hulls for UI lists, drawn from the armour regions:
//! the ship points up, regions are shaded alternately and the outline is
//! brighter.

use alpha_content::defs::ShipDef;
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::ship::hull_polygons;

/// An RGBA icon of `hull`, `size` pixels square, in `color`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn hull_icon(hull: &ShipDef, color: Color, size: u32) -> Image {
    let polygons = hull_polygons(hull);
    let extent = polygons
        .iter()
        .flatten()
        .fold(Vec2::splat(1.0), |extent, point| extent.max(point.abs()));
    // The ship points up: hull +X is up, hull +Y (port) is left.
    let scale = size as f32 * 0.46 / extent.x.max(extent.y);
    let centre = size as f32 * 0.5;
    let inside = |px: f32, py: f32| -> Option<usize> {
        let point = Vec2::new((centre - py) / scale, (centre - px) / scale);
        polygons.iter().position(|polygon| contains(polygon, point))
    };
    let base = color.to_srgba();
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let pixel = match inside(px, py) {
                None => [0, 0, 0, 0],
                Some(region) => {
                    let edge = [(1.5, 0.0), (-1.5, 0.0), (0.0, 1.5), (0.0, -1.5)]
                        .iter()
                        .any(|(dx, dy)| inside(px + dx, py + dy).is_none());
                    let shade = if edge {
                        1.0
                    } else if region % 2 == 0 {
                        0.5
                    } else {
                        0.38
                    };
                    [
                        byte(base.red * shade),
                        byte(base.green * shade),
                        byte(base.blue * shade),
                        if edge { 255 } else { 235 },
                    ]
                }
            };
            data.extend_from_slice(&pixel);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = bevy::image::ImageSampler::linear();
    image
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Whether a convex polygon (either winding) contains `point`.
fn contains(polygon: &[Vec2], point: Vec2) -> bool {
    let (mut left, mut right) = (false, false);
    for (index, from) in polygon.iter().enumerate() {
        let to = polygon[(index + 1) % polygon.len()];
        let side = (to - *from).perp_dot(point - *from);
        left |= side > f32::EPSILON;
        right |= side < -f32::EPSILON;
    }
    !(left && right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_contains_its_middle_and_not_the_outside() {
        let square = [
            Vec2::new(-1.0, -1.0),
            Vec2::new(1.0, -1.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(-1.0, 1.0),
        ];
        assert!(contains(&square, Vec2::ZERO));
        assert!(!contains(&square, Vec2::new(1.5, 0.0)));
        let reversed: Vec<Vec2> = square.iter().rev().copied().collect();
        assert!(contains(&reversed, Vec2::new(0.5, -0.5)));
    }

    #[test]
    fn the_kestrel_icon_is_filled_in_the_middle_and_clear_at_the_corners() {
        use alpha_content::load_mods;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let report = load_mods(&root);
        let kestrel = report
            .db
            .ship(&"base.ship.kestrel".parse().unwrap())
            .expect("kestrel");
        let icon = hull_icon(kestrel, Color::WHITE, 32);
        let data = icon.data.as_ref().expect("pixels");
        let alpha = |x: usize, y: usize| data[(y * 32 + x) * 4 + 3];
        assert!(alpha(16, 16) > 200);
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(31, 31), 0);
    }
}
