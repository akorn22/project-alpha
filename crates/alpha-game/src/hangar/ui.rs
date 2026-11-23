//! Rendering and input for the fleet refit screen.
//!
//! The screen is hybrid on purpose: the fleet list and module browser are
//! keyboard-driven, while fleet rows and mount chips are picked with Bevy's
//! UI picking. The hull diagram is a UI layout (a hull rectangle plus absolutely
//! positioned mount chips), not a second camera. All edits go through
//! [`FleetRefit`]; the drawing systems never keep their own copy of the data.

use alpha_content::ContentDb;
use alpha_content::defs::{
    EngineControl, ModuleDef, ModuleKind, MountDef, MountFitting, MountKind, ShipDef,
};
use alpha_content::id::ModuleId;
use alpha_content::registry::BuildError;
use bevy::prelude::*;
use bevy::text::FontSize;
use bevy::ui_widgets::ScrollArea;
use std::fmt::Write as _;

use super::refit::{
    FleetRefit, RefitRole, RefitShip, ShipStats, loadout_differs, loadout_module, visible_modules,
};
use crate::content::GameContent;
use crate::menu::SelectedScenario;
use crate::state::{AppState, Paused};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Focus {
    #[default]
    Fleet,
    Modules,
}

impl Focus {
    fn toggled(self) -> Self {
        match self {
            Focus::Fleet => Focus::Modules,
            Focus::Modules => Focus::Fleet,
        }
    }
}

pub(super) struct HangarUiPlugin;

impl Plugin for HangarUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HangarUi>()
            .add_systems(OnEnter(AppState::Hangar), setup_hangar)
            .add_systems(
                Update,
                (
                    hangar_keys,
                    clamp_selection,
                    update_fleet_rows,
                    update_diagrams,
                    update_module_rows,
                    update_panels,
                )
                    .chain()
                    .run_if(in_state(AppState::Hangar)),
            )
            .add_observer(on_hangar_click)
            .add_observer(on_hangar_over)
            .add_observer(on_hangar_out);
    }
}

// --------------------------------------------------------------------------
// UI state and markers
// --------------------------------------------------------------------------

#[derive(Resource, Debug)]
struct HangarUi {
    focus: Focus,
    hovered_fleet: Option<usize>,
    hovered_mount: Option<(usize, usize)>,
    status: String,
    /// When true the browser lists every module, including ones that do not
    /// fit, so the rejection reason is visible. `F` toggles it.
    show_all: bool,
}

impl Default for HangarUi {
    fn default() -> Self {
        Self {
            focus: Focus::Fleet,
            hovered_fleet: None,
            hovered_mount: None,
            status: "Click a ship, pick a mount, then choose a module.".to_owned(),
            show_all: true,
        }
    }
}

#[derive(Component)]
struct DiagramLayer;

#[derive(Component)]
struct ModuleList;

#[derive(Component, Debug, Clone, Copy)]
enum DiagramNode {
    Group(usize),
    Hull(usize),
    Chip { ship: usize, mount: usize },
}

#[derive(Component, Debug, Clone, Copy)]
struct ChipText {
    ship: usize,
    mount: usize,
}

#[derive(Component, Debug, Clone, Copy)]
struct FleetRow {
    index: usize,
}

#[derive(Component, Debug, Clone, Copy)]
struct FleetRowText {
    index: usize,
}

#[derive(Component, Debug, Clone)]
struct ModuleRow {
    id: ModuleId,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum HangarAction {
    Launch,
    Back,
    ResetShip,
    ResetAll,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum PanelText {
    Scenario,
    HullHeader,
    Mount,
    ModuleHeader,
    Stats,
    ModuleDetail,
    Status,
}

// --------------------------------------------------------------------------
// Setup
// --------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn setup_hangar(
    mut commands: Commands,
    content: Option<Res<GameContent>>,
    selected: Res<SelectedScenario>,
    mut refit: ResMut<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    mut paused: ResMut<Paused>,
    mut virtual_time: ResMut<Time<Virtual>>,
    mut next: ResMut<NextState<AppState>>,
) {
    paused.0 = false;
    virtual_time.unpause();

    let Some(content) = content else {
        next.set(AppState::MainMenu);
        return;
    };
    let db = content.db();
    let scenario = selected
        .0
        .as_ref()
        .and_then(|id| db.scenario(id))
        .or_else(|| db.default_scenario());
    let Some(scenario) = scenario else {
        next.set(AppState::ScenarioSelect);
        return;
    };

    refit.ensure_for(db, scenario);
    *ui = HangarUi::default();
    spawn_hangar_ui(&mut commands, db, &refit);
}

fn spawn_hangar_ui(commands: &mut Commands, db: &ContentDb, refit: &FleetRefit) {
    commands
        .spawn((
            Name::new("hangar"),
            Node {
                position_type: PositionType::Absolute,
                left: px(0.0),
                top: px(0.0),
                width: percent(100.0),
                height: percent(100.0),
                padding: UiRect::all(px(14.0)),
                flex_direction: FlexDirection::Row,
                column_gap: px(12.0),
                ..default()
            },
            BackgroundColor(Color::srgb(0.012, 0.018, 0.032)),
            DespawnOnExit(AppState::Hangar),
        ))
        .with_children(|root| {
            spawn_fleet_panel(root, db, refit);
            spawn_refit_panel(root, db, refit);
            spawn_info_panel(root);
        });
}

fn panel() -> (Node, BackgroundColor, Outline) {
    (
        Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(10.0)),
            row_gap: px(6.0),
            ..default()
        },
        BackgroundColor(Color::srgba(0.035, 0.055, 0.085, 0.92)),
        Outline::new(px(1.0), px(0.0), Color::srgba(0.2, 0.35, 0.5, 0.55)),
    )
}

fn text_font(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..default()
    }
}

fn label(text: impl Into<String>, size: f32, color: Color) -> (Text, TextFont, TextColor) {
    (Text::new(text), text_font(size), TextColor(color))
}

fn title(text: impl Into<String>) -> (Text, TextFont, TextColor) {
    label(text, 15.0, Color::srgb(0.55, 0.82, 1.0))
}

