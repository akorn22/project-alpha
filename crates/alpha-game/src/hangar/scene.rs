//! The world-space part of the hangar: a ship display that can be zoomed and
//! panned, with clickable mount sockets. In the armour layer the armour regions
//! themselves are the click targets; armour mounts have no socket.
//!
//! The hangar deliberately draws the same kind of vector hull as combat, just
//! much larger and with the sockets exposed. The UI panels are ordinary Bevy UI
//! nodes and therefore float above this scene. Everything here despawns with
//! [`AppState::Hangar`].

use alpha_content::defs::{
    ModuleDef, ModuleKind, MountDef, MountFitting, MountKind, MountSize, ShipDef,
};
use alpha_content::id::ShipId;
use alpha_content::{ContentDb, ShipBuild};
use bevy::input::mouse::MouseScrollUnit;
use bevy::picking::mesh_picking::{MeshPickingPlugin, MeshPickingSettings};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::refit::{FleetRefit, RefitShip, loadout_module};
use super::ui::{HangarUi, RefitLayer, weapon_of, weapon_range};
use crate::content::GameContent;
use crate::flight::cursor_world;
use crate::ship::{group_color, hull_mesh, hull_polygons, polygon_mesh};
use crate::state::AppState;

/// The ship is displayed nose-up, so it fits between the left and right panels.
const SHIP_ROTATION: f32 = std::f32::consts::FRAC_PI_2;
/// Share of the window height the hull length fills at the default zoom.
const SHIP_SCREEN_SHARE: f32 = 0.6;
const MIN_SCALE: f32 = 0.025;
const MAX_SCALE: f32 = 2.0;
const PAN_LIMIT: f32 = 1800.0;
const GRID_STEP: f32 = 20.0;
/// Minor grid lines closer than this on screen are not drawn.
const MIN_MINOR_LINE_PIXELS: f32 = 8.0;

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
                display.spawn((
                    Name::new("hull"),
                    Mesh2d(meshes.add(hull_mesh(hull))),
                    MeshMaterial2d(materials.add(rgb(color, 0.34))),
                    Transform::from_xyz(0.0, 0.0, 1.0),
                    Pickable::IGNORE,
                ));
                for (mount_index, mount) in hull.mounts.iter().enumerate() {
                    let module = loadout_module(&ship.spawn, &mount.id)
                        .and_then(|id| db.module(id))
                        .map(|module| &module.def);
                    spawn_slot(display, ship_index, mount_index, mount, module);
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
) {
    let extents = slot_extents(mount);
    let base = mount_color(mount.kind);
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
                spawn_module_shape(slot, extents, base, module);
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

/// A small, kind-specific silhouette. These are placeholders for the distinct
/// weapon and hull models that combat will eventually use.
fn spawn_module_shape(
    parent: &mut ChildSpawnerCommands,
    extents: Vec2,
    base: Color,
    module: &ModuleDef,
) {
    let bright = scale_color(base, 0.95);
    let (size, offset) = match module.effect {
        ModuleKind::Weapon { .. } => (
            Vec2::new(extents.x * 0.95, extents.y * 0.28),
            Vec2::new(extents.x * 0.45, 0.0),
        ),
        ModuleKind::Engine { .. } => (
            Vec2::new(extents.x * 0.42, extents.y * 0.62),
            Vec2::new(-extents.x * 0.12, 0.0),
        ),
        ModuleKind::Armor { .. } => (Vec2::new(extents.x * 0.78, extents.y * 0.78), Vec2::ZERO),
        ModuleKind::Shield { .. } => (Vec2::new(extents.x * 0.58, extents.y * 0.58), Vec2::ZERO),
        ModuleKind::Reactor { .. } | ModuleKind::Battery { .. } => {
            (Vec2::new(extents.x * 0.32, extents.y * 0.32), Vec2::ZERO)
        }
        ModuleKind::Utility => (Vec2::new(extents.x * 0.22, extents.y * 0.22), Vec2::ZERO),
    };
    parent.spawn((
        Sprite::from_color(bright, size),
        Transform::from_xyz(offset.x, offset.y, 2.0),
        Pickable::IGNORE,
    ));
}

// --------------------------------------------------------------------------
// Camera, zoom and pan
// --------------------------------------------------------------------------

fn apply_camera(
    view: Res<HangarView>,
    mut camera: Query<(&mut Transform, &mut Projection), With<Camera2d>>,
) {
    let Ok((mut transform, mut projection)) = camera.single_mut() else {
        return;
    };
    transform.translation.x = view.center.x;
    transform.translation.y = view.center.y;
    if let Projection::Orthographic(ortho) = &mut *projection {
        ortho.scale = view.scale;
    }
}

/// Home frames the selected ship again, whatever the pan and zoom.
fn recenter_view(
    keys: Res<ButtonInput<KeyCode>>,
    content: Option<Res<GameContent>>,
    refit: Res<FleetRefit>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut view: ResMut<HangarView>,
) {
    if keys.just_pressed(KeyCode::Home) {
        view.center = Vec2::ZERO;
        view.scale = fit_scale(content.as_deref(), &refit, window.single().ok());
    }
}

fn on_press(_press: On<PointerPress>, mut view: ResMut<HangarView>) {
    view.drag_travel = 0.0;
}

fn on_pan_drag(drag: On<PointerDrag>, mut view: ResMut<HangarView>) {
    if drag.button != PointerButton::Primary && drag.button != PointerButton::Middle {
        return;
    }
    view.drag_travel += drag.delta.length();
    view.center.x -= drag.delta.x * view.scale;
    view.center.y += drag.delta.y * view.scale;
    view.center = view
        .center
        .clamp(Vec2::splat(-PAN_LIMIT), Vec2::splat(PAN_LIMIT));
}

fn on_scroll(
    scroll: On<PointerScroll>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera2d>>,
    mut view: ResMut<HangarView>,
) {
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.y,
        MouseScrollUnit::Pixel => scroll.y / 48.0,
    };
    if lines.abs() < f32::EPSILON {
        return;
    }
    let (Ok(window), Ok((camera, camera_transform))) = (window.single(), camera.single()) else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let Some(before) = cursor_world(window, camera, camera_transform) else {
        return;
    };

    let factor = (1.0 - lines * 0.12).clamp(0.5, 2.0);
    let scale = (view.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
    let offset = cursor - Vec2::new(window.width(), window.height()) * 0.5;
    let world_offset = Vec2::new(offset.x, -offset.y) * scale;
    view.center = (before - world_offset).clamp(Vec2::splat(-PAN_LIMIT), Vec2::splat(PAN_LIMIT));
    view.scale = scale;
}

// --------------------------------------------------------------------------
// Hover and drawing
// --------------------------------------------------------------------------

fn on_slot_over(
    over: On<PointerOver>,
    state: Res<State<AppState>>,
    refit: Res<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    slots: Query<&Slot>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    if let Ok(slot) = slots.get(over.event_target())
        && slot.ship == refit.selected
    {
        ui.hovered_slot = Some(slot.mount);
    }
}

fn on_slot_out(
    out: On<PointerOut>,
    state: Res<State<AppState>>,
    mut ui: ResMut<HangarUi>,
    slots: Query<&Slot>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    if let Ok(slot) = slots.get(out.event_target())
        && ui.hovered_slot == Some(slot.mount)
    {
        ui.hovered_slot = None;
    }
}

fn update_slot_visuals(
    content: Option<Res<GameContent>>,
    refit: Res<FleetRefit>,
    view: Res<HangarView>,
    ui_scale: Res<UiScale>,
    mut ui: ResMut<HangarUi>,
    mut bodies: Query<
        (
            &SlotBody,
            &mut Sprite,
            &mut Visibility,
            &mut Pickable,
            &mut Transform,
        ),
        Without<SlotBorder>,
    >,
    mut borders: Query<(&SlotBorder, &mut Sprite), Without<SlotBody>>,
) {
    // Fire group of each mount of the selected ship, shown while groups are open.
    let groups: Vec<Option<u8>> = content
        .as_deref()
        .filter(|_| ui.groups_open)
        .and_then(|content| {
            let db = content.db();
            let ship = refit.selected_ship()?;
            let hull = db.ship(&ship.spawn.ship)?;
            Some(
                hull.mounts
                    .iter()
                    .map(|mount| {
                        let module = loadout_module(&ship.spawn, &mount.id)
                            .and_then(|id| db.module(id))
                            .map(|module| &module.def);
                        socket_group(db, ship, mount, module)
                    })
                    .collect(),
            )
        })
        .unwrap_or_default();
    let group_of = |ship: usize, mount: usize| {
        (ship == refit.selected)
            .then(|| groups.get(mount).copied().flatten())
            .flatten()
    };

    for (body, mut sprite, mut visibility, mut pickable, mut transform) in &mut bodies {
        let grow = (MIN_SOCKET_PIXELS * ui_scale.0 * view.scale
            / body.extents.min_element().max(0.01))
        .max(1.0);
        if (transform.scale.x - grow).abs() > 1e-3 {
            transform.scale = Vec3::new(grow, grow, 1.0);
        }
        let selected = refit.selected == body.ship && ui.editing_mount() == Some(body.mount);
        let hovered = refit.selected == body.ship && ui.hovered_slot == Some(body.mount);
        // Armour is fitted by clicking its region, so armour mounts have no
        // socket.
        let on_layer = body.kind != MountKind::Armor && ui.shown_layer().matches(body.kind);
        *visibility = if on_layer {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        *pickable = if on_layer {
            Pickable::default()
        } else {
            Pickable::IGNORE
        };
        // Armour mounts are hovered through their region in the armour layer.
        let hoverable = if body.kind == MountKind::Armor {
            ui.shown_layer() == RefitLayer::Armour
        } else {
            on_layer
        };
        if !hoverable && hovered {
            ui.hovered_slot = None;
        }
        sprite.color = if let Some(group) = group_of(body.ship, body.mount) {
            scale_color(group_color(group), if hovered { 0.55 } else { 0.35 })
        } else if body.filled {
            scale_color(
                body.base,
                if selected {
                    0.55
                } else if hovered {
                    0.4
                } else {
                    0.28
                },
            )
        } else if selected {
            Color::srgba(0.12, 0.24, 0.36, 0.65)
        } else if hovered {
            Color::srgba(0.07, 0.14, 0.22, 0.55)
        } else {
            Color::srgba(0.02, 0.04, 0.07, 0.35)
        };
    }

    for (border, mut sprite) in &mut borders {
        let selected = refit.selected == border.ship && ui.editing_mount() == Some(border.mount);
        let hovered = refit.selected == border.ship && ui.hovered_slot == Some(border.mount);
        sprite.color = if let Some(group) = group_of(border.ship, border.mount) {
            scale_color(group_color(group), if hovered { 1.2 } else { 1.0 })
        } else if selected {
            Color::srgb(0.95, 0.98, 1.0)
        } else if hovered {
            scale_color(border.base, 1.0)
        } else if border.filled {
            scale_color(border.base, 0.78)
        } else {
            Color::srgba(0.48, 0.62, 0.78, 0.55)
        };
    }
}

#[allow(clippy::too_many_lines)]
/// Region click targets exist only in the armour layer.
fn update_region_slots(
    refit: Res<FleetRefit>,
    ui: Res<HangarUi>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut regions: Query<(
        &RegionSlot,
        &MeshMaterial2d<ColorMaterial>,
        &mut Visibility,
        &mut Pickable,
    )>,
) {
    let active = ui.shown_layer() == RefitLayer::Armour;
    for (region, material, mut visibility, mut pickable) in &mut regions {
        let current = refit.selected == region.ship;
        let fill = if current && ui.editing_mount() == Some(region.mount) {
            Color::srgba(1.0, 0.82, 0.42, 0.16)
        } else if current && ui.hovered_slot == Some(region.mount) {
            Color::srgba(0.85, 0.92, 1.0, 0.12)
        } else {
            Color::NONE
        };
        if let Some(mut material) = materials.get_mut(&material.0)
            && material.color != fill
        {
            material.color = fill;
        }
        let (shown, pick) = if active {
            (Visibility::Inherited, Pickable::default())
        } else {
            (Visibility::Hidden, Pickable::IGNORE)
        };
        if *visibility != shown {
            *visibility = shown;
        }
        if *pickable != pick {
            *pickable = pick;
        }
    }
}

fn draw_scene(
    view: Res<HangarView>,
    content: Option<Res<GameContent>>,
    refit: Res<FleetRefit>,
    ui: Res<HangarUi>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut gizmos: Gizmos,
) {
    draw_grid(&view, window.single().ok(), &mut gizmos);

    let (Some(content), Some(ship)) = (content, refit.selected_ship()) else {
        return;
    };
    let Some(hull) = content.db().ship(&ship.spawn.ship) else {
        return;
    };
    let color = content.db().faction_color(ship.spawn.faction.as_ref());
    let rotate = Vec2::from_angle(SHIP_ROTATION);
    let rotate_point = |point: Vec2| {
        Vec2::new(
            point.x * rotate.x - point.y * rotate.y,
            point.x * rotate.y + point.y * rotate.x,
        )
    };
    for polygon in hull_polygons(hull) {
        let outline: Vec<Vec2> = polygon.iter().map(|point| rotate_point(*point)).collect();
        gizmos.linestrip_2d(
            outline.iter().copied().chain(outline.first().copied()),
            rgb(color, 0.9),
        );
    }

    if matches!(ui.shown_layer(), RefitLayer::All | RefitLayer::Armour) {
        let build = content.db().build_ship(&ship.spawn).ok();
        draw_armor_regions(
            hull,
            build.as_ref(),
            ui.editing_mount(),
            &rotate_point,
            &mut gizmos,
        );
    }
    if matches!(ui.shown_layer(), RefitLayer::All | RefitLayer::Weapons) {
        let db = content.db();
        let editing = ui.editing_mount();
        for (index, mount) in hull.mounts.iter().enumerate() {
            if mount.kind != MountKind::Weapon {
                continue;
            }
            let module = loadout_module(&ship.spawn, &mount.id)
                .and_then(|id| db.module(id))
                .map(|module| &module.def);
            let group = socket_group(db, ship, mount, module);
            let (range, tint) = if editing == Some(index) {
                (ui.editing_weapon_range(db), ArcTint::Selected)
            } else if ui.hovered_slot == Some(index) {
                (weapon_of(db, module).map(weapon_range), ArcTint::Selected)
            } else if group.is_some() && group == ui.highlighted_group() {
                (
                    weapon_of(db, module).map(weapon_range),
                    ArcTint::Group(group_color(group.unwrap_or(1))),
                )
            } else {
                (weapon_of(db, module).map(weapon_range), ArcTint::Muted)
            };
            // An empty mount only shows its arc while it is being edited.
            if range.is_some() || editing == Some(index) {
                draw_weapon_arc(hull, mount, range, tint, &rotate_point, &mut gizmos);
            }
        }
    }
    if matches!(ui.shown_layer(), RefitLayer::All | RefitLayer::Engines) {
        draw_engine_vectors(hull, &rotate_point, &mut gizmos);
    }
    if matches!(ui.shown_layer(), RefitLayer::All | RefitLayer::Weapons) {
        draw_group_badges(content.db(), ship, hull, &rotate_point, &mut gizmos);
    }
}

fn draw_group_badges(
    db: &ContentDb,
    ship: &RefitShip,
    hull: &ShipDef,
    rotate_point: &impl Fn(Vec2) -> Vec2,
    gizmos: &mut Gizmos,
) {
    for mount in &hull.mounts {
        if mount.kind != MountKind::Weapon {
            continue;
        }
        let module = loadout_module(&ship.spawn, &mount.id)
            .and_then(|id| db.module(id))
            .map(|module| &module.def);
        let Some(group) = socket_group(db, ship, mount, module) else {
            continue;
        };
        let center = rotate_point(mount.offset);
        let base = center + Vec2::new(-3.2, 3.0);
        let color = group_color(group);
        for pip in 0..group {
            let offset = Vec2::new(f32::from(pip) * 1.5, 0.0);
            gizmos.circle_2d(base + offset, 0.55, color);
        }
    }
}

/// Region outlines, coloured by their armour with the current plating fitted
/// (the hull's base armour if the loadout does not build).
fn draw_armor_regions(
    hull: &ShipDef,
    build: Option<&ShipBuild>,
    editing: Option<usize>,
    rotate_point: &impl Fn(Vec2) -> Vec2,
    gizmos: &mut Gizmos,
) {
    let selected_region = editing
        .and_then(|index| hull.mounts.get(index))
        .filter(|mount| mount.kind == MountKind::Armor)
        .and_then(|mount| mount.armor_region.as_deref());
    for region in &hull.armor_regions {
        if region.polygon.len() < 3 {
            continue;
        }
        let selected = selected_region == Some(region.id.as_str());
        let armor = build
            .and_then(|build| {
                build
                    .armor_regions
                    .iter()
                    .find(|fitted| fitted.id == region.id)
            })
            .map_or(region.armor, |fitted| fitted.armor);
        let color = if selected {
            Color::srgb(1.0, 0.82, 0.42)
        } else {
            armour_color(armor)
        };
        let mut points: Vec<Vec2> = region
            .polygon
            .iter()
            .map(|point| rotate_point(*point))
            .collect();
        points.push(points[0]);
        gizmos.linestrip_2d(points, color);
    }
}

#[derive(Clone, Copy)]
enum ArcTint {
    Muted,
    Selected,
    Group(Color),
}

#[allow(clippy::cast_precision_loss)]
fn draw_weapon_arc(
    hull: &ShipDef,
    mount: &MountDef,
    range: Option<f32>,
    tint: ArcTint,
    rotate_point: &impl Fn(Vec2) -> Vec2,
    gizmos: &mut Gizmos,
) {
    let center = rotate_point(mount.offset);
    let facing = mount.angle + SHIP_ROTATION;
    let half_arc = mount.arc().clamp(0.0, std::f32::consts::PI);
    // True weapon range, so the sector shows reach; a small fallback while empty.
    let radius = range.unwrap_or_else(|| (hull.length * 0.18).max(8.0));
    let steps = 48;
    let (color, facing_color, edge_color) = match tint {
        ArcTint::Selected => (
            Color::srgba(0.95, 0.62, 0.28, 0.75),
            Color::srgba(1.0, 0.78, 0.4, 0.7),
            Color::srgba(0.9, 0.55, 0.24, 0.4),
        ),
        ArcTint::Group(color) => (
            color.with_alpha(0.85),
            color.with_alpha(0.6),
            color.with_alpha(0.5),
        ),
        ArcTint::Muted => (
            Color::srgba(0.6, 0.7, 0.8, 0.16),
            Color::srgba(0.6, 0.7, 0.8, 0.1),
            Color::srgba(0.6, 0.7, 0.8, 0.08),
        ),
    };
    let mut previous = center + Vec2::from_angle(facing + half_arc) * radius;
    for index in 1..=steps {
        let t = index as f32 / steps as f32;
        let angle = facing + half_arc - 2.0 * half_arc * t;
        let point = center + Vec2::from_angle(angle) * radius;
        gizmos.line_2d(previous, point, color);
        previous = point;
    }
    gizmos.line_2d(
        center,
        center + Vec2::from_angle(facing) * radius,
        facing_color,
    );
    for edge in [facing - half_arc, facing + half_arc] {
        gizmos.line_2d(center, center + Vec2::from_angle(edge) * radius, edge_color);
    }
}

fn draw_engine_vectors(hull: &ShipDef, rotate_point: &impl Fn(Vec2) -> Vec2, gizmos: &mut Gizmos) {
    for mount in &hull.mounts {
        if mount.kind != MountKind::Engine {
            continue;
        }
        let center = rotate_point(mount.offset);
        let direction = Vec2::from_angle(mount.angle + SHIP_ROTATION);
        let length = hull.length * 0.14;
        gizmos.line_2d(
            center,
            center + direction * length,
            Color::srgba(0.3, 0.75, 0.95, 0.45),
        );
        let tip = center + direction * length;
        let left = Vec2::from_angle(mount.angle + SHIP_ROTATION + 2.5) * length * 0.22;
        let right = Vec2::from_angle(mount.angle + SHIP_ROTATION - 2.5) * length * 0.22;
        gizmos.line_2d(tip, tip + left, Color::srgba(0.3, 0.75, 0.95, 0.45));
        gizmos.line_2d(tip, tip + right, Color::srgba(0.3, 0.75, 0.95, 0.45));
    }
}

/// Grid lines over the visible area. Absolute world lines decide the
/// major/minor pattern, so it does not slide or shimmer while panning.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn draw_grid(view: &HangarView, window: Option<&Window>, gizmos: &mut Gizmos) {
    let half = window.map_or(Vec2::new(1280.0, 720.0), |window| {
        Vec2::new(window.width(), window.height()) * 0.5
    }) * view.scale
        + GRID_STEP;
    let low = view.center - half;
    let high = view.center + half;
    // Zoomed far out, the minor lines would be a dense haze: major lines only.
    let minor = GRID_STEP / view.scale >= MIN_MINOR_LINE_PIXELS;
    let range =
        |from: f32, to: f32| (from / GRID_STEP).floor() as i64..=(to / GRID_STEP).ceil() as i64;
    for index in range(low.x, high.x) {
        let major = index.rem_euclid(5) == 0;
        if major || minor {
            let x = index as f32 * GRID_STEP;
            gizmos.line_2d(Vec2::new(x, low.y), Vec2::new(x, high.y), grid_color(major));
        }
    }
    for index in range(low.y, high.y) {
        let major = index.rem_euclid(5) == 0;
        if major || minor {
            let y = index as f32 * GRID_STEP;
            gizmos.line_2d(Vec2::new(low.x, y), Vec2::new(high.x, y), grid_color(major));
        }
    }
}

fn grid_color(major: bool) -> Color {
    if major {
        Color::srgba(0.16, 0.28, 0.42, 0.28)
    } else {
        Color::srgba(0.12, 0.2, 0.3, 0.12)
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
        MountKind::Engine => Vec2::new(base * 1.0, base * 0.9),
        MountKind::Armor => Vec2::splat(base * 1.35),
        MountKind::Shield => Vec2::splat(base * 1.2),
        MountKind::Reactor | MountKind::Battery | MountKind::Utility => Vec2::splat(base),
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

fn mount_color(kind: MountKind) -> Color {
    match kind {
        MountKind::Weapon => Color::srgb(0.95, 0.55, 0.24),
        MountKind::Engine => Color::srgb(0.3, 0.75, 0.95),
        MountKind::Armor => Color::srgb(0.58, 0.65, 0.72),
        MountKind::Shield => Color::srgb(0.4, 0.55, 1.0),
        MountKind::Reactor => Color::srgb(0.95, 0.8, 0.3),
        MountKind::Battery => Color::srgb(0.65, 0.9, 0.35),
        MountKind::Utility => Color::srgb(0.4, 0.85, 0.5),
    }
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
