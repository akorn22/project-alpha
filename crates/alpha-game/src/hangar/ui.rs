//! Rendering and input for the fleet refit screen.
//!
//! The hangar is a world-space ship display (see [`super::scene`]) with three
//! floating UI layers: the fleet list, the selected ship's statistics, and a
//! component picker that opens when a mount socket is clicked. All edits go
//! through [`FleetRefit`]; the drawing systems never keep their own copy of the
//! data.
//!
//! The screen is intentionally mouse-first and self-explanatory: there are no
//! hotkey hints or instruction blocks, only labels and controls that describe
//! what they do.

use alpha_content::ContentDb;
use alpha_content::defs::{
    AutofirePriority, DamageProfileDef, DamageType, EngineControl, ModuleDef, ModuleKind, MountDef,
    MountFitting, ProjectileKind, ShipDef, WeaponDef,
};
use alpha_content::id::ModuleId;
use bevy::prelude::*;
use bevy::text::FontSize;
use bevy::ui::RepeatedGridTrack;
use bevy::ui_widgets::ScrollArea;
use std::fmt::Write as _;

use super::refit::{
    FleetRefit, RefitShip, ShipStats, loadout_differs, loadout_module, picker_modules,
    visible_modules,
};
use super::scene::Slot;
use crate::content::GameContent;
use crate::menu::SelectedScenario;
use crate::state::{AppState, Paused};

pub(super) struct HangarUiPlugin;

impl Plugin for HangarUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HangarUi>()
            .add_systems(OnEnter(AppState::Hangar), setup_hangar)
            .add_systems(
                Update,
                (
                    hangar_keys,
                    sync_overlay,
                    sync_groups_overlay,
                    sync_confirmation,
                    update_fleet_rows,
                    update_module_rows,
                    update_buttons,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum RefitLayer {
    #[default]
    All,
    Armour,
    Weapons,
    Engines,
    Systems,
}

impl RefitLayer {
    #[must_use]
    pub(super) fn label(self) -> &'static str {
        match self {
            RefitLayer::All => "ALL",
            RefitLayer::Armour => "ARMOUR",
            RefitLayer::Weapons => "WEAPONS",
            RefitLayer::Engines => "ENGINES",
            RefitLayer::Systems => "SYSTEMS",
        }
    }

    #[must_use]
    pub(super) fn matches(self, kind: alpha_content::defs::MountKind) -> bool {
        use alpha_content::defs::MountKind;
        match self {
            RefitLayer::All => true,
            RefitLayer::Armour => kind == MountKind::Armor,
            RefitLayer::Weapons => kind == MountKind::Weapon,
            RefitLayer::Engines => kind == MountKind::Engine,
            RefitLayer::Systems => matches!(
                kind,
                MountKind::Shield | MountKind::Reactor | MountKind::Battery | MountKind::Utility
            ),
        }
    }
}

#[derive(Resource, Default)]
pub(super) struct HangarUi {
    pub(super) layer: RefitLayer,
    hovered_fleet: Option<usize>,
    pub(super) hovered_slot: Option<usize>,
    hovered_module: Option<ModuleId>,
    hovered_button: Option<Entity>,
    selection: Option<SlotSelection>,
    /// Key of the overlay that is currently spawned. Kept separate from
    /// `selection` so a changed candidate can rebuild the picker in place.
    overlay: Option<OverlayKey>,
    confirmation: Option<ResetScope>,
    /// Scope whose confirmation dialog is currently spawned.
    confirmation_spawned: Option<ResetScope>,
    groups_open: bool,
    groups_dirty: bool,
}

#[derive(Clone, Debug)]
struct SlotSelection {
    ship: usize,
    mount: usize,
    candidate: Option<ModuleId>,
    equipped: Option<ModuleId>,
}

type OverlayKey = (usize, usize, Option<ModuleId>, Option<ModuleId>);

#[derive(Component)]
struct FleetRow {
    index: usize,
}

#[derive(Component)]
enum FleetRowText {
    Title(usize),
    Name(usize),
    Indicator(usize),
}

#[derive(Component)]
struct ModuleOption {
    id: ModuleId,
    enabled: bool,
}

#[derive(Component)]
struct LayerButton(RefitLayer);

#[derive(Component)]
struct SelectionOverlay;

#[derive(Component)]
struct ConfirmationOverlay;

#[derive(Component)]
struct FireGroupsOverlay;

#[derive(Component)]
struct GroupCell {
    mount: String,
    group: u8,
}

#[derive(Component)]
struct GroupAutofire {
    group: u8,
}

#[derive(Component)]
struct GroupPriority {
    group: u8,
}

#[derive(Component)]
struct ButtonVisual {
    primary: bool,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum HangarAction {
    Finish,
    Back,
    ResetShip,
    ResetAll,
    OpenGroups,
    CloseGroups,
}

#[derive(Component)]
enum SelectionAction {
    Equip,
    Remove,
    Close,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum ConfirmAction {
    Confirm,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResetScope {
    Ship,
    Fleet,
}

#[derive(Component)]
enum PanelText {
    InfoTitle,
    InfoSub,
    InfoBody,
    Stats,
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
    spawn_hangar_ui(&mut commands, &refit);
}

fn spawn_hangar_ui(commands: &mut Commands, refit: &FleetRefit) {
    commands
        .spawn((
            Name::new("hangar ui"),
            Node {
                position_type: PositionType::Absolute,
                left: px(0.0),
                top: px(0.0),
                width: percent(100.0),
                height: percent(100.0),
                padding: UiRect::all(px(16.0)),
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::FlexStart,
                column_gap: px(16.0),
                ..default()
            },
            Pickable::IGNORE,
            DespawnOnExit(AppState::Hangar),
        ))
        .with_children(|root| {
            spawn_fleet_panel(root, refit);
            spawn_layer_selector(root);
            spawn_info_panel(root);
        });
}

fn spawn_layer_selector(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: percent(50.0),
                bottom: px(18.0),
                margin: UiRect::left(px(-236.0)),
                width: px(472.0),
                padding: UiRect::axes(px(8.0), px(6.0)),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(4.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.03, 0.05, 0.082, 0.88)),
            Outline::new(px(1.0), px(0.0), Color::srgba(0.2, 0.35, 0.5, 0.55)),
            GlobalZIndex(4),
            Pickable::IGNORE,
        ))
        .with_children(|bar| {
            bar.spawn(label("LAYER", 10.0, Color::srgb(0.55, 0.82, 1.0)));
            for layer in [
                RefitLayer::All,
                RefitLayer::Armour,
                RefitLayer::Weapons,
                RefitLayer::Engines,
                RefitLayer::Systems,
            ] {
                bar.spawn((
                    Node {
                        flex_grow: 1.0,
                        padding: UiRect::axes(px(7.0), px(5.0)),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    BackgroundColor(button_background(false, false)),
                    Outline::new(px(1.0), px(0.0), button_outline(false, false)),
                    ButtonVisual { primary: false },
                    LayerButton(layer),
                ))
                .with_children(|button| {
                    button.spawn(label(layer.label(), 9.5, Color::srgb(0.65, 0.78, 0.9)));
                });
            }
        });
}

fn panel() -> (Node, BackgroundColor, Outline) {
    (
        Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(12.0)),
            row_gap: px(8.0),
            ..default()
        },
        BackgroundColor(Color::srgba(0.03, 0.05, 0.082, 0.88)),
        Outline::new(px(1.0), px(0.0), Color::srgba(0.2, 0.35, 0.5, 0.55)),
    )
}

fn text_font(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..default()
    }
}

fn label(
    text: impl Into<String>,
    size: f32,
    color: Color,
) -> (Text, TextFont, TextColor, Pickable) {
    (
        Text::new(text),
        text_font(size),
        TextColor(color),
        Pickable::IGNORE,
    )
}

fn title(text: impl Into<String>) -> (Text, TextFont, TextColor, Pickable) {
    label(text, 13.0, Color::srgb(0.55, 0.82, 1.0))
}

