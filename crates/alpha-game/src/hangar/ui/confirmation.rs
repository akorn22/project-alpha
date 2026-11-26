use super::drawer::spawn_confirm_button;
use super::widgets::{label, title};
use super::{
    AlignItems, AppState, BackgroundColor, Color, Commands, ConfirmAction, ConfirmationOverlay,
    DespawnOnExit, Entity, FlexDirection, GlobalZIndex, HangarUi, JustifyContent, Name, Node,
    Outline, PositionType, Query, ResMut, ResetScope, UiRect, With, default, percent, px,
};

pub(super) fn sync_confirmation(
    mut commands: Commands,
    mut ui: ResMut<HangarUi>,
    overlays: Query<Entity, With<ConfirmationOverlay>>,
) {
    if ui.confirmation == ui.confirmation_spawned {
        return;
    }
    for entity in &overlays {
        commands.entity(entity).despawn();
    }
    ui.confirmation_spawned = ui.confirmation;
    let Some(scope) = ui.confirmation else {
        return;
    };
    spawn_confirmation(&mut commands, scope);
}

pub(super) fn spawn_confirmation(commands: &mut Commands, scope: ResetScope) {
    let (heading, body) = match scope {
        ResetScope::Ship => ("RESET THIS SHIP?", "Restore its original modules."),
        ResetScope::Fleet => (
            "RESET THE FLEET?",
            "Restore the original modules on every ship.",
        ),
    };

    commands
        .spawn((
            Name::new("reset confirmation"),
            Node {
                position_type: PositionType::Absolute,
                left: px(0.0),
                top: px(0.0),
                width: percent(100.0),
                height: percent(100.0),
                padding: UiRect::all(px(22.0)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.004, 0.008, 0.016, 0.58)),
            GlobalZIndex(20),
            ConfirmationOverlay,
            DespawnOnExit(AppState::Hangar),
        ))
        .with_children(|overlay| {
            overlay
                .spawn((
                    Node {
                        width: px(390.0),
                        max_width: percent(94.0),
                        padding: UiRect::all(px(16.0)),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(10.0),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.035, 0.055, 0.085, 0.98)),
                    Outline::new(px(1.0), px(0.0), Color::srgba(0.28, 0.48, 0.68, 0.7)),
                ))
                .with_children(|dialog| {
                    dialog.spawn(title(heading));
                    dialog.spawn(label(body, 11.0, Color::srgb(0.62, 0.72, 0.82)));
                    dialog
                        .spawn(Node {
                            width: percent(100.0),
                            flex_direction: FlexDirection::Row,
                            justify_content: JustifyContent::FlexEnd,
                            column_gap: px(7.0),
                            margin: UiRect::top(px(4.0)),
                            ..default()
                        })
                        .with_children(|row| {
                            spawn_confirm_button(row, "CANCEL", ConfirmAction::Cancel, false);
                            spawn_confirm_button(row, "RESET", ConfirmAction::Confirm, true);
                        });
                });
        });
}