fn spawn_fleet_panel(parent: &mut ChildSpawnerCommands, db: &ContentDb, refit: &FleetRefit) {
    parent
        .spawn((
            Node {
                width: px(268.0),
                flex_direction: FlexDirection::Column,
                row_gap: px(6.0),
                ..panel().0
            },
            panel().1,
            panel().2,
        ))
        .with_children(|panel| {
            panel.spawn(title("FLEET"));
            panel.spawn((
                label("", 11.0, Color::srgb(0.55, 0.65, 0.75)),
                PanelText::Scenario,
            ));
            panel.spawn((label(
                "Hulls are fixed by the scenario.\nModules are yours to change.",
                10.0,
                Color::srgb(0.38, 0.48, 0.58),
            ),));

            for (index, ship) in refit.ships.iter().enumerate() {
                spawn_fleet_row(panel, db, index, ship);
            }

            panel.spawn(Node {
                flex_grow: 1.0,
                ..default()
            });
            spawn_action_row(panel);
            panel.spawn((label(
                "L launch | Esc back\nClick a ship to refit it",
                10.0,
                Color::srgb(0.38, 0.48, 0.58),
            ),));
        });
}

fn spawn_fleet_row(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    index: usize,
    ship: &RefitShip,
) {
    let hull = db.ship(&ship.spawn.ship);
    let color = hull.map_or([150, 160, 170], |_| {
        db.faction_color(ship.spawn.faction.as_ref())
    });
    let (length, width) = hull.map_or((56.0, 36.0), |hull| {
        (hull.length, hull.width.unwrap_or(hull.length * 0.64))
    });

    parent
        .spawn((
            Node {
                width: percent(100.0),
                height: px(42.0),
                padding: UiRect::all(px(5.0)),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(7.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.04, 0.07, 0.11, 0.7)),
            Outline::new(px(1.0), px(0.0), Color::NONE),
            FleetRow { index },
        ))
        .with_children(|row| {
            // A small top-down hull icon: body plus a brighter nose bar.
            row.spawn(Node {
                width: px(46.0),
                height: px(22.0),
                position_type: PositionType::Relative,
                ..default()
            })
            .with_children(|icon| {
                let scale = (42.0 / length.max(1.0)).min(18.0 / width.max(1.0));
                let body_w = (length * scale).max(8.0);
                let body_h = (width * scale).max(4.0);
                icon.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: px((46.0 - body_w) / 2.0),
                        top: px((22.0 - body_h) / 2.0),
                        width: px(body_w),
                        height: px(body_h),
                        ..default()
                    },
                    BackgroundColor(rgb(color, 0.45)),
                    Outline::new(px(1.0), px(0.0), rgb(color, 0.9)),
                ));
                icon.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(f32::midpoint(46.0, body_w) - 3.0),
                        top: px((22.0 - body_h) / 2.0),
                        width: px(3.0),
                        height: px(body_h),
                        ..default()
                    },
                    BackgroundColor(rgb(color, 1.0)),
                ));
            });
            row.spawn((
                label(ship.label.clone(), 11.5, Color::srgb(0.82, 0.88, 0.95)),
                FleetRowText { index },
            ));
        });
}

fn spawn_action_row(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(4.0),
            ..default()
        })
        .with_children(|actions| {
            actions
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    column_gap: px(4.0),
                    ..default()
                })
                .with_children(|row| {
                    spawn_action(row, "LAUNCH", HangarAction::Launch, true);
                    spawn_action(row, "BACK", HangarAction::Back, false);
                });
            actions
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    column_gap: px(4.0),
                    ..default()
                })
                .with_children(|row| {
                    spawn_action(row, "RESET SHIP", HangarAction::ResetShip, false);
                    spawn_action(row, "RESET ALL", HangarAction::ResetAll, false);
                });
        });
}

fn spawn_action(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    action: HangarAction,
    primary: bool,
) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(9.0), px(4.0)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(if primary {
                Color::srgba(0.12, 0.32, 0.5, 0.95)
            } else {
                Color::srgba(0.08, 0.13, 0.19, 0.9)
            }),
            Outline::new(
                px(1.0),
                px(0.0),
                if primary {
                    Color::srgba(0.4, 0.8, 1.0, 0.8)
                } else {
                    Color::srgba(0.3, 0.42, 0.55, 0.55)
                },
            ),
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

fn spawn_refit_panel(parent: &mut ChildSpawnerCommands, db: &ContentDb, refit: &FleetRefit) {
    parent
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                row_gap: px(6.0),
                ..panel().0
            },
            panel().1,
            panel().2,
        ))
        .with_children(|panel| {
            panel.spawn((
                label("", 18.0, Color::srgb(0.85, 0.93, 1.0)),
                PanelText::HullHeader,
            ));

            panel
                .spawn((
                    Node {
                        width: percent(100.0),
                        height: px(318.0),
                        position_type: PositionType::Relative,
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.008, 0.014, 0.026, 0.85)),
                    Outline::new(px(1.0), px(0.0), Color::srgba(0.12, 0.22, 0.34, 0.6)),
                ))
                .with_children(|diagram| {
                    diagram
                        .spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                width: percent(100.0),
                                height: percent(100.0),
                                ..default()
                            },
                            DiagramLayer,
                        ))
                        .with_children(|layer| {
                            for (index, ship) in refit.ships.iter().enumerate() {
                                spawn_ship_diagram(layer, db, index, ship);
                            }
                        });
                });

            panel.spawn((
                label("", 11.0, Color::srgb(0.55, 0.78, 0.95)),
                PanelText::Mount,
            ));
            panel.spawn((
                label("", 12.0, Color::srgb(0.62, 0.72, 0.82)),
                PanelText::ModuleHeader,
            ));
            panel
                .spawn((
                    Node {
                        width: percent(100.0),
                        flex_grow: 1.0,
                        min_height: px(0.0),
                        flex_direction: FlexDirection::Column,
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    ScrollArea,
                    ScrollPosition::default(),
                    ModuleList,
                ))
                .with_children(|list| {
                    for module in db.modules() {
                        spawn_module_row(list, &module.id);
                    }
                });
        });
}