fn divider() -> impl Bundle {
    (
        Node {
            height: px(1.0),
            width: percent(100.0),
            margin: UiRect::vertical(px(2.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.18, 0.3, 0.42, 0.7)),
        Pickable::IGNORE,
    )
}

fn spawn_fleet_panel(parent: &mut ChildSpawnerCommands, refit: &FleetRefit) {
    parent
        .spawn((
            Node {
                width: px(274.0),
                max_height: percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: px(7.0),
                ..panel().0
            },
            panel().1,
            panel().2,
        ))
        .with_children(|panel| {
            panel.spawn(title("FLEET"));
            panel.spawn(divider());

            for index in 0..refit.ships.len() {
                spawn_fleet_row(panel, index);
            }

            panel.spawn(Node {
                flex_grow: 1.0,
                min_height: px(8.0),
                ..default()
            });
            spawn_action_row(panel);
        });
}

fn spawn_fleet_row(parent: &mut ChildSpawnerCommands, index: usize) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                min_height: px(50.0),
                padding: UiRect::axes(px(9.0), px(7.0)),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                row_gap: px(3.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.04, 0.07, 0.11, 0.7)),
            Outline::new(px(1.0), px(0.0), Color::NONE),
            FleetRow { index },
        ))
        .with_children(|row| {
            row.spawn((
                label("", 13.5, Color::srgb(0.85, 0.91, 0.98)),
                FleetRowText::Title(index),
            ));
            row.spawn(Node {
                width: percent(100.0),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(6.0),
                ..default()
            })
            .with_children(|bottom| {
                bottom.spawn((
                    label("", 10.5, Color::srgb(0.55, 0.66, 0.76)),
                    FleetRowText::Name(index),
                ));
                bottom.spawn(Node {
                    flex_grow: 1.0,
                    ..default()
                });
                // Reserved for later status markers (empty mounts, damage, …).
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
}

fn spawn_action_row(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn(Node {
            display: Display::Grid,
            width: percent(100.0),
            grid_template_columns: RepeatedGridTrack::flex(2, 1.0),
            column_gap: px(5.0),
            row_gap: px(5.0),
            ..default()
        })
        .with_children(|grid| {
            spawn_action(grid, "FINISH", HangarAction::Finish, true);
            spawn_action(grid, "BACK", HangarAction::Back, false);
            spawn_action(grid, "RESET SHIP", HangarAction::ResetShip, false);
            spawn_action(grid, "RESET ALL", HangarAction::ResetAll, false);
        });
    parent
        .spawn((Node {
            width: percent(100.0),
            margin: UiRect::top(px(5.0)),
            ..default()
        },))
        .with_children(|row| {
            spawn_action(row, "FIRE GROUPS", HangarAction::OpenGroups, false);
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

fn button_background(primary: bool, hovered: bool) -> Color {
    match (primary, hovered) {
        (true, false) => Color::srgba(0.12, 0.32, 0.5, 0.95),
        (true, true) => Color::srgba(0.19, 0.44, 0.66, 1.0),
        (false, false) => Color::srgba(0.08, 0.13, 0.19, 0.9),
        (false, true) => Color::srgba(0.15, 0.25, 0.36, 0.96),
    }
}

fn button_outline(primary: bool, hovered: bool) -> Color {
    match (primary, hovered) {
        (true, false) => Color::srgba(0.4, 0.8, 1.0, 0.8),
        (true, true) => Color::srgba(0.68, 0.92, 1.0, 1.0),
        (false, false) => Color::srgba(0.3, 0.42, 0.55, 0.55),
        (false, true) => Color::srgba(0.5, 0.7, 0.9, 0.85),
    }
}

fn spawn_info_panel(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Node {
                width: px(336.0),
                max_height: percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: px(7.0),
                ..panel().0
            },
            panel().1,
            panel().2,
        ))
        .with_children(|panel| {
            panel.spawn(title("INFORMATION"));
            panel.spawn((
                label("", 17.0, Color::srgb(0.85, 0.93, 1.0)),
                PanelText::InfoTitle,
            ));
            panel.spawn((
                label("", 10.5, Color::srgb(0.55, 0.7, 0.84)),
                PanelText::InfoSub,
            ));
            panel
                .spawn((
                    Node {
                        width: percent(100.0),
                        min_height: px(76.0),
                        padding: UiRect::all(px(8.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.015, 0.03, 0.05, 0.55)),
                    Outline::new(px(1.0), px(0.0), Color::srgba(0.15, 0.26, 0.38, 0.5)),
                ))
                .with_children(|info| {
                    info.spawn((
                        Node {
                            width: percent(100.0),
                            ..default()
                        },
                        label("", 10.0, Color::srgb(0.48, 0.6, 0.71)),
                        PanelText::InfoBody,
                    ));
                });

            panel.spawn(divider());
            panel.spawn(title("STATISTICS"));
            panel.spawn((
                Node {
                    width: percent(100.0),
                    flex_grow: 1.0,
                    ..default()
                },
                label("", 10.5, Color::srgb(0.74, 0.82, 0.9)),
                PanelText::Stats,
            ));
        });
}

// --------------------------------------------------------------------------
// Keyboard
// --------------------------------------------------------------------------

fn hangar_keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut ui: ResMut<HangarUi>,
    mut next: ResMut<NextState<AppState>>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        if ui.groups_open {
            ui.groups_open = false;
        } else if ui.confirmation.is_some() {
            ui.confirmation = None;
        } else if ui.selection.is_some() {
            ui.selection = None;
        } else {
            next.set(AppState::ScenarioSelect);
        }
        return;
    }
    if keys.just_pressed(KeyCode::KeyL)
        && ui.selection.is_none()
        && ui.confirmation.is_none()
        && !ui.groups_open
    {
        next.set(AppState::Combat);
    }
}

// --------------------------------------------------------------------------
// Component picker
// --------------------------------------------------------------------------

fn sync_overlay(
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
    spawn_selection_overlay(&mut commands, content.db(), &refit, &selection);
}

fn sync_confirmation(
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

fn spawn_confirmation(commands: &mut Commands, scope: ResetScope) {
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

fn sync_groups_overlay(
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
    spawn_groups_overlay(&mut commands, content.db(), &refit);
}

fn spawn_groups_overlay(commands: &mut Commands, db: &ContentDb, refit: &FleetRefit) {
    let Some(ship) = refit.selected_ship() else {
        return;
    };
    let Some(hull) = db.ship(&ship.spawn.ship) else {
        return;
    };

    commands
        .spawn((
            Name::new("fire groups"),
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
            BackgroundColor(Color::srgba(0.004, 0.008, 0.016, 0.62)),
            GlobalZIndex(10),
            FireGroupsOverlay,
            DespawnOnExit(AppState::Hangar),
        ))
        .with_children(|overlay| {
            overlay
                .spawn((
                    Node {
                        width: px(700.0),
                        max_width: percent(96.0),
                        padding: UiRect::all(px(16.0)),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(8.0),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.035, 0.055, 0.085, 0.98)),
                    Outline::new(px(1.0), px(0.0), Color::srgba(0.28, 0.48, 0.68, 0.7)),
                ))
                .with_children(|dialog| {
                    dialog.spawn(title("FIRE GROUPS"));
                    dialog.spawn((label(
                        format!("{}  -  {}", ship.name, hull.name),
                        10.5,
                        Color::srgb(0.55, 0.7, 0.84),
                    ),));
                    spawn_group_grid(dialog, db, ship, hull);
                    dialog
                        .spawn(Node {
                            width: percent(100.0),
                            flex_direction: FlexDirection::Row,
                            justify_content: JustifyContent::FlexEnd,
                            margin: UiRect::top(px(4.0)),
                            ..default()
                        })
                        .with_children(|row| {
                            spawn_action(row, "CLOSE", HangarAction::CloseGroups, false);
                        });
                });
        });
}

fn spawn_group_grid(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    ship: &RefitShip,
    hull: &ShipDef,
) {
    const LABEL_WIDTH: f32 = 270.0;
    const CELL_WIDTH: f32 = 70.0;

    parent
        .spawn(Node {
            width: percent(100.0),
            flex_direction: FlexDirection::Column,
            row_gap: px(3.0),
            ..default()
        })
        .with_children(|grid| {
            // Column headers.
            grid.spawn(Node {
                width: percent(100.0),
                height: px(22.0),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(4.0),
                ..default()
            })
            .with_children(|row| {
                row.spawn(Node {
                    width: px(LABEL_WIDTH),
                    ..default()
                });
                for group in 1..=5 {
                    row.spawn((
                        Node {
                            width: px(CELL_WIDTH),
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        label(group.to_string(), 10.0, Color::srgb(0.55, 0.82, 1.0)),
                    ));
                }
            });

            for mount in &hull.mounts {
                let Some(fitting) = ship
                    .spawn
                    .loadout
                    .iter()
                    .find(|fitting| fitting.mount == mount.id)
                else {
                    continue;
                };
                let Some(module) = db.module(&fitting.module) else {
                    continue;
                };
                if !matches!(module.effect, ModuleKind::Weapon { .. }) {
                    continue;
                }
                let selected_group = fitting.group.unwrap_or(1);
                grid.spawn(Node {
                    width: percent(100.0),
                    height: px(27.0),
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(4.0),
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((
                        Node {
                            width: px(LABEL_WIDTH),
                            ..default()
                        },
                        label(
                            format!("{}  ({})", module.name, mount.mount_type.label()),
                            10.5,
                            Color::srgb(0.78, 0.86, 0.94),
                        ),
                    ));
                    for group in 1..=5 {
                        spawn_group_cell(
                            row,
                            &mount.id,
                            group,
                            selected_group == group,
                            CELL_WIDTH,
                        );
                    }
                });
            }

            spawn_group_setting_row(
                grid,
                "AUTOFIRE",
                LABEL_WIDTH,
                CELL_WIDTH,
                &ship.spawn.group_settings,
                ship.role,
                true,
            );
            spawn_group_setting_row(
                grid,
                "PRIORITY",
                LABEL_WIDTH,
                CELL_WIDTH,
                &ship.spawn.group_settings,
                ship.role,
                false,
            );
        });
}

fn spawn_group_cell(
    parent: &mut ChildSpawnerCommands,
    mount: &str,
    group: u8,
    checked: bool,
    width: f32,
) {
    parent
        .spawn((
            Node {
                width: px(width),
                height: px(22.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(button_background(checked, false)),
            Outline::new(px(1.0), px(0.0), button_outline(checked, false)),
            ButtonVisual { primary: checked },
            GroupCell {
                mount: mount.to_owned(),
                group,
            },
        ))
        .with_children(|cell| {
            cell.spawn(label(
                if checked { "X" } else { "" },
                11.0,
                Color::srgb(0.9, 0.97, 1.0),
            ));
        });
}

fn spawn_group_setting_row(
    parent: &mut ChildSpawnerCommands,
    label_text: &str,
    label_width: f32,
    cell_width: f32,
    settings: &[alpha_content::defs::GroupSettingDef],
    role: super::refit::RefitRole,
    autofire: bool,
) {
    parent
        .spawn(Node {
            width: percent(100.0),
            height: px(26.0),
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(4.0),
            margin: UiRect::top(px(3.0)),
            ..default()
        })
        .with_children(|row| {
            row.spawn((
                Node {
                    width: px(label_width),
                    ..default()
                },
                label(label_text, 9.0, Color::srgb(0.45, 0.58, 0.7)),
            ));
            for group in 1..=5 {
                let setting = settings.iter().find(|setting| setting.group == group);
                let on = setting
                    .and_then(|setting| setting.autofire)
                    .unwrap_or(role != super::refit::RefitRole::Player);
                let priority = setting.map_or(AutofirePriority::Target, |setting| setting.priority);
                let primary = autofire && on;
                let node = Node {
                    width: px(cell_width),
                    height: px(22.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                };
                let background = button_background(primary, false);
                let outline = Outline::new(px(1.0), px(0.0), button_outline(primary, false));
                if autofire {
                    row.spawn((
                        node,
                        BackgroundColor(background),
                        outline,
                        ButtonVisual { primary },
                        GroupAutofire { group },
                    ))
                    .with_children(|cell| {
                        cell.spawn(label(
                            if on { "ON" } else { "OFF" },
                            8.5,
                            Color::srgb(0.82, 0.9, 1.0),
                        ));
                    });
                } else {
                    row.spawn((
                        node,
                        BackgroundColor(background),
                        outline,
                        ButtonVisual { primary },
                        GroupPriority { group },
                    ))
                    .with_children(|cell| {
                        cell.spawn(label(
                            format!("{} >", priority_label(priority)),
                            8.5,
                            Color::srgb(0.82, 0.9, 1.0),
                        ));
                    });
                }
            }
        });
}

fn priority_label(priority: AutofirePriority) -> &'static str {
    match priority {
        AutofirePriority::Target => "TARGET",
        AutofirePriority::Nearest => "NEAR",
        AutofirePriority::PointDefence => "PD",
        AutofirePriority::PointDefenceThenTarget => "PD>T",
    }
}

fn spawn_selection_overlay(
    commands: &mut Commands,
    db: &ContentDb,
    refit: &FleetRefit,
    selection: &SlotSelection,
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
    let options = picker_modules(db, &ship.spawn.ship, mount);
    let rows = comparison_rows(db, ship, mount, candidate, equipped);

    commands
        .spawn((
            Name::new("component picker"),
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
            BackgroundColor(Color::srgba(0.004, 0.008, 0.016, 0.62)),
            GlobalZIndex(10),
            SelectionOverlay,
            DespawnOnExit(AppState::Hangar),
        ))
        .with_children(|overlay| {
            overlay
                .spawn((
                    Node {
                        width: px(900.0),
                        max_width: percent(96.0),
                        height: px(566.0),
                        max_height: percent(96.0),
                        padding: UiRect::all(px(14.0)),
                        flex_direction: FlexDirection::Row,
                        column_gap: px(14.0),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.035, 0.055, 0.085, 0.98)),
                    Outline::new(px(1.0), px(0.0), Color::srgba(0.28, 0.48, 0.68, 0.7)),
                ))
                .with_children(|dialog| {
                    spawn_option_list(dialog, db, selection, &options, mount);
                    spawn_comparison(dialog, candidate, equipped, &rows);
                });
        });
}

fn spawn_option_list(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    selection: &SlotSelection,
    options: &[(ModuleId, Option<String>)],
    mount: &MountDef,
) {
    parent
        .spawn(Node {
            width: px(286.0),
            height: percent(100.0),
            flex_direction: FlexDirection::Column,
            row_gap: px(6.0),
            ..default()
        })
        .with_children(|column| {
            column.spawn(title("FIT COMPONENTS"));
            column.spawn(label(
                format!("{} {}", mount.kind.label(), mount.size.label()),
                10.0,
                Color::srgb(0.45, 0.58, 0.7),
            ));
            column
                .spawn((
                    Node {
                        width: percent(100.0),
                        flex_grow: 1.0,
                        min_height: px(0.0),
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
                            "Nothing fits this socket.",
                            10.5,
                            Color::srgb(0.5, 0.58, 0.66),
                        ));
                    }
                    for (id, disabled) in options {
                        spawn_module_option(list, db, id, disabled.as_deref(), selection);
                    }
                });
        });
}

fn spawn_module_option(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    id: &ModuleId,
    disabled: Option<&str>,
    selection: &SlotSelection,
) {
    let Some(module) = db.module(id) else {
        return;
    };
    let enabled = disabled.is_none();
    let is_candidate = selection.candidate.as_ref() == Some(id);
    let is_equipped = selection.equipped.as_ref() == Some(id);
    let background = if is_candidate {
        Color::srgba(0.15, 0.28, 0.42, 0.95)
    } else if is_equipped {
        Color::srgba(0.08, 0.22, 0.16, 0.8)
    } else if !enabled {
        Color::srgba(0.08, 0.05, 0.05, 0.55)
    } else {
        Color::NONE
    };
    let outline = if is_candidate {
        Color::srgba(0.4, 0.8, 1.0, 0.9)
    } else if is_equipped {
        Color::srgba(0.35, 0.8, 0.55, 0.6)
    } else if !enabled {
        Color::srgba(0.45, 0.25, 0.22, 0.5)
    } else {
        Color::NONE
    };

    parent
        .spawn((
            Node {
                width: percent(100.0),
                padding: UiRect::axes(px(7.0), px(5.0)),
                flex_direction: FlexDirection::Column,
                row_gap: px(2.0),
                ..default()
            },
            BackgroundColor(background),
            Outline::new(px(1.0), px(0.0), outline),
            ModuleOption {
                id: id.clone(),
                enabled,
            },
        ))
        .with_children(|row| {
            row.spawn(label(
                module.name.clone(),
                11.5,
                if !enabled {
                    Color::srgb(0.62, 0.48, 0.46)
                } else if is_candidate {
                    Color::srgb(0.98, 0.99, 1.0)
                } else {
                    Color::srgb(0.78, 0.86, 0.94)
                },
            ));
            row.spawn(label(
                format!(
                    "{} {}  |  {}",
                    module.size.label(),
                    module.effect.mount_kind().label(),
                    module_summary(db, module)
                ),
                9.0,
                Color::srgb(0.5, 0.62, 0.72),
            ));
            if let Some(reason) = disabled {
                row.spawn(label(reason.to_owned(), 8.5, Color::srgb(0.95, 0.5, 0.42)));
            }
        });
}

fn spawn_comparison(
    parent: &mut ChildSpawnerCommands,
    candidate: Option<&ModuleDef>,
    equipped: Option<&ModuleDef>,
    rows: &[CompareRow],
) {
    parent
        .spawn(Node {
            flex_grow: 1.0,
            height: percent(100.0),
            flex_direction: FlexDirection::Column,
            row_gap: px(6.0),
            ..default()
        })
        .with_children(|column| {
            column
                .spawn(Node {
                    width: percent(100.0),
                    flex_direction: FlexDirection::Row,
                    column_gap: px(14.0),
                    ..default()
                })
                .with_children(|headers| {
                    spawn_module_heading(headers, "SELECTED", candidate, true);
                    spawn_module_heading(headers, "EQUIPPED", equipped, false);
                });

            column
                .spawn((
                    Node {
                        width: percent(100.0),
                        flex_grow: 1.0,
                        min_height: px(0.0),
                        flex_direction: FlexDirection::Column,
                        overflow: Overflow::scroll_y(),
                        row_gap: px(1.0),
                        ..default()
                    },
                    ScrollArea,
                    ScrollPosition::default(),
                ))
                .with_children(|table| {
                    spawn_compare_header(table);
                    for row in rows {
                        spawn_compare_row(table, row);
                    }
                });

            column
                .spawn(Node {
                    width: percent(100.0),
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(7.0),
                    ..default()
                })
                .with_children(|footer| {
                    spawn_selection_button(footer, "EQUIP", SelectionAction::Equip, true);
                    spawn_selection_button(footer, "REMOVE", SelectionAction::Remove, false);
                    footer.spawn(Node {
                        flex_grow: 1.0,
                        ..default()
                    });
                    spawn_selection_button(footer, "CLOSE", SelectionAction::Close, false);
                });
        });
}

fn spawn_module_heading(
    parent: &mut ChildSpawnerCommands,
    caption: &str,
    module: Option<&ModuleDef>,
    selected: bool,
) {
    parent
        .spawn(Node {
            flex_grow: 1.0,
            flex_basis: px(0.0),
            flex_direction: FlexDirection::Column,
            row_gap: px(1.0),
            ..default()
        })
        .with_children(|column| {
            column.spawn(label(
                caption,
                9.0,
                if selected {
                    Color::srgb(0.55, 0.82, 1.0)
                } else {
                    Color::srgb(0.45, 0.56, 0.66)
                },
            ));
            column.spawn(label(
                module.map_or_else(|| "None".to_owned(), |module| module.name.clone()),
                15.0,
                if selected {
                    Color::srgb(0.9, 0.96, 1.0)
                } else {
                    Color::srgb(0.7, 0.78, 0.86)
                },
            ));
            let meta = module.map_or_else(String::new, |module| {
                format!(
                    "{} {}  |  mass {:.1}  |  health {:.0}",
                    module.size.label(),
                    module.effect.mount_kind().label(),
                    module.mass,
                    module.health
                )
            });
            column.spawn(label(meta, 9.0, Color::srgb(0.48, 0.6, 0.7)));
        });
}

fn spawn_compare_header(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn(Node {
            width: percent(100.0),
            height: px(18.0),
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
                134.0,
                9.0,
                Color::srgb(0.45, 0.56, 0.66),
                false,
            );
            spawn_cell(
                row,
                "SELECTED",
                104.0,
                9.0,
                Color::srgb(0.55, 0.82, 1.0),
                true,
            );
            spawn_cell(
                row,
                "EQUIPPED",
                104.0,
                9.0,
                Color::srgb(0.6, 0.7, 0.8),
                true,
            );
            spawn_cell(row, "CHANGE", 96.0, 9.0, Color::srgb(0.5, 0.62, 0.72), true);
            row.spawn(Node {
                flex_grow: 1.0,
                ..default()
            });
        });
}

fn spawn_compare_row(parent: &mut ChildSpawnerCommands, row: &CompareRow) {
    if row.section {
        parent
            .spawn((
                Node {
                    width: percent(100.0),
                    height: px(22.0),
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
            height: px(17.0),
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
                134.0,
                10.0,
                Color::srgb(0.55, 0.65, 0.76),
                false,
            );
            spawn_cell(
                line,
                &row.candidate,
                104.0,
                10.0,
                Color::srgb(0.9, 0.96, 1.0),
                true,
            );
            spawn_cell(
                line,
                &row.equipped,
                104.0,
                10.0,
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
            spawn_cell(line, &delta, 96.0, 10.0, color, true);
            line.spawn(Node {
                flex_grow: 1.0,
                ..default()
            });
        });
}

fn spawn_cell(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    width: f32,
    size: f32,
    color: Color,
    right: bool,
) {
    parent.spawn((
        label(text.to_owned(), size, color),
        Node {
            width: px(width),
            ..default()
        },
        TextLayout::justify(if right { Justify::Right } else { Justify::Left }),
    ));
}

fn spawn_selection_button(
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

fn spawn_confirm_button(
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

// --------------------------------------------------------------------------
// Mouse
// --------------------------------------------------------------------------

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn on_hangar_click(
    click: On<PointerClick>,
    state: Res<State<AppState>>,
    content: Option<Res<GameContent>>,
    mut refit: ResMut<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    mut next: ResMut<NextState<AppState>>,
    actions: Query<&HangarAction>,
    selection_actions: Query<&SelectionAction>,
    confirm_actions: Query<&ConfirmAction>,
    group_cells: Query<&GroupCell>,
    group_autofire: Query<&GroupAutofire>,
    group_priorities: Query<&GroupPriority>,
    layer_buttons: Query<&LayerButton>,
    fleet_rows: Query<&FleetRow>,
    module_options: Query<&ModuleOption>,
    slots: Query<&Slot>,
) {
    if *state.get() != AppState::Hangar || click.button != PointerButton::Primary {
        return;
    }
    let target = click.event_target();

    if let Ok(action) = confirm_actions.get(target) {
        if *action == ConfirmAction::Confirm {
            match ui.confirmation {
                Some(ResetScope::Ship) => refit.reset_selected(),
                Some(ResetScope::Fleet) => refit.reset_all(),
                None => {}
            }
            ui.selection = None;
        }
        ui.confirmation = None;
        return;
    }

    if let Ok(button) = layer_buttons.get(target) {
        ui.layer = button.0;
        return;
    }

    if let Ok(cell) = group_cells.get(target) {
        refit.set_group(&cell.mount, cell.group);
        ui.groups_dirty = true;
        return;
    }

    if let Ok(button) = group_autofire.get(target) {
        let next = !refit.group_autofire(button.group);
        refit.set_group_autofire(button.group, next);
        ui.groups_dirty = true;
        return;
    }

    if let Ok(button) = group_priorities.get(target) {
        let next = match refit.group_priority(button.group) {
            AutofirePriority::Target => AutofirePriority::Nearest,
            AutofirePriority::Nearest => AutofirePriority::PointDefence,
            AutofirePriority::PointDefence => AutofirePriority::PointDefenceThenTarget,
            AutofirePriority::PointDefenceThenTarget => AutofirePriority::Target,
        };
        refit.set_group_priority(button.group, next);
        ui.groups_dirty = true;
        return;
    }

    if let Ok(action) = actions.get(target) {
        match action {
            HangarAction::Finish => next.set(AppState::Combat),
            HangarAction::Back => next.set(AppState::ScenarioSelect),
            HangarAction::ResetShip => ui.confirmation = Some(ResetScope::Ship),
            HangarAction::ResetAll => ui.confirmation = Some(ResetScope::Fleet),
            HangarAction::OpenGroups => {
                ui.selection = None;
                ui.groups_open = true;
                ui.groups_dirty = true;
            }
            HangarAction::CloseGroups => ui.groups_open = false,
        }
        return;
    }

    if let Ok(action) = selection_actions.get(target) {
        apply_selection_action(action, content.as_deref(), &mut refit, &mut ui);
        return;
    }

    if let Ok(row) = fleet_rows.get(target) {
        refit.selected = row.index;
        refit.selected_mount = 0;
        ui.selection = None;
        return;
    }

    if let Ok(option) = module_options.get(target)
        && option.enabled
        && let Some(selection) = ui.selection.as_mut()
    {
        selection.candidate = Some(option.id.clone());
        return;
    }

    if let Ok(slot) = slots.get(target)
        && let Some(content) = content
    {
        let selection = {
            let Some(ship) = refit.ships.get(slot.ship) else {
                return;
            };
            let Some(hull) = content.db().ship(&ship.spawn.ship) else {
                return;
            };
            let Some(mount) = hull.mounts.get(slot.mount) else {
                return;
            };
            let equipped = loadout_module(&ship.spawn, &mount.id).cloned();
            let candidate = equipped.clone().or_else(|| {
                visible_modules(content.db(), &ship.spawn.ship, mount, false)
                    .first()
                    .cloned()
            });
            SlotSelection {
                ship: slot.ship,
                mount: slot.mount,
                candidate,
                equipped,
            }
        };
        refit.selected = slot.ship;
        refit.selected_mount = slot.mount;
        ui.groups_open = false;
        ui.selection = Some(selection);
    }
}

fn apply_selection_action(
    action: &SelectionAction,
    content: Option<&GameContent>,
    refit: &mut FleetRefit,
    ui: &mut HangarUi,
) {
    let Some(selection) = ui.selection.clone() else {
        return;
    };
    match action {
        SelectionAction::Equip => {
            let (Some(content), Some(candidate)) = (content, selection.candidate) else {
                return;
            };
            let db = content.db();
            let Some(ship) = refit.ships.get(selection.ship) else {
                return;
            };
            let Some(hull) = db.ship(&ship.spawn.ship) else {
                return;
            };
            let Some(mount) = hull.mounts.get(selection.mount) else {
                return;
            };
            if let Err(error) = refit.fit(db, &mount.id, &candidate) {
                warn!("component did not fit after all: {error}");
                return;
            }
            ui.selection = None;
        }
        SelectionAction::Remove => {
            let Some(content) = content else {
                return;
            };
            let db = content.db();
            let Some(ship) = refit.ships.get(selection.ship) else {
                return;
            };
            let Some(hull) = db.ship(&ship.spawn.ship) else {
                return;
            };
            let Some(mount) = hull.mounts.get(selection.mount) else {
                return;
            };
            refit.clear(&mount.id);
            ui.selection = None;
        }
        SelectionAction::Close => ui.selection = None,
    }
}

#[allow(clippy::too_many_arguments)]
fn on_hangar_over(
    over: On<PointerOver>,
    state: Res<State<AppState>>,
    refit: Res<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    fleet_rows: Query<&FleetRow>,
    module_options: Query<&ModuleOption>,
    buttons: Query<&ButtonVisual>,
    slots: Query<&Slot>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    let target = over.event_target();
    if buttons.get(target).is_ok() {
        ui.hovered_button = Some(target);
    }
    if let Ok(row) = fleet_rows.get(target) {
        ui.hovered_fleet = Some(row.index);
    }
    if let Ok(option) = module_options.get(target) {
        ui.hovered_module = Some(option.id.clone());
    }
    if let Ok(slot) = slots.get(target)
        && slot.ship == refit.selected
    {
        ui.hovered_slot = Some(slot.mount);
    }
}

fn on_hangar_out(
    out: On<PointerOut>,
    state: Res<State<AppState>>,
    mut ui: ResMut<HangarUi>,
    fleet_rows: Query<&FleetRow>,
    module_options: Query<&ModuleOption>,
    buttons: Query<&ButtonVisual>,
    slots: Query<&Slot>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    let target = out.event_target();
    if buttons.get(target).is_ok() && ui.hovered_button == Some(target) {
        ui.hovered_button = None;
    }
    if let Ok(row) = fleet_rows.get(target)
        && ui.hovered_fleet == Some(row.index)
    {
        ui.hovered_fleet = None;
    }
    if let Ok(option) = module_options.get(target)
        && ui.hovered_module.as_ref() == Some(&option.id)
    {
        ui.hovered_module = None;
    }
    if let Ok(slot) = slots.get(target)
        && ui.hovered_slot == Some(slot.mount)
    {
        ui.hovered_slot = None;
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

    for (text, mut body, mut color) in &mut texts {
        let (index, kind) = match text {
            FleetRowText::Title(index) => (*index, 0),
            FleetRowText::Name(index) => (*index, 1),
            FleetRowText::Indicator(index) => (*index, 2),
        };
        let Some(ship) = refit.ships.get(index) else {
            continue;
        };
        let hull_name = db
            .ship(&ship.spawn.ship)
            .map_or_else(|| "Unknown hull".to_owned(), |hull| hull.name.clone());
        match kind {
            0 => {
                body.0 = hull_name;
                color.0 = if index == refit.selected {
                    Color::srgb(0.92, 0.97, 1.0)
                } else if ship.role == super::refit::RefitRole::Player {
                    Color::srgb(0.78, 0.9, 1.0)
                } else {
                    Color::srgb(0.76, 0.84, 0.92)
                };
            }
            1 => {
                body.0.clone_from(&ship.name);
                color.0 = if index == refit.selected {
                    Color::srgb(0.68, 0.82, 0.94)
                } else {
                    Color::srgb(0.55, 0.66, 0.76)
                };
            }
            _ => {
                body.0 = if loadout_differs(ship) {
                    "MODIFIED".to_owned()
                } else {
                    String::new()
                };
            }
        }
    }
}

fn update_module_rows(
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

fn update_buttons(
    ui: Res<HangarUi>,
    mut buttons: Query<(
        Entity,
        &ButtonVisual,
        &mut BackgroundColor,
        &mut Outline,
        Option<&LayerButton>,
    )>,
) {
    for (entity, visual, mut background, mut outline, layer) in &mut buttons {
        let hovered = ui.hovered_button == Some(entity);
        let active = layer.is_some_and(|button| button.0 == ui.layer);
        background.0 = if active {
            Color::srgba(0.16, 0.34, 0.5, 0.96)
        } else {
            button_background(visual.primary, hovered)
        };
        outline.color = if active {
            Color::srgba(0.55, 0.85, 1.0, 0.9)
        } else {
            button_outline(visual.primary, hovered)
        };
    }
}

fn update_panels(
    content: Res<GameContent>,
    refit: Res<FleetRefit>,
    mut panels: Query<(&PanelText, &mut Text, &mut TextColor)>,
) {
    let db = content.db();
    let ship = refit.selected_ship();
    let hull = ship.and_then(|ship| db.ship(&ship.spawn.ship));

    for (panel, mut text, mut color) in &mut panels {
        color.0 = Color::srgb(0.74, 0.82, 0.9);
        match panel {
            PanelText::InfoTitle => {
                text.0 =
                    hull.map_or_else(|| "No ship selected".to_owned(), |hull| hull.name.clone());
            }
            PanelText::InfoSub => {
                text.0 = match (ship, hull) {
                    (Some(ship), Some(hull)) => {
                        format!("{}  -  {}", ship.name, hull.class.label())
                    }
                    _ => String::new(),
                };
                color.0 = Color::srgb(0.55, 0.7, 0.84);
            }
            PanelText::InfoBody => {
                text.0 = hull.map_or_else(String::new, |hull| {
                    if hull.description.is_empty() {
                        "No records available.".to_owned()
                    } else {
                        hull.description.clone()
                    }
                });
                color.0 = Color::srgb(0.48, 0.6, 0.71);
            }
            PanelText::Stats => {
                text.0 = match (ship, hull) {
                    (Some(ship), Some(hull)) => stats_text(db, ship, hull),
                    _ => "No ship selected.".to_owned(),
                };
            }
        }
    }
}

// --------------------------------------------------------------------------
// Comparison rows
// --------------------------------------------------------------------------

struct CompareRow {
    label: &'static str,
    candidate: String,
    equipped: String,
    delta: Option<Delta>,
    section: bool,
}

struct Delta {
    text: String,
    good: bool,
}

#[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
fn comparison_rows(
    db: &ContentDb,
    ship: &RefitShip,
    mount: &MountDef,
    candidate: Option<&ModuleDef>,
    equipped: Option<&ModuleDef>,
) -> Vec<CompareRow> {
    let mut rows = Vec::new();

    push_text(
        &mut rows,
        "Size",
        candidate.map(|module| module.size.label().to_owned()),
        equipped.map(|module| module.size.label().to_owned()),
    );
    push_text(
        &mut rows,
        "Type",
        candidate.map(|module| module.effect.mount_kind().label().to_owned()),
        equipped.map(|module| module.effect.mount_kind().label().to_owned()),
    );
    push_numeric(
        &mut rows,
        "Mass",
        candidate.map(|module| module.mass),
        equipped.map(|module| module.mass),
        1,
        "t",
        false,
    );
    push_numeric(
        &mut rows,
        "Health",
        candidate.map(|module| module.health),
        equipped.map(|module| module.health),
        0,
        "",
        true,
    );

    push_text(
        &mut rows,
        "Mount kind",
        Some(mount.kind.label().to_owned()),
        Some(mount.kind.label().to_owned()),
    );
    push_text(
        &mut rows,
        "Mount type",
        Some(mount.mount_type.label().to_owned()),
        Some(mount.mount_type.label().to_owned()),
    );
    push_numeric(
        &mut rows,
        "Arc",
        Some(mount.arc().to_degrees()),
        Some(mount.arc().to_degrees()),
        0,
        "deg",
        true,
    );
    push_text(
        &mut rows,
        "Accepts",
        Some(if mount.accepts.is_empty() {
            "any".to_owned()
        } else {
            mount.accepts.join(", ")
        }),
        Some(if mount.accepts.is_empty() {
            "any".to_owned()
        } else {
            mount.accepts.join(", ")
        }),
    );

    let candidate_weapon = weapon_of(db, candidate);
    let equipped_weapon = weapon_of(db, equipped);
    if candidate_weapon.is_some() || equipped_weapon.is_some() {
        push_text(
            &mut rows,
            "Damage type",
            candidate_weapon.map(|weapon| damage_type_label(weapon.damage_type).to_owned()),
            equipped_weapon.map(|weapon| damage_type_label(weapon.damage_type).to_owned()),
        );
        push_text(
            &mut rows,
            "Mounts",
            candidate_weapon.map(weapon_mounts),
            equipped_weapon.map(weapon_mounts),
        );
        let group = effective_group(db, ship, mount);
        let group_text = Some(group.to_string());
        push_text(&mut rows, "Group", group_text.clone(), group_text);
        push_text(
            &mut rows,
            "Autofire",
            Some(autofire_label(ship, group)),
            Some(autofire_label(ship, group)),
        );
        push_text(
            &mut rows,
            "Priority",
            Some(priority_label(effective_priority(db, ship, group)).to_owned()),
            Some(priority_label(effective_priority(db, ship, group)).to_owned()),
        );
        push_numeric(
            &mut rows,
            "Damage",
            candidate_weapon.map(|weapon| weapon.damage),
            equipped_weapon.map(|weapon| weapon.damage),
            0,
            "",
            true,
        );
        push_numeric(
            &mut rows,
            "Cooldown",
            candidate_weapon.map(|weapon| weapon.cooldown),
            equipped_weapon.map(|weapon| weapon.cooldown),
            2,
            "s",
            false,
        );
        push_numeric(
            &mut rows,
            "DPS",
            candidate_weapon.map(weapon_dps),
            equipped_weapon.map(weapon_dps),
            1,
            "",
            true,
        );
        push_numeric(
            &mut rows,
            "Muzzle speed",
            candidate_weapon.map(|weapon| weapon.projectile_speed),
            equipped_weapon.map(|weapon| weapon.projectile_speed),
            0,
            "u/s",
            true,
        );
        push_numeric(
            &mut rows,
            "Spread",
            candidate_weapon.map(|weapon| weapon.spread),
            equipped_weapon.map(|weapon| weapon.spread),
            3,
            "rad",
            false,
        );
        push_numeric(
            &mut rows,
            "Tracking",
            candidate_weapon.and_then(|weapon| weapon.turn_rate),
            equipped_weapon.and_then(|weapon| weapon.turn_rate),
            2,
            "rad/s",
            true,
        );
        push_numeric(
            &mut rows,
            "Impulse",
            candidate_weapon.map(|weapon| weapon_impulse(db, weapon)),
            equipped_weapon.map(|weapon| weapon_impulse(db, weapon)),
            2,
            "x",
            true,
        );
        let candidate_profile = candidate_weapon.and_then(|weapon| weapon_profile(db, weapon));
        let equipped_profile = equipped_weapon.and_then(|weapon| weapon_profile(db, weapon));
        push_numeric(
            &mut rows,
            "Armour resistance",
            candidate_profile.map(|profile| profile.armor_resistance),
            equipped_profile.map(|profile| profile.armor_resistance),
            2,
            "x",
            false,
        );
        push_numeric(
            &mut rows,
            "Armour damage",
            candidate_profile.map(|profile| profile.armor_damage),
            equipped_profile.map(|profile| profile.armor_damage),
            2,
            "x",
            true,
        );
        push_numeric(
            &mut rows,
            "Structure damage",
            candidate_profile.map(|profile| profile.structure_damage),
            equipped_profile.map(|profile| profile.structure_damage),
            2,
            "x",
            true,
        );
        push_numeric(
            &mut rows,
            "Shield damage",
            candidate_profile.map(|profile| profile.shield_damage),
            equipped_profile.map(|profile| profile.shield_damage),
            2,
            "x",
            true,
        );
        push_numeric(
            &mut rows,
            "Module damage",
            candidate_profile.map(|profile| profile.module_damage),
            equipped_profile.map(|profile| profile.module_damage),
            2,
            "x",
            true,
        );
        push_numeric(
            &mut rows,
            "Projectile damage",
            candidate_profile.map(|profile| profile.projectile_damage),
            equipped_profile.map(|profile| profile.projectile_damage),
            2,
            "x",
            true,
        );
        push_numeric(
            &mut rows,
            "Range",
            candidate_weapon.map(weapon_range),
            equipped_weapon.map(weapon_range),
            0,
            "u",
            true,
        );
        push_text(
            &mut rows,
            "Projectile",
            candidate_weapon
                .map(|weapon| projectile_kind_label(weapon_projectile_kind(weapon)).to_owned()),
            equipped_weapon
                .map(|weapon| projectile_kind_label(weapon_projectile_kind(weapon)).to_owned()),
        );
        push_numeric(
            &mut rows,
            "Projectile mass",
            candidate_weapon.map(weapon_projectile_mass),
            equipped_weapon.map(weapon_projectile_mass),
            3,
            "t",
            true,
        );
        push_numeric(
            &mut rows,
            "Projectile radius",
            candidate_weapon.map(weapon_projectile_radius),
            equipped_weapon.map(weapon_projectile_radius),
            1,
            "u",
            true,
        );
        push_numeric(
            &mut rows,
            "Lifetime",
            candidate_weapon.map(weapon_projectile_lifetime),
            equipped_weapon.map(weapon_projectile_lifetime),
            2,
            "s",
            true,
        );
        push_numeric(
            &mut rows,
            "Drag",
            candidate_weapon.map(weapon_projectile_drag),
            equipped_weapon.map(weapon_projectile_drag),
            2,
            "/s",
            false,
        );
        push_numeric(
            &mut rows,
            "Thrust",
            candidate_weapon
                .and_then(|weapon| weapon_projectile_fuel(weapon).map(|fuel| fuel.accel)),
            equipped_weapon
                .and_then(|weapon| weapon_projectile_fuel(weapon).map(|fuel| fuel.accel)),
            1,
            "u/s2",
            true,
        );
        push_numeric(
            &mut rows,
            "Fuel time",
            candidate_weapon
                .and_then(|weapon| weapon_projectile_fuel(weapon).map(|fuel| fuel.fuel_time)),
            equipped_weapon
                .and_then(|weapon| weapon_projectile_fuel(weapon).map(|fuel| fuel.fuel_time)),
            2,
            "s",
            true,
        );
        push_numeric(
            &mut rows,
            "Full-damage range",
            candidate_weapon.and_then(|weapon| {
                weapon
                    .projectile
                    .as_ref()
                    .and_then(|projectile| projectile.damage_distance)
            }),
            equipped_weapon.and_then(|weapon| {
                weapon
                    .projectile
                    .as_ref()
                    .and_then(|projectile| projectile.damage_distance)
            }),
            0,
            "u",
            true,
        );
        push_numeric(
            &mut rows,
            "Falloff",
            candidate_weapon.map(weapon_projectile_falloff),
            equipped_weapon.map(weapon_projectile_falloff),
            2,
            "x",
            false,
        );
        push_numeric(
            &mut rows,
            "Blast radius",
            candidate_weapon.and_then(|weapon| {
                weapon
                    .projectile
                    .as_ref()
                    .and_then(|projectile| projectile.blast_radius)
            }),
            equipped_weapon.and_then(|weapon| {
                weapon
                    .projectile
                    .as_ref()
                    .and_then(|projectile| projectile.blast_radius)
            }),
            0,
            "u",
            true,
        );
        push_numeric(
            &mut rows,
            "Projectile health",
            candidate_weapon.and_then(|weapon| {
                weapon
                    .projectile
                    .as_ref()
                    .and_then(|projectile| projectile.health)
            }),
            equipped_weapon.and_then(|weapon| {
                weapon
                    .projectile
                    .as_ref()
                    .and_then(|projectile| projectile.health)
            }),
            1,
            "",
            true,
        );
        push_text(
            &mut rows,
            "Anti-projectile",
            candidate_weapon.map(|weapon| bool_label(weapon_anti_projectile(weapon))),
            equipped_weapon.map(|weapon| bool_label(weapon_anti_projectile(weapon))),
        );
        push_numeric(
            &mut rows,
            "Burst",
            candidate_weapon
                .and_then(|weapon| weapon.firing.as_ref().map(|firing| firing.burst as f32)),
            equipped_weapon
                .and_then(|weapon| weapon.firing.as_ref().map(|firing| firing.burst as f32)),
            0,
            "",
            true,
        );
        push_numeric(
            &mut rows,
            "Burst interval",
            candidate_weapon
                .and_then(|weapon| weapon.firing.as_ref().map(|firing| firing.interval)),
            equipped_weapon.and_then(|weapon| weapon.firing.as_ref().map(|firing| firing.interval)),
            2,
            "s",
            false,
        );
        push_numeric(
            &mut rows,
            "Magazine",
            candidate_weapon
                .and_then(|weapon| weapon.ammo.as_ref().map(|ammo| ammo.capacity as f32)),
            equipped_weapon
                .and_then(|weapon| weapon.ammo.as_ref().map(|ammo| ammo.capacity as f32)),
            0,
            "",
            true,
        );
        push_numeric(
            &mut rows,
            "Reload",
            candidate_weapon.and_then(|weapon| weapon.ammo.as_ref().map(|ammo| ammo.reload_time)),
            equipped_weapon.and_then(|weapon| weapon.ammo.as_ref().map(|ammo| ammo.reload_time)),
            2,
            "s",
            false,
        );
        push_numeric(
            &mut rows,
            "Reload amount",
            candidate_weapon.and_then(reload_amount),
            equipped_weapon.and_then(reload_amount),
            0,
            "",
            true,
        );
        push_numeric(
            &mut rows,
            "Reloads",
            candidate_weapon.and_then(max_reloads),
            equipped_weapon.and_then(max_reloads),
            0,
            "",
            true,
        );
        push_numeric(
            &mut rows,
            "Total rounds",
            candidate_weapon.and_then(total_rounds),
            equipped_weapon.and_then(total_rounds),
            0,
            "",
            true,
        );
        push_numeric(
            &mut rows,
            "Energy / shot",
            candidate_weapon.map(weapon_energy_per_shot),
            equipped_weapon.map(weapon_energy_per_shot),
            2,
            "",
            false,
        );
        push_numeric(
            &mut rows,
            "Energy / s",
            candidate_weapon.map(weapon_energy_per_second),
            equipped_weapon.map(weapon_energy_per_second),
            2,
            "/s",
            false,
        );
        if candidate_weapon.is_some_and(weapon_has_guidance)
            || equipped_weapon.is_some_and(weapon_has_guidance)
        {
            push_numeric(
                &mut rows,
                "Blind fire",
                candidate_weapon.and_then(weapon_blind_fire),
                equipped_weapon.and_then(weapon_blind_fire),
                2,
                "s",
                true,
            );
            push_numeric(
                &mut rows,
                "Seek turn rate",
                candidate_weapon.and_then(weapon_seek_turn_rate),
                equipped_weapon.and_then(weapon_seek_turn_rate),
                2,
                "rad/s",
                true,
            );
            push_numeric(
                &mut rows,
                "Seek range",
                candidate_weapon.and_then(weapon_seek_range),
                equipped_weapon.and_then(weapon_seek_range),
                0,
                "u",
                true,
            );
            push_numeric(
                &mut rows,
                "Seek cone",
                candidate_weapon.and_then(weapon_seek_cone),
                equipped_weapon.and_then(weapon_seek_cone),
                2,
                "rad",
                true,
            );
        }
    }

    let candidate_engine = engine_of(candidate);
    let equipped_engine = engine_of(equipped);
    if candidate_engine.is_some() || equipped_engine.is_some() {
        push_numeric(
            &mut rows,
            "Thrust",
            candidate_engine.map(|(thrust, _)| thrust),
            equipped_engine.map(|(thrust, _)| thrust),
            0,
            "",
            true,
        );
        push_text(
            &mut rows,
            "Control",
            candidate_engine.map(|(_, control)| control_label(control).to_owned()),
            equipped_engine.map(|(_, control)| control_label(control).to_owned()),
        );
        push_numeric(
            &mut rows,
            "Energy / thrust",
            candidate.and_then(engine_energy),
            equipped.and_then(engine_energy),
            3,
            "",
            false,
        );
    }

    let candidate_armor = armor_of(candidate);
    let equipped_armor = armor_of(equipped);
    if candidate_armor.is_some() || equipped_armor.is_some() {
        push_text(
            &mut rows,
            "Region",
            candidate.and_then(armor_region),
            equipped.and_then(armor_region),
        );
        push_numeric(
            &mut rows,
            "Armour",
            candidate_armor,
            equipped_armor,
            0,
            "",
            true,
        );
        push_numeric(
            &mut rows,
            "Armour hp",
            candidate.and_then(armor_health),
            equipped.and_then(armor_health),
            0,
            "",
            true,
        );
        push_numeric(
            &mut rows,
            "Structure",
            candidate.and_then(armor_structure),
            equipped.and_then(armor_structure),
            0,
            "",
            true,
        );
    }

    let candidate_shield = shield_of(candidate);
    let equipped_shield = shield_of(equipped);
    if candidate_shield.is_some() || equipped_shield.is_some() {
        push_numeric(
            &mut rows,
            "Shield",
            candidate_shield.map(|(capacity, _)| capacity),
            equipped_shield.map(|(capacity, _)| capacity),
            0,
            "",
            true,
        );
        push_numeric(
            &mut rows,
            "Regen",
            candidate_shield.map(|(_, regen)| regen),
            equipped_shield.map(|(_, regen)| regen),
            1,
            "/s",
            true,
        );
        push_numeric(
            &mut rows,
            "Upkeep",
            candidate.and_then(shield_upkeep),
            equipped.and_then(shield_upkeep),
            1,
            "/s",
            false,
        );
        push_numeric(
            &mut rows,
            "Regen cost",
            candidate.and_then(shield_regen_cost),
            equipped.and_then(shield_regen_cost),
            1,
            "/s",
            false,
        );
        push_numeric(
            &mut rows,
            "Recharge delay",
            candidate.and_then(shield_recharge_delay),
            equipped.and_then(shield_recharge_delay),
            1,
            "s",
            true,
        );
    }

    let candidate_reactor = reactor_of(candidate);
    let equipped_reactor = reactor_of(equipped);
    if candidate_reactor.is_some() || equipped_reactor.is_some() {
        push_numeric(
            &mut rows,
            "Power",
            candidate_reactor,
            equipped_reactor,
            0,
            "/s",
            true,
        );
    }

    let candidate_battery = battery_of(candidate);
    let equipped_battery = battery_of(equipped);
    if candidate_battery.is_some() || equipped_battery.is_some() {
        push_numeric(
            &mut rows,
            "Battery",
            candidate_battery,
            equipped_battery,
            0,
            "",
            true,
        );
    }

    push_text(&mut rows, "Tags", tags_of(candidate), tags_of(equipped));

    let current_stats = db
        .build_ship(&ship.spawn)
        .ok()
        .map(|build| ShipStats::from_build(&build));
    let candidate_stats = candidate.and_then(|module| {
        let mut spawn = ship.spawn.clone();
        spawn.loadout.retain(|fitting| fitting.mount != mount.id);
        spawn.loadout.push(MountFitting {
            mount: mount.id.clone(),
            module: module.id.clone(),
            group: None,
            autofire: None,
        });
        db.build_ship(&spawn)
            .ok()
            .map(|build| ShipStats::from_build(&build))
    });

    push_section(&mut rows, "PROJECTED SHIP");
    push_numeric(
        &mut rows,
        "Hull",
        candidate_stats.map(|stats| stats.hull),
        current_stats.map(|stats| stats.hull),
        0,
        "",
        true,
    );
    push_numeric(
        &mut rows,
        "Mass",
        candidate_stats.map(|stats| stats.mass),
        current_stats.map(|stats| stats.mass),
        1,
        "t",
        false,
    );
    push_numeric(
        &mut rows,
        "Shield",
        candidate_stats.map(|stats| stats.shield),
        current_stats.map(|stats| stats.shield),
        0,
        "",
        true,
    );
    push_numeric(
        &mut rows,
        "Acceleration",
        candidate_stats.map(|stats| stats.accel()),
        current_stats.map(|stats| stats.accel()),
        1,
        "u/s2",
        true,
    );
    push_numeric(
        &mut rows,
        "Top speed",
        candidate_stats.map(|stats| finite_or_zero(stats.top_speed())),
        current_stats.map(|stats| finite_or_zero(stats.top_speed())),
        0,
        "u/s",
        true,
    );
    push_numeric(
        &mut rows,
        "Turn rate",
        candidate_stats.map(|stats| stats.turn_rate()),
        current_stats.map(|stats| stats.turn_rate()),
        2,
        "rad/s",
        true,
    );
    push_numeric(
        &mut rows,
        "DPS",
        candidate_stats.map(|stats| stats.dps),
        current_stats.map(|stats| stats.dps),
        1,
        "",
        true,
    );
    push_numeric(
        &mut rows,
        "Reactor",
        candidate_stats.map(|stats| stats.reactor_output),
        current_stats.map(|stats| stats.reactor_output),
        1,
        "/s",
        true,
    );
    push_numeric(
        &mut rows,
        "Battery",
        candidate_stats.map(|stats| stats.battery_capacity),
        current_stats.map(|stats| stats.battery_capacity),
        0,
        "",
        true,
    );
    push_numeric(
        &mut rows,
        "Sustained draw",
        candidate_stats.map(|stats| stats.sustained_draw),
        current_stats.map(|stats| stats.sustained_draw),
        1,
        "/s",
        false,
    );
    push_numeric(
        &mut rows,
        "Alpha draw",
        candidate_stats.map(|stats| stats.alpha_draw),
        current_stats.map(|stats| stats.alpha_draw),
        1,
        "",
        false,
    );
    let candidate_empty = candidate_stats.and_then(|stats| stats.time_to_empty);
    let current_empty = current_stats.and_then(|stats| stats.time_to_empty);
    if candidate_empty.is_some() || current_empty.is_some() {
        push_numeric(
            &mut rows,
            "Time to empty",
            candidate_empty,
            current_empty,
            1,
            "s",
            true,
        );
    }
    push_numeric(
        &mut rows,
        "Systems",
        candidate_stats.map(|stats| stats.modules as f32),
        current_stats.map(|stats| stats.modules as f32),
        0,
        "",
        true,
    );

    rows
}

fn push_section(rows: &mut Vec<CompareRow>, label: &'static str) {
    rows.push(CompareRow {
        label,
        candidate: String::new(),
        equipped: String::new(),
        delta: None,
        section: true,
    });
}

fn push_text(
    rows: &mut Vec<CompareRow>,
    label: &'static str,
    candidate: Option<String>,
    equipped: Option<String>,
) {
    if candidate.is_none() && equipped.is_none() {
        return;
    }
    rows.push(CompareRow {
        label,
        candidate: candidate.unwrap_or_else(|| "-".to_owned()),
        equipped: equipped.unwrap_or_else(|| "-".to_owned()),
        delta: None,
        section: false,
    });
}

#[allow(clippy::cast_precision_loss)]
fn push_numeric(
    rows: &mut Vec<CompareRow>,
    label: &'static str,
    candidate: Option<f32>,
    equipped: Option<f32>,
    precision: usize,
    unit: &str,
    higher_is_better: bool,
) {
    if candidate.is_none() && equipped.is_none() {
        return;
    }
    let delta = match (candidate, equipped) {
        (Some(candidate), Some(equipped)) => {
            let difference = candidate - equipped;
            let threshold = if precision >= 2 { 0.0005 } else { 0.05 };
            if difference.abs() < threshold {
                None
            } else {
                Some(Delta {
                    text: format!("{difference:+.precision$}{}", unit_suffix(unit)),
                    good: (difference > 0.0) == higher_is_better,
                })
            }
        }
        _ => None,
    };
    rows.push(CompareRow {
        label,
        candidate: format_value(candidate, precision, unit),
        equipped: format_value(equipped, precision, unit),
        delta,
        section: false,
    });
}

fn format_value(value: Option<f32>, precision: usize, unit: &str) -> String {
    value.map_or_else(
        || "-".to_owned(),
        |value| format!("{value:.precision$}{}", unit_suffix(unit)),
    )
}

fn unit_suffix(unit: &str) -> String {
    if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    }
}

fn weapon_of<'a>(db: &'a ContentDb, module: Option<&ModuleDef>) -> Option<&'a WeaponDef> {
    let id = module.and_then(|module| module.effect.weapon())?;
    db.weapon(id).map(|weapon| &weapon.def)
}

fn weapon_dps(weapon: &WeaponDef) -> f32 {
    weapon.beam_dps.unwrap_or_else(|| {
        if weapon.cooldown > 0.0 {
            weapon.damage / weapon.cooldown
        } else {
            0.0
        }
    })
}

fn effective_group(db: &ContentDb, ship: &RefitShip, mount: &MountDef) -> u8 {
    let fitting = ship
        .spawn
        .loadout
        .iter()
        .find(|fitting| fitting.mount == mount.id);
    fitting
        .and_then(|fitting| fitting.group)
        .unwrap_or_else(|| {
            let point_defence = fitting
                .and_then(|fitting| db.module(&fitting.module))
                .map(|module| &module.def)
                .and_then(|module| match &module.effect {
                    ModuleKind::Weapon { weapon } => db.weapon(weapon),
                    _ => None,
                })
                .and_then(|weapon| weapon.projectile.as_ref())
                .is_some_and(|projectile| projectile.anti_projectile);
            if point_defence { 2 } else { 1 }
        })
}

fn group_setting(ship: &RefitShip, group: u8) -> Option<&alpha_content::defs::GroupSettingDef> {
    ship.spawn
        .group_settings
        .iter()
        .find(|setting| setting.group == group)
}

fn autofire_label(ship: &RefitShip, group: u8) -> String {
    match group_setting(ship, group).and_then(|setting| setting.autofire) {
        Some(true) => "on".to_owned(),
        Some(false) => "off".to_owned(),
        None => "auto".to_owned(),
    }
}

fn effective_priority(db: &ContentDb, ship: &RefitShip, group: u8) -> AutofirePriority {
    group_setting(ship, group).map_or_else(
        || {
            let Ok(build) = db.build_ship(&ship.spawn) else {
                return AutofirePriority::Target;
            };
            let mut weapons = 0_u32;
            let mut point_defence = 0_u32;
            for fitted in &build.fitted {
                if fitted.group != group {
                    continue;
                }
                if let Some(weapon) = &fitted.weapon {
                    weapons += 1;
                    if weapon
                        .projectile
                        .as_ref()
                        .is_some_and(|projectile| projectile.anti_projectile)
                    {
                        point_defence += 1;
                    }
                }
            }
            if point_defence * 2 > weapons {
                AutofirePriority::PointDefence
            } else {
                AutofirePriority::Target
            }
        },
        |setting| setting.priority,
    )
}

fn weapon_profile<'a>(db: &'a ContentDb, weapon: &WeaponDef) -> Option<&'a DamageProfileDef> {
    let combat = db.combat()?;
    Some(match weapon.damage_type {
        DamageType::Kinetic => &combat.damage_types.kinetic,
        DamageType::Thermal => &combat.damage_types.thermal,
        DamageType::Explosive => &combat.damage_types.explosive,
        DamageType::Ion => &combat.damage_types.ion,
    })
}

fn weapon_seek_turn_rate(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.guidance.as_ref())
        .map(|guidance| guidance.aiming.turn_rate)
}

#[allow(clippy::cast_precision_loss)]
fn reload_amount(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .ammo
        .as_ref()
        .map(|ammo| ammo.reload_amount.unwrap_or(ammo.capacity) as f32)
}

#[allow(clippy::cast_precision_loss)]
fn max_reloads(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .ammo
        .as_ref()
        .and_then(|ammo| ammo.max_reloads)
        .map(|reloads| reloads as f32)
}

fn damage_type_label(damage_type: DamageType) -> &'static str {
    match damage_type {
        DamageType::Kinetic => "kinetic",
        DamageType::Thermal => "thermal",
        DamageType::Explosive => "explosive",
        DamageType::Ion => "ion",
    }
}

fn projectile_kind_label(kind: ProjectileKind) -> &'static str {
    match kind {
        ProjectileKind::Ballistic => "ballistic",
        ProjectileKind::Hitscan => "hitscan",
        ProjectileKind::Rocket => "rocket",
        ProjectileKind::Beam => "beam",
    }
}

fn weapon_mounts(weapon: &WeaponDef) -> String {
    weapon
        .mounts
        .iter()
        .map(|mount| mount.label())
        .collect::<Vec<_>>()
        .join(", ")
}

fn weapon_impulse(db: &ContentDb, weapon: &WeaponDef) -> f32 {
    db.combat().map_or(1.0, |combat| match weapon.damage_type {
        DamageType::Kinetic => combat.damage_types.kinetic.impulse,
        DamageType::Thermal => combat.damage_types.thermal.impulse,
        DamageType::Explosive => combat.damage_types.explosive.impulse,
        DamageType::Ion => combat.damage_types.ion.impulse,
    })
}

fn weapon_range(weapon: &WeaponDef) -> f32 {
    crate::ship::weapon_spec(weapon).projectile.nominal_range()
}

fn weapon_projectile_kind(weapon: &WeaponDef) -> ProjectileKind {
    weapon
        .projectile
        .as_ref()
        .map_or(ProjectileKind::Ballistic, |projectile| projectile.kind)
}

fn weapon_projectile_mass(weapon: &WeaponDef) -> f32 {
    weapon
        .projectile
        .as_ref()
        .map_or(0.02, |projectile| projectile.mass)
}

fn weapon_projectile_radius(weapon: &WeaponDef) -> f32 {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.radius)
        .unwrap_or(weapon.projectile_radius)
}

