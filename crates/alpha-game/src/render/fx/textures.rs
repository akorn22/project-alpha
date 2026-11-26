//! The procedural textures every effect shares, generated once at start-up.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use super::FxAssets;

const DISC_SIZE: u32 = 64;
const RING_SIZE: u32 = 128;

pub(super) fn build_fx_assets(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(FxAssets {
        soft_disc: images.add(soft_disc_image(DISC_SIZE)),
        ring: images.add(ring_image(RING_SIZE, 0.82, 0.12)),
        streak: images.add(streak_image(64, 16)),
        beam: images.add(beam_image(8, 32)),
        nebula: [
            images.add(nebula_image(192, 3)),
            images.add(nebula_image(192, 11)),
        ],
        vignette: images.add(vignette_image(128)),
    });
}

fn white_image(width: u32, height: u32, data: Vec<u8>) -> Image {
    Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn alpha_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// White RGBA pixels whose alpha comes from `alpha(u, v)`, with `u` from 0 at
/// the left to 1 at the right and `v` from -1 at the top to 1 at the bottom.
#[allow(clippy::cast_precision_loss)]
fn alpha_image(width: u32, height: u32, alpha: impl Fn(f32, f32) -> f32) -> Image {
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let u = (x as f32 + 0.5) / width as f32;
            let v = ((y as f32 + 0.5) / height as f32) * 2.0 - 1.0;
            data.extend_from_slice(&[255, 255, 255, alpha_byte(alpha(u, v))]);
        }
    }
    white_image(width, height, data)
}

/// White RGBA pixels whose alpha comes from `alpha(distance from centre,
/// 0 at the centre and 1 at the edge of the image)`.
fn radial_image(size: u32, alpha: impl Fn(f32) -> f32) -> Image {
    alpha_image(size, size, |u, v| {
        let x = u * 2.0 - 1.0;
        alpha((x * x + v * v).sqrt())
    })
}

/// A disc that is brightest in the middle and fades quadratically to nothing.
#[must_use]
pub fn soft_disc_image(size: u32) -> Image {
    radial_image(size, |distance| (1.0 - distance).max(0.0).powi(2))
}

/// A ring peaking at `radius` (0 to 1 of the image half-size) and fading over
/// `width` on both sides.
#[must_use]
pub fn ring_image(size: u32, radius: f32, width: f32) -> Image {
    radial_image(size, move |distance| {
        (1.0 - (distance - radius).abs() / width).max(0.0)
    })
}

/// A streak with its head on the right: the brightness builds along its length
/// and the tip is rounded off.
#[must_use]
pub fn streak_image(width: u32, height: u32) -> Image {
    alpha_image(width, height, |u, v| {
        let along = u.powf(1.6);
        let tip = ((1.0 - u) / 0.12).clamp(0.0, 1.0).sqrt();
        along * tip * (1.0 - v.abs()).powf(1.5)
    })
}

/// A band, bright along its middle, constant along its length.
#[must_use]
pub fn beam_image(width: u32, height: u32) -> Image {
    alpha_image(width, height, |_, v| (1.0 - v.abs()).powi(2))
}

/// A deterministic pseudo-random value in `0.0..1.0` for a lattice point.
fn lattice(x: i32, y: i32, seed: u32) -> f32 {
    let mut hash = x.cast_unsigned().wrapping_mul(0x9E37_79B1)
        ^ y.cast_unsigned().wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    hash ^= hash >> 15;
    hash = hash.wrapping_mul(0x2C1B_3C6D);
    hash ^= hash >> 12;
    hash = hash.wrapping_mul(0x297A_2D39);
    hash ^= hash >> 15;
    #[allow(clippy::cast_precision_loss)]
    let value = (hash >> 8) as f32 / (1_u32 << 24) as f32;
    value
}

/// Smooth value noise: lattice values blended with a smoothstep.
#[allow(clippy::cast_possible_truncation)]
fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (smooth(fx), smooth(fy));
    let (ix, iy) = (x0 as i32, y0 as i32);
    let top = lattice(ix, iy, seed) * (1.0 - sx) + lattice(ix + 1, iy, seed) * sx;
    let bottom = lattice(ix, iy + 1, seed) * (1.0 - sx) + lattice(ix + 1, iy + 1, seed) * sx;
    top * (1.0 - sy) + bottom * sy
}

