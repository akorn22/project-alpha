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

use crate::render::fx::FxEvent;
use crate::ship::arena::Arena;
use crate::ship::fleet::Tactical;
use crate::ship::flight::PilotInput;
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
            .init_resource::<CameraShake>()
            .init_resource::<ShakeSetting>()
            .add_systems(Startup, spawn_camera)
            .add_systems(
                Update,
                (zoom_input, shake_from_events, follow_camera)
                    .chain()
                    .run_if(in_state(AppState::Combat)),
            );
    }
}

/// Whether the camera shakes at all; a setting for those who would rather it
/// did not.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShakeSetting(pub bool);

impl Default for ShakeSetting {
    fn default() -> Self {
        Self(true)
    }
}

/// Screen shake. Hits and explosions add trauma; it fades quickly, and the
/// camera is knocked about by an amount that grows with the square of it, so
/// small knocks are a tremor and big ones a jolt.
#[derive(Resource, Debug, Default)]
pub struct CameraShake {
    trauma: f32,
    /// Offset currently applied to the camera, so it can be taken off again
    /// before the camera follows its target.
    offset: Vec2,
}

/// Trauma lost per second.
const SHAKE_DECAY: f32 = 1.6;
/// Largest knock, in screen pixels.
const SHAKE_PIXELS: f32 = 16.0;
/// Distance at which an explosion's shake has dropped to a quarter.
const SHAKE_REACH: f32 = 500.0;

impl CameraShake {
    pub fn add(&mut self, amount: f32) {
        self.trauma = (self.trauma + amount).clamp(0.0, 1.0);
    }

    /// Fade the trauma and return the offset for this frame, `scale` world
    /// units per pixel.
    fn step(&mut self, dt: f32, seconds: f32, scale: f32) -> Vec2 {
        self.trauma = (self.trauma - SHAKE_DECAY * dt).max(0.0);
        let strength = self.trauma * self.trauma * SHAKE_PIXELS * scale;
        // Two incommensurable waves per axis: irregular, and no RNG needed.
        Vec2::new(
            (seconds * 43.0).sin() + (seconds * 71.0 + 1.3).sin(),
            (seconds * 53.0 + 2.1).sin() + (seconds * 89.0 + 3.7).sin(),
        ) * 0.5
            * strength
    }
}

/// How much one effect shakes the camera, given its distance from it: hits on
/// the player's ship always do, explosions and rams less the farther away they
/// are.
#[must_use]
pub fn shake_amount(event: &FxEvent, distance: f32) -> f32 {
    let nearby = 1.0 / (1.0 + (distance / SHAKE_REACH).powi(2));
    match *event {
        FxEvent::Hit {
            player: true,
            damage,
            shield,
            ..
        } => (damage / 160.0).clamp(0.02, 0.3) * if shield { 0.5 } else { 1.0 },
        FxEvent::Breach { .. } => 0.12 * nearby,
        FxEvent::Blast { radius, .. } => (radius / 250.0).clamp(0.05, 0.35) * nearby,
        FxEvent::Collision { closing, .. } => (closing / 500.0).clamp(0.05, 0.4) * nearby,
        FxEvent::Destroyed { radius, .. } => (radius / 70.0).clamp(0.15, 0.8) * nearby,
        _ => 0.0,
    }
}

fn effect_point(event: &FxEvent) -> Option<Vec2> {
    match *event {
        FxEvent::Hit { point, .. }
        | FxEvent::Breach { point }
        | FxEvent::Blast { point, .. }
        | FxEvent::Collision { point, .. } => Some(point),
        FxEvent::Destroyed { position, .. } => Some(position),
        _ => None,
    }
}

fn shake_from_events(
    setting: Res<ShakeSetting>,
    mut events: MessageReader<FxEvent>,
    camera: Query<&Transform, With<Camera2d>>,
    mut shake: ResMut<CameraShake>,
) {
    if !setting.0 {
        events.clear();
        return;
    }
    let center = camera
        .single()
        .map_or(Vec2::ZERO, |transform| transform.translation.truncate());
    for event in events.read() {
        if let Some(point) = effect_point(event) {
            shake.add(shake_amount(event, point.distance(center)));
        }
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
        crate::render::fx::camera_bloom(),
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
    mut shake: ResMut<CameraShake>,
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

    // Take last frame's shake off before following, so it does not feed back.
    let followed = camera_transform.translation.truncate() - shake.offset;
    let smoothed = damp_vec2(followed, target, follow_rate, dt);

    if let Projection::Orthographic(ortho) = &mut *projection {
        ortho.scale = damp(ortho.scale, target_scale, zoom_rate, dt);
        let knock = shake.step(dt, time.elapsed_secs(), ortho.scale);
        shake.offset = if tactical.active { Vec2::ZERO } else { knock };
    }
    camera_transform.translation.x = smoothed.x + shake.offset.x;
    camera_transform.translation.y = smoothed.y + shake.offset.y;
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_sim::damage::DamageType;

    fn hit(damage: f32, shield: bool, player: bool) -> FxEvent {
        FxEvent::Hit {
            target: Entity::PLACEHOLDER,
            point: Vec2::ZERO,
            direction: Vec2::X,
            damage,
            damage_type: DamageType::Kinetic,
            shield,
            stripped: false,
            player,
        }
    }

    #[test]
    fn hits_on_the_player_shake_more_the_harder_they_are_and_less_on_shields() {
        let light = shake_amount(&hit(10.0, false, true), 0.0);
        let heavy = shake_amount(&hit(120.0, false, true), 0.0);
        assert!(heavy > light);
        assert!(shake_amount(&hit(120.0, true, true), 0.0) < heavy);
        assert!(
            shake_amount(&hit(50.0, false, false), 0.0).abs() < f32::EPSILON,
            "other ships' hits do not shake"
        );
    }

    #[test]
    fn explosions_shake_less_the_farther_away_they_are() {
        let blast = FxEvent::Destroyed {
            position: Vec2::ZERO,
            radius: 60.0,
        };
        let near = shake_amount(&blast, 50.0);
        let far = shake_amount(&blast, 2000.0);
        assert!(near > 4.0 * far);
        let smaller = FxEvent::Destroyed {
            position: Vec2::ZERO,
            radius: 30.0,
        };
        assert!(
            shake_amount(&smaller, 50.0) < near,
            "a bigger ship shakes more"
        );
    }

    #[test]
    fn trauma_is_capped_fades_and_gives_a_zero_offset_at_rest() {
        let mut shake = CameraShake::default();
        shake.add(5.0);
        assert!((shake.trauma - 1.0).abs() < f32::EPSILON);
        let first = shake.step(0.1, 1.0, 1.0);
        assert!(first.length() > 0.0 && first.length() <= SHAKE_PIXELS * 2.0);
        for frame in 0..60_u8 {
            shake.step(0.05, f32::from(frame) * 0.05, 1.0);
        }
        assert_eq!(shake.trauma, 0.0);
        assert!(shake.step(0.05, 9.0, 1.0).length() < 1e-6);
    }

    #[test]
    fn the_knock_scales_with_the_zoom_so_it_is_the_same_size_on_screen() {
        let mut near = CameraShake::default();
        let mut far = CameraShake::default();
        near.add(0.5);
        far.add(0.5);
        let a = near.step(0.0, 1.0, 1.0);
        let b = far.step(0.0, 1.0, 4.0);
        assert!((b.length() - 4.0 * a.length()).abs() < 1e-3);
    }
}
