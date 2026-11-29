//! The space behind the fight: three layers of twinkling stars and soft clouds
//! of gas that drift at different depths, a vignette that darkens the corners
//! of the screen, and the arena border as a glowing frame.
//!
//! Stars and clouds live in screen space: each wraps around a span that covers
//! the visible area, so the sky is full at any zoom and any window size, and
//! depth comes from how much of the camera's movement each one follows.

use alpha_sim::rng::Rng;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::content::GameContent;
use crate::render::fx::{FxAssets, FxRng};
use crate::render::hull_icon::hull_icon;
use crate::render::hull_visuals::{mesh_from, strip_mesh};
use crate::render::style::{self, glow, z};
use crate::ship::arena::{Arena, spawn_arena};
use crate::state::AppState;

pub struct BackdropPlugin;

/// The screens that show the starfield behind their panels.
const MENU_STATES: [AppState; 7] = [
    AppState::MainMenu,
    AppState::ScenarioSelect,
    AppState::Settings,
    AppState::ModsInfo,
    AppState::LoadGame,
    AppState::Dead,
    AppState::Victory,
];

/// A big dim hull silhouette drifting slowly behind the menus.
#[derive(Component, Debug)]
struct MenuShip {
    velocity: Vec2,
    spin: f32,
}

/// Size of the drifting silhouette, in world units.
const MENU_SHIP_SIZE: f32 = 720.0;

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn spawn_menu_ship(
    state: AppState,
    commands: &mut Commands,
    content: Option<&GameContent>,
    mut images: ResMut<Assets<Image>>,
    time: &Time<Real>,
) {
    let Some(content) = content else {
        return;
    };
    let db = content.db();
    let count = db.ships().count();
    if count == 0 {
        return;
    }
    // A different hull each visit, without any randomness state.
    let pick = (time.elapsed_secs() * 7.0) as usize % count;
    let Some(hull) = db.ships().nth(pick) else {
        return;
    };
    let icon = images.add(hull_icon(hull, Color::srgb(0.55, 0.75, 1.0), 256));
    let side = if pick.is_multiple_of(2) { -1.0 } else { 1.0 };
    commands.spawn((
        Name::new("menu ship"),
        MenuShip {
            velocity: Vec2::new(14.0 * side, 4.0),
            spin: 0.02 * side,
        },
        Sprite {
            image: icon,
            color: Color::srgba(1.0, 1.0, 1.0, 0.1),
            custom_size: Some(Vec2::splat(MENU_SHIP_SIZE)),
            ..default()
        },
        Transform::from_xyz(-500.0 * side, -80.0, z::STARS + 0.5)
            .with_rotation(Quat::from_rotation_z(pick as f32)),
        DespawnOnExit(state),
    ));
}

fn drift_menu_ship(
    time: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut ships: Query<(&MenuShip, &mut Transform)>,
) {
    let reach = window.single().map_or(1300.0, Window::width) * 0.5 + MENU_SHIP_SIZE;
    for (ship, mut transform) in &mut ships {
        transform.translation += (ship.velocity * time.delta_secs()).extend(0.0);
        transform.rotate_z(ship.spin * time.delta_secs());
        if transform.translation.x.abs() > reach {
            transform.translation.x = -transform.translation.x.signum() * reach;
        }
    }
}

fn in_combat_or_menu(state: Res<State<AppState>>) -> bool {
    matches!(state.get(), AppState::Combat | AppState::Campaign)
        || MENU_STATES.contains(state.get())
}

impl Plugin for BackdropPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(AppState::Combat),
            (
                spawn_sky,
                spawn_vignette,
                spawn_arena_frame.after(spawn_arena),
            ),
        )
        .init_resource::<SkyBrightness>()
        .add_systems(
            OnEnter(AppState::Campaign),
            |commands: Commands, assets: Option<Res<FxAssets>>, rng: ResMut<FxRng>| {
                spawn_sky_for(AppState::Campaign, commands, assets, rng);
            },
        )
        .add_systems(Update, update_vignette.run_if(in_state(AppState::Combat)))
        .add_systems(Update, update_sky.run_if(in_combat_or_menu));
        // The menus sit on the same sky.
        for state in MENU_STATES {
            app.add_systems(
                OnEnter(state),
                move |mut commands: Commands,
                      assets: Option<Res<FxAssets>>,
                      rng: ResMut<FxRng>,
                      content: Option<Res<GameContent>>,
                      images: ResMut<Assets<Image>>,
                      time: Res<Time<Real>>| {
                    spawn_sky_for(state, commands.reborrow(), assets, rng);
                    spawn_menu_ship(state, &mut commands, content.as_deref(), images, &time);
                },
            );
        }
        app.add_systems(Update, drift_menu_ship.run_if(in_combat_or_menu));
    }
}