/// One ship's hull and mount chips. Hidden groups are kept in the tree so
/// switching ships only toggles `Display`, not the UI hierarchy.
fn spawn_ship_diagram(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    index: usize,
    ship: &RefitShip,
) {
    let Some(hull) = db.ship(&ship.spawn.ship) else {
        return;
    };
    parent
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.0),
                height: percent(100.0),
                display: if index == 0 {
                    Display::Flex
                } else {
                    Display::None
                },
                ..default()
            },
            BackgroundColor(Color::NONE),
            DiagramNode::Group(index),
        ))
        .with_children(|group| {
            group.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
                BackgroundColor(Color::NONE),
                Outline::new(px(1.0), px(0.0), Color::NONE),
                DiagramNode::Hull(index),
            ));

            for mount_index in 0..hull.mounts.len() {
                group
                    .spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            width: px(CHIP_WIDTH),
                            height: px(CHIP_HEIGHT),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        BackgroundColor(Color::NONE),
                        Outline::new(px(1.0), px(0.0), Color::NONE),
                        DiagramNode::Chip {
                            ship: index,
                            mount: mount_index,
                        },
                    ))
                    .with_children(|chip| {
                        chip.spawn((
                            Text::new(""),
                            text_font(8.0),
                            TextColor(Color::srgb(0.7, 0.78, 0.86)),
                            TextLayout::justify(Justify::Center),
                            ChipText {
                                ship: index,
                                mount: mount_index,
                            },
                        ));
                    });
            }
        });
}

fn spawn_module_row(parent: &mut ChildSpawnerCommands, id: &ModuleId) {
    parent.spawn((
        label("", 10.5, Color::srgb(0.55, 0.65, 0.75)),
        Node {
            width: percent(100.0),
            height: px(MODULE_ROW_HEIGHT),
            padding: UiRect::axes(px(5.0), px(1.0)),
            ..default()
        },
        BackgroundColor(Color::NONE),
        ModuleRow { id: id.clone() },
    ));
}

fn spawn_info_panel(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Node {
                width: px(310.0),
                flex_direction: FlexDirection::Column,
                row_gap: px(6.0),
                ..panel().0
            },
            panel().1,
            panel().2,
        ))
        .with_children(|panel| {
            panel.spawn(title("SHIP STATS"));
            panel.spawn((
                label("", 11.0, Color::srgb(0.78, 0.86, 0.94)),
                PanelText::Stats,
            ));
            panel.spawn((
                Node {
                    height: px(1.0),
                    width: percent(100.0),
                    margin: UiRect::vertical(px(4.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.18, 0.3, 0.42, 0.7)),
            ));
            panel.spawn(title("MODULE"));
            panel.spawn((
                label("", 10.5, Color::srgb(0.72, 0.8, 0.88)),
                PanelText::ModuleDetail,
            ));
            panel.spawn((
                label("", 10.5, Color::srgb(0.95, 0.82, 0.45)),
                PanelText::Status,
            ));
            panel.spawn(Node {
                flex_grow: 1.0,
                ..default()
            });
            panel.spawn((label(
                "Tab focus | Up/Down move | Left/Right mount\n\
Enter fit | Del clear | F filter | R reset ship\n\
Shift+R reset fleet | L launch | Esc back",
                9.5,
                Color::srgb(0.38, 0.48, 0.58),
            ),));
        });
}

// --------------------------------------------------------------------------
// Selection, fitting and keyboard
// --------------------------------------------------------------------------