/// A cloud of gas: four octaves of noise under a radial mask, so it fades to
/// nothing before the edge of the image.
#[must_use]
pub fn nebula_image(size: u32, seed: u32) -> Image {
    alpha_image(size, size, |u, v| {
        let x = u * 2.0 - 1.0;
        let mask = (1.0 - (x * x + v * v).sqrt()).clamp(0.0, 1.0).powf(1.3);
        let (px, py) = (u * 4.0, (v * 0.5 + 0.5) * 4.0);
        let mut total = 0.0;
        let mut amplitude = 0.5;
        let mut frequency = 1.0;
        for octave in 0..4 {
            total += amplitude * value_noise(px * frequency, py * frequency, seed + octave);
            amplitude *= 0.5;
            frequency *= 2.0;
        }
        ((total * 1.5 - 0.3).clamp(0.0, 1.0)) * mask
    })
}

/// Clear in the middle, dark towards the corners.
#[must_use]
pub fn vignette_image(size: u32) -> Image {
    radial_image(size, |distance| {
        let t = ((distance - 0.55) / 0.8).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t) * 0.75
    })
}

/// The alpha of the pixel at `(x, y)`.
#[cfg(test)]
fn alpha_at(image: &Image, x: u32, y: u32) -> u8 {
    let width = image.texture_descriptor.size.width;
    image.data.as_ref().expect("pixel data")[((y * width + x) * 4 + 3) as usize]
}
#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;

    #[test]
    fn the_soft_disc_is_opaque_in_the_middle_and_clear_at_the_edge() {
        let disc = soft_disc_image(DISC_SIZE);
        let middle = alpha_at(&disc, DISC_SIZE / 2, DISC_SIZE / 2);
        let near_edge = alpha_at(&disc, 1, DISC_SIZE / 2);
        let corner = alpha_at(&disc, 0, 0);
        assert!(middle > 240, "middle {middle}");
        assert!(near_edge < 12, "edge {near_edge}");
        assert_eq!(corner, 0);
    }

    #[test]
    fn the_ring_peaks_away_from_the_centre() {
        let ring = ring_image(RING_SIZE, 0.82, 0.12);
        let centre = alpha_at(&ring, RING_SIZE / 2, RING_SIZE / 2);
        // 0.82 of the half-size out from the centre along the x axis.
        let on_ring = alpha_at(
            &ring,
            RING_SIZE / 2 + (RING_SIZE as f32 * 0.5 * 0.82) as u32,
            RING_SIZE / 2,
        );
        assert_eq!(centre, 0);
        assert!(on_ring > 200, "ring {on_ring}");
    }

    #[test]
    fn the_streak_is_brightest_near_its_head_and_fades_to_its_tail() {
        let streak = streak_image(64, 16);
        let middle_row = 8;
        let tail = alpha_at(&streak, 4, middle_row);
        let body = alpha_at(&streak, 40, middle_row);
        let head = alpha_at(&streak, 56, middle_row);
        let tip = alpha_at(&streak, 63, middle_row);
        assert!(tail < body && body < head, "{tail} {body} {head}");
        assert!(tip < head, "the tip is rounded off");
        assert!(alpha_at(&streak, 56, 0) < head / 2, "and thin at the edges");
    }

    #[test]
    fn the_beam_band_is_the_same_along_its_length_and_bright_in_the_middle() {
        let beam = beam_image(8, 32);
        assert_eq!(alpha_at(&beam, 0, 16), alpha_at(&beam, 7, 16));
        assert!(alpha_at(&beam, 3, 16) > 230);
        assert!(alpha_at(&beam, 3, 0) < 10);
    }

    #[test]
    fn a_nebula_fades_out_at_the_edge_and_has_structure_inside() {
        let nebula = nebula_image(192, 3);
        assert_eq!(alpha_at(&nebula, 0, 0), 0);
        assert_eq!(alpha_at(&nebula, 191, 96), 0);
        let inside: Vec<u8> = (60..130).map(|x| alpha_at(&nebula, x, 96)).collect();
        assert!(inside.iter().any(|alpha| *alpha > 40));
        assert!(
            inside.iter().max() > inside.iter().min(),
            "clouds are not flat"
        );
        let other = nebula_image(192, 11);
        assert_ne!(nebula.data, other.data, "seeds make different clouds");
        assert_eq!(nebula.data, nebula_image(192, 3).data, "and are repeatable");
    }

    #[test]
    fn the_vignette_is_clear_in_the_middle_and_dark_in_the_corners() {
        let vignette = vignette_image(128);
        assert_eq!(alpha_at(&vignette, 64, 64), 0);
        assert!(alpha_at(&vignette, 1, 1) > 120);
        assert!(alpha_at(&vignette, 64, 4) > alpha_at(&vignette, 64, 40));
    }
}