/// Scales how bright the whole sky is. The campaign map dims it beyond the
/// edge of the star system.
#[derive(Resource, Debug, Clone, Copy)]
pub struct SkyBrightness(pub f32);

impl Default for SkyBrightness {
    fn default() -> Self {
        Self(1.0)
    }
}

/// Extra span the stars wrap around, beyond the screen.
const STAR_SPAN: f32 = 1.15;
/// Clouds wrap further out, so a big cloud is off screen when it jumps.
const CLOUD_SPAN: f32 = 2.2;

#[derive(Debug, Clone, Copy)]
enum SkyKind {
    Star {
        /// Size on screen, in pixels.
        size_px: f32,
        /// Twinkle speed in radians per second, and where in the cycle it is.
        speed: f32,
        phase: f32,
        color: Color,
    },
    Cloud {
        /// Height of the cloud as a share of the screen height.
        extent: f32,
        color: Color,
    },
}

#[derive(Component, Debug)]
struct SkyObject {
    /// Place in the wrapping span, each axis from 0 to 1.
    base: Vec2,
    /// Share of the camera's movement it keeps up with: 1 stays put on the
    /// screen (infinitely far away), 0 stays put in the world (as near as the
    /// ships).
    follow: f32,
    kind: SkyKind,
}

/// A star layer: how many, how far, how big and how bright.
struct StarLayer {
    count: usize,
    follow: (f32, f32),
    size_px: (f32, f32),
    brightness: (f32, f32),
    z: f32,
    glow: f32,
}

const STAR_LAYERS: [StarLayer; 3] = [
    StarLayer {
        count: 170,
        follow: (0.88, 0.94),
        size_px: (1.0, 1.9),
        brightness: (0.3, 0.65),
        z: z::STARS,
        glow: 1.0,
    },
    StarLayer {
        count: 80,
        follow: (0.7, 0.82),
        size_px: (1.8, 3.0),
        brightness: (0.5, 0.85),
        z: z::STARS + 0.1,
        glow: 1.0,
    },
    StarLayer {
        count: 26,
        follow: (0.45, 0.6),
        size_px: (3.0, 5.0),
        brightness: (0.8, 1.0),
        z: z::STARS + 0.2,
        glow: 1.4,
    },
];

/// Colours stars come in: mostly white and blue-white, a few warm.
const STAR_COLORS: [(f32, f32, f32); 4] = [
    (0.78, 0.86, 1.0),
    (1.0, 1.0, 1.0),
    (1.0, 0.88, 0.72),
    (1.0, 0.72, 0.66),
];

/// Tints clouds come in.
const CLOUD_TINTS: [(f32, f32, f32); 4] = [
    (0.12, 0.22, 0.6),
    (0.35, 0.15, 0.55),
    (0.1, 0.45, 0.5),
    (0.5, 0.2, 0.3),
];

/// Pick a star colour: the first colours are more likely.
fn star_color(rng: &mut Rng) -> (f32, f32, f32) {
    let roll = rng.range(0.0, 1.0);
    let index = if roll < 0.45 {
        0
    } else if roll < 0.8 {
        1
    } else if roll < 0.95 {
        2
    } else {
        3
    };
    STAR_COLORS[index]
}

fn spawn_sky(commands: Commands, assets: Option<Res<FxAssets>>, rng: ResMut<FxRng>) {
    spawn_sky_for(AppState::Combat, commands, assets, rng);
}

