//! The own-ship panel (schematic and weapon groups, bottom left) and the
//! target panel, which floats next to the targeted ship.
//!
//! Schematics are drawn with gizmos in world space, placed over an empty UI
//! slot, because UI is drawn on top of the world and cannot draw polygons.
//! Both use the muted HUD palette: grey, and one accent for losses.

use alpha_sim::damage::ArmorRegion;
use alpha_sim::shield::{ShieldState, ShieldStatus};
use bevy::math::Isometry2d;
use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;
use bevy::window::PrimaryWindow;

use super::{ACCENT, MUTED, MUTED_DIM, label};
use crate::render::style;
use crate::ship::fleet::Tactical;
use crate::ship::{
    Health, PlayerShip, SelectedTarget, ShipBody, ShipInfo, ShipSystems, group_color,
    priority_label,
};

const WEAPON_ROWS: usize = 16;
const OWN_SCHEMATIC: f32 = 170.0;
const TARGET_SCHEMATIC: f32 = 84.0;
const TARGET_TEXT_WIDTH: f32 = 176.0;
const TARGET_PAD: f32 = 6.0;
const TARGET_GAP: f32 = 8.0;
/// Space between the targeted hull and its panel, in pixels.
const TARGET_OFFSET: f32 = 22.0;
/// Keeps the panel this far from the window edges.
const SCREEN_MARGIN: f32 = 8.0;

#[derive(Component)]
pub(super) struct WeaponRow(usize);
#[derive(Component)]
pub(super) struct OwnSchematic;
#[derive(Component)]
pub(super) struct TargetSchematic;
#[derive(Component)]
pub(super) struct TargetPanel;
#[derive(Component)]
pub(super) enum TargetText {
    Name,
    Status,
    Integrity,
    Shield,
    Systems,
}
#[derive(Component)]
pub(super) struct TargetHullFill;

/// Where the target panel's schematic is centred this frame, in UI units
/// (window pixels divided by [`UiScale`]). Set when the panel is placed, read when drawing, so the
/// schematic moves with the panel without waiting for the next UI layout.
#[derive(Resource, Default)]
pub(super) struct TargetAnchor(Option<Vec2>);

fn schematic_slot(size: f32) -> (Node, BorderColor) {
    (
        Node {
            width: px(size),
            height: px(size),
            border: UiRect::all(px(1.0)),
            ..default()
        },
        BorderColor::all(style::PANEL_BORDER.with_alpha(0.35)),
    )
}

pub(super) fn spawn_own_panel(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::FlexEnd,
            column_gap: px(12.0),
            ..default()
        })
        .with_children(|panel| {
            panel.spawn((schematic_slot(OWN_SCHEMATIC), OwnSchematic));
            panel
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::all(px(8.0)),
                        row_gap: px(1.0),
                        border: UiRect::all(px(1.0)),
                        ..default()
                    },
                    BackgroundColor(style::PANEL_FILL),
                    BorderColor::all(style::PANEL_BORDER),
                ))
                .with_children(|rows| {
                    for index in 0..WEAPON_ROWS {
                        rows.spawn((label("", 12.0, MUTED_DIM), WeaponRow(index)));
                    }
                });
        });
}

