//! The world-space part of the hangar: a ship display that can be zoomed and
//! panned, with clickable mount sockets. In the armour layer the armour regions
//! themselves are the click targets; armour mounts have no socket.
//!
//! The hangar deliberately draws the same kind of vector hull as combat, just
//! much larger and with the sockets exposed. The UI panels are ordinary Bevy UI
//! nodes and therefore float above this scene. Everything here despawns with
//! [`AppState::Hangar`].
//!
//! * [`camera`] — framing, zoom and pan.
//! * [`slots`] — hovering and picking sockets and armour regions.
//! * [`draw`] — the gizmos for the hull, sockets, arcs and grid.

use alpha_content::ContentDb;
use alpha_content::defs::{
    ModuleDef, ModuleKind, MountDef, MountFitting, MountKind, MountSize, ShipDef, WeaponClass,
};
use alpha_content::id::ShipId;
use bevy::picking::mesh_picking::{MeshPickingPlugin, MeshPickingSettings};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::refit::{FleetRefit, RefitShip, loadout_module};

use crate::content::GameContent;
use crate::render::glyphs::{self, glyph_color, glyph_of, slot_color};
use crate::ship::polygon_mesh;
use crate::state::AppState;

mod camera;
mod draw;
mod slots;

use camera::{apply_camera, on_pan_drag, on_press, on_scroll, recenter_view};
use draw::draw_scene;
use slots::{on_slot_out, on_slot_over, update_region_slots, update_slot_visuals};

/// The ship is displayed nose-up, so it fits between the left and right panels.
const SHIP_ROTATION: f32 = std::f32::consts::FRAC_PI_2;
/// Share of the window height the hull length fills at the default zoom.
const SHIP_SCREEN_SHARE: f32 = 0.6;
const MIN_SCALE: f32 = 0.025;
const MAX_SCALE: f32 = 2.0;
const PAN_LIMIT: f32 = 1800.0;
const GRID_STEP: f32 = 20.0;
/// On-screen spacing in pixels at which grid lines are gone and fully visible:
/// minor lines (every step) and major lines (every fifth).
const MINOR_FADE: (f32, f32) = (16.0, 28.0);
const MAJOR_FADE: (f32, f32) = (24.0, 40.0);

pub(super) struct HangarScenePlugin;

impl Plugin for HangarScenePlugin {
    fn build(&self, app: &mut App) {
        // Armour regions are picked as meshes. Only entities with `Pickable`
        // and cameras marked `MeshPickingCamera` take part, so combat hulls
        // are never ray cast.
        app.add_plugins(MeshPickingPlugin)
            .insert_resource(MeshPickingSettings {
                require_markers: true,
                ..default()
            })
            .init_resource::<HangarView>()
            .init_resource::<HangarScene>()
            .add_systems(OnEnter(AppState::Hangar), setup_scene)
            .add_systems(
                Update,
                (
                    sync_scene,
                    recenter_view,
                    apply_camera,
                    update_slot_visuals,
                    update_region_slots,
                    draw_scene,
                )
                    .chain()
                    .run_if(in_state(AppState::Hangar)),
            )
            .add_observer(on_slot_over)
            .add_observer(on_slot_out);
    }
}

#[derive(Resource)]
pub(super) struct HangarView {
    pub(super) center: Vec2,
    pub(super) scale: f32,
    /// Pixels the pointer has dragged since the last press, so a click that
    /// ends a pan does not open the picker.
    pub(super) drag_travel: f32,
}

impl Default for HangarView {
    fn default() -> Self {
        Self {
            center: Vec2::ZERO,
            scale: 0.11,
            drag_travel: 0.0,
        }
    }
}

/// Pointer travel beyond which a press counts as a drag, not a click.
pub(super) const CLICK_SLOP: f32 = 4.0;

#[derive(Resource, Default)]
struct HangarScene {
    key: Option<SceneKey>,
}

#[derive(Clone, PartialEq)]
struct SceneKey {
    index: usize,
    hull: ShipId,
    loadout: Vec<MountFitting>,
}

#[derive(Component)]
struct HangarSceneRoot;

#[derive(Component)]
struct ShipDisplay;

/// A clickable mount socket on the displayed ship.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct Slot {
    pub(super) ship: usize,
    pub(super) mount: usize,
}

/// An armour region's click target; it also carries the [`Slot`] of the
/// armour mount that plates the region. Filled faintly when hovered or
/// selected.
#[derive(Component)]
struct RegionSlot {
    ship: usize,
    mount: usize,
}