/// Spawn the sky; it goes away when `state` is left.
#[allow(clippy::cast_precision_loss)]
fn spawn_sky_for(
    state: AppState,
    mut commands: Commands,
    assets: Option<Res<FxAssets>>,
    mut rng: ResMut<FxRng>,
) {
    let Some(assets) = assets else {
        return;
    };
    let rng = &mut rng.0;
    for index in 0..7 {
        let tint = CLOUD_TINTS[index % CLOUD_TINTS.len()];
        let alpha = rng.range(0.05, 0.11);
        commands.spawn((
            Name::new("cloud"),
            SkyObject {
                base: Vec2::new(rng.range(0.0, 1.0), rng.range(0.0, 1.0)),
                follow: rng.range(0.95, 0.985),
                kind: SkyKind::Cloud {
                    extent: rng.range(0.8, 1.4),
                    color: Color::srgba(tint.0, tint.1, tint.2, alpha),
                },
            },
            Transform::from_xyz(0.0, 0.0, z::STARS - 5.0 - index as f32 * 0.01)
                .with_rotation(Quat::from_rotation_z(rng.range(0.0, std::f32::consts::TAU))),
            Sprite {
                image: assets.nebula[index % 2].clone(),
                color: Color::srgba(tint.0, tint.1, tint.2, alpha),
                ..default()
            },
            DespawnOnExit(state),
        ));
    }
    for layer in &STAR_LAYERS {
        for _ in 0..layer.count {
            let brightness = rng.range(layer.brightness.0, layer.brightness.1);
            let (red, green, blue) = star_color(rng);
            let color = glow(
                Color::srgba(
                    red * brightness,
                    green * brightness,
                    blue * brightness,
                    0.95,
                ),
                layer.glow,
            );
            commands.spawn((
                Name::new("star"),
                SkyObject {
                    base: Vec2::new(rng.range(0.0, 1.0), rng.range(0.0, 1.0)),
                    follow: rng.range(layer.follow.0, layer.follow.1),
                    kind: SkyKind::Star {
                        size_px: rng.range(layer.size_px.0, layer.size_px.1),
                        speed: rng.range(0.6, 2.4),
                        phase: rng.range(0.0, std::f32::consts::TAU),
                        color,
                    },
                },
                Transform::from_xyz(0.0, 0.0, layer.z),
                Sprite {
                    image: assets.soft_disc.clone(),
                    color,
                    ..default()
                },
                DespawnOnExit(state),
            ));
        }
    }
}

/// The world-space size of the visible area and the camera's position and
/// zoom, if there is a window and a camera.
fn view(
    window: &Query<&Window, With<PrimaryWindow>>,
    camera: &Query<(&Transform, &Projection), With<Camera2d>>,
) -> Option<(Vec2, Vec2, f32)> {
    let window = window.single().ok()?;
    let (transform, projection) = camera.single().ok()?;
    let Projection::Orthographic(ortho) = projection else {
        return None;
    };
    let scale = ortho.scale;
    Some((
        transform.translation.truncate(),
        Vec2::new(window.width(), window.height()) * scale,
        scale,
    ))
}

/// Where an object with this `base` and `follow` sits relative to the camera,
/// on a wrapping `span` that is centred on the camera.
#[must_use]
pub fn wrapped_offset(base: Vec2, follow: f32, camera: Vec2, span: Vec2) -> Vec2 {
    (base * span - camera * (1.0 - follow)).rem_euclid(span) - span * 0.5
}

fn update_sky(
    time: Res<Time<Real>>,
    brightness: Res<SkyBrightness>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Transform, &Projection), With<Camera2d>>,
    mut sky: Query<(&SkyObject, &mut Transform, &mut Sprite), Without<Camera2d>>,
) {
    let Some((center, viewport, scale)) = view(&window, &camera) else {
        return;
    };
    let seconds = time.elapsed_secs();
    for (object, mut transform, mut sprite) in &mut sky {
        let (span, size, color) = match object.kind {
            SkyKind::Star {
                size_px,
                speed,
                phase,
                color,
            } => {
                let twinkle = 0.75 + 0.25 * (seconds * speed + phase).sin();
                (
                    viewport * STAR_SPAN,
                    Vec2::splat(size_px * scale),
                    color.with_alpha(color.alpha() * twinkle),
                )
            }
            SkyKind::Cloud { extent, color } => (
                viewport * CLOUD_SPAN,
                Vec2::splat(viewport.y * extent),
                color,
            ),
        };
        let offset = wrapped_offset(object.base, object.follow, center, span);
        let z = transform.translation.z;
        transform.translation = (center + offset).extend(z);
        sprite.custom_size = Some(size);
        sprite.color = color.with_alpha(color.alpha() * brightness.0);
    }
}

