//! Markers and overlays drawn over the fight: the reticle, the target and
//! player markers, tactical contact rings, and the range and arc of the
//! selected weapons.

use bevy::prelude::*;

use crate::render::camera::CameraZoom;
use crate::render::fx::FxEvent;
use crate::render::style::{self, glow};
use crate::ship::fleet::Tactical;
use crate::ship::flight::PilotInput;
use crate::ship::{Health, PlayerShip, SelectedTarget, ShipBody, ShipSystems, Team, group_color};
use crate::state::AppState;

pub struct VisualsPlugin;

impl Plugin for VisualsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DamageDirections>().add_systems(
            Update,
            (
                track_damage_directions,
                draw_damage_directions,
                draw_reticle,
                draw_player_marker,
                draw_selected_target,
                draw_tactical_contacts,
                draw_weapon_ranges,
            )
                .run_if(in_state(AppState::Combat)),
        );
    }
}

/// Lock brackets around the selected target, with its structure and shield as
/// arcs inside them.
fn draw_selected_target(
    time: Res<Time<Real>>,
    selected: Query<&SelectedTarget, With<PlayerShip>>,
    ships: Query<(&ShipBody, &Health), Without<PlayerShip>>,
    camera: Query<&Projection, With<Camera2d>>,
    mut gizmos: Gizmos,
) {
    let Ok(selected) = selected.single() else {
        return;
    };
    let Some(entity) = selected.entity else {
        return;
    };
    let Ok((body, health)) = ships.get(entity) else {
        return;
    };
    let scale = camera_scale(&camera);
    // Never smaller than a readable lock on screen, however far out we are.
    let pulse = 1.0 + 0.04 * (time.elapsed_secs() * 5.0).sin();
    let half = (body.radius() * 1.5).max(16.0 * scale) * pulse;
    let arm = half * 0.4;
    let color = glow(style::DANGER, 1.4).with_alpha(0.9);
    for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
        let corner = body.state.pos + Vec2::new(sx * half, sy * half);
        gizmos.line_2d(corner, corner - Vec2::new(sx * arm, 0.0), color);
        gizmos.line_2d(corner, corner - Vec2::new(0.0, sy * arm), color);
    }

    let integrity = health.structure.fraction();
    let structure_color = if integrity > 0.25 {
        style::HULL_BAR
    } else {
        style::DANGER
    };
    draw_gauge(
        &mut gizmos,
        body.state.pos,
        half * 1.12,
        integrity,
        structure_color,
    );
    if let Some(shield) = health.shield.as_ref().filter(|shield| shield.present()) {
        draw_gauge(
            &mut gizmos,
            body.state.pos,
            half * 1.24,
            shield.fraction(),
            style::SHIELD_BAR,
        );
    }
}

/// A ring with a lit arc that covers `fraction` of it, clockwise from the top.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn draw_gauge(gizmos: &mut Gizmos, center: Vec2, radius: f32, fraction: f32, color: Color) {
    gizmos.circle_2d(center, radius, color.with_alpha(0.12));
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction <= 0.0 {
        return;
    }
    let steps = ((fraction * 64.0).ceil() as usize).max(2);
    let points = (0..=steps).map(|step| {
        let t = step as f32 / steps as f32;
        let angle = std::f32::consts::FRAC_PI_2 - t * fraction * std::f32::consts::TAU;
        center + Vec2::from_angle(angle) * radius
    });
    gizmos.linestrip_2d(points, glow(color, 1.5).with_alpha(0.9));
}

/// Hits taken by the player's ship, kept for a moment so a red arc can point
/// at where they came from.
#[derive(Resource, Debug, Default)]
struct DamageDirections(Vec<DamageArc>);

#[derive(Debug, Clone, Copy)]
struct DamageArc {
    /// World direction from the ship to the point that was hit.
    angle: f32,
    age: f32,
    shield: bool,
}

const DAMAGE_ARC_LIFE: f32 = 0.9;