#[derive(Component)]
struct SlotBody {
    ship: usize,
    mount: usize,
    kind: MountKind,
    base: Color,
    filled: bool,
    /// Socket size in hull units, before the minimum on-screen size.
    extents: Vec2,
}

/// Sockets never get smaller than this on screen (in UI units), so the small
/// mounts of a big hull stay visible and clickable.
const MIN_SOCKET_PIXELS: f32 = 14.0;

#[derive(Component)]
struct SlotBorder {
    ship: usize,
    mount: usize,
    base: Color,
    filled: bool,
}

// --------------------------------------------------------------------------
// Setup and scene rebuilding
// --------------------------------------------------------------------------

fn setup_scene(
    mut commands: Commands,
    content: Option<Res<GameContent>>,
    refit: Res<FleetRefit>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut view: ResMut<HangarView>,
    mut scene: ResMut<HangarScene>,
) {
    scene.key = None;
    *view = HangarView {
        center: Vec2::ZERO,
        scale: fit_scale(content.as_deref(), &refit, window.single().ok()),
        drag_travel: 0.0,
    };

    let root = commands
        .spawn((
            Name::new("hangar scene"),
            Transform::default(),
            Visibility::default(),
            HangarSceneRoot,
            DespawnOnExit(AppState::Hangar),
        ))
        .id();
    commands.entity(root).with_children(|parent| {
        // A transparent, screen-sized pick target: dragging or scrolling over
        // empty space pans and zooms. It is behind everything else, but well
        // inside the camera's depth range: on the far plane, frustum culling
        // can drop it, and an unseen sprite is not pickable.
        parent.spawn((
            Name::new("hangar backdrop"),
            Sprite::from_color(Color::NONE, Vec2::splat(20_000.0)),
            Transform::from_xyz(0.0, 0.0, -500.0),
            Pickable::default(),
        ));
    });
    commands
        .entity(root)
        .observe(on_press)
        .observe(on_pan_drag)
        .observe(on_scroll);
}

fn fit_scale(content: Option<&GameContent>, refit: &FleetRefit, window: Option<&Window>) -> f32 {
    content
        .and_then(|content| {
            let ship = refit.selected_ship()?;
            content.db().ship(&ship.spawn.ship)
        })
        .map_or(HangarView::default().scale, |hull| {
            framed_scale(hull.length, window)
        })
}

/// Camera scale (world units per pixel) that fits a hull of `length` into
/// [`SHIP_SCREEN_SHARE`] of the window height.
fn framed_scale(length: f32, window: Option<&Window>) -> f32 {
    let height = window.map_or(720.0, Window::height).max(1.0);
    (length / (height * SHIP_SCREEN_SHARE)).clamp(MIN_SCALE, MAX_SCALE)
}

#[allow(clippy::too_many_arguments)]
fn sync_scene(
    mut commands: Commands,
    content: Option<Res<GameContent>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    refit: Res<FleetRefit>,
    mut view: ResMut<HangarView>,
    mut scene: ResMut<HangarScene>,
    roots: Query<Entity, With<HangarSceneRoot>>,
    displays: Query<Entity, With<ShipDisplay>>,
    window: Query<&Window, With<PrimaryWindow>>,
) {
    let (Some(content), Ok(root)) = (content, roots.single()) else {
        return;
    };
    let Some(ship) = refit.selected_ship() else {
        return;
    };
    let Some(hull) = content.db().ship(&ship.spawn.ship) else {
        return;
    };
    let key = SceneKey {
        index: refit.selected,
        hull: ship.spawn.ship.clone(),
        loadout: ship.spawn.loadout.clone(),
    };
    if scene.key.as_ref() == Some(&key) {
        return;
    }

    let ship_changed = scene
        .key
        .as_ref()
        .is_none_or(|old| old.index != key.index || old.hull != key.hull);
    if let Ok(old) = displays.single() {
        commands.entity(old).despawn();
    }
    if ship_changed {
        view.center = Vec2::ZERO;
        view.scale = framed_scale(hull.length, window.single().ok());
    }

    spawn_ship_display(
        &mut commands,
        root,
        content.db(),
        &mut meshes,
        &mut materials,
        refit.selected,
        hull,
        ship,
    );
    scene.key = Some(key);
}

