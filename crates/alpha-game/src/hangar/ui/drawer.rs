use std::collections::BTreeMap;

use super::compare::{CompareRow, comparison_rows};
use super::values::{module_summary, slot_summary};
use super::widgets::{
    ACCENT, DIM, GOOD, VALUE, button_background, button_outline, capitalise, divider, label,
};
use super::{
    ACTION_BAR_HEIGHT, AlignItems, AppState, BackgroundColor, ButtonVisual, ChildSpawnerCommands,
    Color, Commands, ConfirmAction, ContentDb, DespawnOnExit, DetailsToggle, Entity, FleetRefit,
    FlexDirection, GameContent, GlobalZIndex, HangarUi, Justify, JustifyContent, ModuleDef,
    ModuleId, ModuleOption, MountDef, Name, Node, Outline, Overflow, Pickable, PositionType, Query,
    Res, ResMut, ScrollArea, ScrollPosition, SelectionAction, SelectionOverlay, SlotSelection,
    String, TextLayout, ToOwned, UiRect, Vec, With, default, format, percent, px, visible_modules,
};
use crate::hangar::refit::module_category;

// --------------------------------------------------------------------------
// Component picker
// --------------------------------------------------------------------------

pub(super) fn sync_overlay(
    mut commands: Commands,
    content: Option<Res<GameContent>>,
    refit: Res<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    overlays: Query<Entity, With<SelectionOverlay>>,
) {
    let selection = ui.selection.clone();
    let key = selection.as_ref().map(|selection| {
        (
            selection.ship,
            selection.mount,
            selection.candidate.clone(),
            selection.equipped.clone(),
            ui.details_open,
        )
    });
    if ui.overlay == key {
        return;
    }

    for entity in &overlays {
        commands.entity(entity).despawn();
    }
    ui.overlay = key;
    ui.hovered_module = None;

    let (Some(selection), Some(content)) = (selection, content) else {
        return;
    };
    spawn_selection_overlay(
        &mut commands,
        content.db(),
        &refit,
        &selection,
        ui.details_open,
    );
}

pub(super) const KEY_ROWS: &[&str] = &[
    "Region",
    "DPS",
    "Damage",
    "Damage type",
    "Range",
    "Tracking",
    "Magazine",
    "Energy / shot",
    "Energy / s",
    "Thrust",
    "Control",
    "Energy / thrust",
    "Armour",
    "Armour hp",
    "Structure",
    "Shield",
    "Regen",
    "Upkeep",
    "Power",
    "Battery",
    "Mass",
];

/// The component drawer: docked on the right so the ship and the edited
/// socket stay visible.
pub(super) fn spawn_selection_overlay(
    commands: &mut Commands,
    db: &ContentDb,
    refit: &FleetRefit,
    selection: &SlotSelection,
    details_open: bool,
) {
    let Some(ship) = refit.ships.get(selection.ship) else {
        return;
    };
    let Some(hull) = db.ship(&ship.spawn.ship) else {
        return;
    };
    let Some(mount) = hull.mounts.get(selection.mount) else {
        return;
    };
    let candidate = selection
        .candidate
        .as_ref()
        .and_then(|id| db.module(id))
        .map(|module| &module.def);
    let equipped = selection
        .equipped
        .as_ref()
        .and_then(|id| db.module(id))
        .map(|module| &module.def);
    // Only what fits, grouped by category with the biggest first.
    let available = |module: &ModuleId| refit.available(module, selection.equipped.as_ref());
    let options = visible_modules(db, &ship.spawn.ship, mount, false, &available);
    let spares = refit.inventory.as_ref().map(|_| refit.spares());
    let rows = comparison_rows(db, ship, mount, candidate, equipped);
    let split = rows
        .iter()
        .position(|row| row.section && row.label == "PROJECTED SHIP")
        .unwrap_or(rows.len());
    let (attributes, projected) = rows.split_at(split);
    let changes: Vec<&CompareRow> = projected
        .iter()
        .filter(|row| !row.section && row.delta.is_some())
        .collect();

    commands
        .spawn((
            Name::new("component drawer"),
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
            SelectionOverlay,
            DespawnOnExit(AppState::Hangar),
        ))
        .with_children(|drawer| {
            spawn_drawer_header(drawer, mount);

            spawn_option_list(drawer, db, selection, &options, spares.as_ref());
            drawer.spawn(divider());

            spawn_drawer_table(
                drawer,
                candidate,
                equipped,
                attributes,
                &changes,
                details_open,
            );
            spawn_drawer_footer(drawer, selection, details_open);
        });
}