#[derive(Component, Debug)]
struct Vignette;

fn spawn_vignette(
    mut commands: Commands,
    assets: Option<Res<FxAssets>>,
    camera: Query<Entity, With<Camera2d>>,
) {
    let (Some(assets), Ok(camera)) = (assets, camera.single()) else {
        return;
    };
    commands.entity(camera).with_children(|parent| {
        parent.spawn((
            Name::new("vignette"),
            Vignette,
            Sprite {
                image: assets.vignette.clone(),
                color: Color::BLACK,
                ..default()
            },
            Transform::from_xyz(0.0, 0.0, 10.0),
            DespawnOnExit(AppState::Combat),
        ));
    });
}

/// Keep the vignette exactly the size of the screen.
fn update_vignette(
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Transform, &Projection), With<Camera2d>>,
    mut vignettes: Query<&mut Sprite, With<Vignette>>,
) {
    let Some((_, viewport, _)) = view(&window, &camera) else {
        return;
    };
    for mut sprite in &mut vignettes {
        sprite.custom_size = Some(viewport * 1.02);
    }
}

/// Distance outside the arena the dark veil reaches.
const VEIL_REACH: f32 = 8000.0;
/// Width of the bright line on the arena's edge.
const EDGE_WIDTH: f32 = 3.0;

/// A quad `a b c d` (counter-clockwise) whose vertices carry the given alpha:
/// `edge` on `a` and `b`, `inner` on `c` and `d`.
fn quad(vertices: [Vec2; 4], edge: f32, inner: f32) -> (Vec<[f32; 3]>, Vec<[f32; 4]>) {
    let alphas = [edge, edge, inner, inner];
    (
        vertices.iter().map(|v| [v.x, v.y, 0.0]).collect(),
        alphas.iter().map(|alpha| [1.0, 1.0, 1.0, *alpha]).collect(),
    )
}