fn weapon_projectile_lifetime(weapon: &WeaponDef) -> f32 {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.lifetime)
        .unwrap_or(weapon.projectile_lifetime)
}

fn weapon_projectile_drag(weapon: &WeaponDef) -> f32 {
    weapon
        .projectile
        .as_ref()
        .map_or(0.0, |projectile| projectile.drag)
}

fn weapon_projectile_fuel(weapon: &WeaponDef) -> Option<alpha_content::defs::FuelDef> {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.thrust)
}

fn weapon_projectile_falloff(weapon: &WeaponDef) -> f32 {
    weapon
        .projectile
        .as_ref()
        .map_or(0.0, |projectile| projectile.falloff_fraction)
}

fn weapon_anti_projectile(weapon: &WeaponDef) -> bool {
    weapon
        .projectile
        .as_ref()
        .is_some_and(|projectile| projectile.anti_projectile)
}

fn weapon_energy_per_shot(weapon: &WeaponDef) -> f32 {
    weapon
        .energy
        .map_or(weapon.energy_cost, |energy| energy.per_shot)
}

fn weapon_energy_per_second(weapon: &WeaponDef) -> f32 {
    weapon.energy.map_or(0.0, |energy| energy.per_second)
}

fn weapon_blind_fire(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.guidance.as_ref())
        .and_then(|guidance| guidance.blind_fire)
        .map(|blind| blind.time)
}

