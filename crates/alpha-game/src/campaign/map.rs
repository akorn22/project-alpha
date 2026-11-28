//! Drawing the system: the star, bodies on their orbits, stations, the fleet,
//! the outer shell, labels and the camera.
//!
//! Distances are compressed but still huge next to a ship. Fleets and stations
//! are drawn at their real size, with a floor of a few pixels so they do not
//! vanish when zoomed out: each sprite is resized every frame from the
//! camera's world-units-per-pixel.

use alpha_campaign::{Body, BodyId, BodyKind, STATION_RADIUS, StationId};
use alpha_sim::math::{damp, damp_vec2};
use alpha_sim::rng::Rng;
use bevy::math::DVec2;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::ActiveCampaign;
use crate::content::GameContent;
use crate::render::backdrop::SkyBrightness;
use crate::render::fx::FxAssets;
use crate::render::style::{ACCENT, DANGER, WARNING, glow};
use crate::state::AppState;
use crate::ui::kit::{self, label};

/// World units per pixel at the closest zoom and the default zoom.
const MIN_SCALE: f32 = 0.25;
const DEFAULT_SCALE: f32 = 1.0;
/// Zoom change per wheel line.
const ZOOM_STEP: f32 = 1.2;
/// The sky never goes fully black beyond the shell, so the player can still
/// see they are moving.
const MIN_SKY: f32 = 0.06;
/// Debris dots making up the outer shell.
const SHELL_DEBRIS: usize = 700;
/// Orbit outlines are only drawn when the orbit is at least this wide on
/// screen, and fade in over this many more pixels.
const ORBIT_MIN_PX: f32 = 10.0;
const ORBIT_FADE_PX: f32 = 40.0;
/// A moon or station label shows once it is this far from its parent on screen.
const LABEL_SEPARATION_PX: f32 = 34.0;

#[derive(Resource, Debug)]
pub struct MapView {
    /// World units per pixel the player has zoomed to.
    pub scale: f32,
    /// Show the whole system centred on the star.
    pub overview: bool,
    /// The place the map's markers were made for; after a jump the map waits
    /// for its rebuild instead of looking up the old place's bodies.
    pub built_for: Option<alpha_campaign::Location>,
}

impl Default for MapView {
    fn default() -> Self {
        Self {
            scale: DEFAULT_SCALE,
            overview: false,
            built_for: None,
        }
    }
}

fn map_current(campaign: Option<Res<ActiveCampaign>>, view: Res<MapView>) -> bool {
    campaign.is_some_and(|campaign| view.built_for == Some(campaign.0.location()))
}

impl MapView {
    pub fn zoom_lines(&mut self, lines: f32) {
        self.scale = (self.scale * ZOOM_STEP.powf(-lines)).max(MIN_SCALE);
    }
}

/// Labels of NPC fleets show once the map is zoomed in this far, in world
/// units per pixel.
const FLEET_LABEL_SCALE: f32 = 2.5;

/// What a map sprite stands for.
#[derive(Component, Debug, Clone, Copy)]
enum Marker {
    Star {
        radius: f32,
    },
    Body {
        id: BodyId,
        radius: f32,
        min_px: f32,
    },
    Station {
        id: StationId,
        min_px: f32,
    },
    Fleet,
    /// An NPC fleet.
    Npc {
        id: alpha_campaign::FleetId,
    },
    Debris {
        position: DVec2,
    },
}

/// A text label that follows a world point.
#[derive(Component, Debug, Clone, Copy)]
struct MapLabel {
    target: LabelTarget,
}

#[derive(Debug, Clone, Copy)]
enum LabelTarget {
    Star,
    Body(BodyId),
    Station(StationId),
    /// An NPC fleet; its name shows only when zoomed in.
    Fleet(alpha_campaign::FleetId),
}

pub(super) struct MapPlugin;

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MapView>()
            .add_systems(OnEnter(AppState::Campaign), spawn_map.after(super::start))
            .add_systems(OnExit(AppState::Campaign), reset_camera)
            .add_systems(
                Update,
                (
                    sync_fleets,
                    camera,
                    place_markers,
                    place_labels,
                    draw_orbits,
                    dim_sky,
                )
                    .chain()
                    .after(super::step)
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>)
                    .run_if(map_current),
            );
    }
}