fn clamp_selection(content: Res<GameContent>, ui: Res<HangarUi>, mut refit: ResMut<FleetRefit>) {
    let db = content.db();
    let selected = refit.selected.min(refit.ships.len().saturating_sub(1));
    refit.selected = selected;

    // Collect what we need before mutating the resource; the hull comes from
    // content, not the refit, but the selected ship borrow would otherwise
    // overlap the writes below.
    let (mount_count, visible_len) = {
        let Some(ship) = refit.ships.get(selected) else {
            return;
        };
        let Some(hull) = db.ship(&ship.spawn.ship) else {
            return;
        };
        let mount_count = hull.mounts.len();
        if mount_count == 0 {
            (0, 0)
        } else {
            let mount_index = refit.selected_mount.min(mount_count - 1);
            let visible =
                visible_modules(db, &ship.spawn.ship, &hull.mounts[mount_index], ui.show_all);
            (mount_count, visible.len())
        }
    };

    if mount_count == 0 {
        refit.selected_mount = 0;
        refit.module_cursor = 0;
    } else {
        refit.selected_mount = refit.selected_mount.min(mount_count - 1);
        refit.module_cursor = refit.module_cursor.min(visible_len.saturating_sub(1));
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn hangar_keys(
    keys: Res<ButtonInput<KeyCode>>,
    content: Res<GameContent>,
    mut refit: ResMut<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    mut next: ResMut<NextState<AppState>>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::ScenarioSelect);
        return;
    }
    if keys.just_pressed(KeyCode::KeyL) {
        next.set(AppState::Combat);
        return;
    }
    if keys.just_pressed(KeyCode::Tab) {
        ui.focus = ui.focus.toggled();
    }
    if keys.just_pressed(KeyCode::KeyF) {
        ui.show_all = !ui.show_all;
        refit.module_cursor = 0;
        ui.status = if ui.show_all {
            "Showing every module; incompatible ones give a reason.".to_owned()
        } else {
            "Showing only modules that fit this mount.".to_owned()
        };
    }

    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    if keys.just_pressed(KeyCode::KeyR) {
        if shift {
            refit.reset_all();
            "Fleet reset to scenario defaults.".clone_into(&mut ui.status);
        } else {
            refit.reset_selected();
            "Ship reset to its scenario default.".clone_into(&mut ui.status);
        }
        refit.module_cursor = 0;
    }

    let db = content.db();
    let Some(ship) = refit.ships.get(refit.selected) else {
        return;
    };
    let ship_id = ship.spawn.ship.clone();
    let Some(hull) = db.ship(&ship_id) else {
        return;
    };
    let mounts = hull.mounts.clone();
    if mounts.is_empty() {
        return;
    }
    let ship_count = refit.ships.len();

    let up = keys.just_pressed(KeyCode::ArrowUp) || keys.just_pressed(KeyCode::KeyW);
    let down = keys.just_pressed(KeyCode::ArrowDown) || keys.just_pressed(KeyCode::KeyS);
    let left = keys.just_pressed(KeyCode::ArrowLeft) || keys.just_pressed(KeyCode::KeyA);
    let right = keys.just_pressed(KeyCode::ArrowRight) || keys.just_pressed(KeyCode::KeyD);

    match ui.focus {
        Focus::Fleet => {
            if up && ship_count > 0 {
                refit.selected = (refit.selected + ship_count - 1) % ship_count;
                refit.selected_mount = 0;
                refit.module_cursor = 0;
                "Ship selected. Pick a mount.".clone_into(&mut ui.status);
            }
            if down && ship_count > 0 {
                refit.selected = (refit.selected + 1) % ship_count;
                refit.selected_mount = 0;
                refit.module_cursor = 0;
                "Ship selected. Pick a mount.".clone_into(&mut ui.status);
            }
        }
        Focus::Modules => {
            let mount = &mounts[refit.selected_mount.min(mounts.len() - 1)];
            let visible = visible_modules(db, &ship_id, mount, ui.show_all);
            if up {
                refit.module_cursor = refit.module_cursor.saturating_sub(1);
            }
            if down {
                refit.module_cursor =
                    (refit.module_cursor + 1).min(visible.len().saturating_sub(1));
            }
        }
    }

    if left {
        refit.selected_mount =
            (refit.selected_mount.min(mounts.len() - 1) + mounts.len() - 1) % mounts.len();
        refit.module_cursor = 0;
        ui.status = format!(
            "Mount `{}` selected. Choose a module.",
            mounts[refit.selected_mount].id
        );
    }
    if right {
        refit.selected_mount = (refit.selected_mount.min(mounts.len() - 1) + 1) % mounts.len();
        refit.module_cursor = 0;
        ui.status = format!(
            "Mount `{}` selected. Choose a module.",
            mounts[refit.selected_mount].id
        );
    }

    let mount = &mounts[refit.selected_mount.min(mounts.len() - 1)];
    if keys.just_pressed(KeyCode::Delete) || keys.just_pressed(KeyCode::Backspace) {
        refit.clear(&mount.id);
        ui.status = format!("Cleared mount `{}`.", mount.id);
        return;
    }

    if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter) {
        let visible = visible_modules(db, &ship_id, mount, ui.show_all);
        if let Some(module) = visible.get(refit.module_cursor) {
            match refit.fit(db, &mount.id, module) {
                Ok(()) => {
                    ui.status = format!("Fitted {} to {}.", module_name(db, module), mount.id);
                }
                Err(error) => ui.status = error.to_string(),
            }
        } else {
            "No module selected. Press F to show every module.".clone_into(&mut ui.status);
        }
    }
}

// --------------------------------------------------------------------------
// Mouse
// --------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn on_hangar_click(
    click: On<PointerClick>,
    state: Res<State<AppState>>,
    content: Option<Res<GameContent>>,
    mut refit: ResMut<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    mut next: ResMut<NextState<AppState>>,
    actions: Query<&HangarAction>,
    fleet_rows: Query<&FleetRow>,
    diagram: Query<&DiagramNode>,
    module_rows: Query<&ModuleRow>,
) {
    if *state.get() != AppState::Hangar || click.button != PointerButton::Primary {
        return;
    }
    let target = click.event_target();

    if let Ok(action) = actions.get(target) {
        match action {
            HangarAction::Launch => next.set(AppState::Combat),
            HangarAction::Back => next.set(AppState::ScenarioSelect),
            HangarAction::ResetShip => {
                refit.reset_selected();
                "Ship reset to its scenario default.".clone_into(&mut ui.status);
                refit.module_cursor = 0;
            }
            HangarAction::ResetAll => {
                refit.reset_all();
                "Fleet reset to scenario defaults.".clone_into(&mut ui.status);
                refit.module_cursor = 0;
            }
        }
        return;
    }

    if let Ok(row) = fleet_rows.get(target) {
        refit.selected = row.index;
        refit.selected_mount = 0;
        refit.module_cursor = 0;
        ui.focus = Focus::Fleet;
        "Ship selected. Pick a mount.".clone_into(&mut ui.status);
        return;
    }

    if let Ok(DiagramNode::Chip { ship, mount }) = diagram.get(target) {
        refit.selected = *ship;
        refit.selected_mount = *mount;
        refit.module_cursor = 0;
        ui.focus = Focus::Modules;
        "Mount selected. Choose a module.".clone_into(&mut ui.status);
        return;
    }

    let Ok(row) = module_rows.get(target) else {
        return;
    };
    let Some(content) = content else {
        return;
    };
    let db = content.db();
    let Some(ship) = refit.ships.get(refit.selected) else {
        return;
    };
    let ship_id = ship.spawn.ship.clone();
    let Some(hull) = db.ship(&ship_id) else {
        return;
    };
    let Some(mount) = hull.mounts.get(refit.selected_mount).cloned() else {
        return;
    };
    let visible = visible_modules(db, &ship_id, &mount, ui.show_all);
    let Some(index) = visible.iter().position(|id| *id == row.id) else {
        return;
    };
    refit.module_cursor = index;
    ui.focus = Focus::Modules;

    match db.check_fitting(&ship_id, &mount.id, &row.id) {
        Ok(()) => match refit.fit(db, &mount.id, &row.id) {
            Ok(()) => {
                ui.status = format!("Fitted {} to {}.", module_name(db, &row.id), mount.id);
            }
            Err(error) => ui.status = error.to_string(),
        },
        Err(error) => ui.status = error.to_string(),
    }
}