/// The four sides of a rectangle as quads reaching `depth` from the edge, going
/// `inwards` (towards the middle) or outwards, with alpha `edge` on the edge and
/// `far` at the far side.
#[must_use]
pub fn border_bands(half: Vec2, depth: f32, inwards: bool, edge: f32, far: f32) -> Mesh {
    let sign = if inwards { -1.0 } else { 1.0 };
    let corners = [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(half.x, half.y),
        Vec2::new(-half.x, half.y),
    ];
    // Outward normals of the bottom, right, top and left sides.
    let normals = [-Vec2::Y, Vec2::X, Vec2::Y, -Vec2::X];
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    let mut indices = Vec::new();
    for side in 0..4 {
        let (a, b) = (corners[side], corners[(side + 1) % 4]);
        let push = normals[side] * depth * sign;
        // Extend along the side so the corners are covered.
        let along = (b - a).normalize() * depth;
        let vertices = if inwards {
            [a, b, b + push, a + push]
        } else {
            [a - along, b + along, b + along + push, a - along + push]
        };
        let base = u32::try_from(positions.len()).unwrap_or(0);
        let (quad_positions, quad_colors) = quad(vertices, edge, far);
        positions.extend(quad_positions);
        colors.extend(quad_colors);
        // The vertex order flips with the side of the edge it grows to.
        if inwards {
            indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        } else {
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    let mut mesh = mesh_from(positions, Some(colors), indices);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        vec![[0.0, 0.0, 1.0]; mesh.count_vertices()],
    );
    debug_assert_eq!(mesh.primitive_topology(), PrimitiveTopology::TriangleList);
    mesh
}

/// The outline of a rectangle as four segments.
#[must_use]
pub fn rectangle_segments(half: Vec2) -> Vec<(Vec2, Vec2)> {
    let corners = [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(half.x, half.y),
        Vec2::new(-half.x, half.y),
    ];
    (0..4).map(|i| (corners[i], corners[(i + 1) % 4])).collect()
}

/// The arena border as a glowing frame: a bright line on the edge, a soft glow
/// in the zone where the border pushes back, and a dark veil outside.
fn spawn_arena_frame(
    mut commands: Commands,
    arena: Option<Res<Arena>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let Some(arena) = arena else {
        return;
    };
    let bounds = arena.0;
    let half = bounds.half_extents;
    let glow_material = materials.add(ColorMaterial::from_color(
        glow(style::ACCENT, 1.0).with_alpha(0.3),
    ));
    let line_material = materials.add(ColorMaterial::from_color(
        glow(style::ACCENT, 1.8).with_alpha(0.7),
    ));
    let veil_material = materials.add(ColorMaterial::from_color(Color::srgba(0.0, 0.0, 0.02, 0.6)));
    let parts = [
        (
            "arena glow",
            border_bands(half, bounds.margin, true, 0.35, 0.0),
            glow_material,
            -4.5,
        ),
        (
            "arena edge",
            strip_mesh(&rectangle_segments(half), EDGE_WIDTH),
            line_material,
            -4.4,
        ),
        (
            "arena veil",
            border_bands(half, VEIL_REACH, false, 1.0, 1.0),
            veil_material,
            -4.0,
        ),
    ];
    for (name, mesh, material, depth) in parts {
        commands.spawn((
            Name::new(name),
            Mesh2d(meshes.add(mesh)),
            MeshMaterial2d(material),
            Transform::from_xyz(0.0, 0.0, depth),
            DespawnOnExit(AppState::Combat),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrapped_offset_stays_inside_the_span_around_the_camera() {
        let span = Vec2::new(1000.0, 600.0);
        for camera in [
            Vec2::ZERO,
            Vec2::new(12345.0, -9876.0),
            Vec2::new(-3.0, 70000.0),
        ] {
            for base in [Vec2::ZERO, Vec2::splat(0.5), Vec2::new(0.99, 0.01)] {
                let offset = wrapped_offset(base, 0.4, camera, span);
                assert!(offset.x.abs() <= span.x * 0.5 + 1e-3);
                assert!(offset.y.abs() <= span.y * 0.5 + 1e-3);
            }
        }
    }

    #[test]
    fn farther_layers_slide_less_across_the_screen_when_the_camera_moves() {
        let span = Vec2::splat(10_000.0);
        let base = Vec2::splat(0.5);
        let slide = |follow: f32| {
            let before = wrapped_offset(base, follow, Vec2::ZERO, span);
            let after = wrapped_offset(base, follow, Vec2::new(100.0, 0.0), span);
            (before - after).x
        };
        // An object that follows not at all stays in the world: it slides by
        // the whole camera movement. One that follows fully stays on screen.
        assert!((slide(0.0) - 100.0).abs() < 1e-3);
        assert!(slide(1.0).abs() < 1e-3);
        assert!(slide(0.9) < slide(0.5));
    }

    #[test]
    fn border_bands_cover_four_sides_with_their_alpha_ramp() {
        let mesh = border_bands(Vec2::new(100.0, 60.0), 20.0, true, 0.4, 0.0);
        assert_eq!(mesh.count_vertices(), 16);
        let Some(bevy::mesh::VertexAttributeValues::Float32x4(colors)) =
            mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("vertex colours");
        };
        assert!(colors.iter().any(|c| (c[3] - 0.4).abs() < 1e-6));
        assert!(colors.iter().any(|c| c[3].abs() < 1e-6));
    }

    #[test]
    fn an_inward_band_stays_inside_the_rectangle_and_an_outward_one_outside() {
        let half = Vec2::new(100.0, 60.0);
        let positions = |mesh: &Mesh| -> Vec<[f32; 3]> {
            let Some(bevy::mesh::VertexAttributeValues::Float32x3(positions)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                panic!("positions");
            };
            positions.clone()
        };
        let inward = positions(&border_bands(half, 20.0, true, 1.0, 0.0));
        assert!(
            inward
                .iter()
                .all(|p| p[0].abs() <= half.x + 1e-3 && p[1].abs() <= half.y + 1e-3)
        );
        let outward = positions(&border_bands(half, 20.0, false, 1.0, 1.0));
        assert!(
            outward
                .iter()
                .any(|p| p[0].abs() > half.x + 10.0 || p[1].abs() > half.y + 10.0)
        );
    }

    #[test]
    fn the_outline_is_four_segments_that_close_the_rectangle() {
        let segments = rectangle_segments(Vec2::new(10.0, 5.0));
        assert_eq!(segments.len(), 4);
        for pair in segments.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
        }
        assert_eq!(segments[3].1, segments[0].0);
    }
}