pub(super) fn spawn_target_panel(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Name::new("target panel"),
            Node {
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::FlexStart,
                padding: UiRect::all(px(TARGET_PAD)),
                column_gap: px(TARGET_GAP),
                display: Display::None,
                ..default()
            },
            TargetPanel,
        ))
        .with_children(|panel| {
            panel.spawn((schematic_slot(TARGET_SCHEMATIC), TargetSchematic));
            panel
                .spawn((
                    Node {
                        width: px(TARGET_TEXT_WIDTH),
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::all(px(6.0)),
                        row_gap: px(2.0),
                        border: UiRect::all(px(1.0)),
                        ..default()
                    },
                    BackgroundColor(style::PANEL_FILL),
                    BorderColor::all(style::DANGER.with_alpha(0.5)),
                ))
                .with_children(|text| {
                    text.spawn((label("", 13.0, MUTED), TargetText::Name));
                    text.spawn((
                        Node {
                            width: percent(100.0),
                            height: px(3.0),
                            margin: UiRect::vertical(px(2.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.4, 0.44, 0.5, 0.25)),
                    ))
                    .with_children(|bar| {
                        bar.spawn((
                            Node {
                                width: percent(100.0),
                                height: percent(100.0),
                                ..default()
                            },
                            BackgroundColor(MUTED),
                            TargetHullFill,
                        ));
                    });
                    for kind in [
                        TargetText::Status,
                        TargetText::Integrity,
                        TargetText::Shield,
                        TargetText::Systems,
                    ] {
                        text.spawn((label("", 11.0, MUTED_DIM), kind));
                    }
                });
        });
}

/// Status text and colour of one weapon.
fn weapon_status(module: &crate::ship::ModuleRuntime) -> (String, Color) {
    let Some(weapon) = &module.weapon else {
        return (String::new(), MUTED_DIM);
    };
    if !module.operational {
        return ("OFFLINE".to_owned(), ACCENT);
    }
    if module.disrupted > 0.0 {
        return (format!("DISRUPTED {:.0}s", module.disrupted.ceil()), MUTED);
    }
    let ammo = weapon.spec.ammo.map(|ammo| {
        let reloads = weapon.state.reloads_left();
        if reloads == u32::MAX {
            format!("{}/{}", weapon.state.rounds(), ammo.capacity)
        } else {
            format!("{}/{} +{reloads}", weapon.state.rounds(), ammo.capacity)
        }
    });
    if weapon.state.reloading() {
        return (
            format!(
                "RELOAD {:.1}s  {}",
                weapon.state.reload_remaining(),
                ammo.unwrap_or_default()
            ),
            MUTED,
        );
    }
    if weapon.spec.ammo.is_some() && weapon.state.rounds() == 0 {
        return ("EMPTY".to_owned(), ACCENT);
    }
    let cadence = if weapon.state.ready() {
        "READY".to_owned()
    } else {
        format!("{:.1}s", weapon.state.cooldown())
    };
    match ammo {
        Some(ammo) => (format!("{cadence}  {ammo}"), MUTED_DIM),
        None => (cadence, MUTED_DIM),
    }
}

/// The weapon panel as lines: a header per fire group with weapons, then one
/// line per weapon.
fn weapon_lines(systems: &ShipSystems) -> Vec<(String, Color)> {
    let mut lines = Vec::new();
    for group in 1..=5_u8 {
        let weapons: Vec<_> = systems
            .modules
            .iter()
            .filter(|module| {
                module
                    .weapon
                    .as_ref()
                    .is_some_and(|weapon| weapon.group == group)
            })
            .collect();
        if weapons.is_empty() {
            continue;
        }
        let bit = 1_u8 << (group - 1);
        let selected = systems.selected_groups & bit != 0;
        let auto = systems.autofire_groups & bit != 0;
        let mut header = format!("GROUP {group}");
        if selected {
            header.push_str("  SELECTED");
        }
        if auto {
            header.push_str("  AUTO ");
            header.push_str(priority_label(
                systems.group_priorities[usize::from(group - 1)],
            ));
        }
        let color = if selected {
            group_color(group)
        } else {
            group_color(group).with_alpha(0.55)
        };
        lines.push((header, color));
        for module in weapons {
            let (status, color) = weapon_status(module);
            lines.push((format!("  {}  {status}", module.module.name), color));
        }
    }
    if lines.is_empty() {
        lines.push(("NO WEAPONS".to_owned(), MUTED_DIM));
    }
    lines
}

