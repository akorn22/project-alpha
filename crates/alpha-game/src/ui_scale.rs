//! Scales all UI with the window height, so a layout designed for a 720 px
//! tall window keeps its proportions at 1080p, 1440p and beyond.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

/// Window height (logical pixels) the UI sizes are written for.
const DESIGN_HEIGHT: f32 = 720.0;

pub struct UiScalePlugin;

impl Plugin for UiScalePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, scale_ui);
    }
}

/// UI scale for a window of `height` logical pixels; never shrinks below the
/// design size.
fn scale_for(height: f32) -> f32 {
    (height / DESIGN_HEIGHT).max(1.0)
}

fn scale_ui(window: Query<&Window, With<PrimaryWindow>>, mut scale: ResMut<UiScale>) {
    let Ok(window) = window.single() else {
        return;
    };
    let target = scale_for(window.height());
    if (scale.0 - target).abs() > 0.01 {
        scale.0 = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ui_grows_with_the_window_but_never_shrinks() {
        assert_eq!(scale_for(720.0), 1.0);
        assert_eq!(scale_for(1440.0), 2.0);
        assert_eq!(scale_for(500.0), 1.0);
    }
}