fn on_hangar_over(
    over: On<PointerOver>,
    state: Res<State<AppState>>,
    mut ui: ResMut<HangarUi>,
    fleet_rows: Query<&FleetRow>,
    diagram: Query<&DiagramNode>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    let target = over.event_target();
    if let Ok(row) = fleet_rows.get(target) {
        ui.hovered_fleet = Some(row.index);
        return;
    }
    if let Ok(DiagramNode::Chip { ship, mount }) = diagram.get(target) {
        ui.hovered_mount = Some((*ship, *mount));
    }
}

fn on_hangar_out(
    out: On<PointerOut>,
    state: Res<State<AppState>>,
    mut ui: ResMut<HangarUi>,
    fleet_rows: Query<&FleetRow>,
    diagram: Query<&DiagramNode>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    let target = out.event_target();
    if fleet_rows.get(target).is_ok() {
        ui.hovered_fleet = None;
    }
    if let Ok(DiagramNode::Chip { ship, mount }) = diagram.get(target)
        && ui.hovered_mount == Some((*ship, *mount))
    {
        ui.hovered_mount = None;
    }
}

// --------------------------------------------------------------------------
// Rendering the current state
// --------------------------------------------------------------------------

fn update_fleet_rows(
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

    for (row, mut text, mut color) in &mut texts {
        let Some(ship) = refit.ships.get(row.index) else {
            continue;
        };
        let class = db
            .ship(&ship.spawn.ship)
            .map_or("unknown", |hull| hull.class.label());
        let modified = if loadout_differs(ship) { "  *" } else { "" };
        text.0 = format!("{}\n{class}{modified}", ship.label);
        color.0 = if row.index == refit.selected {
            Color::srgb(0.92, 0.97, 1.0)
        } else if ship.role == RefitRole::Player {
            Color::srgb(0.72, 0.86, 1.0)
        } else {
            Color::srgb(0.72, 0.8, 0.88)
        };
    }
}

#[allow(clippy::type_complexity)]
fn update_diagrams(
    content: Res<GameContent>,
    refit: Res<FleetRefit>,
    ui: Res<HangarUi>,
    layer: Query<&ComputedNode, With<DiagramLayer>>,
    mut nodes: Query<(
        &DiagramNode,
        &mut Node,
        &mut BackgroundColor,
        Option<&mut Outline>,
    )>,
    mut chip_texts: Query<(&ChipText, &mut Text, &mut TextColor)>,
) {
    let db = content.db();
    let size = layer.single().map_or(Vec2::new(640.0, 318.0), |node| {
        node.size() * node.inverse_scale_factor
    });
    let center = size * 0.5;

    for (marker, mut node, mut background, outline) in &mut nodes {
        match marker {
            DiagramNode::Group(index) => {
                node.display = if *index == refit.selected {
                    Display::Flex
                } else {
                    Display::None
                };
            }
            DiagramNode::Hull(index) => {
                let Some(ship) = refit.ships.get(*index) else {
                    continue;
                };
                let Some(hull) = db.ship(&ship.spawn.ship) else {
                    continue;
                };
                let scale = diagram_scale(size, hull);
                let width = hull.length * scale;
                let height = hull.width.unwrap_or(hull.length * 0.64) * scale;
                node.width = px(width);
                node.height = px(height);
                node.left = px(center.x - width * 0.5);
                node.top = px(center.y - height * 0.5);
                let color = db.faction_color(ship.spawn.faction.as_ref());
                background.0 = rgb(color, 0.2);
                if let Some(mut outline) = outline {
                    outline.color = rgb(color, 0.55);
                }
            }
            DiagramNode::Chip { ship, mount } => {
                let Some(refit_ship) = refit.ships.get(*ship) else {
                    continue;
                };
                let Some(hull) = db.ship(&refit_ship.spawn.ship) else {
                    continue;
                };
                let Some(mount_def) = hull.mounts.get(*mount) else {
                    continue;
                };
                let scale = diagram_scale(size, hull);
                node.left = px(center.x + mount_def.offset.x * scale - CHIP_WIDTH * 0.5);
                node.top = px(center.y - mount_def.offset.y * scale - CHIP_HEIGHT * 0.5);

                let fitted = loadout_module(&refit_ship.spawn, &mount_def.id);
                let selected = *ship == refit.selected && *mount == refit.selected_mount;
                let hovered = ui.hovered_mount == Some((*ship, *mount));
                let base = mount_color(mount_def.kind);
                background.0 = if fitted.is_some() {
                    scale_color(base, if selected { 0.55 } else { 0.38 })
                } else {
                    scale_color(base, if selected { 0.3 } else { 0.16 })
                };
                if let Some(mut outline) = outline {
                    outline.color = if selected {
                        Color::srgb(0.95, 0.98, 1.0)
                    } else if hovered {
                        scale_color(base, 0.95)
                    } else if fitted.is_some() {
                        scale_color(base, 0.7)
                    } else {
                        Color::srgba(0.2, 0.3, 0.4, 0.45)
                    };
                }
            }
        }
    }

    for (marker, mut text, mut color) in &mut chip_texts {
        let Some(ship) = refit.ships.get(marker.ship) else {
            continue;
        };
        let Some(hull) = db.ship(&ship.spawn.ship) else {
            continue;
        };
        let Some(mount) = hull.mounts.get(marker.mount) else {
            continue;
        };
        let module = loadout_module(&ship.spawn, &mount.id)
            .and_then(|id| db.module(id))
            .map_or_else(|| "empty".to_owned(), |module| short_name(&module.name));
        text.0 = format!("{}\n{module}", mount_short(&mount.id));
        color.0 = if marker.ship == refit.selected && marker.mount == refit.selected_mount {
            Color::srgb(1.0, 1.0, 1.0)
        } else {
            Color::srgb(0.7, 0.78, 0.86)
        };
    }
}

