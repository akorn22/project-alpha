use super::drawer::DRAWER_WIDTH;
use super::values::{effective_group, effective_priority};
use super::widgets::{
    DIM, VALUE, button_background, button_outline, counted_list, divider, label, spawn_action,
};
use super::{
    ACTION_BAR_HEIGHT, AlignItems, AppState, BackgroundColor, BorderColor, Bundle, ButtonVisual,
    ChildSpawnerCommands, Color, Commands, ContentDb, DespawnOnExit, Entity, FireGroupsOverlay,
    FleetRefit, FlexDirection, GameContent, GlobalZIndex, GroupAutofire, GroupCard, GroupPriority,
    HangarAction, HangarUi, JustifyContent, ModuleKind, Name, Node, Outline, Overflow,
    PositionType, Query, RefitShip, Res, ResMut, ScrollArea, ScrollPosition, String, UiRect, Vec,
    With, default, format, group_color, loadout_module, percent, priority_label, px,
};

pub(super) fn sync_groups_overlay(
    mut commands: Commands,
    content: Option<Res<GameContent>>,
    refit: Res<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    overlays: Query<Entity, With<FireGroupsOverlay>>,
) {
    if !ui.groups_open {
        for entity in &overlays {
            commands.entity(entity).despawn();
        }
        return;
    }
    if !ui.groups_dirty && !overlays.is_empty() {
        return;
    }
    for entity in &overlays {
        commands.entity(entity).despawn();
    }
    ui.groups_dirty = false;
    let Some(content) = content else {
        return;
    };
    spawn_groups_overlay(&mut commands, content.db(), &refit, ui.active_group);
}

#[allow(clippy::too_many_lines)]
pub(super) fn spawn_groups_overlay(
    commands: &mut Commands,
    db: &ContentDb,
    refit: &FleetRefit,
    active: Option<u8>,
) {
    let Some(ship) = refit.selected_ship() else {
        return;
    };
    let Some(hull) = db.ship(&ship.spawn.ship) else {
        return;
    };
    let mut groups: [Vec<String>; 5] = Default::default();
    for mount in &hull.mounts {
        let Some(module) = loadout_module(&ship.spawn, &mount.id).and_then(|id| db.module(id))
        else {
            continue;
        };
        if matches!(module.effect, ModuleKind::Weapon { .. }) {
            groups[usize::from(effective_group(db, ship, mount) - 1)].push(module.name.clone());
        }
    }

    commands
        .spawn((
            Name::new("fire groups"),
            Node {
                position_type: PositionType::Absolute,
                right: px(16.0),
                top: px(16.0),
                bottom: px(ACTION_BAR_HEIGHT + 28.0),
                width: px(DRAWER_WIDTH),
                padding: UiRect::all(px(12.0)),
                flex_direction: FlexDirection::Column,
                row_gap: px(8.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.03, 0.05, 0.082, 0.96)),
            Outline::new(px(1.0), px(0.0), Color::srgba(0.28, 0.48, 0.68, 0.7)),
            GlobalZIndex(10),
            FireGroupsOverlay,
            DespawnOnExit(AppState::Hangar),
        ))
        .with_children(|panel| {
            panel
                .spawn(Node {
                    width: percent(100.0),
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::FlexStart,
                    ..default()
                })
                .with_children(|header| {
                    header
                        .spawn(Node {
                            flex_grow: 1.0,
                            flex_direction: FlexDirection::Column,
                            row_gap: px(2.0),
                            ..default()
                        })
                        .with_children(|titles| {
                            titles.spawn(label("Fire groups", 18.0, VALUE));
                            titles.spawn(label(
                                format!("{}  |  {}", ship.name, hull.name),
                                10.5,
                                DIM,
                            ));
                        });
                    header
                        .spawn(Node {
                            column_gap: px(6.0),
                            ..default()
                        })
                        .with_children(|buttons| {
                            spawn_action(buttons, "AUTO", HangarAction::AutoGroups, false);
                            spawn_action(buttons, "CLOSE", HangarAction::CloseGroups, false);
                        });
                });
            panel.spawn(label(
                "AUTO groups weapons by type, arc and range. Click a weapon to move it to\n\
                 the next group, right-click for the previous.\n\
                 Or click a group below, then click weapons to add them to it.",
                10.5,
                Color::srgb(0.62, 0.74, 0.86),
            ));
            panel.spawn(divider());

            panel
                .spawn((
                    Node {
                        width: percent(100.0),
                        flex_grow: 1.0,
                        min_height: px(0.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(8.0),
                        overflow: Overflow::scroll_y(),
                        padding: UiRect::all(px(1.0)),
                        ..default()
                    },
                    ScrollArea,
                    ScrollPosition::default(),
                ))
                .with_children(|list| {
                    for (group, names) in (1..=5_u8).zip(&groups) {
                        spawn_group_card(
                            list,
                            db,
                            refit,
                            ship,
                            group,
                            names,
                            active == Some(group),
                        );
                    }
                });

            panel.spawn(label(
                "Autofire groups fire on their own at their priority, also when \
                 switched to autofire in combat.\n\
                 TARGET: your selected target, else the nearest enemy.\n\
                 NEAR: the nearest enemy.  PD: incoming rockets only.\n\
                 PD>T: incoming rockets, then your target.",
                9.5,
                DIM,
            ));
        });
}

pub(super) fn spawn_group_card(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    refit: &FleetRefit,
    ship: &RefitShip,
    group: u8,
    names: &[String],
    active: bool,
) {
    let autofire = refit.group_autofire(db, group);
    parent
        .spawn((
            Node {
                width: percent(100.0),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(9.0)),
                row_gap: px(6.0),
                border: UiRect::left(px(3.0)),
                ..default()
            },
            BackgroundColor(if active {
                Color::srgba(0.1, 0.17, 0.26, 0.95)
            } else {
                Color::srgba(0.05, 0.085, 0.13, 0.85)
            }),
            BorderColor::all(group_color(group)),
            Outline::new(
                px(1.0),
                px(0.0),
                if active {
                    group_color(group)
                } else {
                    Color::NONE
                },
            ),
            GroupCard { group },
        ))
        .with_children(|card| {
            card.spawn(Node {
                width: percent(100.0),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(6.0),
                ..default()
            })
            .with_children(|row| {
                row.spawn((
                    label(format!("GROUP {group}"), 11.0, group_color(group)),
                    Node {
                        flex_grow: 1.0,
                        ..default()
                    },
                ));
                spawn_group_button(
                    row,
                    if autofire { "AUTOFIRE" } else { "MANUAL" },
                    autofire,
                    GroupAutofire { group },
                );
                spawn_group_button(
                    row,
                    priority_label(effective_priority(db, ship, group)),
                    false,
                    GroupPriority { group },
                );
            });
            if names.is_empty() {
                card.spawn(label("Empty", 11.0, DIM));
            } else {
                card.spawn(label(counted_list(names.iter().cloned()), 11.0, VALUE));
            }
        });
}

pub(super) fn spawn_group_button(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    primary: bool,
    marker: impl Bundle,
) {
    parent
        .spawn((
            Node {
                width: px(76.0),
                padding: UiRect::vertical(px(5.0)),
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(button_background(primary, false)),
            Outline::new(px(1.0), px(0.0), button_outline(primary, false)),
            ButtonVisual { primary },
            marker,
        ))
        .with_children(|button| {
            button.spawn(label(text, 9.5, Color::srgb(0.82, 0.9, 1.0)));
        });
}