pub(super) fn spawn_drawer_table(
    parent: &mut ChildSpawnerCommands,
    candidate: Option<&ModuleDef>,
    equipped: Option<&ModuleDef>,
    attributes: &[CompareRow],
    changes: &[&CompareRow],
    details_open: bool,
) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                flex_grow: 1.0,
                min_height: px(0.0),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                padding: UiRect::all(px(1.0)),
                row_gap: px(1.0),
                ..default()
            },
            ScrollArea,
            ScrollPosition::default(),
        ))
        .with_children(|table| {
            if candidate.is_some() || equipped.is_some() {
                let heading = match (candidate, equipped) {
                    (Some(candidate), Some(equipped)) if candidate.id == equipped.id => {
                        format!("{}  (equipped)", candidate.name)
                    }
                    _ => format!(
                        "{}  vs  {}",
                        candidate.map_or("Empty", |module| module.name.as_str()),
                        equipped.map_or("empty", |module| module.name.as_str())
                    ),
                };
                table.spawn(label(heading, 11.0, ACCENT));
                spawn_compare_header(table);
                for row in attributes
                    .iter()
                    .filter(|row| !row.section && KEY_ROWS.contains(&row.label))
                {
                    spawn_compare_row(table, row);
                }
            }

            spawn_compare_row(
                table,
                &CompareRow {
                    label: "EFFECT ON SHIP",
                    candidate: String::new(),
                    equipped: String::new(),
                    delta: None,
                    section: true,
                },
            );
            if changes.is_empty() {
                table.spawn(label("No change to the ship.", 10.5, DIM));
            }
            for row in changes {
                spawn_compare_row(table, row);
            }

            if details_open {
                for row in attributes.iter().filter(|row| !row.section) {
                    spawn_compare_row(table, row);
                }
            }
        });
}

pub(super) fn spawn_drawer_header(parent: &mut ChildSpawnerCommands, mount: &MountDef) {
    parent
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
                    titles.spawn(label(capitalise(&mount.id), 18.0, VALUE));
                    titles.spawn(label(slot_summary(mount), 10.5, DIM));
                });
            spawn_selection_button(header, "CLOSE", SelectionAction::Close, false);
        });
}

pub(super) fn spawn_drawer_footer(
    parent: &mut ChildSpawnerCommands,
    selection: &SlotSelection,
    details_open: bool,
) {
    parent
        .spawn(Node {
            width: percent(100.0),
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(7.0),
            ..default()
        })
        .with_children(|footer| {
            let changes_module = selection.candidate != selection.equipped;
            spawn_selection_button(
                footer,
                if changes_module { "EQUIP" } else { "EQUIPPED" },
                SelectionAction::Equip,
                changes_module,
            );
            if selection.equipped.is_some() {
                spawn_selection_button(footer, "REMOVE", SelectionAction::Remove, false);
            }
            footer.spawn(Node {
                flex_grow: 1.0,
                ..default()
            });
            footer
                .spawn((
                    Node {
                        padding: UiRect::axes(px(8.0), px(5.0)),
                        ..default()
                    },
                    BackgroundColor(button_background(false, false)),
                    Outline::new(px(1.0), px(0.0), button_outline(false, false)),
                    ButtonVisual { primary: false },
                    DetailsToggle,
                ))
                .with_children(|button| {
                    button.spawn(label(
                        if details_open {
                            "FEWER DETAILS"
                        } else {
                            "ALL DETAILS"
                        },
                        10.0,
                        Color::srgb(0.62, 0.72, 0.82),
                    ));
                });
        });
    parent.spawn(label("double-click or Enter to equip", 9.5, DIM));
}

