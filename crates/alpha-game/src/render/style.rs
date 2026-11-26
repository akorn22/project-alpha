//! The visual language: palette tokens, glow colours and draw order.
//!
//! The combat view is dark and low-contrast on purpose; emissive things
//! (engines, tracers, beams, shields, trim) use colours above 1.0 so the HDR
//! camera blooms them. Everything that draws a colour takes it from here.

use alpha_sim::damage::DamageType;
use bevy::prelude::*;

/// Deep blue-black space.
pub const BACKGROUND: Color = Color::srgb(0.012, 0.016, 0.032);
/// UI and marker accent: cool cyan.
pub const ACCENT: Color = Color::srgb(0.45, 0.85, 1.0);
/// Shields and shield impacts.
pub const SHIELD: Color = Color::srgb(0.45, 0.7, 1.0);
/// A region that has lost its armour, and warnings.
pub const WARNING: Color = Color::srgb(1.0, 0.62, 0.22);
/// Danger and hostile markers.
pub const DANGER: Color = Color::srgb(1.0, 0.36, 0.28);
/// Fire and sparks from a hull that is being torn open.
pub const EMBER: Color = Color::srgb(1.0, 0.55, 0.2);

/// HUD text and panels. Glass panels are dark and slightly blue with a thin
/// accent border, text is cool grey in two strengths.
pub const TEXT: Color = Color::srgba(0.78, 0.86, 0.94, 0.92);
pub const TEXT_DIM: Color = Color::srgba(0.5, 0.6, 0.7, 0.75);
pub const PANEL_FILL: Color = Color::srgba(0.015, 0.03, 0.055, 0.72);
pub const PANEL_BORDER: Color = Color::srgba(0.3, 0.55, 0.8, 0.45);
pub const BAR_BACK: Color = Color::srgba(0.25, 0.32, 0.4, 0.28);
pub const HULL_BAR: Color = Color::srgb(0.82, 0.9, 0.96);
pub const SHIELD_BAR: Color = Color::srgb(0.38, 0.65, 1.0);
pub const ENERGY_BAR: Color = Color::srgb(0.55, 0.9, 0.5);

/// Draw order along the camera's Z axis. Gizmos and UI are drawn separately.
pub mod z {
    pub const STARS: f32 = -10.0;
    pub const SHIP: f32 = 1.0;
    pub const PROJECTILE: f32 = 2.0;
    pub const PARTICLE: f32 = 3.0;
    pub const SHOCKWAVE: f32 = 3.5;
}

/// `color` made emissive: its linear channels scaled by `intensity`, so values
/// above 1.0 bloom on the HDR camera. The alpha is kept.
#[must_use]
pub fn glow(color: Color, intensity: f32) -> Color {
    let linear = color.to_linear();
    Color::LinearRgba(LinearRgba::new(
        linear.red * intensity,
        linear.green * intensity,
        linear.blue * intensity,
        linear.alpha,
    ))
}

/// The colour a damage type shows up as in sparks, flashes and impacts.
#[must_use]
pub fn damage_color(damage_type: DamageType) -> Color {
    match damage_type {
        DamageType::Kinetic => Color::srgb(1.0, 0.72, 0.3),
        DamageType::Thermal => Color::srgb(1.0, 0.42, 0.18),
        DamageType::Explosive => Color::srgb(1.0, 0.86, 0.4),
        DamageType::Ion => Color::srgb(0.6, 0.62, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glow_scales_the_channels_and_keeps_alpha() {
        let base = Color::srgba(0.5, 0.25, 1.0, 0.4);
        let linear = base.to_linear();
        let bright = glow(base, 3.0).to_linear();
        assert!((bright.red - linear.red * 3.0).abs() < 1e-5);
        assert!((bright.blue - linear.blue * 3.0).abs() < 1e-5);
        assert!((bright.alpha - 0.4).abs() < 1e-6);
        assert!(bright.blue > 1.0, "an emissive colour goes above 1");
    }

    #[test]
    fn every_damage_type_has_its_own_colour() {
        let colors = [
            DamageType::Kinetic,
            DamageType::Thermal,
            DamageType::Explosive,
            DamageType::Ion,
        ]
        .map(|damage_type| damage_color(damage_type).to_linear().to_f32_array());
        for (index, color) in colors.iter().enumerate() {
            assert!(!colors[index + 1..].contains(color));
        }
    }

    /// Machado et al. (2009) full-severity colour vision deficiency matrices,
    /// applied to linear RGB.
    const DEFICIENCIES: [(&str, [[f32; 3]; 3]); 3] = [
        (
            "protanopia",
            [
                [0.152_286, 1.052_583, -0.204_868],
                [0.114_503, 0.786_281, 0.099_216],
                [-0.003_882, -0.048_116, 1.051_998],
            ],
        ),
        (
            "deuteranopia",
            [
                [0.367_322, 0.860_646, -0.227_968],
                [0.280_085, 0.672_501, 0.047_413],
                [-0.011_820, 0.042_940, 0.968_881],
            ],
        ),
        (
            "tritanopia",
            [
                [1.255_528, -0.076_749, -0.178_779],
                [-0.078_411, 0.930_809, 0.147_602],
                [0.004_733, 0.691_367, 0.303_900],
            ],
        ),
    ];

    fn simulate(color: Color, matrix: &[[f32; 3]; 3]) -> [f32; 3] {
        let linear = color.to_linear();
        let rgb = [linear.red, linear.green, linear.blue];
        matrix.map(|row| (row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]).clamp(0.0, 1.0))
    }

    /// Distance between two colours as someone with the given deficiency sees
    /// them.
    fn seen_apart(a: Color, b: Color, matrix: &[[f32; 3]; 3]) -> f32 {
        let (a, b) = (simulate(a, matrix), simulate(b, matrix));
        (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
    }

    #[test]
    fn friend_and_foe_stay_apart_for_the_common_kinds_of_colour_blindness() {
        use crate::ship::Team;
        // Shot colours, markers, and the two factions' hull colours (hostile
        // hulls are drawn 40 brighter per channel).
        let pairs = [
            (Team::Player.bullet_color(), Team::Hostile.bullet_color()),
            (ACCENT, DANGER),
            (
                Color::srgb_u8(90, 200, 255),
                Color::srgb_u8(255 - 40, 90 + 40, 70 + 40),
            ),
        ];
        for (name, matrix) in &DEFICIENCIES[..2] {
            for (friend, foe) in pairs {
                let apart = seen_apart(friend, foe, matrix);
                assert!(
                    apart > 0.3,
                    "{name}: {friend:?} and {foe:?} are only {apart} apart"
                );
            }
        }
    }

    #[test]
    fn draw_order_runs_from_the_backdrop_to_the_shockwaves() {
        let order = [z::STARS, z::SHIP, z::PROJECTILE, z::PARTICLE, z::SHOCKWAVE];
        assert!(order.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
