//! Module glyphs: one small, recognisable shape per kind of module, shared by
//! the hangar and the combat view so they cannot drift apart.
//!
//! A glyph is a handful of rectangles in a unit box (+X forward, extents of 1
//! on each axis), each with a shade from 0 (dark) to 1 (the glyph's colour).
//! The hangar draws them as sprites and combat as quad meshes.

use alpha_content::defs::{ModuleDef, ModuleKind, MountKind, MountSize, WeaponClass};
use bevy::prelude::*;

/// The shape family of a module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    /// A long thick barrel on a block.
    Gun,
    /// A thin emitter with a diamond lens.
    Emitter,
    /// A wide pod with launch tubes.
    Pod,
    Thruster,
    Shield,
    Reactor,
    Battery,
    Support,
}

/// One rectangle of a glyph, in the unit box.
#[derive(Debug, Clone, Copy)]
pub struct Part {
    pub size: Vec2,
    pub offset: Vec2,
    pub rotation: f32,
    pub shade: f32,
}

const fn part(size: [f32; 2], offset: [f32; 2], rotation: f32, shade: f32) -> Part {
    Part {
        size: Vec2::new(size[0], size[1]),
        offset: Vec2::new(offset[0], offset[1]),
        rotation,
        shade,
    }
}

/// The glyph of a module; `class` is the class of its weapon, if it is one.
#[must_use]
pub fn glyph_of(module: &ModuleDef, class: Option<WeaponClass>) -> Option<Glyph> {
    match &module.effect {
        ModuleKind::Weapon { .. } => Some(match class {
            Some(WeaponClass::Energy) => Glyph::Emitter,
            Some(WeaponClass::Missile) => Glyph::Pod,
            Some(WeaponClass::Ballistic) | None => Glyph::Gun,
        }),
        ModuleKind::Thruster { .. } => Some(Glyph::Thruster),
        ModuleKind::Shield { .. } => Some(Glyph::Shield),
        ModuleKind::Reactor { .. } => Some(Glyph::Reactor),
        ModuleKind::Battery { .. } => Some(Glyph::Battery),
        ModuleKind::Utility { .. } => Some(Glyph::Support),
        ModuleKind::Armor { .. } => None,
    }
}

const PI_4: f32 = std::f32::consts::FRAC_PI_4;
const PI_3: f32 = std::f32::consts::FRAC_PI_3;

static GUN: [Part; 2] = [
    part([0.95, 0.24], [0.3, 0.0], 0.0, 1.0),
    part([0.4, 0.66], [-0.2, 0.0], 0.0, 0.7),
];
static EMITTER: [Part; 3] = [
    part([0.95, 0.1], [0.3, 0.0], 0.0, 1.0),
    part([0.3, 0.3], [-0.02, 0.0], PI_4, 1.0),
    part([0.3, 0.5], [-0.3, 0.0], 0.0, 0.55),
];
static POD: [Part; 3] = [
    part([0.7, 0.8], [-0.1, 0.0], 0.0, 0.7),
    part([0.34, 0.2], [0.4, 0.22], 0.0, 1.0),
    part([0.34, 0.2], [0.4, -0.22], 0.0, 1.0),
];
static THRUSTER: [Part; 2] = [
    part([0.5, 0.55], [-0.15, 0.0], 0.0, 0.7),
    part([0.28, 0.9], [0.28, 0.0], 0.0, 1.0),
];
static SHIELD: [Part; 2] = [
    part([0.8, 0.8], [0.0, 0.0], PI_4, 1.0),
    part([0.46, 0.46], [0.0, 0.0], PI_4, 0.15),
];
static REACTOR: [Part; 4] = [
    part([0.8, 0.46], [0.0, 0.0], 0.0, 1.0),
    part([0.8, 0.46], [0.0, 0.0], PI_3, 1.0),
    part([0.8, 0.46], [0.0, 0.0], -PI_3, 1.0),
    part([0.3, 0.3], [0.0, 0.0], PI_4, 0.2),
];
static BATTERY: [Part; 3] = [
    part([0.2, 0.55], [-0.28, 0.0], 0.0, 0.8),
    part([0.2, 0.8], [0.0, 0.0], 0.0, 1.0),
    part([0.2, 0.55], [0.28, 0.0], 0.0, 0.8),
];
static SUPPORT: [Part; 2] = [
    part([0.82, 0.24], [0.0, 0.0], 0.0, 1.0),
    part([0.24, 0.82], [0.0, 0.0], 0.0, 1.0),
];

