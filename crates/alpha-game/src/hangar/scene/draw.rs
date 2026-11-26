//! The gizmo drawing of the displayed hull: outline, armour regions, sockets,
//! group badges, weapon arcs, engine vectors and the grid.

use alpha_content::defs::{MountDef, MountKind, ShipDef};
use alpha_content::{ContentDb, ShipBuild};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::{
    GRID_STEP, HangarView, MAJOR_FADE, MINOR_FADE, SHIP_ROTATION, armour_color, rgb, socket_group,
};
use crate::content::GameContent;
use crate::hangar::refit::{FleetRefit, RefitShip, loadout_module};
use crate::hangar::ui::{HangarUi, RefitLayer, weapon_of, weapon_range};
use crate::ship::{group_color, hull_polygons};

pub(super) fn draw_scene(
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

pub(super) fn draw_group_badges(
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
pub(super) fn draw_armor_regions(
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
pub(super) enum ArcTint {
    Muted,
    Selected,
    Group(Color),
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn draw_weapon_arc(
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
        // Sectors the hull blocks are left out of the arc.
        let middle = angle + half_arc / steps as f32;
        if !mount.is_blind(middle - SHIP_ROTATION) {
            gizmos.line_2d(previous, point, color);
        }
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

pub(super) fn draw_engine_vectors(
    hull: &ShipDef,
    rotate_point: &impl Fn(Vec2) -> Vec2,
    gizmos: &mut Gizmos,
) {
    for mount in &hull.mounts {
        if mount.kind != MountKind::Thruster {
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
pub(super) fn draw_grid(view: &HangarView, window: Option<&Window>, gizmos: &mut Gizmos) {
    let half = window.map_or(Vec2::new(1280.0, 720.0), |window| {
        Vec2::new(window.width(), window.height()) * 0.5
    }) * view.scale
        + GRID_STEP;
    let low = view.center - half;
    let high = view.center + half;
    // Zoomed out the lines would be a dense haze: each kind fades out as its
    // on-screen spacing shrinks.
    let minor = grid_alpha(GRID_STEP / view.scale, MINOR_FADE);
    let major = grid_alpha(5.0 * GRID_STEP / view.scale, MAJOR_FADE);
    let range =
        |from: f32, to: f32| (from / GRID_STEP).floor() as i64..=(to / GRID_STEP).ceil() as i64;
    for index in range(low.x, high.x) {
        let is_major = index.rem_euclid(5) == 0;
        let color = grid_color(is_major, if is_major { major } else { minor });
        if color.alpha() > 0.0 {
            let x = index as f32 * GRID_STEP;
            gizmos.line_2d(Vec2::new(x, low.y), Vec2::new(x, high.y), color);
        }
    }
    for index in range(low.y, high.y) {
        let is_major = index.rem_euclid(5) == 0;
        let color = grid_color(is_major, if is_major { major } else { minor });
        if color.alpha() > 0.0 {
            let y = index as f32 * GRID_STEP;
            gizmos.line_2d(Vec2::new(low.x, y), Vec2::new(high.x, y), color);
        }
    }
}

/// How visible grid lines are, from 0 (gone) to 1, for their on-screen spacing:
/// gone at or below `fade.0` pixels, fully visible at `fade.1` and above.
pub(super) fn grid_alpha(spacing_px: f32, fade: (f32, f32)) -> f32 {
    ((spacing_px - fade.0) / (fade.1 - fade.0)).clamp(0.0, 1.0)
}

pub(super) fn grid_color(major: bool, visibility: f32) -> Color {
    let base = if major {
        Color::srgba(0.16, 0.28, 0.42, 0.28)
    } else {
        Color::srgba(0.12, 0.2, 0.3, 0.12)
    };
    base.with_alpha(base.alpha() * visibility)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hangar::scene::{MAJOR_FADE, MINOR_FADE};

    #[test]
    fn grid_lines_fade_out_as_the_zoom_shrinks_their_spacing() {
        assert_eq!(grid_alpha(8.0, MINOR_FADE), 0.0);
        assert_eq!(grid_alpha(16.0, MINOR_FADE), 0.0);
        assert!((grid_alpha(22.0, MINOR_FADE) - 0.5).abs() < 1e-6);
        assert_eq!(grid_alpha(40.0, MINOR_FADE), 1.0);
        // Major lines hold on longer than minor ones.
        assert!(grid_alpha(20.0, MAJOR_FADE) == 0.0 && grid_alpha(20.0, MINOR_FADE) > 0.0);
        assert_eq!(grid_color(false, 0.0).alpha(), 0.0);
    }
}