fn track_damage_directions(
    time: Res<Time<Real>>,
    mut events: MessageReader<FxEvent>,
    player: Query<&ShipBody, With<PlayerShip>>,
    mut arcs: ResMut<DamageDirections>,
) {
    let dt = time.delta_secs();
    for arc in &mut arcs.0 {
        arc.age += dt;
    }
    arcs.0.retain(|arc| arc.age < DAMAGE_ARC_LIFE);
    let Ok(body) = player.single() else {
        events.clear();
        return;
    };
    for event in events.read() {
        if let FxEvent::Hit {
            point,
            shield,
            player: true,
            ..
        } = *event
            && arcs.0.len() < 12
        {
            arcs.0.push(DamageArc {
                angle: (point - body.state.pos).to_angle(),
                age: 0.0,
                shield,
            });
        }
    }
}

/// A short arc around the player's ship towards each recent hit.
#[allow(clippy::cast_precision_loss)]
fn draw_damage_directions(
    arcs: Res<DamageDirections>,
    camera: Query<&Projection, With<Camera2d>>,
    player: Query<&ShipBody, With<PlayerShip>>,
    mut gizmos: Gizmos,
) {
    let Ok(body) = player.single() else {
        return;
    };
    let radius = (body.radius() * 2.1).max(54.0 * camera_scale(&camera));
    for arc in &arcs.0 {
        let life = 1.0 - arc.age / DAMAGE_ARC_LIFE;
        let base = if arc.shield {
            style::SHIELD
        } else {
            style::DANGER
        };
        let color = glow(base, 2.0).with_alpha(life.clamp(0.0, 1.0));
        for ring in [radius, radius * 1.05] {
            let points = (0..=12_u8).map(|step| {
                let t = f32::from(step) / 12.0 - 0.5;
                body.state.pos + Vec2::from_angle(arc.angle + t * 0.8) * ring
            });
            gizmos.linestrip_2d(points, color);
        }
    }
}

/// Zoom level from which contacts get rings, because hulls are only a few
/// pixels wide.
const CONTACT_ZOOM: f32 = 2.0;

fn camera_scale(camera: &Query<&Projection, With<Camera2d>>) -> f32 {
    match camera.single() {
        Ok(Projection::Orthographic(ortho)) => ortho.scale,
        _ => 1.0,
    }
}

/// Bigger contact rings in the tactical view and when zoomed far out.
fn draw_tactical_contacts(
    tactical: Res<Tactical>,
    zoom: Res<CameraZoom>,
    camera: Query<&Projection, With<Camera2d>>,
    ships: Query<(&ShipBody, &Team), Without<PlayerShip>>,
    mut gizmos: Gizmos,
) {
    if !tactical.active && zoom.0 < CONTACT_ZOOM {
        return;
    }
    let pixels = camera_scale(&camera);
    for (body, team) in &ships {
        let color = match team {
            Team::Player => crate::render::style::ACCENT.with_alpha(0.8),
            Team::Hostile => crate::render::style::DANGER.with_alpha(0.8),
        };
        let (ring, cross) = if tactical.active {
            (64.0, 18.0)
        } else {
            ((10.0 * pixels).max(body.radius() * 1.6), 4.0 * pixels)
        };
        gizmos.circle_2d(body.state.pos, ring, color);
        gizmos.cross_2d(body.state.pos, cross, color);
    }
}