#[allow(clippy::cast_precision_loss)]
fn update_module_rows(
    content: Res<GameContent>,
    refit: Res<FleetRefit>,
    ui: Res<HangarUi>,
    mut last_cursor: Local<Option<usize>>,
    mut list: Query<(&ComputedNode, &mut ScrollPosition), With<ModuleList>>,
    mut rows: Query<(
        &ModuleRow,
        &mut Text,
        &mut TextColor,
        &mut BackgroundColor,
        &mut Node,
    )>,
) {
    let db = content.db();
    let Some(ship) = refit.selected_ship() else {
        return;
    };
    let Some(hull) = db.ship(&ship.spawn.ship) else {
        return;
    };
    let Some(mount) = hull.mounts.get(refit.selected_mount) else {
        // A hull without mounts (possible in a mod) must not leave the previous
        // ship's module rows on screen.
        for (_, _, _, _, mut node) in &mut rows {
            node.display = Display::None;
        }
        return;
    };
    let visible = visible_modules(db, &ship.spawn.ship, mount, ui.show_all);
    let cursor = visible.get(refit.module_cursor);
    let equipped = loadout_module(&ship.spawn, &mount.id);

    // Keep the keyboard cursor in view. The list is scrollable with the wheel
    // as well; this only moves it when the cursor actually changes (or on the
    // first layout), so manual scrolling is not fought every frame.
    if let Ok((computed, mut scroll)) = list.single_mut() {
        let cursor_changed = *last_cursor != Some(refit.module_cursor);
        let viewport = computed.size().y * computed.inverse_scale_factor;
        if cursor_changed && viewport > 0.0 {
            let content = visible.len() as f32 * MODULE_ROW_HEIGHT;
            let centred = (refit.module_cursor as f32 + 0.5) * MODULE_ROW_HEIGHT - viewport * 0.5;
            scroll.0.y = centred.clamp(0.0, (content - viewport).max(0.0));
            *last_cursor = Some(refit.module_cursor);
        }
    }

    for (row, mut text, mut color, mut background, mut node) in &mut rows {
        let fit = db.check_fitting(&ship.spawn.ship, &mount.id, &row.id);
        let shown = ui.show_all || fit.is_ok();
        node.display = if shown { Display::Flex } else { Display::None };
        if !shown {
            continue;
        }

        let Some(module) = db.module(&row.id) else {
            continue;
        };
        let is_cursor = cursor == Some(&row.id);
        let is_equipped = equipped == Some(&row.id);
        let status = match &fit {
            Ok(()) if is_equipped => "FITTED",
            Ok(()) => "fits",
            Err(error) => fit_reason(error),
        };
        text.0 = format!(
            "{}  [{} {}]  {}  ({status})",
            module.name,
            module.size.label(),
            module.effect.mount_kind().label(),
            module_summary(db, module),
        );
        color.0 = if is_cursor {
            Color::srgb(0.98, 0.99, 1.0)
        } else if fit.is_ok() {
            Color::srgb(0.68, 0.9, 0.78)
        } else {
            Color::srgb(0.55, 0.48, 0.48)
        };
        background.0 = if is_cursor {
            Color::srgba(0.15, 0.28, 0.42, 0.95)
        } else if is_equipped {
            Color::srgba(0.08, 0.22, 0.16, 0.8)
        } else {
            Color::NONE
        };
    }
}

fn update_panels(
    content: Res<GameContent>,
    refit: Res<FleetRefit>,
    ui: Res<HangarUi>,
    selected: Res<SelectedScenario>,
    mut panels: Query<(&PanelText, &mut Text, &mut TextColor)>,
) {
    let db = content.db();
    let scenario = selected
        .0
        .as_ref()
        .and_then(|id| db.scenario(id))
        .or_else(|| db.default_scenario());
    let ship = refit.selected_ship();
    let hull = ship.and_then(|ship| db.ship(&ship.spawn.ship));
    let mount = hull.and_then(|hull| hull.mounts.get(refit.selected_mount));

    for (panel, mut text, mut color) in &mut panels {
        color.0 = Color::srgb(0.78, 0.86, 0.94);
        match panel {
            PanelText::Scenario => {
                text.0 = scenario.map_or_else(
                    || "No scenario selected.".to_owned(),
                    |scenario| {
                        format!(
                            "{}\n{} friendly | {} hostile",
                            scenario.name,
                            1 + scenario.allies.len(),
                            scenario.hostiles.len()
                        )
                    },
                );
            }
            PanelText::HullHeader => {
                text.0 = match (ship, hull, scenario) {
                    (Some(ship), Some(hull), _) => format!(
                        "{}  -  {}   (hull fixed)\n{}",
                        hull.name,
                        hull.class.label(),
                        if hull.description.is_empty() {
                            &ship.label
                        } else {
                            &hull.description
                        }
                    ),
                    _ => "No ship selected.".to_owned(),
                };
            }
            PanelText::Mount => {
                text.0 = mount.map_or_else(
                    || "This hull has no mounts.".to_owned(),
                    |mount| mount_text(db, ship, mount),
                );
            }
            PanelText::ModuleHeader => {
                text.0 = format!(
                    "MODULES  -  {} shown  -  F: {}",
                    if ui.show_all { "all" } else { "fitting only" },
                    if ui.show_all {
                        "hide incompatible"
                    } else {
                        "show rejected + reasons"
                    }
                );
            }
            PanelText::Stats => {
                text.0 = match (ship, hull) {
                    (Some(ship), Some(hull)) => stats_text(db, ship, hull),
                    _ => "No ship selected.".to_owned(),
                };
            }
            PanelText::ModuleDetail => {
                text.0 = match (ship, mount) {
                    (Some(ship), Some(mount)) => {
                        let ids = visible_modules(db, &ship.spawn.ship, mount, ui.show_all);
                        ids.get(refit.module_cursor).map_or_else(
                            || {
                                "No module selected. Press F to include modules that do not fit."
                                    .to_owned()
                            },
                            |id| module_detail_text(db, ship, mount, id),
                        )
                    }
                    _ => "No mount selected.".to_owned(),
                };
            }
            PanelText::Status => {
                text.0 = format!(
                    "FOCUS: {}\n{}",
                    match ui.focus {
                        Focus::Fleet => "FLEET",
                        Focus::Modules => "MODULES",
                    },
                    ui.status
                );
                color.0 = Color::srgb(0.95, 0.82, 0.45);
            }
        }
    }
}