fn weapon_seek_range(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.guidance.as_ref())
        .map(|guidance| guidance.aiming.seek_range)
}

fn weapon_seek_cone(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.guidance.as_ref())
        .map(|guidance| guidance.aiming.seek_cone)
}

fn weapon_has_guidance(weapon: &WeaponDef) -> bool {
    weapon
        .projectile
        .as_ref()
        .is_some_and(|projectile| projectile.guidance.is_some())
}

#[allow(clippy::cast_precision_loss)]
fn total_rounds(weapon: &WeaponDef) -> Option<f32> {
    let ammo = weapon.ammo.as_ref()?;
    let reloads = ammo.max_reloads?;
    Some((ammo.capacity + reloads * ammo.reload_amount.unwrap_or(ammo.capacity)) as f32)
}

fn bool_label(value: bool) -> String {
    if value {
        "yes".to_owned()
    } else {
        "no".to_owned()
    }
}

fn engine_energy(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Engine {
            energy_per_thrust, ..
        } => Some(energy_per_thrust),
        _ => None,
    }
}

fn armor_region(module: &ModuleDef) -> Option<String> {
    match &module.effect {
        ModuleKind::Armor { region, .. } => {
            Some(region.clone().unwrap_or_else(|| "structure".to_owned()))
        }
        _ => None,
    }
}