/// On the interstellar map, a system's marker shows how the faction owning
/// most of its stations regards the player.
fn system_color(campaign: &alpha_campaign::Campaign, body: &Body) -> Option<Color> {
    let BodyKind::StarSystem(id) = body.kind else {
        return None;
    };
    let economy = &campaign
        .place(alpha_campaign::Location::System(id))?
        .economy;
    let mut owners: std::collections::BTreeMap<&alpha_content::prelude::FactionId, usize> =
        std::collections::BTreeMap::new();
    for station in economy.stations.iter().filter(|station| !station.abandoned) {
        *owners.entry(&station.owner).or_insert(0) += 1;
    }
    let (owner, _) = owners.into_iter().max_by_key(|(_, count)| *count)?;
    Some(if economy.is_hostile(owner) {
        DANGER
    } else if economy.is_friendly(owner) {
        Color::srgb(0.5, 0.8, 0.95)
    } else {
        Color::srgb(0.92, 0.9, 1.0)
    })
}

fn body_color(body: &Body) -> Color {
    let habitable = body.tags.iter().any(|tag| tag == "habitable");
    let (red, green, blue) = match body.kind {
        _ if habitable => (0.45, 0.75, 0.62),
        BodyKind::Rocky if body.parent.is_some() => (0.62, 0.6, 0.58),
        BodyKind::Rocky => (0.78, 0.66, 0.5),
        BodyKind::Giant => (0.82, 0.68, 0.45),
        BodyKind::Belt { .. } => (0.6, 0.55, 0.5),
        BodyKind::StarSystem(_) => (0.92, 0.9, 1.0),
    };
    Color::srgb(red, green, blue)
}

#[allow(clippy::cast_possible_truncation, clippy::too_many_lines)]
fn spawn_map(
    mut commands: Commands,
    campaign: Res<ActiveCampaign>,
    content: Res<GameContent>,
    assets: Option<Res<FxAssets>>,
    mut view: ResMut<MapView>,
) {
    let Some(assets) = assets else {
        return;
    };
    *view = MapView {
        built_for: Some(campaign.0.location()),
        ..MapView::default()
    };
    let system = &campaign.0.here.system;
    let disc = assets.soft_disc.clone();
    let sprite = |color: Color| Sprite {
        image: disc.clone(),
        color,
        ..default()
    };

    let star = Color::srgb_u8(
        system.well.color[0],
        system.well.color[1],
        system.well.color[2],
    );
    commands.spawn((
        Name::new("star"),
        Marker::Star {
            radius: system.well.radius as f32,
        },
        sprite(glow(star, 3.0)),
        Transform::from_xyz(0.0, 0.0, 0.5),
        DespawnOnExit(AppState::Campaign),
    ));
    spawn_label(
        &mut commands,
        LabelTarget::Star,
        &system.well.name,
        kit::VALUE,
        16.0,
    );

    for body in &system.bodies {
        let min_px = if body.parent.is_some() { 3.0 } else { 5.0 };
        commands.spawn((
            Name::new(body.name.clone()),
            Marker::Body {
                id: body.id,
                radius: body.radius as f32,
                min_px,
            },
            sprite(glow(
                system_color(&campaign.0, body).unwrap_or_else(|| body_color(body)),
                1.2,
            )),
            Transform::from_xyz(0.0, 0.0, 0.4),
            DespawnOnExit(AppState::Campaign),
        ));
        let size = if body.parent.is_some() { 11.0 } else { 13.0 };
        spawn_label(
            &mut commands,
            LabelTarget::Body(body.id),
            &body.name,
            kit::DIM,
            size,
        );
    }
    for station in &system.stations {
        let shipyard = content
            .db()
            .station_archetype(&station.archetype)
            .is_some_and(|archetype| archetype.shipyard);
        let hostile = campaign
            .0
            .here
            .economy
            .is_hostile(&campaign.0.here.economy.station(station.id).owner);
        let color = if hostile {
            DANGER
        } else if shipyard {
            ACCENT
        } else {
            WARNING
        };
        commands.spawn((
            Name::new(station.name.clone()),
            Marker::Station {
                id: station.id,
                min_px: 4.0,
            },
            sprite(glow(color, 2.0)),
            Transform::from_xyz(0.0, 0.0, 0.6),
            DespawnOnExit(AppState::Campaign),
        ));
        spawn_label(
            &mut commands,
            LabelTarget::Station(station.id),
            &station.name,
            color,
            11.0,
        );
    }
    for fleet in &campaign.0.here.fleets {
        spawn_fleet(&mut commands, &assets, &campaign.0.here.economy, fleet);
    }
    commands.spawn((
        Name::new("fleet"),
        Marker::Fleet,
        sprite(glow(ACCENT, 2.5)),
        Transform::from_xyz(0.0, 0.0, 0.8),
        DespawnOnExit(AppState::Campaign),
    ));

    // The outer shell: seeded debris in a band around the edge radius.
    let mut rng = Rng::new(system.seed ^ 0x5EED_5EA1);
    for _ in 0..SHELL_DEBRIS {
        let angle = f64::from(rng.range(0.0, std::f32::consts::TAU));
        let radius = system.edge_radius * f64::from(rng.range(0.97, 1.05));
        commands.spawn((
            Marker::Debris {
                position: DVec2::from_angle(angle) * radius,
            },
            sprite(Color::srgba(0.6, 0.65, 0.75, rng.range(0.15, 0.5))),
            Transform::from_xyz(0.0, 0.0, 0.1),
            DespawnOnExit(AppState::Campaign),
        ));
    }
}