// --------------------------------------------------------------------------
// Text builders
// --------------------------------------------------------------------------

fn stats_text(db: &ContentDb, ship: &RefitShip, hull: &ShipDef) -> String {
    let Ok(current_build) = db.build_ship(&ship.spawn) else {
        return "This loadout does not build.".to_owned();
    };
    let current = ShipStats::from_build(&current_build);

    let mut baseline_spawn = ship.spawn.clone();
    baseline_spawn.loadout.clone_from(&ship.default_loadout);
    let baseline = db
        .build_ship(&baseline_spawn)
        .ok()
        .map(|build| ShipStats::from_build(&build));

    let hull_max = hull.hull.max(current.hull);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "HULL     {:>6.0} / {:<6.0} {}",
        current.hull,
        hull_max,
        delta_value(current.hull, baseline.map(|stats| stats.hull), 1)
    );
    let _ = writeln!(
        out,
        "MASS     {:>6.1} t      {}",
        current.mass,
        delta_value(current.mass, baseline.map(|stats| stats.mass), 1)
    );
    let _ = writeln!(
        out,
        "SHIELD   {:>6.0} (+{:.1}/s) {}",
        current.shield,
        current.shield_regen,
        delta_value(current.shield, baseline.map(|stats| stats.shield), 1)
    );
    let _ = writeln!(
        out,
        "ACCEL    {:>6.0} u/s2   {}",
        current.accel(),
        delta_value(current.accel(), baseline.map(|stats| stats.accel()), 1)
    );
    let _ = writeln!(
        out,
        "VMAX     {:>6.0} u/s    {}",
        finite_or_zero(current.top_speed()),
        delta_value(
            finite_or_zero(current.top_speed()),
            baseline.map(|stats| finite_or_zero(stats.top_speed())),
            1
        )
    );
    let _ = writeln!(
        out,
        "TURN     {:>6.2} rad/s  {}",
        current.turn_rate(),
        delta_value(
            current.turn_rate(),
            baseline.map(|stats| stats.turn_rate()),
            2
        )
    );
    let _ = writeln!(
        out,
        "DPS      {:>6.1}        {}",
        current.dps,
        delta_value(current.dps, baseline.map(|stats| stats.dps), 1)
    );
    let _ = writeln!(
        out,
        "SYSTEMS  {:>6}        {} weapon(s)",
        current.modules, current.weapons
    );
    out
}

fn mount_text(db: &ContentDb, ship: Option<&RefitShip>, mount: &MountDef) -> String {
    let fitted = ship
        .and_then(|ship| loadout_module(&ship.spawn, &mount.id))
        .and_then(|id| db.module(id))
        .map_or_else(|| "empty".to_owned(), |module| module.name.clone());
    let accepts = if mount.accepts.is_empty() {
        "anything of the right kind/size".to_owned()
    } else {
        mount.accepts.join(", ")
    };
    format!(
        "MOUNT {}  |  {}, {}  |  accepts: {}\nfitted: {}   [Del: clear]",
        mount.id,
        mount.kind.label(),
        mount.size.label(),
        accepts,
        fitted
    )
}

fn module_detail_text(db: &ContentDb, ship: &RefitShip, mount: &MountDef, id: &ModuleId) -> String {
    let Some(module) = db.module(id) else {
        return format!("Unknown module `{id}`.");
    };
    let fitted = loadout_module(&ship.spawn, &mount.id) == Some(id);
    let fit = db.check_fitting(&ship.spawn.ship, &mount.id, id);

    let description = if module.description.is_empty() {
        ""
    } else {
        &module.description
    };
    let tags = if module.tags.is_empty() {
        "none".to_owned()
    } else {
        module.tags.join(", ")
    };
    let mut out = format!(
        "{}\n{}\n\n{} | {} | mass {:.1} | health {:.0}\nTags: {}\nEffect: {}",
        module.name,
        description,
        module.size.label(),
        module.effect.mount_kind().label(),
        module.mass,
        module.health,
        tags,
        module_summary(db, module),
    );

    match &fit {
        Ok(()) if fitted => out.push_str("\n\nCurrently fitted to this mount."),
        Ok(()) => {
            out.push_str("\n\nFits this mount.");
            if let Some(preview) = preview_text(db, ship, mount, id) {
                out.push('\n');
                out.push_str(&preview);
            }
        }
        Err(error) => {
            let _ = write!(out, "\n\nCANNOT FIT: {error}");
        }
    }
    out
}

/// Show the immediate stat difference if this module were fitted, so the choice
/// is a comparison rather than a guess.
fn preview_text(
    db: &ContentDb,
    ship: &RefitShip,
    mount: &MountDef,
    id: &ModuleId,
) -> Option<String> {
    let current = db.build_ship(&ship.spawn).ok()?;
    let current = ShipStats::from_build(&current);

    let mut candidate_spawn = ship.spawn.clone();
    candidate_spawn
        .loadout
        .retain(|fitting| fitting.mount != mount.id);
    candidate_spawn.loadout.push(MountFitting {
        mount: mount.id.clone(),
        module: id.clone(),
    });
    let candidate = db.build_ship(&candidate_spawn).ok()?;
    let candidate = ShipStats::from_build(&candidate);

    let mut parts = Vec::new();
    push_delta(&mut parts, "mass", candidate.mass - current.mass, 1, "t");
    push_delta(&mut parts, "hull", candidate.hull - current.hull, 1, "");
    push_delta(
        &mut parts,
        "shield",
        candidate.shield - current.shield,
        1,
        "",
    );
    push_delta(
        &mut parts,
        "accel",
        candidate.accel() - current.accel(),
        1,
        "u/s2",
    );
    push_delta(
        &mut parts,
        "vmax",
        finite_or_zero(candidate.top_speed()) - finite_or_zero(current.top_speed()),
        1,
        "u/s",
    );
    push_delta(
        &mut parts,
        "turn",
        candidate.turn_rate() - current.turn_rate(),
        2,
        "rad/s",
    );
    push_delta(&mut parts, "dps", candidate.dps - current.dps, 1, "");

    if parts.is_empty() {
        None
    } else {
        Some(format!("If fitted: {}", parts.join(", ")))
    }
}

