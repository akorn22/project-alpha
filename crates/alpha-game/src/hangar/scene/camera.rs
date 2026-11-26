//! Camera framing, zoom and pan for the hangar ship display.

use bevy::input::mouse::MouseScrollUnit;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::{HangarView, MAX_SCALE, MIN_SCALE, PAN_LIMIT, fit_scale};
use crate::content::GameContent;
use crate::hangar::refit::FleetRefit;
use crate::ship::flight::cursor_world;

// --------------------------------------------------------------------------
// Camera, zoom and pan
// --------------------------------------------------------------------------

pub(super) fn apply_camera(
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
pub(super) fn recenter_view(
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

pub(super) fn on_press(_press: On<PointerPress>, mut view: ResMut<HangarView>) {
    view.drag_travel = 0.0;
}

pub(super) fn on_pan_drag(drag: On<PointerDrag>, mut view: ResMut<HangarView>) {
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

pub(super) fn on_scroll(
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