/// A sprite and a label for one NPC fleet.
fn spawn_fleet(
    commands: &mut Commands,
    assets: &FxAssets,
    economy: &alpha_campaign::Economy,
    fleet: &alpha_campaign::NpcFleet,
) {
    // The colour follows the player's standing with the fleet's faction.
    let color = if economy.is_hostile(&fleet.faction) {
        DANGER
    } else if economy.is_friendly(&fleet.faction) {
        Color::srgb(0.4, 0.7, 0.85)
    } else {
        Color::srgb(0.7, 0.7, 0.72)
    };
    commands.spawn((
        Name::new(fleet.name.clone()),
        Marker::Npc { id: fleet.id },
        Sprite {
            image: assets.soft_disc.clone(),
            color: glow(color, 1.6),
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, 0.7),
        DespawnOnExit(AppState::Campaign),
    ));
    spawn_label(
        commands,
        LabelTarget::Fleet(fleet.id),
        &fleet.name,
        color,
        10.0,
    );
}

/// Fleets that were destroyed lose their marker; fleets that were rebuilt get
/// one.
fn sync_fleets(
    mut commands: Commands,
    campaign: Res<ActiveCampaign>,
    assets: Option<Res<FxAssets>>,
    markers: Query<(Entity, &Marker)>,
    labels: Query<(Entity, &MapLabel)>,
) {
    let Some(assets) = assets else {
        return;
    };
    let fleets = &campaign.0.here.fleets;
    for (entity, marker) in &markers {
        if let Marker::Npc { id } = marker
            && fleets.iter().all(|fleet| fleet.id != *id)
        {
            commands.entity(entity).despawn();
        }
    }
    for (entity, label) in &labels {
        if let LabelTarget::Fleet(id) = label.target
            && fleets.iter().all(|fleet| fleet.id != id)
        {
            commands.entity(entity).despawn();
        }
    }
    for fleet in fleets {
        let shown = markers
            .iter()
            .any(|(_, marker)| matches!(marker, Marker::Npc { id } if *id == fleet.id));
        if !shown {
            spawn_fleet(&mut commands, &assets, &campaign.0.here.economy, fleet);
        }
    }
}

fn spawn_label(commands: &mut Commands, target: LabelTarget, text: &str, color: Color, size: f32) {
    commands.spawn((
        Name::new("map label"),
        MapLabel { target },
        label(text, size, color),
        Node {
            position_type: PositionType::Absolute,
            ..default()
        },
        Visibility::Hidden,
        DespawnOnExit(AppState::Campaign),
    ));
}

/// World units per pixel the camera currently shows.
fn scale_of(projection: &Projection) -> f32 {
    match projection {
        Projection::Orthographic(ortho) => ortho.scale,
        _ => 1.0,
    }
}

#[allow(clippy::cast_possible_truncation)]
fn camera(
    time: Res<Time<Real>>,
    campaign: Res<ActiveCampaign>,
    view: Res<MapView>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut camera: Query<(&mut Transform, &mut Projection), With<Camera2d>>,
) {
    let Ok((mut transform, mut projection)) = camera.single_mut() else {
        return;
    };
    let dt = time.delta_secs();
    let system = &campaign.0.here.system;
    let (target, scale) = if view.overview {
        let size = window.single().map_or(720.0, |w| w.width().min(w.height()));
        (Vec2::ZERO, system.edge_radius as f32 * 2.3 / size.max(1.0))
    } else {
        (campaign.0.fleet.position.as_vec2(), view.scale)
    };
    let center = damp_vec2(transform.translation.truncate(), target, 6.0, dt);
    transform.translation = center.extend(transform.translation.z);
    if let Projection::Orthographic(ortho) = &mut *projection {
        ortho.scale = damp(ortho.scale, scale, 6.0, dt);
    }
}