fn push_delta(parts: &mut Vec<String>, name: &str, value: f32, precision: usize, unit: &str) {
    let threshold = if precision >= 2 { 0.0005 } else { 0.05 };
    if value.abs() < threshold {
        return;
    }
    let unit = if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    };
    parts.push(format!("{name} {value:+.precision$}{unit}"));
}

fn delta_value(current: f32, baseline: Option<f32>, precision: usize) -> String {
    let Some(baseline) = baseline else {
        return String::new();
    };
    let delta = current - baseline;
    let threshold = if precision >= 2 { 0.0005 } else { 0.05 };
    if delta.abs() < threshold {
        " (base)".to_owned()
    } else {
        format!(" ({delta:+.precision$})")
    }
}

fn module_summary(db: &ContentDb, module: &ModuleDef) -> String {
    match &module.effect {
        ModuleKind::Weapon { weapon } => db.weapon(weapon).map_or_else(
            || "missing weapon".to_owned(),
            |weapon| {
                let dps = if weapon.cooldown > 0.0 {
                    weapon.damage / weapon.cooldown
                } else {
                    0.0
                };
                format!(
                    "dmg {:.0}, {:.2}s ({:.1} dps), {:.0} u/s",
                    weapon.damage, weapon.cooldown, dps, weapon.projectile_speed
                )
            },
        ),
        ModuleKind::Engine { thrust, control } => {
            format!("thrust {thrust:.0}, {}", control_label(*control))
        }
        ModuleKind::Armor { hull_bonus } => format!("+{hull_bonus:.0} hull"),
        ModuleKind::Shield { capacity, regen } => {
            format!("+{capacity:.0} shield, {regen:.1}/s")
        }
        ModuleKind::Reactor { power } => format!("power {power:.0} (reserved)"),
        ModuleKind::Utility => "utility (no active effect yet)".to_owned(),
    }
}

fn control_label(control: EngineControl) -> &'static str {
    match control {
        EngineControl::Main => "main",
        EngineControl::Retro => "retro",
        EngineControl::StrafeLeft => "strafe left",
        EngineControl::StrafeRight => "strafe right",
        EngineControl::TurnLeft => "turn left",
        EngineControl::TurnRight => "turn right",
    }
}

fn module_name(db: &ContentDb, id: &ModuleId) -> String {
    db.module(id)
        .map_or_else(|| id.to_string(), |module| module.name.clone())
}

fn fit_reason(error: &BuildError) -> &'static str {
    match error {
        BuildError::WrongKind { .. } => "wrong kind",
        BuildError::TooBig { .. } => "too big",
        BuildError::TagNotAccepted { .. } => "wrong tags",
        BuildError::UnknownModule { .. } => "missing module",
        BuildError::UnknownWeapon { .. } => "missing weapon",
        BuildError::UnknownShip { .. }
        | BuildError::UnknownMount { .. }
        | BuildError::DuplicateMount { .. } => "unavailable",
    }
}

fn mount_short(id: &str) -> String {
    match id {
        "main_left" => "MAIN L".to_owned(),
        "main_right" => "MAIN R".to_owned(),
        "turn_left" => "TURN L".to_owned(),
        "turn_right" => "TURN R".to_owned(),
        "strafe_left" => "STRF L".to_owned(),
        "strafe_right" => "STRF R".to_owned(),
        "retro_left" => "RETRO L".to_owned(),
        "retro_right" => "RETRO R".to_owned(),
        "left_wing" => "L WING".to_owned(),
        "right_wing" => "R WING".to_owned(),
        "nose" => "NOSE".to_owned(),
        "plating" => "PLATING".to_owned(),
        other => other.replace('_', " ").to_uppercase(),
    }
}

fn short_name(name: &str) -> String {
    let first = name.split_whitespace().next().unwrap_or(name);
    if first.len() <= 9 {
        first.to_owned()
    } else {
        first.chars().take(9).collect()
    }
}

fn diagram_scale(size: Vec2, hull: &ShipDef) -> f32 {
    let width = hull.width.unwrap_or(hull.length * 0.64);
    let sx = (size.x - CHIP_WIDTH - 20.0) / hull.length.max(1.0);
    let sy = (size.y - CHIP_HEIGHT - 20.0) / width.max(1.0);
    sx.min(sy).clamp(1.5, 9.0)
}

const CHIP_WIDTH: f32 = 64.0;
const CHIP_HEIGHT: f32 = 30.0;
const MODULE_ROW_HEIGHT: f32 = 16.0;

fn mount_color(kind: MountKind) -> Color {
    match kind {
        MountKind::Weapon => Color::srgb(0.95, 0.55, 0.24),
        MountKind::Engine => Color::srgb(0.3, 0.75, 0.95),
        MountKind::Armor => Color::srgb(0.58, 0.65, 0.72),
        MountKind::Shield => Color::srgb(0.4, 0.55, 1.0),
        MountKind::Reactor => Color::srgb(0.95, 0.8, 0.3),
        MountKind::Utility => Color::srgb(0.4, 0.85, 0.5),
    }
}

fn scale_color(color: Color, factor: f32) -> Color {
    let srgb = color.to_srgba();
    Color::srgba(
        (srgb.red * factor).clamp(0.0, 1.0),
        (srgb.green * factor).clamp(0.0, 1.0),
        (srgb.blue * factor).clamp(0.0, 1.0),
        1.0,
    )
}

fn rgb(color: [u8; 3], factor: f32) -> Color {
    Color::srgb(
        (f32::from(color[0]) / 255.0 * factor).clamp(0.0, 1.0),
        (f32::from(color[1]) / 255.0 * factor).clamp(0.0, 1.0),
        (f32::from(color[2]) / 255.0 * factor).clamp(0.0, 1.0),
    )
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}