#[allow(clippy::too_many_arguments)]
fn spawn_ship_display(
    commands: &mut Commands,
    root: Entity,
    db: &ContentDb,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    ship_index: usize,
    hull: &ShipDef,
    ship: &RefitShip,
) {
    let color = db.faction_color(ship.spawn.faction.as_ref());

    commands.entity(root).with_children(|parent| {
        parent
            .spawn((
                Name::new("ship display"),
                ShipDisplay,
                Transform::from_rotation(Quat::from_rotation_z(SHIP_ROTATION)),
                Visibility::default(),
            ))
            .with_children(|display| {
                let fitted = hull.mounts.iter().filter_map(|mount| {
                    let module =
                        loadout_module(&ship.spawn, &mount.id).and_then(|id| db.module(id))?;
                    Some((mount, &module.def))
                });
                let plating = crate::render::hull_visuals::tiers_of(hull, fitted);
                display
                    .spawn((
                        Name::new("hull"),
                        Transform::from_xyz(0.0, 0.0, 1.0),
                        Visibility::default(),
                        Pickable::IGNORE,
                    ))
                    .with_children(|hull_parts| {
                        crate::render::hull_visuals::spawn_static_hull(
                            hull_parts,
                            hull,
                            rgb(color, 1.0),
                            &plating,
                            meshes,
                            materials,
                        );
                    });
                for (mount_index, mount) in hull.mounts.iter().enumerate() {
                    let module = loadout_module(&ship.spawn, &mount.id)
                        .and_then(|id| db.module(id))
                        .map(|module| &module.def);
                    let class = module.and_then(|module| {
                        module
                            .effect
                            .weapon()
                            .and_then(|weapon| db.weapon(weapon))
                            .map(|weapon| weapon.class)
                    });
                    spawn_slot(display, ship_index, mount_index, mount, module, class);
                }

                // Each armour region opens the picker of the mount that
                // plates it.
                for region in &hull.armor_regions {
                    let Some(mount_index) = hull.mounts.iter().position(|mount| {
                        mount.kind == MountKind::Armor
                            && mount.armor_region.as_deref() == Some(region.id.as_str())
                    }) else {
                        continue;
                    };
                    display.spawn((
                        Name::new("armour region"),
                        RegionSlot {
                            ship: ship_index,
                            mount: mount_index,
                        },
                        Slot {
                            ship: ship_index,
                            mount: mount_index,
                        },
                        Mesh2d(meshes.add(polygon_mesh(std::slice::from_ref(&region.polygon)))),
                        MeshMaterial2d(materials.add(Color::NONE)),
                        Transform::from_xyz(0.0, 0.0, 1.5),
                        Visibility::Hidden,
                        Pickable::IGNORE,
                    ));
                }
            });
    });
}

fn socket_group(
    db: &ContentDb,
    ship: &RefitShip,
    mount: &MountDef,
    module: Option<&ModuleDef>,
) -> Option<u8> {
    let ModuleKind::Weapon { weapon } = &module?.effect else {
        return None;
    };
    let explicit = ship
        .spawn
        .loadout
        .iter()
        .find(|fitting| fitting.mount == mount.id)
        .and_then(|fitting| fitting.group);
    Some(explicit.unwrap_or_else(|| {
        let pd = db
            .weapon(weapon)
            .and_then(|weapon| weapon.projectile.as_ref())
            .is_some_and(|projectile| projectile.anti_projectile);
        if pd { 2 } else { 1 }
    }))
}