pub(super) fn update_weapon_rows(
    player: Query<&ShipSystems, With<PlayerShip>>,
    mut rows: Query<(&WeaponRow, &mut Text, &mut TextColor, &mut Node)>,
) {
    let Ok(systems) = player.single() else {
        return;
    };
    let lines = weapon_lines(systems);
    for (row, mut text, mut color, mut node) in &mut rows {
        let display = if let Some((line, line_color)) = lines.get(row.0) {
            if text.0 != *line {
                text.0.clone_from(line);
            }
            color.0 = *line_color;
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
}

/// World point to logical window pixels, (0, 0) top left, for a camera at
/// `camera` with orthographic `scale`.
fn world_to_screen(point: Vec2, window: &Window, camera: &Transform, scale: f32) -> Vec2 {
    let offset = (point - camera.translation.truncate()) / scale.max(f32::EPSILON);
    Vec2::new(
        window.width() * 0.5 + offset.x,
        window.height() * 0.5 - offset.y,
    )
}

/// Logical window pixels to a world point; the inverse of [`world_to_screen`].
fn screen_to_world(point: Vec2, window: &Window, camera: &Transform, scale: f32) -> Vec2 {
    let offset = Vec2::new(
        point.x - window.width() * 0.5,
        window.height() * 0.5 - point.y,
    );
    camera.translation.truncate() + offset * scale
}

/// Top-left corner of the target panel: right of the ship, or left of it when
/// there is no room, kept inside the window so an off-screen target pins the
/// panel to the nearest edge.
fn place_panel(ship: Vec2, clearance: f32, panel: Vec2, window: Vec2) -> Vec2 {
    let gap = clearance + TARGET_OFFSET;
    let mut left = ship.x + gap;
    if left + panel.x > window.x - SCREEN_MARGIN {
        left = ship.x - gap - panel.x;
    }
    let top = ship.y - panel.y * 0.5;
    Vec2::new(
        left.clamp(
            SCREEN_MARGIN,
            (window.x - panel.x - SCREEN_MARGIN).max(SCREEN_MARGIN),
        ),
        top.clamp(
            SCREEN_MARGIN,
            (window.y - panel.y - SCREEN_MARGIN).max(SCREEN_MARGIN),
        ),
    )
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn update_target_panel(
    tactical: Res<Tactical>,
    mut anchor: ResMut<TargetAnchor>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Transform, &Projection), With<Camera2d>>,
    player: Query<(&ShipBody, &SelectedTarget), With<PlayerShip>>,
    targets: Query<(&ShipBody, &Transform, &ShipInfo, &Health, &ShipSystems), Without<PlayerShip>>,
    ui_scale: Res<UiScale>,
    mut panel: Query<(&mut Node, &ComputedNode), (With<TargetPanel>, Without<TargetHullFill>)>,
    mut fill: Query<&mut Node, (With<TargetHullFill>, Without<TargetPanel>)>,
    mut texts: Query<(&TargetText, &mut Text, &mut TextColor)>,
) {
    anchor.0 = None;
    let target = player.single().ok().and_then(|(body, selected)| {
        let target = targets.get(selected.entity?).ok()?;
        Some((body, target))
    });
    let (Ok((mut panel, computed)), Ok(window), Ok((camera, Projection::Orthographic(ortho)))) =
        (panel.single_mut(), window.single(), camera.single())
    else {
        return;
    };
    let Some((own, (body, transform, info, health, systems))) = target.filter(|_| !tactical.active)
    else {
        if panel.display != Display::None {
            panel.display = Display::None;
        }
        return;
    };
    if panel.display != Display::Flex {
        panel.display = Display::Flex;
    }

    // Placement works in UI units, so it matches the panel's own sizes.
    let ui = ui_scale.0.max(f32::EPSILON);
    let measured = computed.size() * computed.inverse_scale_factor;
    let size = Vec2::new(
        TARGET_SCHEMATIC + TARGET_TEXT_WIDTH + TARGET_GAP + TARGET_PAD * 2.0,
        measured.y.max(TARGET_SCHEMATIC + TARGET_PAD * 2.0),
    );
    let ship = world_to_screen(
        transform.translation.truncate(),
        window,
        camera,
        ortho.scale,
    ) / ui;
    let top_left = place_panel(
        ship,
        body.radius() / ortho.scale / ui,
        size,
        Vec2::new(window.width(), window.height()) / ui,
    );
    panel.left = px(top_left.x);
    panel.top = px(top_left.y);
    anchor.0 = Some(top_left + Vec2::splat(TARGET_PAD + TARGET_SCHEMATIC * 0.5));

    let structure = health.structure.fraction();
    if let Ok(mut fill) = fill.single_mut() {
        fill.width = percent(structure * 100.0);
    }
    let armour = armour_fraction(&health.armor);
    let shield_down = health
        .shield
        .as_ref()
        .is_some_and(|shield| shield.present() && shield.status.is_breached());
    for (kind, mut text, mut color) in &mut texts {
        let (line, tint) = match kind {
            TargetText::Name => (format!("{}  {}", info.name, info.class), MUTED),
            TargetText::Status => (
                format!(
                    "{:.0} u  |  {:.0} u/s",
                    own.state.pos.distance(body.state.pos),
                    body.state.speed(),
                ),
                MUTED_DIM,
            ),
            TargetText::Integrity => (
                format!(
                    "STR {:.0}%  |  ARM {:.0}%",
                    structure * 100.0,
                    armour * 100.0
                ),
                MUTED_DIM,
            ),
            TargetText::Shield => (
                target_shield_label(health.shield.as_ref()),
                if shield_down { ACCENT } else { MUTED_DIM },
            ),
            TargetText::Systems => {
                let offline = systems.total() - systems.operational();
                if offline == 0 {
                    (
                        format!("SYS {}/{}", systems.total(), systems.total()),
                        MUTED_DIM,
                    )
                } else {
                    (
                        format!(
                            "SYS {}/{}  {offline} OFFLINE",
                            systems.operational(),
                            systems.total()
                        ),
                        ACCENT,
                    )
                }
            }
        };
        if text.0 != line {
            text.0 = line;
        }
        color.0 = tint;
    }
}

/// Short shield state for the target panel.
fn target_shield_label(shield: Option<&ShieldState>) -> String {
    match shield {
        Some(shield) if shield.present() => {
            let state = match shield.status {
                ShieldStatus::Up => "",
                ShieldStatus::Overloaded | ShieldStatus::Recharging => " DOWN",
                ShieldStatus::ChargingUp => " CHARGING",
                ShieldStatus::ManuallyDisabled => " OFF",
            };
            format!("SHD{state} {:.0}/{:.0}", shield.current, shield.max)
        }
        _ => "SHD --".to_owned(),
    }
}

/// Remaining armour health over all regions, 0 when the hull has none.
fn armour_fraction(regions: &[ArmorRegion]) -> f32 {
    let max: f32 = regions.iter().map(|region| region.max_health).sum();
    if max <= 0.0 {
        return 0.0;
    }
    regions.iter().map(|region| region.health).sum::<f32>() / max
}

/// Centre and size of a UI slot in world space, or `None` when it is hidden.
fn slot_in_world(
    node: &ComputedNode,
    ui: &UiGlobalTransform,
    window: &Window,
    camera: &Transform,
    scale: f32,
) -> Option<(Vec2, Vec2)> {
    // Physical pixels to window pixels; UI scaling is already in them.
    let to_window = 1.0 / window.scale_factor().max(f32::EPSILON);
    let size = node.size() * to_window;
    if size.min_element() < 8.0 {
        return None;
    }
    let screen = ui.translation * to_window;
    Some((screen_to_world(screen, window, camera, scale), size * scale))
}

fn region_color(region: &ArmorRegion) -> Color {
    if region.stripped {
        ACCENT.with_alpha(0.55)
    } else {
        MUTED.with_alpha(0.2 + 0.6 * region.fraction())
    }
}

fn module_color(module: &crate::ship::ModuleRuntime) -> Color {
    if !module.operational {
        ACCENT
    } else if module.disrupted > 0.0 || module.health < module.max_health {
        MUTED
    } else {
        MUTED_DIM
    }
}

/// One ship, nose up, fitted into a box: armour regions (the hull) that fade
/// with health, damaged modules brighter and offline ones in the accent,
/// the shield as a ring whose length is its charge, and a circle on the module
/// the crew is repairing.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_arguments
)]
fn draw_schematic(
    gizmos: &mut Gizmos,
    center: Vec2,
    size: Vec2,
    pixel: f32,
    info: &ShipInfo,
    health: &Health,
    systems: &ShipSystems,
) {
    // The armour regions are the hull; a hull without any is a triangle.
    let length = info.length.max(1.0);
    let fallback = health.armor.is_empty().then(|| {
        [
            Vec2::new(length * 0.5, 0.0),
            Vec2::new(-length * 0.5, length * 0.32),
            Vec2::new(-length * 0.5, -length * 0.32),
        ]
    });
    let extent = fallback
        .iter()
        .flatten()
        .chain(health.armor.iter().flat_map(|region| region.polygon.iter()))
        .chain(systems.modules.iter().map(|module| &module.mount.offset))
        .fold(Vec2::ONE, |extent, point| extent.max(point.abs()));
    let fit = (size.x * 0.4 / extent.y).min(size.y * 0.4 / extent.x);
    let map = |point: Vec2| center + Vec2::new(-point.y, point.x) * fit;

    if let Some(hull) = fallback {
        gizmos.linestrip_2d(
            hull.iter()
                .chain(std::iter::once(&hull[0]))
                .map(|point| map(*point)),
            MUTED_DIM.with_alpha(0.35),
        );
    }

    for region in &health.armor {
        if region.polygon.len() < 3 {
            continue;
        }
        let color = region_color(region);
        let centroid = region.polygon.iter().copied().sum::<Vec2>() / region.polygon.len() as f32;
        for inset in [1.0, 0.8] {
            let outline = region
                .polygon
                .iter()
                .chain(std::iter::once(&region.polygon[0]))
                .map(|point| map(centroid + (*point - centroid) * inset));
            gizmos.linestrip_2d(outline, color);
        }
    }

    for (index, module) in systems.modules.iter().enumerate() {
        let at = map(module.mount.offset);
        gizmos.rect_2d(
            Isometry2d::from_translation(at),
            Vec2::splat(5.0 * pixel),
            module_color(module),
        );
        if systems.repair_target == Some(index) {
            gizmos.circle_2d(at, 6.0 * pixel, MUTED.with_alpha(0.8));
        }
    }

    if let Some(shield) = health.shield.as_ref().filter(|shield| shield.present()) {
        let radius = size.min_element() * 0.47;
        let color = if shield.status.is_breached() {
            ACCENT.with_alpha(0.5)
        } else {
            MUTED.with_alpha(0.5)
        };
        gizmos.circle_2d(center, radius, color.with_alpha(0.12));
        let sweep = shield.fraction() * std::f32::consts::TAU;
        let steps = ((sweep / 0.08).ceil() as usize).max(1);
        let points = (0..=steps).map(|index| {
            let angle = std::f32::consts::FRAC_PI_2 - sweep * index as f32 / steps as f32;
            center + Vec2::from_angle(angle) * radius
        });
        gizmos.linestrip_2d(points, color);
    }

    let structure = health.structure.fraction();
    let bar_y = center.y - size.y * 0.5 + 6.0 * pixel;
    let bar_left = center.x - size.x * 0.4;
    let bar_width = size.x * 0.8;
    gizmos.line_2d(
        Vec2::new(bar_left, bar_y),
        Vec2::new(bar_left + bar_width, bar_y),
        Color::srgba(0.3, 0.35, 0.4, 0.6),
    );
    gizmos.line_2d(
        Vec2::new(bar_left, bar_y),
        Vec2::new(bar_left + bar_width * structure, bar_y),
        if structure > 0.25 { MUTED } else { ACCENT },
    );
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn draw_schematics(
    tactical: Res<Tactical>,
    anchor: Res<TargetAnchor>,
    ui_scale: Res<UiScale>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Transform, &Projection), With<Camera2d>>,
    own_slot: Query<(&ComputedNode, &UiGlobalTransform), With<OwnSchematic>>,
    player: Query<(&ShipInfo, &Health, &ShipSystems, &SelectedTarget), With<PlayerShip>>,
    ships: Query<(&ShipInfo, &Health, &ShipSystems), Without<PlayerShip>>,
    mut gizmos: Gizmos,
) {
    if tactical.active {
        return;
    }
    let (Ok(window), Ok((camera, Projection::Orthographic(ortho)))) =
        (window.single(), camera.single())
    else {
        return;
    };
    let Ok((info, health, systems, selected)) = player.single() else {
        return;
    };
    let pixel = ortho.scale;
    if let Ok((node, ui)) = own_slot.single()
        && let Some((center, size)) = slot_in_world(node, ui, window, camera, pixel)
    {
        draw_schematic(&mut gizmos, center, size, pixel, info, health, systems);
    }
    if let Some((info, health, systems)) = selected.entity.and_then(|entity| ships.get(entity).ok())
        && let Some(screen) = anchor.0
    {
        let center = screen_to_world(screen * ui_scale.0, window, camera, pixel);
        let size = Vec2::splat(TARGET_SCHEMATIC * ui_scale.0 * pixel);
        draw_schematic(&mut gizmos, center, size, pixel, info, health, systems);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::WeaponRuntime;
    use crate::ship::tests::module;
    use alpha_sim::combat::{AmmoSpec, WeaponSpec, WeaponState};

    fn weapon(name: &str, group: u8, ammo: Option<AmmoSpec>) -> crate::ship::ModuleRuntime {
        let spec = WeaponSpec {
            ammo,
            ..WeaponSpec::default()
        };
        crate::ship::ModuleRuntime {
            weapon: Some(WeaponRuntime {
                state: WeaponState::from_spec(&spec),
                spec,
                current_angle: 0.0,
                beam_timer: 0.0,
                beam_active: false,
                group,
            }),
            ..module(name, Vec2::ZERO, 10.0)
        }
    }

    #[test]
    fn weapon_lines_group_weapons_and_show_their_state() {
        let ammo = AmmoSpec {
            capacity: 30,
            reload_time: 3.0,
            reload_amount: 30,
            max_reloads: Some(2),
        };
        let mut systems = ShipSystems {
            modules: vec![
                weapon("coilgun", 1, Some(ammo)),
                weapon("pulse", 2, None),
                weapon("laser", 1, None),
            ],
            selected_groups: 0b01,
            autofire_groups: 0b10,
            ..ShipSystems::default()
        };
        systems.damage_module(2, 10.0);

        let lines: Vec<String> = weapon_lines(&systems)
            .into_iter()
            .map(|(line, _)| line)
            .collect();
        assert_eq!(
            lines,
            vec![
                "GROUP 1  SELECTED",
                "  coilgun  READY  30/30 +2",
                "  laser  OFFLINE",
                "GROUP 2  AUTO TARGET",
                "  pulse  READY",
            ]
        );
    }

    #[test]
    fn the_target_panel_sits_beside_the_ship_and_stays_on_screen() {
        let window = Vec2::new(1280.0, 720.0);
        let panel = Vec2::new(280.0, 100.0);
        let right = place_panel(Vec2::new(400.0, 300.0), 10.0, panel, window);
        assert_eq!(right, Vec2::new(432.0, 250.0));
        let left = place_panel(Vec2::new(1200.0, 300.0), 10.0, panel, window);
        assert_eq!(left.x, 1200.0 - 32.0 - 280.0);
        let pinned = place_panel(Vec2::new(-500.0, 2000.0), 10.0, panel, window);
        assert_eq!(
            pinned,
            Vec2::new(SCREEN_MARGIN, 720.0 - 100.0 - SCREEN_MARGIN)
        );
    }
}