fn armor_health(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Armor { health_bonus, .. } => Some(health_bonus),
        _ => None,
    }
}

fn armor_structure(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Armor {
            structure_bonus, ..
        } => Some(structure_bonus),
        _ => None,
    }
}

fn shield_upkeep(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Shield { upkeep, .. } => Some(upkeep),
        _ => None,
    }
}

fn shield_regen_cost(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Shield { regen_cost, .. } => Some(regen_cost),
        _ => None,
    }
}

fn shield_recharge_delay(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Shield { recharge_delay, .. } => Some(recharge_delay),
        _ => None,
    }
}

fn engine_of(module: Option<&ModuleDef>) -> Option<(f32, EngineControl)> {
    match &module?.effect {
        ModuleKind::Engine {
            thrust, control, ..
        } => Some((*thrust, *control)),
        _ => None,
    }
}

fn armor_of(module: Option<&ModuleDef>) -> Option<f32> {
    match &module?.effect {
        ModuleKind::Armor {
            armor_bonus,
            structure_bonus,
            ..
        } => Some(*armor_bonus + *structure_bonus),
        _ => None,
    }
}

fn shield_of(module: Option<&ModuleDef>) -> Option<(f32, f32)> {
    match &module?.effect {
        ModuleKind::Shield {
            capacity, regen, ..
        } => Some((*capacity, *regen)),
        _ => None,
    }
}