pub(super) const DRAWER_WIDTH: f32 = 440.0;
/// Two clicks on the same module within this time equip it.
pub(super) const DOUBLE_CLICK_SECONDS: f64 = 0.4;

pub(super) fn spawn_option_list(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    selection: &SlotSelection,
    options: &[ModuleId],
    spares: Option<&BTreeMap<ModuleId, u32>>,
) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                max_height: percent(30.0),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                padding: UiRect::all(px(1.0)),
                row_gap: px(2.0),
                ..default()
            },
            ScrollArea,
            ScrollPosition::default(),
        ))
        .with_children(|list| {
            if options.is_empty() {
                list.spawn(label(
                    if spares.is_some() {
                        "Nothing you own fits this mount."
                    } else {
                        "Nothing fits this mount."
                    },
                    11.0,
                    DIM,
                ));
            }
            let mut group = String::new();
            for id in options {
                if let Some(module) = db.module(id) {
                    let category = module_category(db, module);
                    if category != group {
                        list.spawn(label(category.to_uppercase(), 9.5, ACCENT));
                        group = category;
                    }
                }
                let spare = spares.map(|spares| spares.get(id).copied().unwrap_or(0));
                spawn_module_option(list, db, id, selection, spare);
            }
        });
}

pub(super) fn spawn_module_option(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    id: &ModuleId,
    selection: &SlotSelection,
    spare: Option<u32>,
) {
    let Some(module) = db.module(id) else {
        return;
    };
    let is_equipped = selection.equipped.as_ref() == Some(id);
    parent
        .spawn((
            Node {
                width: percent(100.0),
                flex_shrink: 0.0,
                padding: UiRect::axes(px(8.0), px(6.0)),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(8.0),
                ..default()
            },
            BackgroundColor(Color::NONE),
            Outline::new(px(1.0), px(0.0), Color::NONE),
            ModuleOption { id: id.clone() },
        ))
        .with_children(|row| {
            let class = module
                .effect
                .weapon()
                .and_then(|weapon| db.weapon(weapon))
                .map(|weapon| weapon.class);
            if let Some(glyph) = crate::render::glyphs::glyph_of(module, class) {
                crate::ui::kit::glyph_icon(row, glyph, 26.0);
            }
            row.spawn((
                Node {
                    flex_grow: 1.0,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2.0),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|text| {
                text.spawn(label(module.name.clone(), 12.5, VALUE));
                text.spawn(label(module_summary(db, module), 10.0, DIM));
            });
            if is_equipped {
                row.spawn(label("EQUIPPED", 9.5, GOOD));
            } else if let Some(spare) = spare {
                row.spawn(label(format!("x{spare}"), 10.5, ACCENT));
            }
        });
}

pub(super) const COLUMN_VALUE: f32 = 88.0;
pub(super) const COLUMN_LABEL: f32 = 0.0;

pub(super) fn spawn_compare_header(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn(Node {
            width: percent(100.0),
            height: px(18.0),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(6.0),
            padding: UiRect::horizontal(px(3.0)),
            ..default()
        })
        .with_children(|row| {
            spawn_cell(
                row,
                "ATTRIBUTE",
                COLUMN_LABEL,
                9.0,
                Color::srgb(0.45, 0.56, 0.66),
                false,
            );
            spawn_cell(
                row,
                "SELECTED",
                COLUMN_VALUE,
                9.0,
                Color::srgb(0.55, 0.82, 1.0),
                true,
            );
            spawn_cell(
                row,
                "EQUIPPED",
                COLUMN_VALUE,
                9.0,
                Color::srgb(0.6, 0.7, 0.8),
                true,
            );
            spawn_cell(
                row,
                "CHANGE",
                COLUMN_VALUE,
                9.0,
                Color::srgb(0.5, 0.62, 0.72),
                true,
            );
        });
}

pub(super) fn spawn_compare_row(parent: &mut ChildSpawnerCommands, row: &CompareRow) {
    if row.section {
        parent
            .spawn((
                Node {
                    width: percent(100.0),
                    height: px(22.0),
                    flex_shrink: 0.0,
                    margin: UiRect::top(px(5.0)),
                    padding: UiRect::horizontal(px(3.0)),
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(Color::srgba(0.06, 0.1, 0.15, 0.7)),
            ))
            .with_children(|section| {
                section.spawn(label(row.label, 9.0, Color::srgb(0.55, 0.82, 1.0)));
            });
        return;
    }

    parent
        .spawn(Node {
            width: percent(100.0),
            min_height: px(16.0),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(6.0),
            padding: UiRect::horizontal(px(3.0)),
            ..default()
        })
        .with_children(|line| {
            spawn_cell(
                line,
                row.label,
                COLUMN_LABEL,
                11.0,
                Color::srgb(0.55, 0.65, 0.76),
                false,
            );
            spawn_cell(
                line,
                &row.candidate,
                COLUMN_VALUE,
                11.0,
                Color::srgb(0.9, 0.96, 1.0),
                true,
            );
            spawn_cell(
                line,
                &row.equipped,
                COLUMN_VALUE,
                11.0,
                Color::srgb(0.68, 0.76, 0.84),
                true,
            );
            let (delta, color) = row.delta.as_ref().map_or_else(
                || ("-".to_owned(), Color::srgb(0.36, 0.44, 0.52)),
                |delta| {
                    (
                        delta.text.clone(),
                        if delta.good {
                            Color::srgb(0.42, 0.9, 0.58)
                        } else {
                            Color::srgb(0.95, 0.5, 0.42)
                        },
                    )
                },
            );
            spawn_cell(line, &delta, COLUMN_VALUE, 11.0, color, true);
        });
}

pub(super) fn spawn_cell(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    width: f32,
    size: f32,
    color: Color,
    right: bool,
) {
    parent.spawn((
        label(text.to_owned(), size, color),
        if width > 0.0 {
            Node {
                width: px(width),
                flex_shrink: 0.0,
                ..default()
            }
        } else {
            Node {
                flex_grow: 1.0,
                min_width: px(0.0),
                ..default()
            }
        },
        TextLayout::justify(if right { Justify::Right } else { Justify::Left }),
    ));
}

pub(super) fn spawn_selection_button(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    action: SelectionAction,
    primary: bool,
) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(14.0), px(7.0)),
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
                10.5,
                if primary {
                    Color::srgb(0.85, 0.95, 1.0)
                } else {
                    Color::srgb(0.62, 0.72, 0.82)
                },
            ));
        });
}

