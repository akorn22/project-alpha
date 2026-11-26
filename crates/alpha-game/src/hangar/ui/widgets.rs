//! The hangar's buttons, on top of the shared UI kit.

pub(super) use crate::ui::kit::{
    ACCENT, BAD, DIM, GOOD, VALUE, bar, button_background, button_outline, capitalise, card,
    change, counted_list, divider, label, panel, stat_row, title,
};

use super::{
    AlignItems, BackgroundColor, ButtonVisual, ChildSpawnerCommands, Color, HangarAction,
    JustifyContent, Node, Outline, UiRect, default, px,
};

pub(super) fn spawn_action(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    action: HangarAction,
    primary: bool,
) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(9.0), px(6.0)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(button_background(primary, false)),
            Outline::new(px(1.0), px(0.0), button_outline(primary, false)),
            ButtonVisual { primary },
            action,
        ))
        .with_children(|button| {
            button.spawn(label(
                text,
                10.0,
                if primary {
                    Color::srgb(0.85, 0.95, 1.0)
                } else {
                    Color::srgb(0.62, 0.72, 0.82)
                },
            ));
        });
}