fn reactor_of(module: Option<&ModuleDef>) -> Option<f32> {
    match &module?.effect {
        ModuleKind::Reactor { power } => Some(*power),
        _ => None,
    }
}

fn battery_of(module: Option<&ModuleDef>) -> Option<f32> {
    match &module?.effect {
        ModuleKind::Battery { capacity } => Some(*capacity),
        _ => None,
    }
}

fn tags_of(module: Option<&ModuleDef>) -> Option<String> {
    let module = module?;
    if module.tags.is_empty() {
        Some("none".to_owned())
    } else {
        Some(module.tags.join(", "))
    }
}

// --------------------------------------------------------------------------
// Text builders
// --------------------------------------------------------------------------

#[allow(clippy::too_many_lines)]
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
    let total_mounts = hull.mounts.len();
    let fitted = ship.spawn.loadout.len().min(total_mounts);
    let empty = total_mounts.saturating_sub(fitted);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "HULL      {:>6.0} / {:<6.0} {}",
        current.hull,
        hull_max,
        delta_value(current.hull, baseline.map(|stats| stats.hull), 1)
    );
    let _ = writeln!(
        out,
        "MASS      {:>6.1} t      {}",
        current.mass,
        delta_value(current.mass, baseline.map(|stats| stats.mass), 1)
    );
    let _ = writeln!(
        out,
        "SHIELD    {:>6.0} (+{:.1}/s) {}",
        current.shield,
        current.shield_regen,
        delta_value(current.shield, baseline.map(|stats| stats.shield), 1)
    );
    if current_build.shield > 0.0 {
        let _ = writeln!(
            out,
            "SHIELD SYS  upkeep {:.1}/s  regen {:.1}/s  delay {:.1}s",
            current_build.shield_upkeep,
            current_build.shield_regen_cost,
            current_build.shield_recharge_delay
        );
    }
    let _ = writeln!(
        out,
        "ACCEL     {:>6.1} u/s2   {}",
        current.accel(),
        delta_value(current.accel(), baseline.map(|stats| stats.accel()), 1)
    );
    let _ = writeln!(
        out,
        "TOP SPEED {:>6.0} u/s    {}",
        finite_or_zero(current.top_speed()),
        delta_value(
            finite_or_zero(current.top_speed()),
            baseline.map(|stats| finite_or_zero(stats.top_speed())),
            1
        )
    );
    let _ = writeln!(
        out,
        "TURN RATE {:>6.2} rad/s  {}",
        current.turn_rate(),
        delta_value(
            current.turn_rate(),
            baseline.map(|stats| stats.turn_rate()),
            2
        )
    );
    let _ = writeln!(
        out,
        "DPS       {:>6.1}        {}",
        current.dps,
        delta_value(current.dps, baseline.map(|stats| stats.dps), 1)
    );
    let _ = writeln!(
        out,
        "REACTOR   {:>6.1}/s    BATTERY {:>5.0}   {}",
        current.reactor_output,
        current.battery_capacity,
        match current.time_to_empty {
            Some(seconds) => format!("empty in {seconds:.1}s"),
            None => "stable".to_owned(),
        }
    );
    let _ = writeln!(
        out,
        "DRAW      {:>6.1}/s    ALPHA   {:>5.1}",
        current.sustained_draw, current.alpha_draw
    );
    let _ = writeln!(
        out,
        "SYSTEMS   {:>6}        {} weapon(s)",
        current.modules, current.weapons
    );
    let _ = writeln!(
        out,
        "MOUNTS    {fitted:>3}/{total_mounts:<3}       {empty} empty"
    );
    if !current_build.armor_regions.is_empty() {
        out.push_str("ARMOUR\n");
        for region in &current_build.armor_regions {
            let _ = writeln!(
                out,
                "  {:<8} {:>4.0} armour  {:>5.0} hp",
                region.id, region.armor, region.health
            );
        }
    }
    let mut group_lines = [
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    ];
    let mut group_counts = [0_u32; 5];
    let mut group_energy = [0.0_f32; 5];
    let mut group_ammo = [0_u32; 5];
    let mut group_names: [Vec<&str>; 5] = std::array::from_fn(|_| Vec::new());
    for fitted in &current_build.fitted {
        let Some(weapon) = &fitted.weapon else {
            continue;
        };
        let index = usize::from(fitted.group.saturating_sub(1).min(4));
        group_counts[index] += 1;
        group_energy[index] += weapon_energy_per_shot(weapon);
        group_ammo[index] =
            group_ammo[index].saturating_add(weapon.ammo.as_ref().map_or(0, |ammo| ammo.capacity));
        group_names[index].push(weapon.name.as_str());
    }
    for index in 0..5 {
        let group = u8::try_from(index).unwrap_or(0) + 1;
        if group_counts[index] == 0 {
            continue;
        }
        let names = group_names[index].join(", ");
        let _ = writeln!(
            group_lines[index],
            "G{group} {:<1} {}x {}  {}  ammo {}  E{:.1}",
            if autofire_label(ship, group) == "on" {
                "*"
            } else {
                " "
            },
            group_counts[index],
            short_names(&names, 24),
            priority_label(effective_priority(db, ship, group)),
            if group_ammo[index] == 0 {
                "-".to_owned()
            } else {
                group_ammo[index].to_string()
            },
            group_energy[index]
        );
        out.push_str(&group_lines[index]);
    }
    out
}