fn spawn_slot(
    parent: &mut ChildSpawnerCommands,
    ship: usize,
    mount_index: usize,
    mount: &MountDef,
    module: Option<&ModuleDef>,
    class: Option<WeaponClass>,
) {
    let extents = slot_extents(mount);
    let base = slot_color(mount.kind, mount.weapon_class);
    let filled = module.is_some();
    let body_color = if filled {
        scale_color(base, 0.28)
    } else {
        Color::srgba(0.02, 0.04, 0.07, 0.35)
    };
    let border_color = if filled {
        scale_color(base, 0.85)
    } else {
        Color::srgba(0.48, 0.62, 0.78, 0.55)
    };

    parent
        .spawn((
            Name::new("mount socket"),
            Slot {
                ship,
                mount: mount_index,
            },
            SlotBody {
                ship,
                mount: mount_index,
                kind: mount.kind,
                base,
                filled,
                extents,
            },
            Sprite::from_color(body_color, extents),
            Transform::from_xyz(mount.offset.x, mount.offset.y, 3.0)
                .with_rotation(Quat::from_rotation_z(mount.angle)),
            Pickable::default(),
        ))
        .with_children(|slot| {
            spawn_border(slot, extents, border_color, ship, mount_index, base, filled);
            if let Some(module) = module {
                spawn_module_shape(slot, extents, module, class);
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn spawn_border(
    parent: &mut ChildSpawnerCommands,
    extents: Vec2,
    color: Color,
    ship: usize,
    mount: usize,
    base: Color,
    filled: bool,
) {
    let thickness = (extents.x.min(extents.y) * 0.13).max(0.55);
    let half_x = (extents.x - thickness) * 0.5;
    let half_y = (extents.y - thickness) * 0.5;
    let mut bars = vec![
        (Vec2::new(extents.x, thickness), Vec2::new(0.0, half_y)),
        (Vec2::new(extents.x, thickness), Vec2::new(0.0, -half_y)),
        (Vec2::new(thickness, extents.y), Vec2::new(half_x, 0.0)),
        (Vec2::new(thickness, extents.y), Vec2::new(-half_x, 0.0)),
    ];
    if !filled {
        // An empty socket gets a dashed outline: each side as three dashes.
        bars = bars
            .into_iter()
            .flat_map(|(size, offset)| {
                let along_x = size.x > size.y;
                let length = if along_x { size.x } else { size.y };
                let dash = length / 5.0;
                [-2.0_f32, 0.0, 2.0].map(move |step| {
                    let shift = step * dash;
                    if along_x {
                        (Vec2::new(dash, size.y), offset + Vec2::new(shift, 0.0))
                    } else {
                        (Vec2::new(size.x, dash), offset + Vec2::new(0.0, shift))
                    }
                })
            })
            .collect();
    }
    for (size, offset) in bars {
        parent.spawn((
            Sprite::from_color(color, size),
            Transform::from_xyz(offset.x, offset.y, 1.0),
            SlotBorder {
                ship,
                mount,
                base,
                filled,
            },
            Pickable::IGNORE,
        ));
    }
}

/// The module's glyph (see [`glyphs`]), drawn inside its slot.
fn spawn_module_shape(
    parent: &mut ChildSpawnerCommands,
    extents: Vec2,
    module: &ModuleDef,
    class: Option<WeaponClass>,
) {
    let Some(glyph) = glyph_of(module, class) else {
        // Armour plating fills the slot: the region it covers shows it.
        parent.spawn((
            Sprite::from_color(
                scale_color(Color::srgb(0.58, 0.65, 0.72), 0.95),
                extents * 0.78,
            ),
            Transform::from_xyz(0.0, 0.0, 2.0),
            Pickable::IGNORE,
        ));
        return;
    };
    let color = glyph_color(glyph);
    let scale = extents.min_element() * 0.95;
    let mut depth = 0.0_f32;
    for part in glyphs::parts(glyph) {
        depth += 0.01;
        parent.spawn((
            Sprite::from_color(
                scale_color(color, 0.3 + 0.65 * part.shade),
                part.size * scale,
            ),
            Transform::from_xyz(
                part.offset.x * extents.x,
                part.offset.y * extents.y,
                2.0 + depth,
            )
            .with_rotation(Quat::from_rotation_z(part.rotation)),
            Pickable::IGNORE,
        ));
    }
}

// --------------------------------------------------------------------------
// Shapes and colours
// --------------------------------------------------------------------------

fn slot_extents(mount: &MountDef) -> Vec2 {
    let base = match mount.size {
        MountSize::Small => 5.4,
        MountSize::Medium => 8.2,
        MountSize::Large => 12.0,
    };
    match mount.kind {
        MountKind::Weapon => Vec2::new(base * 1.65, base * 0.72),
        MountKind::Thruster => Vec2::new(base * 1.0, base * 0.9),
        MountKind::Armor => Vec2::splat(base * 1.35),
        MountKind::System => Vec2::splat(base * 1.2),
    }
}

fn armour_color(value: f32) -> Color {
    let strength = (value / 20.0).clamp(0.0, 1.0);
    Color::srgba(
        0.42 + 0.35 * strength,
        0.6 + 0.2 * strength,
        0.85 - 0.1 * strength,
        0.45,
    )
}

fn scale_color(color: Color, factor: f32) -> Color {
    let srgb = color.to_srgba();
    Color::srgba(
        (srgb.red * factor).clamp(0.0, 1.0),
        (srgb.green * factor).clamp(0.0, 1.0),
        (srgb.blue * factor).clamp(0.0, 1.0),
        1.0,
    )
}

fn rgb(color: [u8; 3], factor: f32) -> Color {
    Color::srgb(
        (f32::from(color[0]) / 255.0 * factor).clamp(0.0, 1.0),
        (f32::from(color[1]) / 255.0 * factor).clamp(0.0, 1.0),
        (f32::from(color[2]) / 255.0 * factor).clamp(0.0, 1.0),
    )
}
