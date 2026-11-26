//! Scales all UI with the window height, so a layout designed for a 900 px
//! tall window keeps its proportions at 1080p, 1440p and beyond, times the
//! player's UI size setting.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::ui::menu::GameSettings;

/// Window height (logical pixels) the UI sizes are written for.
const DESIGN_HEIGHT: f32 = 900.0;

/// The player's choice of how big the UI is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UiSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl UiSize {
    #[must_use]
    pub fn factor(self) -> f32 {
        match self {
            UiSize::Small => 0.85,
            UiSize::Medium => 1.0,
            UiSize::Large => 1.25,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            UiSize::Small => "SMALL",
            UiSize::Medium => "MEDIUM",
            UiSize::Large => "LARGE",
        }
    }

    /// The next size, wrapping from large to small.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            UiSize::Small => UiSize::Medium,
            UiSize::Medium => UiSize::Large,
            UiSize::Large => UiSize::Small,
        }
    }

    /// The previous size, wrapping from small to large.
    #[must_use]
    pub fn previous(self) -> Self {
        match self {
            UiSize::Small => UiSize::Large,
            UiSize::Medium => UiSize::Small,
            UiSize::Large => UiSize::Medium,
        }
    }
}

pub struct UiScalePlugin;

impl Plugin for UiScalePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, scale_ui);
    }
}

/// UI scale for a window of `height` logical pixels; never shrinks below the
/// design size, then the size setting applies on top.
fn scale_for(height: f32, size: UiSize) -> f32 {
    (height / DESIGN_HEIGHT).max(1.0) * size.factor()
}

fn scale_ui(
    window: Query<&Window, With<PrimaryWindow>>,
    settings: Res<GameSettings>,
    mut scale: ResMut<UiScale>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let target = scale_for(window.height(), settings.ui_size);
    if (scale.0 - target).abs() > 0.01 {
        scale.0 = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ui_grows_with_the_window_but_never_shrinks_below_the_design_size() {
        assert_eq!(scale_for(900.0, UiSize::Medium), 1.0);
        assert!((scale_for(1440.0, UiSize::Medium) - 1.6).abs() < 1e-6);
        assert!((scale_for(1080.0, UiSize::Medium) - 1.2).abs() < 1e-6);
        assert_eq!(scale_for(500.0, UiSize::Medium), 1.0);
    }

    #[test]
    fn the_size_setting_scales_on_top() {
        let small = scale_for(1440.0, UiSize::Small);
        let medium = scale_for(1440.0, UiSize::Medium);
        let large = scale_for(1440.0, UiSize::Large);
        assert!(small < medium && medium < large);
        assert_eq!(UiSize::Large.next(), UiSize::Small);
        assert_eq!(UiSize::Small.previous(), UiSize::Large);
    }
}