fn short_names(names: &str, max_chars: usize) -> String {
    if names.chars().count() <= max_chars {
        return names.to_owned();
    }
    let mut short: String = names.chars().take(max_chars.saturating_sub(1)).collect();
    short.push('…');
    short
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
                if let Some(dps) = weapon.beam_dps {
                    format!("{} dps beam", format_number(dps))
                } else {
                    format!(
                        "{} dmg, {} dps",
                        format_number(weapon.damage),
                        format_number(weapon_dps(weapon))
                    )
                }
            },
        ),
        ModuleKind::Engine {
            thrust, control, ..
        } => {
            format!("{thrust:.0} thrust, {}", control_label(*control))
        }
        ModuleKind::Armor {
            region,
            armor_bonus,
            health_bonus,
            structure_bonus,
        } => match region {
            Some(region) => format!("{region}: +{armor_bonus:.0} armour, +{health_bonus:.0} hp"),
            None => format!("+{structure_bonus:.0} structure"),
        },
        ModuleKind::Shield {
            capacity,
            regen,
            upkeep,
            regen_cost,
            ..
        } => format!("+{capacity:.0} shield, {regen:.1}/s, {upkeep:.1}+{regen_cost:.1} energy/s"),
        ModuleKind::Reactor { power } => format!("{power:.0} power"),
        ModuleKind::Battery { capacity } => format!("{capacity:.0} battery"),
        ModuleKind::Utility => "utility".to_owned(),
    }
}

fn format_number(value: f32) -> String {
    if value.abs() >= 100.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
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

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_content::defs::MountKind;

    #[test]
    fn layer_filter_matches_the_expected_mount_kinds() {
        assert!(RefitLayer::All.matches(MountKind::Weapon));
        assert!(RefitLayer::All.matches(MountKind::Engine));
        assert!(RefitLayer::Weapons.matches(MountKind::Weapon));
        assert!(!RefitLayer::Weapons.matches(MountKind::Engine));
        assert!(RefitLayer::Engines.matches(MountKind::Engine));
        assert!(RefitLayer::Armour.matches(MountKind::Armor));
        assert!(RefitLayer::Systems.matches(MountKind::Shield));
        assert!(RefitLayer::Systems.matches(MountKind::Reactor));
        assert!(RefitLayer::Systems.matches(MountKind::Battery));
        assert!(!RefitLayer::Systems.matches(MountKind::Weapon));
    }
}
