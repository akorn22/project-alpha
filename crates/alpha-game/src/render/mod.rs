//! Everything cosmetic: the camera, the shared style palette, the backdrop,
//! engine exhaust, hull visuals, projectile effects and the shield dome.
//!
//! Nothing in here feeds back into the simulation; render code only reads
//! components and writes [`bevy`] entities, meshes and materials.

pub mod backdrop;
pub mod camera;
pub mod fx;
pub mod glyphs;
pub mod hull_icon;
pub mod hull_visuals;
pub mod projectile_fx;
pub mod shield_fx;
pub mod style;
pub mod visuals;