fn reset_camera(mut camera: Query<(&mut Transform, &mut Projection), With<Camera2d>>) {
    if let Ok((mut transform, mut projection)) = camera.single_mut() {
        transform.translation = Vec3::new(0.0, 0.0, transform.translation.z);
        if let Projection::Orthographic(ortho) = &mut *projection {
            ortho.scale = 0.72;
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::type_complexity)]
fn place_markers(
    campaign: Res<ActiveCampaign>,
    camera: Query<&Projection, With<Camera2d>>,
    mut markers: Query<(&Marker, &mut Transform, &mut Sprite)>,
) {
    let Ok(projection) = camera.single() else {
        return;
    };
    let scale = scale_of(projection);
    let campaign = &campaign.0;
    let (system, day) = (&campaign.here.system, campaign.day);
    for (marker, mut transform, mut sprite) in &mut markers {
        let (position, world_size, min_px) = match *marker {
            Marker::Star { radius } => (DVec2::ZERO, radius * 2.0, 10.0),
            Marker::Body { id, radius, min_px } => {
                (system.body_position(id, day), radius * 2.0, min_px)
            }
            Marker::Station { id, min_px } => (
                system.station_position(id, day),
                (STATION_RADIUS * 2.0) as f32,
                min_px,
            ),
            Marker::Fleet => (
                campaign.fleet.position,
                (campaign.fleet_radius() * 2.0) as f32,
                2.5,
            ),
            Marker::Npc { id } => match campaign.here.fleets.iter().find(|fleet| fleet.id == id) {
                Some(fleet) => (fleet.position, (fleet.radius() * 2.0) as f32, 2.0),
                None => continue,
            },
            Marker::Debris { position } => (position, 0.0, 1.6),
        };
        transform.translation = position.as_vec2().extend(transform.translation.z);
        // Soft discs have a faded rim; draw them a little larger.
        let size = world_size.max(min_px * scale) * 1.6;
        sprite.custom_size = Some(Vec2::splat(size));
    }
}

/// A label's screen position: a little right of and below the point.
const LABEL_OFFSET: Vec2 = Vec2::new(10.0, 6.0);

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn place_labels(
    campaign: Res<ActiveCampaign>,
    ui_scale: Res<UiScale>,
    camera: Query<(&Camera, &GlobalTransform, &Projection), With<Camera2d>>,
    mut labels: Query<(&MapLabel, &mut Node, &mut Visibility)>,
) {
    let Ok((camera, camera_transform, projection)) = camera.single() else {
        return;
    };
    let scale = scale_of(projection);
    let campaign = &campaign.0;
    let (system, day) = (&campaign.here.system, campaign.day);
    let project = |position: DVec2| {
        camera
            .world_to_viewport(camera_transform, position.as_vec2().extend(0.0))
            .ok()
    };
    for (marker, mut node, mut visibility) in &mut labels {
        let (position, parent) = match marker.target {
            LabelTarget::Star => (DVec2::ZERO, None),
            // Top-level bodies crowd against the star, moons against their planet.
            LabelTarget::Body(id) => (
                system.body_position(id, day),
                Some(
                    system
                        .body(id)
                        .parent
                        .map_or(DVec2::ZERO, |parent| system.body_position(parent, day)),
                ),
            ),
            LabelTarget::Station(id) => (
                system.station_position(id, day),
                Some(system.body_position(system.station(id).host, day)),
            ),
            LabelTarget::Fleet(id) => {
                match campaign.here.fleets.iter().find(|fleet| fleet.id == id) {
                    Some(fleet) if scale < FLEET_LABEL_SCALE => (fleet.position, None),
                    _ => {
                        *visibility = Visibility::Hidden;
                        continue;
                    }
                }
            }
        };
        let screen = project(position);
        let crowded = match (screen, parent.and_then(project)) {
            (Some(own), Some(parent)) => own.distance(parent) < LABEL_SEPARATION_PX,
            _ => false,
        };
        match screen {
            Some(point) if !crowded => {
                let at = (point + LABEL_OFFSET) / ui_scale.0;
                node.left = px(at.x);
                node.top = px(at.y);
                *visibility = Visibility::Inherited;
            }
            _ => *visibility = Visibility::Hidden,
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
fn draw_orbits(
    campaign: Res<ActiveCampaign>,
    camera: Query<&Projection, With<Camera2d>>,
    mut gizmos: Gizmos,
) {
    let Ok(projection) = camera.single() else {
        return;
    };
    let scale = scale_of(projection);
    let campaign = &campaign.0;
    let (system, day) = (&campaign.here.system, campaign.day);

    // How visible an orbit of this world radius is at the current zoom.
    let visibility = |radius: f64| -> f32 {
        let pixels = radius as f32 / scale;
        ((pixels - ORBIT_MIN_PX) / ORBIT_FADE_PX).clamp(0.0, 1.0)
    };

    for body in &system.bodies {
        let parent = body
            .parent
            .map_or(DVec2::ZERO, |parent| system.body_position(parent, day));
        let strength = visibility(body.orbit.semi_major);
        if strength <= 0.0 {
            continue;
        }
        if let BodyKind::Belt { inner, outer } = body.kind {
            for radius in [inner, outer] {
                gizmos
                    .circle_2d(
                        parent.as_vec2(),
                        radius as f32,
                        Color::srgba(0.7, 0.6, 0.45, 0.22 * strength),
                    )
                    .resolution(160);
            }
        } else {
            let tint = if body.parent.is_some() { 0.16 } else { 0.28 };
            gizmos.linestrip_2d(
                body.orbit
                    .outline(128)
                    .map(|point| (parent + point).as_vec2()),
                Color::srgba(0.4, 0.6, 0.85, tint * strength),
            );
        }
    }
    for station in &system.stations {
        let strength = visibility(station.orbit.semi_major);
        if strength > 0.0 {
            let host = system.body_position(station.host, day);
            gizmos
                .circle_2d(
                    host.as_vec2(),
                    station.orbit.semi_major as f32,
                    Color::srgba(0.9, 0.7, 0.3, 0.14 * strength),
                )
                .resolution(48);
        }
    }

    gizmos
        .circle_2d(
            Vec2::ZERO,
            system.edge_radius as f32,
            Color::srgba(0.6, 0.65, 0.75, 0.12),
        )
        .resolution(256);

    let fleet = &campaign.fleet;
    if let Some((target, radius)) = campaign.target_position() {
        // Bright while the fleet flies there by itself, dim once steering took
        // over: the target stays selected either way.
        let alpha = if fleet.auto_flight { 0.9 } else { 0.45 };
        let color = Color::srgba(0.45, 0.85, 1.0, alpha);
        let at = fleet.position.as_vec2();
        gizmos.circle_2d(
            target.as_vec2(),
            (radius as f32 * 1.8).max(10.0 * scale),
            color,
        );
        // A guide arrow around the fleet, pointing at the target.
        let to = target.as_vec2() - at;
        if to.length() > 48.0 * scale {
            let direction = to.normalize();
            gizmos.arrow_2d(
                at + direction * 24.0 * scale,
                at + direction * 40.0 * scale,
                color,
            );
        }
    }
    // The fleet marker: a triangle pointing along its heading.
    let heading = Vec2::from_angle(fleet.heading as f32);
    let size = (campaign.fleet_radius() as f32).max(6.0 * scale);
    let at = fleet.position.as_vec2();
    gizmos.linestrip_2d(
        [
            at + heading * size,
            at + heading.rotate(Vec2::from_angle(2.5)) * size * 0.8,
            at + heading.rotate(Vec2::from_angle(-2.5)) * size * 0.8,
            at + heading * size,
        ],
        ACCENT,
    );
}

/// Fade the starfield beyond the system's outer shell.
#[allow(clippy::cast_possible_truncation)]
fn dim_sky(
    campaign: Res<ActiveCampaign>,
    camera: Query<&Transform, With<Camera2d>>,
    mut brightness: ResMut<SkyBrightness>,
) {
    let Ok(transform) = camera.single() else {
        return;
    };
    let darkness = campaign
        .0
        .darkness(transform.translation.truncate().as_dvec2()) as f32;
    brightness.0 = 1.0 - (1.0 - MIN_SKY) * darkness;
}
