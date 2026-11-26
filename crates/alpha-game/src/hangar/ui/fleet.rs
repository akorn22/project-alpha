use super::widgets::{divider, label, panel, title};
use super::{
    AlignItems, BackgroundColor, ChildSpawnerCommands, Color, FleetRefit, FleetRow, FleetRowText,
    FlexDirection, GameContent, Handle, HangarUi, Image, ImageNode, JustifyContent, Node, Outline,
    Pickable, Query, Res, String, Text, TextColor, ToOwned, UiRect, default, format,
    loadout_differs, percent, px,
};

pub(super) fn spawn_fleet_panel(
    parent: &mut ChildSpawnerCommands,
    refit: &FleetRefit,
    icons: &[Handle<Image>],
) {
    parent
        .spawn((
            Node {
                width: px(250.0),
                max_height: percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: px(6.0),
                ..panel().0
            },
            panel().1,
            panel().2,
        ))
        .with_children(|panel| {
            panel.spawn(title("FLEET"));
            panel.spawn(divider());

            for index in 0..refit.ships.len() {
                spawn_fleet_row(panel, index, icons.get(index));
            }
        });
}

pub(super) fn spawn_fleet_row(
    parent: &mut ChildSpawnerCommands,
    index: usize,
    icon: Option<&Handle<Image>>,
) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                min_height: px(56.0),
                padding: UiRect::axes(px(9.0), px(7.0)),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(10.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.04, 0.07, 0.11, 0.7)),
            Outline::new(px(1.0), px(0.0), Color::NONE),
            FleetRow { index },
        ))
        .with_children(|row| {
            if let Some(icon) = icon {
                row.spawn((
                    Node {
                        width: px(44.0),
                        height: px(44.0),
                        flex_shrink: 0.0,
                        ..default()
                    },
                    ImageNode::new(icon.clone()),
                    Pickable::IGNORE,
                ));
            }
            row.spawn(Node {
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                row_gap: px(3.0),
                ..default()
            })
            .with_children(|text| {
                text.spawn((
                    label("", 14.0, Color::srgb(0.85, 0.91, 0.98)),
                    FleetRowText::Name(index),
                ));
                text.spawn(Node {
                    width: percent(100.0),
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(6.0),
                    ..default()
                })
                .with_children(|bottom| {
                    bottom.spawn((
                        label("", 10.5, Color::srgb(0.55, 0.66, 0.76)),
                        FleetRowText::Hull(index),
                    ));
                    bottom.spawn(Node {
                        flex_grow: 1.0,
                        ..default()
                    });
                    bottom.spawn((
                        Node {
                            min_width: px(46.0),
                            justify_content: JustifyContent::FlexEnd,
                            ..default()
                        },
                        label("", 9.5, Color::srgb(0.95, 0.78, 0.42)),
                        FleetRowText::Indicator(index),
                    ));
                });
            });
        });
}

pub(super) fn update_fleet_rows(
    content: Res<GameContent>,
    refit: Res<FleetRefit>,
    ui: Res<HangarUi>,
    mut rows: Query<(&FleetRow, &mut BackgroundColor, &mut Outline)>,
    mut texts: Query<(&FleetRowText, &mut Text, &mut TextColor)>,
) {
    let db = content.db();
    for (row, mut background, mut outline) in &mut rows {
        let selected = row.index == refit.selected;
        let hovered = ui.hovered_fleet == Some(row.index);
        background.0 = if selected {
            Color::srgba(0.1, 0.24, 0.38, 0.95)
        } else if hovered {
            Color::srgba(0.07, 0.13, 0.2, 0.95)
        } else {
            Color::srgba(0.04, 0.07, 0.11, 0.7)
        };
        outline.color = if selected {
            Color::srgba(0.4, 0.8, 1.0, 0.8)
        } else if hovered {
            Color::srgba(0.3, 0.5, 0.7, 0.5)
        } else {
            Color::NONE
        };
    }

    for (text, mut body, mut color) in &mut texts {
        let index = match text {
            FleetRowText::Name(index)
            | FleetRowText::Hull(index)
            | FleetRowText::Indicator(index) => *index,
        };
        let Some(ship) = refit.ships.get(index) else {
            continue;
        };
        let selected = index == refit.selected;
        let value = match text {
            FleetRowText::Name(_) => {
                color.0 = if selected {
                    Color::srgb(0.95, 0.98, 1.0)
                } else {
                    Color::srgb(0.78, 0.86, 0.94)
                };
                ship.name.clone()
            }
            FleetRowText::Hull(_) => {
                color.0 = if selected {
                    Color::srgb(0.68, 0.82, 0.94)
                } else {
                    Color::srgb(0.5, 0.62, 0.72)
                };
                db.ship(&ship.spawn.ship).map_or_else(
                    || "Unknown hull".to_owned(),
                    |hull| format!("{}  |  {}", hull.name, hull.class.label()),
                )
            }
            FleetRowText::Indicator(_) => {
                if loadout_differs(ship) {
                    "MODIFIED".to_owned()
                } else {
                    String::new()
                }
            }
        };
        if body.0 != value {
            body.0 = value;
        }
    }
}
