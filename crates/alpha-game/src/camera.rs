//! A smooth chase camera with mouse-wheel zoom, plus the zoomed-out tactical
//! framing.
//!
//! Runs in `Update`, not `FixedUpdate`: the camera should move every rendered
//! frame, using the interpolated player transform.

use alpha_sim::math::{damp, damp_vec2};
use bevy::camera::Hdr;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::picking::mesh_picking::MeshPickingCamera;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::arena::Arena;
use crate::fleet::Tactical;
use crate::flight::PilotInput;
use crate::ship::{PlayerShip, ShipBody, ShipInfo};
use crate::state::AppState;

/// World units per pixel at rest. Bigger ships read better with a tighter
/// camera; tactical view zooms out to the arena.
const BASE_SCALE: f32 = 0.72;
/// Hull length `BASE_SCALE` is tuned for. Longer hulls pull the camera back,
/// a little less than proportionally so big ships still look big.
const REFERENCE_LENGTH: f32 = 56.0;
const LENGTH_EXPONENT: f32 = 0.7;
/// Speed at which the camera reaches its maximum zoom-out.
const REFERENCE_SPEED: f32 = 320.0;
/// Player zoom range, as a multiple of the chase camera's scale.
const MIN_ZOOM: f32 = 0.6;
const MAX_ZOOM: f32 = 4.0;
/// Zoom change per mouse-wheel line.
const ZOOM_STEP: f32 = 1.15;
/// Pixels treated as one wheel line on touchpads and smooth-scrolling mice.
const PIXELS_PER_LINE: f32 = 40.0;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CameraZoom>()
            .add_systems(Startup, spawn_camera)
            .add_systems(
                Update,
                (zoom_input, follow_camera)
                    .chain()
                    .run_if(in_state(AppState::Combat)),
            );
    }
}

/// The player's zoom multiplier for the chase camera. 1 is the default view;
/// larger values zoom out.
#[derive(Resource, Debug, Clone, Copy)]
pub struct CameraZoom(pub f32);

impl Default for CameraZoom {
    fn default() -> Self {
        Self(1.0)
    }
}

fn zoom_input(
    scroll: Res<AccumulatedMouseScroll>,
    tactical: Res<Tactical>,
    mut zoom: ResMut<CameraZoom>,
) {
    if tactical.active || scroll.delta.y == 0.0 {
        return;
    }
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_LINE,
    };
    zoom.0 = (zoom.0 * ZOOM_STEP.powf(-lines)).clamp(MIN_ZOOM, MAX_ZOOM);
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Name::new("camera"),
        Camera2d,
        Projection::from(OrthographicProjection {
            scale: BASE_SCALE,
            ..OrthographicProjection::default_2d()
        }),
        Transform::from_xyz(0.0, 0.0, 0.0),
        // Emissive colours above 1.0 bloom; the quality setting can turn the
        // bloom off again.
        Hdr,
        crate::fx::camera_bloom(),
        // Lets the refit screen pick armour regions as meshes.
        MeshPickingCamera,
    ));
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn follow_camera(
    // Real time, not virtual: the camera must keep animating while the sim is
    // paused in the tactical view or by Esc.
    time: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    pilot: Res<PilotInput>,
    tactical: Res<Tactical>,
    zoom: Res<CameraZoom>,
    arena: Option<Res<Arena>>,
    player: Query<(&Transform, &ShipBody, &ShipInfo), (With<PlayerShip>, Without<Camera2d>)>,
    mut camera: Query<(&mut Transform, &mut Projection), (With<Camera2d>, Without<PlayerShip>)>,
) {
    let Ok((mut camera_transform, mut projection)) = camera.single_mut() else {
        return;
    };
    let dt = time.delta_secs();

    let (target, target_scale, follow_rate, zoom_rate) = if tactical.active {
        let height = window.single().map_or(720.0, Window::height);
        let half = arena
            .as_ref()
            .map_or(Vec2::new(1600.0, 1000.0), |arena| arena.0.half_extents);
        let width = window.single().map_or(1280.0, Window::width);
        // Fit the whole rectangle with a little margin. Orthographic `scale`
        // is world units per pixel in the default 2D projection.
        let fit = (half.x * 2.0 / width.max(1.0)).max(half.y * 2.0 / height.max(1.0));
        (Vec2::ZERO, (fit * 1.12).max(0.2), 9.0, 9.0)
    } else {
        let Ok((player_transform, body, info)) = player.single() else {
            return;
        };
        let position = player_transform.translation.truncate();
        // Lead the ship a little, and lean towards the cursor so aiming at the
        // edge of the screen is not a blind spot.
        let aim_offset = pilot.cursor.map_or(Vec2::ZERO, |cursor| {
            (cursor - position).clamp_length_max(220.0) * 0.18
        });
        let speed = (body.state.speed() / REFERENCE_SPEED).clamp(0.0, 1.0);
        (
            position + body.state.vel * 0.3 + aim_offset,
            BASE_SCALE
                * (info.length / REFERENCE_LENGTH)
                    .max(1.0)
                    .powf(LENGTH_EXPONENT)
                * (1.0 + 0.16 * speed)
                * zoom.0,
            7.0,
            3.0,
        )
    };

    let smoothed = damp_vec2(
        camera_transform.translation.truncate(),
        target,
        follow_rate,
        dt,
    );
    camera_transform.translation.x = smoothed.x;
    camera_transform.translation.y = smoothed.y;

    if let Projection::Orthographic(ortho) = &mut *projection {
        ortho.scale = damp(ortho.scale, target_scale, zoom_rate, dt);
    }
}