/// Range and arc of every working weapon in the selected fire groups: a small
/// fan at the ship shows the arc, a faint line at full range shows the reach,
/// and a short line shows where the weapon points. Weapons that would draw the
/// same arc are drawn once.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn draw_weapon_ranges(
    tactical: Res<Tactical>,
    camera: Query<&Projection, With<Camera2d>>,
    player: Query<(&ShipBody, &ShipSystems), With<PlayerShip>>,
    mut gizmos: Gizmos,
) {
    if tactical.active {
        return;
    }
    let Ok((body, systems)) = player.single() else {
        return;
    };
    let fan = 36.0 * camera_scale(&camera);
    let heading = Vec2::from_angle(body.state.heading);
    let mut drawn: Vec<(u8, i32, i32, i32)> = Vec::new();
    for module in &systems.modules {
        let Some(weapon) = &module.weapon else {
            continue;
        };
        let bit = 1_u8 << weapon.group.saturating_sub(1).min(7);
        if !module.operational || systems.selected_groups & bit == 0 {
            continue;
        }
        let range = weapon.spec.projectile.nominal_range();
        if range <= 0.0 {
            continue;
        }
        let muzzle = body.state.pos + module.mount.offset.rotate(heading);
        let facing = body.state.heading + module.mount.angle;
        let half_arc = module.mount.arc().clamp(0.0, std::f32::consts::PI);
        let color = group_color(weapon.group);

        let aim = Vec2::from_angle(body.state.heading + weapon.current_angle);
        gizmos.line_2d(muzzle, muzzle + aim * fan * 1.6, color.with_alpha(0.6));

        let key = (
            weapon.group,
            (module.mount.angle * 100.0).round() as i32,
            (half_arc * 100.0).round() as i32,
            range.round() as i32,
        );
        if drawn.contains(&key) {
            continue;
        }
        drawn.push(key);

        // Sectors the hull blocks are left out of every arc.
        let arc = |radius: f32| {
            let steps = ((half_arc * 2.0 / 0.04).ceil() as usize).clamp(6, 160);
            let mut strips: Vec<Vec<Vec2>> = vec![Vec::new()];
            for index in 0..=steps {
                let angle = facing - half_arc + 2.0 * half_arc * index as f32 / steps as f32;
                if module.mount.is_blind(angle - body.state.heading) {
                    if strips.last().is_some_and(|strip| !strip.is_empty()) {
                        strips.push(Vec::new());
                    }
                    continue;
                }
                if let Some(strip) = strips.last_mut() {
                    strip.push(body.state.pos + Vec2::from_angle(angle) * radius);
                }
            }
            strips
        };
        for strip in arc(range) {
            gizmos.linestrip_2d(strip, color.with_alpha(0.3));
        }
        let near = body.radius() + fan;
        if half_arc < std::f32::consts::PI - 1e-3 {
            let edges = [facing - half_arc, facing + half_arc]
                .map(|edge| body.state.pos + Vec2::from_angle(edge) * near);
            gizmos.linestrip_2d(
                std::iter::once(edges[0])
                    .chain(std::iter::once(body.state.pos))
                    .chain(std::iter::once(edges[1])),
                color.with_alpha(0.25),
            );
        }
        for strip in arc(near) {
            gizmos.linestrip_2d(strip, color.with_alpha(0.45));
        }
    }
}

/// A thin ring around the ship the player is flying, so allies are easy to
/// tell apart from the player in a fleet fight.
fn draw_player_marker(
    tactical: Res<Tactical>,
    camera: Query<&Projection, With<Camera2d>>,
    player: Query<&ShipBody, With<PlayerShip>>,
    mut gizmos: Gizmos,
) {
    let Ok(body) = player.single() else {
        return;
    };
    if tactical.active {
        // At arena zoom the hull is tiny; mark the directly flown ship.
        gizmos.circle_2d(body.state.pos, 72.0, Color::srgba(0.85, 0.98, 1.0, 0.9));
        gizmos.cross_2d(body.state.pos, 22.0, Color::srgba(0.85, 0.98, 1.0, 0.9));
    } else {
        gizmos.circle_2d(
            body.state.pos,
            (body.radius() * 1.7).max(11.0 * camera_scale(&camera)),
            Color::srgba(0.8, 0.95, 1.0, 0.6),
        );
    }
}

/// Crosshair at the mouse position. The ship turns towards it.
fn draw_reticle(
    pilot: Res<PilotInput>,
    tactical: Res<Tactical>,
    paused: Res<crate::state::Paused>,
    mut gizmos: Gizmos,
) {
    if tactical.active || paused.0 {
        return;
    }
    let Some(cursor) = pilot.cursor else {
        return;
    };
    let color = crate::render::style::ACCENT.with_alpha(0.75);
    gizmos.circle_2d(cursor, 9.0, color);
    gizmos.cross_2d(cursor, 6.0, color);
}