pub(super) fn spawn_confirm_button(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    action: ConfirmAction,
    primary: bool,
) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(14.0), px(7.0)),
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
                10.5,
                if primary {
                    Color::srgb(0.85, 0.95, 1.0)
                } else {
                    Color::srgb(0.62, 0.72, 0.82)
                },
            ));
        });
}

pub(super) fn update_module_rows(
    ui: Res<HangarUi>,
    mut rows: Query<(&ModuleOption, &mut BackgroundColor, &mut Outline)>,
) {
    let Some(selection) = ui.selection.as_ref() else {
        return;
    };
    for (row, mut background, mut outline) in &mut rows {
        let is_candidate = selection.candidate.as_ref() == Some(&row.id);
        let is_equipped = selection.equipped.as_ref() == Some(&row.id);
        let is_hovered = ui.hovered_module.as_ref() == Some(&row.id);
        background.0 = if is_candidate {
            Color::srgba(0.15, 0.28, 0.42, 0.95)
        } else if is_hovered {
            Color::srgba(0.08, 0.15, 0.23, 0.9)
        } else if is_equipped {
            Color::srgba(0.08, 0.22, 0.16, 0.8)
        } else {
            Color::NONE
        };
        outline.color = if is_candidate {
            Color::srgba(0.4, 0.8, 1.0, 0.9)
        } else if is_hovered {
            Color::srgba(0.3, 0.5, 0.7, 0.55)
        } else if is_equipped {
            Color::srgba(0.35, 0.8, 0.55, 0.6)
        } else {
            Color::NONE
        };
    }
}