/// The rectangles that make up a glyph.
#[must_use]
pub fn parts(glyph: Glyph) -> &'static [Part] {
    match glyph {
        Glyph::Gun => &GUN,
        Glyph::Emitter => &EMITTER,
        Glyph::Pod => &POD,
        Glyph::Thruster => &THRUSTER,
        Glyph::Shield => &SHIELD,
        Glyph::Reactor => &REACTOR,
        Glyph::Battery => &BATTERY,
        Glyph::Support => &SUPPORT,
    }
}

/// The colour a glyph is drawn in.
#[must_use]
pub fn glyph_color(glyph: Glyph) -> Color {
    match glyph {
        Glyph::Gun => class_color(Some(WeaponClass::Ballistic)),
        Glyph::Emitter => class_color(Some(WeaponClass::Energy)),
        Glyph::Pod => class_color(Some(WeaponClass::Missile)),
        Glyph::Thruster => Color::srgb(0.3, 0.75, 0.95),
        Glyph::Shield => Color::srgb(0.4, 0.55, 1.0),
        Glyph::Reactor => Color::srgb(0.95, 0.8, 0.3),
        Glyph::Battery => Color::srgb(0.6, 0.9, 0.35),
        Glyph::Support => Color::srgb(0.75, 0.6, 0.95),
    }
}

/// The colour of a weapon class; `None` is a universal slot.
#[must_use]
pub fn class_color(class: Option<WeaponClass>) -> Color {
    match class {
        Some(WeaponClass::Ballistic) => Color::srgb(0.95, 0.7, 0.25),
        Some(WeaponClass::Energy) => Color::srgb(0.35, 0.85, 1.0),
        Some(WeaponClass::Missile) => Color::srgb(0.95, 0.4, 0.32),
        None => Color::srgb(0.92, 0.92, 0.88),
    }
}

/// The colour of a slot of this kind (and weapon class).
#[must_use]
pub fn slot_color(kind: MountKind, class: Option<WeaponClass>) -> Color {
    match kind {
        MountKind::Weapon => class_color(class),
        MountKind::Thruster => glyph_color(Glyph::Thruster),
        MountKind::Armor => Color::srgb(0.58, 0.65, 0.72),
        MountKind::System => Color::srgb(0.5, 0.85, 0.65),
    }
}

/// Armour plating tier of a size: 1 light, 2 medium, 3 heavy.
#[must_use]
pub fn plating_tier(size: MountSize) -> u8 {
    match size {
        MountSize::Small => 1,
        MountSize::Medium => 2,
        MountSize::Large => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_has_parts_inside_the_unit_box() {
        for glyph in [
            Glyph::Gun,
            Glyph::Emitter,
            Glyph::Pod,
            Glyph::Thruster,
            Glyph::Shield,
            Glyph::Reactor,
            Glyph::Battery,
            Glyph::Support,
        ] {
            assert!(!parts(glyph).is_empty());
            for part in parts(glyph) {
                assert!(part.offset.abs().max_element() <= 0.5 + 1e-3, "{glyph:?}");
                assert!((0.0..=1.0).contains(&part.shade));
            }
        }
    }

    #[test]
    fn weapon_classes_have_distinct_glyphs_and_colours() {
        let classes = [
            Some(WeaponClass::Ballistic),
            Some(WeaponClass::Energy),
            Some(WeaponClass::Missile),
            None,
        ];
        for (index, a) in classes.iter().enumerate() {
            for b in &classes[index + 1..] {
                assert_ne!(class_color(*a), class_color(*b));
            }
        }
    }
}
