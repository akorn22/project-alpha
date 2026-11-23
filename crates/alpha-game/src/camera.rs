//! A smooth chase camera. Runs in `Update`, not `FixedUpdate`: the camera
//! should move every rendered frame, using the interpolated player transform.

use alpha_sim::math::damp_vec2;
use bevy::prelude::*;

use crate::ship::{PlayerShip, ShipBody};
use crate::state::AppState;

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
        Transform::from_xyz(0.0, 0.0, 0.0),
    ));
}

#[allow(clippy::type_complexity)]
fn follow_camera(
    time: Res<Time>,
    player: Query<(&Transform, &ShipBody), (With<PlayerShip>, Without<Camera2d>)>,
    mut camera: Query<(&mut Transform, &mut Projection), (With<Camera2d>, Without<PlayerShip>)>,
) {
    let (Ok((player_transform, body)), Ok((mut camera_transform, mut projection))) =
        (player.single(), camera.single_mut())
    else {
        return;
    };

    let dt = time.delta_secs();
    let target = player_transform.translation.truncate() + body.state.vel * 0.25;
    let smoothed = damp_vec2(camera_transform.translation.truncate(), target, 7.0, dt);
    camera_transform.translation.x = smoothed.x;
    camera_transform.translation.y = smoothed.y;

    if let Projection::Orthographic(ortho) = &mut *projection {
        let speed = (body.state.speed() / body.params.max_speed.max(1.0)).clamp(0.0, 1.0);
        // Zoom out a little at speed: more room to see incoming fire.
        let target_scale = 1.0 + 0.18 * speed;
        ortho.scale = alpha_sim::math::damp(ortho.scale, target_scale, 3.0, dt);
    }
}
