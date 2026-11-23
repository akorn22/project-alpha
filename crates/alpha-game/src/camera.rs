//! A smooth chase camera, plus the zoomed-out tactical framing.
//!
//! Runs in `Update`, not `FixedUpdate`: the camera should move every rendered
//! frame, using the interpolated player transform.

use alpha_sim::math::{damp, damp_vec2};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::arena::Arena;
use crate::fleet::Tactical;
use crate::flight::PilotInput;
use crate::ship::{PlayerShip, ShipBody};
use crate::state::AppState;

/// World units per pixel at rest. Bigger ships read better with a tighter
/// camera; tactical view zooms out to the arena.
const BASE_SCALE: f32 = 0.72;
/// Speed at which the camera reaches its maximum zoom-out.
const REFERENCE_SPEED: f32 = 320.0;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_camera)
            .add_systems(Update, follow_camera.run_if(in_state(AppState::Combat)));
    }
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
    ));
}

#[allow(clippy::type_complexity)]
fn follow_camera(
    // Real time, not virtual: the camera must keep animating while the sim is
    // paused in the tactical view or by Esc.
    time: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    pilot: Res<PilotInput>,
    tactical: Res<Tactical>,
    arena: Option<Res<Arena>>,
    player: Query<(&Transform, &ShipBody), (With<PlayerShip>, Without<Camera2d>)>,
    mut camera: Query<(&mut Transform, &mut Projection), (With<Camera2d>, Without<PlayerShip>)>,
) {
    let Ok((mut camera_transform, mut projection)) = camera.single_mut() else {
        return;
    };
    let dt = time.delta_secs();

    let (target, target_scale, follow_rate, zoom_rate) = if tactical.active {
        let height = window
            .single()
            .map(|window| window.height())
            .unwrap_or(720.0);
        let half = arena
            .as_ref()
            .map(|arena| arena.0.half_extents)
            .unwrap_or(Vec2::new(1600.0, 1000.0));
        let width = window
            .single()
            .map(|window| window.width())
            .unwrap_or(1280.0);
        // Fit the whole rectangle with a little margin. Orthographic `scale`
        // is world units per pixel in the default 2D projection.
        let fit = (half.x * 2.0 / width.max(1.0)).max(half.y * 2.0 / height.max(1.0));
        (Vec2::ZERO, (fit * 1.12).max(0.2), 9.0, 9.0)
    } else {
        let Ok((player_transform, body)) = player.single() else {
            return;
        };
        let position = player_transform.translation.truncate();
        // Lead the ship a little, and lean towards the cursor so aiming at the
        // edge of the screen is not a blind spot.
        let aim_offset = pilot
            .cursor
            .map(|cursor| (cursor - position).clamp_length_max(220.0) * 0.18)
            .unwrap_or(Vec2::ZERO);
        let speed = (body.state.speed() / REFERENCE_SPEED).clamp(0.0, 1.0);
        (
            position + body.state.vel * 0.3 + aim_offset,
            BASE_SCALE * (1.0 + 0.16 * speed),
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
