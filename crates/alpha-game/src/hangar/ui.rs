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

use alpha_content::defs::{
    AutofirePriority, DamageProfileDef, DamageType, EngineControl, ModuleDef, ModuleKind, MountDef,
    MountFitting, ProjectileKind, WeaponDef,
};
use alpha_content::id::ModuleId;
use alpha_content::{ContentDb, ShipBuild};
use bevy::prelude::*;
use bevy::text::FontSize;
use bevy::ui_widgets::ScrollArea;

use super::refit::{
    FleetRefit, RefitShip, ShipStats, loadout_differs, loadout_module, visible_modules,
};
use super::scene::{CLICK_SLOP, HangarView, Slot};
use crate::content::GameContent;
use crate::menu::SelectedScenario;
use crate::ship::{group_color, priority_label};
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
                    sync_stats,
                    update_socket_tooltip,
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

impl HangarUi {
    /// The layer the ship display shows: weapons only while fire groups are open.
    pub(super) fn shown_layer(&self) -> RefitLayer {
        if self.groups_open {
            RefitLayer::Weapons
        } else {
            self.layer
        }
    }

    /// The mount whose component drawer is open, if any.
    pub(super) fn editing_mount(&self) -> Option<usize> {
        self.selection.as_ref().map(|selection| selection.mount)
    }

    /// Group whose weapons are highlighted: the selected card while the panel is open.
    pub(super) fn highlighted_group(&self) -> Option<u8> {
        self.active_group.filter(|_| self.groups_open)
    }

    /// Nominal range of the weapon in the open picker: the previewed
    /// candidate, else the fitted one.
    pub(super) fn editing_weapon_range(&self, db: &ContentDb) -> Option<f32> {
        let selection = self.selection.as_ref()?;
        let id = selection
            .candidate
            .as_ref()
            .or(selection.equipped.as_ref())?;
        weapon_of(db, db.module(id).map(|module| &module.def)).map(weapon_range)
    }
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
    pub(super) groups_open: bool,
    groups_dirty: bool,
    /// Group that weapon clicks assign to; `None` cycles to the next group.
    active_group: Option<u8>,
    stats_key: Option<StatsKey>,
    /// The drawer's full comparison table is expanded.
    details_open: bool,
    /// Last module clicked in the drawer and when, for double-click equip.
    last_option_click: Option<(ModuleId, f64)>,
}

#[derive(Clone, Debug)]
struct SlotSelection {
    ship: usize,
    mount: usize,
    candidate: Option<ModuleId>,
    equipped: Option<ModuleId>,
}

/// Ship, mount, candidate, equipped, and whether the full details are open.
type OverlayKey = (usize, usize, Option<ModuleId>, Option<ModuleId>, bool);

#[derive(Component)]
struct FleetRow {
    index: usize,
}

#[derive(Component)]
enum FleetRowText {
    Name(usize),
    Hull(usize),
    Indicator(usize),
}

#[derive(Component)]
struct ModuleOption {
    id: ModuleId,
}

#[derive(Component)]
struct LayerButton(RefitLayer);

#[derive(Component)]
struct SelectionOverlay;

#[derive(Component)]
struct DetailsToggle;

#[derive(Component)]
struct ConfirmationOverlay;

#[derive(Component)]
struct FireGroupsOverlay;

/// A group's card; clicking it makes the group the target for weapon clicks.
#[derive(Component)]
struct GroupCard {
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
    AutoGroups,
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
struct SidePanel;

/// Follows the cursor over a socket or armour region.
#[derive(Component)]
struct SocketTooltip;

#[derive(Component)]
enum SocketTooltipText {
    Title,
    Detail,
}

#[derive(Component)]
struct StatsRoot;

#[derive(Component)]
enum PanelText {
    InfoTitle,
    InfoSub,
    InfoBody,
    Mounts,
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
                padding: UiRect {
                    left: px(16.0),
                    right: px(16.0),
                    top: px(16.0),
                    bottom: px(ACTION_BAR_HEIGHT + 28.0),
                },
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
            spawn_side_panel(root);
            spawn_action_bar(root);
            root.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    padding: UiRect::axes(px(9.0), px(6.0)),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2.0),
                    display: Display::None,
                    ..default()
                },
                BackgroundColor(Color::srgba(0.02, 0.035, 0.06, 0.95)),
                Outline::new(px(1.0), px(0.0), Color::srgba(0.3, 0.5, 0.7, 0.7)),
                GlobalZIndex(30),
                Pickable::IGNORE,
                SocketTooltip,
            ))
            .with_children(|tooltip| {
                tooltip.spawn((label("", 12.0, VALUE), SocketTooltipText::Title));
                tooltip.spawn((label("", 10.5, DIM), SocketTooltipText::Detail));
            });
        });
}

const ACTION_BAR_HEIGHT: f32 = 44.0;

/// Bottom bar: leave on the left, layer tabs in the middle, fleet-wide
/// actions and FINISH on the right.
fn spawn_action_bar(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(16.0),
                right: px(16.0),
                bottom: px(16.0),
                height: px(ACTION_BAR_HEIGHT),
                padding: UiRect::axes(px(8.0), px(6.0)),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(6.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.03, 0.05, 0.082, 0.92)),
            Outline::new(px(1.0), px(0.0), Color::srgba(0.2, 0.35, 0.5, 0.55)),
            GlobalZIndex(4),
            Pickable::IGNORE,
        ))
        .with_children(|bar| {
            spawn_action(bar, "BACK", HangarAction::Back, false);
            bar.spawn(Node {
                flex_grow: 1.0,
                ..default()
            });
            bar.spawn(label("SHOW", 10.0, Color::srgb(0.45, 0.58, 0.7)));
            for layer in [
                RefitLayer::All,
                RefitLayer::Armour,
                RefitLayer::Weapons,
                RefitLayer::Engines,
                RefitLayer::Systems,
            ] {
                bar.spawn((
                    Node {
                        min_width: px(74.0),
                        padding: UiRect::axes(px(10.0), px(7.0)),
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
                    button.spawn(label(layer.label(), 10.5, Color::srgb(0.7, 0.82, 0.92)));
                });
            }
            bar.spawn(Node {
                flex_grow: 1.0,
                ..default()
            });
            spawn_action(bar, "RESET SHIP", HangarAction::ResetShip, false);
            spawn_action(bar, "RESET ALL", HangarAction::ResetAll, false);
            spawn_action(bar, "FIRE GROUPS", HangarAction::OpenGroups, false);
            spawn_action(bar, "FINISH", HangarAction::Finish, true);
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
                spawn_fleet_row(panel, index);
            }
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
                label("", 14.0, Color::srgb(0.85, 0.91, 0.98)),
                FleetRowText::Name(index),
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

/// The selected ship's header and statistics cards. Hidden while the
/// component drawer is open, which takes its place.
fn spawn_side_panel(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Node {
                width: px(SIDE_PANEL_WIDTH),
                max_height: percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: px(6.0),
                ..panel().0
            },
            panel().1,
            panel().2,
            SidePanel,
        ))
        .with_children(|panel| {
            panel.spawn((
                label("", 20.0, Color::srgb(0.9, 0.95, 1.0)),
                PanelText::InfoTitle,
            ));
            panel.spawn((
                label("", 11.0, Color::srgb(0.55, 0.7, 0.84)),
                PanelText::InfoSub,
            ));
            panel.spawn((
                label("", 10.5, Color::srgb(0.5, 0.62, 0.72)),
                PanelText::InfoBody,
            ));
            panel.spawn((
                label("", 10.5, Color::srgb(0.62, 0.74, 0.86)),
                PanelText::Mounts,
            ));
            panel.spawn(divider());
            panel.spawn((
                Node {
                    width: percent(100.0),
                    flex_grow: 1.0,
                    min_height: px(0.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(8.0),
                    overflow: Overflow::scroll_y(),
                    // Room for the cards' outlines, which the scroll clip would cut.
                    padding: UiRect::all(px(1.0)),
                    ..default()
                },
                ScrollArea,
                ScrollPosition::default(),
                StatsRoot,
            ));
        });
}

const SIDE_PANEL_WIDTH: f32 = 360.0;
const GOOD: Color = Color::srgb(0.45, 0.9, 0.6);
const BAD: Color = Color::srgb(0.95, 0.5, 0.42);
const DIM: Color = Color::srgb(0.5, 0.62, 0.72);
const VALUE: Color = Color::srgb(0.88, 0.94, 1.0);
const ACCENT: Color = Color::srgb(0.55, 0.82, 1.0);

/// A change against the scenario default: text and whether it is good.
type Change = Option<(String, bool)>;

/// The change from `base` to `current`, if it is visible at `precision`
/// decimals. `higher_is_better` decides its colour.
fn change(current: f32, base: Option<f32>, precision: usize, higher_is_better: bool) -> Change {
    let delta = current - base?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let threshold = 0.5 * 10_f32.powi(-(precision as i32));
    (delta.abs() >= threshold).then(|| {
        (
            format!("{delta:+.precision$}"),
            (delta > 0.0) == higher_is_better,
        )
    })
}

fn card(
    parent: &mut ChildSpawnerCommands,
    heading: &str,
    body: impl FnOnce(&mut ChildSpawnerCommands),
) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(9.0)),
                row_gap: px(4.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.05, 0.085, 0.13, 0.85)),
            Outline::new(px(1.0), px(0.0), Color::srgba(0.16, 0.28, 0.4, 0.6)),
            Pickable::IGNORE,
        ))
        .with_children(|card| {
            card.spawn(label(heading, 10.5, ACCENT));
            body(card);
        });
}

/// `label ........ value  change`
fn stat_row(parent: &mut ChildSpawnerCommands, name: &str, value: String, delta: Change) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(8.0),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|row| {
            row.spawn((
                label(name, 11.5, DIM),
                Node {
                    flex_grow: 1.0,
                    ..default()
                },
            ));
            row.spawn(label(value, 12.0, VALUE));
            let (text, color) = delta.map_or((String::new(), DIM), |(text, good)| {
                (text, if good { GOOD } else { BAD })
            });
            row.spawn((
                label(text, 10.5, color),
                Node {
                    width: px(58.0),
                    ..default()
                },
                TextLayout::justify(Justify::Right),
            ));
        });
}

/// A thin bar, `fraction` full.
fn bar(parent: &mut ChildSpawnerCommands, fraction: f32, color: Color) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                height: px(4.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.3, 0.4, 0.5, 0.25)),
            Pickable::IGNORE,
        ))
        .with_children(|track| {
            track.spawn((
                Node {
                    width: percent(fraction.clamp(0.0, 1.0) * 100.0),
                    height: percent(100.0),
                    ..default()
                },
                BackgroundColor(color),
                Pickable::IGNORE,
            ));
        });
}

/// What the statistics cards were last built for.
type StatsKey = (
    usize,
    Vec<MountFitting>,
    Vec<alpha_content::defs::GroupSettingDef>,
);

fn sync_stats(
    mut commands: Commands,
    content: Res<GameContent>,
    refit: Res<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    roots: Query<Entity, With<StatsRoot>>,
) {
    let Some(ship) = refit.selected_ship() else {
        return;
    };
    let key = (
        refit.selected,
        ship.spawn.loadout.clone(),
        ship.spawn.group_settings.clone(),
    );
    let Ok(root) = roots.single() else {
        return;
    };
    if ui.stats_key.as_ref() == Some(&key) {
        return;
    }
    ui.stats_key = Some(key);
    commands.entity(root).despawn_children();
    let db = content.db();
    commands
        .entity(root)
        .with_children(|cards| spawn_stat_cards(cards, db, &refit, ship));
}

#[allow(clippy::too_many_lines)]
fn spawn_stat_cards(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    refit: &FleetRefit,
    ship: &RefitShip,
) {
    let Ok(build) = db.build_ship(&ship.spawn) else {
        parent.spawn(label("This loadout does not build.", 11.5, BAD));
        return;
    };
    let current = ShipStats::from_build(&build);
    let mut default_spawn = ship.spawn.clone();
    default_spawn.loadout.clone_from(&ship.default_loadout);
    let default_build = db.build_ship(&default_spawn).ok();
    let base = default_build.as_ref().map(ShipStats::from_build);
    let base_of = |value: fn(&ShipStats) -> f32| base.as_ref().map(value);

    card(parent, "HULL & ARMOUR", |card| {
        stat_row(
            card,
            "Structure",
            format!("{:.0}", current.hull),
            change(current.hull, base_of(|stats| stats.hull), 0, true),
        );
        stat_row(
            card,
            "Mass",
            format!("{:.1} t", current.mass),
            change(current.mass, base_of(|stats| stats.mass), 1, false),
        );
        let strongest = build
            .armor_regions
            .iter()
            .map(|region| region.armor)
            .fold(30.0_f32, f32::max);
        for region in &build.armor_regions {
            let before = default_build.as_ref().and_then(|build| {
                build
                    .armor_regions
                    .iter()
                    .find(|other| other.id == region.id)
                    .map(|other| other.armor)
            });
            stat_row(
                card,
                &capitalise(&region.id),
                format!("{:.0} armour  |  {:.0} hp", region.armor, region.health),
                change(region.armor, before, 0, true),
            );
            bar(
                card,
                region.armor / strongest,
                Color::srgba(0.55, 0.72, 0.88, 0.8),
            );
        }
    });

    card(parent, "FLIGHT", |card| {
        stat_row(
            card,
            "Acceleration",
            format!("{:.1} u/s/s", current.accel()),
            change(current.accel(), base_of(ShipStats::accel), 1, true),
        );
        stat_row(
            card,
            "Top speed",
            format!("{:.0} u/s", finite_or_zero(current.top_speed())),
            change(
                finite_or_zero(current.top_speed()),
                base_of(|stats| finite_or_zero(stats.top_speed())),
                0,
                true,
            ),
        );
        stat_row(
            card,
            "Turn rate",
            format!("{:.2} rad/s", current.turn_rate()),
            change(current.turn_rate(), base_of(ShipStats::turn_rate), 2, true),
        );
    });

    card(parent, "WEAPONS", |card| {
        stat_row(
            card,
            "Damage per second",
            format!("{:.1}", current.dps),
            change(current.dps, base_of(|stats| stats.dps), 1, true),
        );
        for group in 1..=5_u8 {
            let weapons: Vec<&WeaponDef> = build
                .fitted
                .iter()
                .filter(|fitted| fitted.group == group)
                .filter_map(|fitted| fitted.weapon.as_ref())
                .collect();
            if weapons.is_empty() {
                continue;
            }
            let list = counted_list(weapons.iter().map(|weapon| weapon.name.clone()));
            let mut details = vec![if refit.group_autofire(db, group) {
                format!(
                    "auto | {}",
                    priority_label(effective_priority(db, ship, group))
                )
            } else {
                "manual".to_owned()
            }];
            let rounds: u32 = weapons
                .iter()
                .filter_map(|weapon| weapon.ammo.as_ref())
                .map(|ammo| ammo.capacity)
                .sum();
            if rounds > 0 {
                details.push(format!("{rounds} rounds"));
            }
            let energy: f32 = weapons
                .iter()
                .map(|weapon| weapon_energy_per_shot(weapon))
                .sum();
            if energy > 0.0 {
                details.push(format!("{energy:.1} energy / volley"));
            }
            card.spawn((
                Node {
                    width: percent(100.0),
                    flex_direction: FlexDirection::Column,
                    margin: UiRect::top(px(3.0)),
                    row_gap: px(1.0),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|entry| {
                entry.spawn(label(format!("Group {group}"), 10.5, ACCENT));
                entry.spawn(label(list, 11.5, VALUE));
                entry.spawn(label(details.join("  |  "), 10.0, DIM));
            });
        }
    });

    card(parent, "POWER", |card| {
        stat_row(
            card,
            "Reactor",
            format!("+{:.1} /s", current.reactor_output),
            change(
                current.reactor_output,
                base_of(|stats| stats.reactor_output),
                1,
                true,
            ),
        );
        stat_row(
            card,
            "Draw at full use",
            format!("{:.1} /s", current.sustained_draw),
            change(
                current.sustained_draw,
                base_of(|stats| stats.sustained_draw),
                1,
                false,
            ),
        );
        let load = if current.reactor_output > 0.0 {
            current.sustained_draw / current.reactor_output
        } else {
            1.0
        };
        bar(
            card,
            load,
            if load <= 1.0 {
                Color::srgba(0.45, 0.8, 0.6, 0.8)
            } else {
                Color::srgba(0.95, 0.6, 0.4, 0.85)
            },
        );
        stat_row(
            card,
            "Battery",
            format!("{:.0}", current.battery_capacity),
            change(
                current.battery_capacity,
                base_of(|stats| stats.battery_capacity),
                0,
                true,
            ),
        );
        let (status, good) = match current.time_to_empty {
            Some(seconds) => (format!("empties in {seconds:.0} s"), false),
            None => ("stable".to_owned(), true),
        };
        card.spawn(label(status, 10.5, if good { GOOD } else { BAD }));
    });

    if build.shield > 0.0 {
        card(parent, "SHIELD", |card| {
            stat_row(
                card,
                "Capacity",
                format!("{:.0}", current.shield),
                change(current.shield, base_of(|stats| stats.shield), 0, true),
            );
            stat_row(
                card,
                "Regeneration",
                format!("{:.1} /s", current.shield_regen),
                change(
                    current.shield_regen,
                    base_of(|stats| stats.shield_regen),
                    1,
                    true,
                ),
            );
            stat_row(
                card,
                "Energy",
                format!(
                    "{:.1} up  |  {:.1} regen",
                    build.shield_upkeep, build.shield_regen_cost
                ),
                None,
            );
            stat_row(
                card,
                "Recharge delay",
                format!("{:.1} s", build.shield_recharge_delay),
                None,
            );
        });
    }
}

/// What the hovered socket or armour region is and what is fitted in it,
/// next to the cursor.
#[allow(clippy::type_complexity)]
fn update_socket_tooltip(
    content: Res<GameContent>,
    refit: Res<FleetRefit>,
    ui: Res<HangarUi>,
    ui_scale: Res<UiScale>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut tooltip: Query<&mut Node, With<SocketTooltip>>,
    mut texts: Query<(&SocketTooltipText, &mut Text)>,
) {
    let Ok(mut node) = tooltip.single_mut() else {
        return;
    };
    let db = content.db();
    let hovered =
        ui.hovered_slot.and_then(|index| {
            // The open drawer already describes its own socket.
            if ui.selection.as_ref().is_some_and(|selection| {
                selection.ship == refit.selected && selection.mount == index
            }) {
                return None;
            }
            let ship = refit.selected_ship()?;
            let mount = db.ship(&ship.spawn.ship)?.mounts.get(index)?;
            let cursor = window.single().ok()?.cursor_position()?;
            Some((ship, mount, cursor))
        });
    let Some((ship, mount, cursor)) = hovered else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    let ui_units = cursor / ui_scale.0.max(f32::EPSILON);
    node.display = Display::Flex;
    node.left = px(ui_units.x + 16.0);
    node.top = px(ui_units.y + 16.0);

    let title = match (mount.kind, mount.armor_region.as_deref()) {
        (alpha_content::defs::MountKind::Armor, Some(region)) => {
            format!("{} armour", capitalise(region))
        }
        _ => capitalise(&mount.id),
    };
    let detail = loadout_module(&ship.spawn, &mount.id)
        .and_then(|id| db.module(id))
        .map_or_else(
            || format!("Empty  |  {} {}", mount.size.label(), mount.kind.label()),
            |module| format!("{}  |  {}", module.name, module_summary(db, module)),
        );
    for (kind, mut text) in &mut texts {
        let value = match kind {
            SocketTooltipText::Title => &title,
            SocketTooltipText::Detail => &detail,
        };
        if text.0 != *value {
            text.0.clone_from(value);
        }
    }
}

/// `left_wing` → `Left wing`.
fn capitalise(id: &str) -> String {
    let text = id.replace('_', " ");
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

// --------------------------------------------------------------------------
// Keyboard
// --------------------------------------------------------------------------

fn hangar_keys(
    keys: Res<ButtonInput<KeyCode>>,
    content: Option<Res<GameContent>>,
    mut refit: ResMut<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    mut next: ResMut<NextState<AppState>>,
) {
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) && ui.selection.is_some() {
        apply_selection_action(
            &SelectionAction::Equip,
            content.as_deref(),
            &mut refit,
            &mut ui,
        );
        return;
    }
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
    spawn_groups_overlay(&mut commands, content.db(), &refit, ui.active_group);
}

/// The fire groups panel, docked where the component drawer opens. Weapons
/// change group by clicking their sockets on the ship.
#[allow(clippy::too_many_lines)]
fn spawn_groups_overlay(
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

/// One fire group: its colour, weapons, and autofire and priority buttons.
fn spawn_group_card(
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

fn spawn_group_button(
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

/// "2x Pulse Laser, Ion Disruptor": names in first-seen order, repeats counted.
fn counted_list(names: impl IntoIterator<Item = String>) -> String {
    let mut counted: Vec<(String, usize)> = Vec::new();
    for name in names {
        match counted.iter_mut().find(|(seen, _)| *seen == name) {
            Some((_, count)) => *count += 1,
            None => counted.push((name, 1)),
        }
    }
    counted
        .iter()
        .map(|(name, count)| {
            if *count > 1 {
                format!("{count}x {name}")
            } else {
                name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Attribute rows shown in the drawer before "show all details", by label.
const KEY_ROWS: &[&str] = &[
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
fn spawn_selection_overlay(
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
    let mut options = visible_modules(db, &ship.spawn.ship, mount, false);
    // The equipped module first, so it is always in view.
    if let Some(index) = options
        .iter()
        .position(|id| Some(id) == selection.equipped.as_ref())
    {
        let equipped = options.remove(index);
        options.insert(0, equipped);
    }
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

            spawn_option_list(drawer, db, selection, &options);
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

/// Key attributes of the candidate against the equipped module, the ship
/// statistics that change, and the full table behind a toggle.
fn spawn_drawer_table(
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

/// The mount's name and kind, and the close button.
fn spawn_drawer_header(parent: &mut ChildSpawnerCommands, mount: &MountDef) {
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
                    titles.spawn(label(
                        format!(
                            "{} {} mount  |  {}",
                            mount.size.label(),
                            mount.kind.label(),
                            mount.mount_type.label()
                        ),
                        10.5,
                        DIM,
                    ));
                });
            spawn_selection_button(header, "CLOSE", SelectionAction::Close, false);
        });
}

/// EQUIP (or EQUIPPED when nothing would change), REMOVE and a hint.
fn spawn_drawer_footer(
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

const DRAWER_WIDTH: f32 = 440.0;
/// Two clicks on the same module within this time equip it.
const DOUBLE_CLICK_SECONDS: f64 = 0.4;

fn spawn_option_list(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    selection: &SlotSelection,
    options: &[ModuleId],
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
                list.spawn(label("Nothing fits this mount.", 11.0, DIM));
            }
            for id in options {
                spawn_module_option(list, db, id, selection);
            }
        });
}

fn spawn_module_option(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    id: &ModuleId,
    selection: &SlotSelection,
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
            }
        });
}

/// Value columns fit a signed value with a unit, such as "+2.00 rad/s";
/// the attribute column takes the remaining width.
const COLUMN_VALUE: f32 = 88.0;
const COLUMN_LABEL: f32 = 0.0;

fn spawn_compare_header(parent: &mut ChildSpawnerCommands) {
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

fn spawn_compare_row(parent: &mut ChildSpawnerCommands, row: &CompareRow) {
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

/// A `width` of 0 makes the cell fill the rest of the row.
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
    (group_autofire, group_priorities, group_cards): (
        Query<&GroupAutofire>,
        Query<&GroupPriority>,
        Query<&GroupCard>,
    ),
    layer_buttons: Query<&LayerButton>,
    fleet_rows: Query<&FleetRow>,
    module_options: Query<&ModuleOption>,
    details_toggles: Query<(), With<DetailsToggle>>,
    slots: Query<&Slot>,
    view: Res<HangarView>,
    time: Res<Time<Real>>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    let target = click.event_target();
    // Right-click only steps a weapon back a group.
    let back = click.button == PointerButton::Secondary;
    if back && !(ui.groups_open && slots.contains(target))
        || !back && click.button != PointerButton::Primary
    {
        return;
    }

    if let Ok(action) = confirm_actions.get(target) {
        if *action == ConfirmAction::Confirm {
            match ui.confirmation {
                Some(ResetScope::Ship) => refit.reset_selected(),
                Some(ResetScope::Fleet) => refit.reset_all(),
                None => {}
            }
            ui.groups_dirty = true;
            ui.selection = None;
        }
        ui.confirmation = None;
        return;
    }

    if let Ok(button) = layer_buttons.get(target) {
        ui.layer = button.0;
        ui.groups_open = false;
        return;
    }

    if let Ok(button) = group_autofire.get(target) {
        let Some(content) = content.as_deref() else {
            return;
        };
        let next = !refit.group_autofire(content.db(), button.group);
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

    if let Ok(card) = group_cards.get(target) {
        ui.active_group = (ui.active_group != Some(card.group)).then_some(card.group);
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
                ui.active_group = None;
                ui.groups_dirty = true;
            }
            HangarAction::CloseGroups => ui.groups_open = false,
            HangarAction::AutoGroups => {
                if let Some(content) = content.as_deref() {
                    refit.auto_groups(content.db());
                    ui.active_group = None;
                    ui.groups_dirty = true;
                }
            }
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
        ui.groups_dirty = true;
        return;
    }

    if details_toggles.get(target).is_ok() {
        ui.details_open = !ui.details_open;
        return;
    }

    if let Ok(option) = module_options.get(target)
        && let Some(selection) = ui.selection.as_mut()
    {
        selection.candidate = Some(option.id.clone());
        let now = time.elapsed_secs_f64();
        let double = ui
            .last_option_click
            .as_ref()
            .is_some_and(|(id, at)| *id == option.id && now - at < DOUBLE_CLICK_SECONDS);
        ui.last_option_click = Some((option.id.clone(), now));
        if double {
            apply_selection_action(
                &SelectionAction::Equip,
                content.as_deref(),
                &mut refit,
                &mut ui,
            );
        }
        return;
    }

    if let Ok(slot) = slots.get(target)
        && view.drag_travel <= CLICK_SLOP
        && let Some(content) = content
    {
        if ui.groups_open {
            let db = content.db();
            let active = ui.active_group;
            let next_group = refit.ships.get(slot.ship).and_then(|ship| {
                let mount = db.ship(&ship.spawn.ship)?.mounts.get(slot.mount)?;
                let module = loadout_module(&ship.spawn, &mount.id).and_then(|id| db.module(id))?;
                matches!(module.effect, ModuleKind::Weapon { .. }).then(|| {
                    let current = effective_group(db, ship, mount);
                    let group = match active {
                        Some(group) if !back => group,
                        _ if back => (current + 3) % 5 + 1,
                        _ => current % 5 + 1,
                    };
                    (mount.id.clone(), group)
                })
            });
            if let Some((mount, group)) = next_group {
                refit.set_group(&mount, group);
                ui.groups_dirty = true;
            }
            return;
        }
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
    ui: Res<HangarUi>,
    mut side: Query<&mut Node, With<SidePanel>>,
    mut panels: Query<(&PanelText, &mut Text)>,
) {
    let db = content.db();
    let ship = refit.selected_ship();
    let hull = ship.and_then(|ship| db.ship(&ship.spawn.ship));

    if let Ok(mut node) = side.single_mut() {
        let display = if ui.selection.is_some() || ui.groups_open {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
    }

    for (panel, mut text) in &mut panels {
        let value = match (panel, ship, hull) {
            (PanelText::InfoTitle, Some(ship), _) => ship.name.clone(),
            (PanelText::InfoSub, _, Some(hull)) => {
                format!("{}  |  {}", hull.name, hull.class.label())
            }
            (PanelText::InfoBody, _, Some(hull)) => hull.description.clone(),
            (PanelText::Mounts, Some(ship), Some(hull)) => {
                let total = hull.mounts.len();
                let fitted = hull
                    .mounts
                    .iter()
                    .filter(|mount| loadout_module(&ship.spawn, &mount.id).is_some())
                    .count();
                match total - fitted {
                    0 => format!("All {total} mounts fitted"),
                    empty => format!("{fitted} of {total} mounts fitted  |  {empty} empty"),
                }
            }
            _ => String::new(),
        };
        if text.0 != value {
            text.0 = value;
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

    push_text_rows(
        &mut rows,
        candidate,
        equipped,
        &[
            ("Size", |module| Some(module.size.label().to_owned())),
            ("Type", |module| {
                Some(module.effect.mount_kind().label().to_owned())
            }),
        ],
    );
    push_numeric_rows(
        &mut rows,
        candidate,
        equipped,
        &[
            ("Mass", |module| Some(module.mass), 1, "t", false),
            ("Health", |module| Some(module.health), 0, "", true),
        ],
    );

    push_text_rows(
        &mut rows,
        Some(mount),
        Some(mount),
        &[
            ("Mount kind", |mount| Some(mount.kind.label().to_owned())),
            ("Mount type", |mount| {
                Some(mount.mount_type.label().to_owned())
            }),
        ],
    );
    push_numeric_rows(
        &mut rows,
        Some(mount),
        Some(mount),
        &[(
            "Arc",
            |mount| Some(mount.arc().to_degrees()),
            0,
            "deg",
            true,
        )],
    );
    push_text_rows(
        &mut rows,
        Some(mount),
        Some(mount),
        &[("Accepts", |mount| {
            Some(if mount.accepts.is_empty() {
                "any".to_owned()
            } else {
                mount.accepts.join(", ")
            })
        })],
    );

    let candidate_weapon = weapon_of(db, candidate);
    let equipped_weapon = weapon_of(db, equipped);
    if candidate_weapon.is_some() || equipped_weapon.is_some() {
        push_text_rows(
            &mut rows,
            candidate_weapon,
            equipped_weapon,
            &[("Damage type", |weapon| {
                Some(damage_type_label(weapon.damage_type).to_owned())
            })],
        );
        let group = effective_group(db, ship, mount);
        let group_text = group.to_string();
        push_text(
            &mut rows,
            "Group",
            Some(group_text.clone()),
            Some(group_text),
        );
        let autofire = autofire_label(ship, group);
        push_text(
            &mut rows,
            "Autofire",
            Some(autofire.clone()),
            Some(autofire),
        );
        let priority = priority_label(effective_priority(db, ship, group)).to_owned();
        push_text(
            &mut rows,
            "Priority",
            Some(priority.clone()),
            Some(priority),
        );
        push_weapon_numeric_rows(
            &mut rows,
            db,
            candidate_weapon,
            equipped_weapon,
            &[
                ("Damage", |weapon, _| Some(weapon.damage), 0, "", true),
                ("Cooldown", |weapon, _| Some(weapon.cooldown), 2, "s", false),
                ("DPS", |weapon, _| Some(weapon_dps(weapon)), 1, "", true),
                (
                    "Muzzle speed",
                    |weapon, _| Some(weapon.projectile_speed),
                    0,
                    "u/s",
                    true,
                ),
                ("Spread", |weapon, _| Some(weapon.spread), 3, "rad", false),
                (
                    "Tracking",
                    |weapon, _| Some(weapon.turn_rate),
                    2,
                    "rad/s",
                    true,
                ),
            ],
        );
        push_weapon_numeric_rows(
            &mut rows,
            db,
            candidate_weapon,
            equipped_weapon,
            &[
                (
                    "Impulse",
                    |weapon, db| Some(weapon_impulse(db, weapon)),
                    2,
                    "x",
                    true,
                ),
                (
                    "Armour resistance",
                    |weapon, db| weapon_profile(db, weapon).map(|profile| profile.armor_resistance),
                    2,
                    "x",
                    false,
                ),
                (
                    "Armour damage",
                    |weapon, db| weapon_profile(db, weapon).map(|profile| profile.armor_damage),
                    2,
                    "x",
                    true,
                ),
                (
                    "Structure damage",
                    |weapon, db| weapon_profile(db, weapon).map(|profile| profile.structure_damage),
                    2,
                    "x",
                    true,
                ),
                (
                    "Shield damage",
                    |weapon, db| weapon_profile(db, weapon).map(|profile| profile.shield_damage),
                    2,
                    "x",
                    true,
                ),
                (
                    "Module damage",
                    |weapon, db| weapon_profile(db, weapon).map(|profile| profile.module_damage),
                    2,
                    "x",
                    true,
                ),
                (
                    "Projectile damage",
                    |weapon, db| {
                        weapon_profile(db, weapon).map(|profile| profile.projectile_damage)
                    },
                    2,
                    "x",
                    true,
                ),
                (
                    "Range",
                    |weapon, _| Some(weapon_range(weapon)),
                    0,
                    "u",
                    true,
                ),
            ],
        );
        push_text_rows(
            &mut rows,
            candidate_weapon,
            equipped_weapon,
            &[("Projectile", |weapon| {
                Some(projectile_kind_label(weapon_projectile_kind(weapon)).to_owned())
            })],
        );
        push_weapon_numeric_rows(
            &mut rows,
            db,
            candidate_weapon,
            equipped_weapon,
            &[
                (
                    "Projectile mass",
                    |weapon, _| Some(weapon_projectile_mass(weapon)),
                    3,
                    "t",
                    true,
                ),
                (
                    "Projectile radius",
                    |weapon, _| Some(weapon_projectile_radius(weapon)),
                    1,
                    "u",
                    true,
                ),
                (
                    "Lifetime",
                    |weapon, _| Some(weapon_projectile_lifetime(weapon)),
                    2,
                    "s",
                    true,
                ),
                (
                    "Drag",
                    |weapon, _| Some(weapon_projectile_drag(weapon)),
                    2,
                    "/s",
                    false,
                ),
                (
                    "Thrust",
                    |weapon, _| weapon_projectile_fuel(weapon).map(|fuel| fuel.accel),
                    1,
                    "u/s/s",
                    true,
                ),
                (
                    "Fuel time",
                    |weapon, _| weapon_projectile_fuel(weapon).map(|fuel| fuel.fuel_time),
                    2,
                    "s",
                    true,
                ),
                (
                    "Full-damage range",
                    |weapon, _| {
                        weapon
                            .projectile
                            .as_ref()
                            .and_then(|projectile| projectile.damage_distance)
                    },
                    0,
                    "u",
                    true,
                ),
                (
                    "Falloff",
                    |weapon, _| Some(weapon_projectile_falloff(weapon)),
                    2,
                    "x",
                    false,
                ),
                (
                    "Blast radius",
                    |weapon, _| {
                        weapon
                            .projectile
                            .as_ref()
                            .and_then(|projectile| projectile.blast_radius)
                    },
                    0,
                    "u",
                    true,
                ),
                (
                    "Projectile health",
                    |weapon, _| {
                        weapon
                            .projectile
                            .as_ref()
                            .and_then(|projectile| projectile.health)
                    },
                    1,
                    "",
                    true,
                ),
            ],
        );
        push_text_rows(
            &mut rows,
            candidate_weapon,
            equipped_weapon,
            &[("Anti-projectile", |weapon| {
                Some(bool_label(weapon_anti_projectile(weapon)))
            })],
        );
        push_weapon_numeric_rows(
            &mut rows,
            db,
            candidate_weapon,
            equipped_weapon,
            &[
                (
                    "Burst",
                    |weapon, _| weapon.firing.as_ref().map(|firing| firing.burst as f32),
                    0,
                    "",
                    true,
                ),
                (
                    "Burst interval",
                    |weapon, _| weapon.firing.as_ref().map(|firing| firing.interval),
                    2,
                    "s",
                    false,
                ),
                (
                    "Magazine",
                    |weapon, _| weapon.ammo.as_ref().map(|ammo| ammo.capacity as f32),
                    0,
                    "",
                    true,
                ),
                (
                    "Reload",
                    |weapon, _| weapon.ammo.as_ref().map(|ammo| ammo.reload_time),
                    2,
                    "s",
                    false,
                ),
                (
                    "Reload amount",
                    |weapon, _| reload_amount(weapon),
                    0,
                    "",
                    true,
                ),
                ("Reloads", |weapon, _| max_reloads(weapon), 0, "", true),
                (
                    "Total rounds",
                    |weapon, _| total_rounds(weapon),
                    0,
                    "",
                    true,
                ),
                (
                    "Energy / shot",
                    |weapon, _| Some(weapon_energy_per_shot(weapon)),
                    2,
                    "",
                    false,
                ),
                (
                    "Energy / s",
                    |weapon, _| Some(weapon_energy_per_second(weapon)),
                    2,
                    "/s",
                    false,
                ),
            ],
        );
        if candidate_weapon.is_some_and(weapon_has_guidance)
            || equipped_weapon.is_some_and(weapon_has_guidance)
        {
            push_weapon_numeric_rows(
                &mut rows,
                db,
                candidate_weapon,
                equipped_weapon,
                &[
                    (
                        "Blind fire",
                        |weapon, _| weapon_blind_fire(weapon),
                        2,
                        "s",
                        true,
                    ),
                    (
                        "Seek turn rate",
                        |weapon, _| weapon_seek_turn_rate(weapon),
                        2,
                        "rad/s",
                        true,
                    ),
                    (
                        "Seek range",
                        |weapon, _| weapon_seek_range(weapon),
                        0,
                        "u",
                        true,
                    ),
                    (
                        "Seek cone",
                        |weapon, _| weapon_seek_cone(weapon),
                        2,
                        "rad",
                        true,
                    ),
                ],
            );
        }
    }

    let candidate_engine = engine_of(candidate);
    let equipped_engine = engine_of(equipped);
    if candidate_engine.is_some() || equipped_engine.is_some() {
        push_numeric_rows(
            &mut rows,
            candidate_engine,
            equipped_engine,
            &[("Thrust", |(thrust, _)| Some(thrust), 0, "", true)],
        );
        push_text_rows(
            &mut rows,
            candidate_engine,
            equipped_engine,
            &[("Control", |(_, control)| {
                Some(control_label(control).to_owned())
            })],
        );
        push_numeric_rows(
            &mut rows,
            candidate.and_then(engine_energy),
            equipped.and_then(engine_energy),
            &[("Energy / thrust", |energy| Some(energy), 3, "", false)],
        );
    }

    let candidate_armor = armor_of(candidate);
    let equipped_armor = armor_of(equipped);
    if candidate_armor.is_some() || equipped_armor.is_some() {
        let region = |module: Option<&ModuleDef>| {
            module.and_then(|module| match module.effect {
                ModuleKind::Armor { .. } => {
                    Some(module.armor_region(mount).unwrap_or("structure").to_owned())
                }
                _ => None,
            })
        };
        push_text(&mut rows, "Region", region(candidate), region(equipped));
        push_numeric_rows(
            &mut rows,
            candidate_armor,
            equipped_armor,
            &[("Armour", |armor| Some(armor), 0, "", true)],
        );
        push_numeric_rows(
            &mut rows,
            candidate,
            equipped,
            &[
                ("Armour hp", armor_health, 0, "", true),
                ("Structure", armor_structure, 0, "", true),
            ],
        );
    }

    let candidate_shield = shield_of(candidate);
    let equipped_shield = shield_of(equipped);
    if candidate_shield.is_some() || equipped_shield.is_some() {
        push_numeric_rows(
            &mut rows,
            candidate_shield,
            equipped_shield,
            &[
                ("Shield", |(capacity, _)| Some(capacity), 0, "", true),
                ("Regen", |(_, regen)| Some(regen), 1, "/s", true),
            ],
        );
        push_numeric_rows(
            &mut rows,
            candidate,
            equipped,
            &[
                ("Upkeep", shield_upkeep, 1, "/s", false),
                ("Regen cost", shield_regen_cost, 1, "/s", false),
                ("Recharge delay", shield_recharge_delay, 1, "s", true),
            ],
        );
    }

    let candidate_reactor = reactor_of(candidate);
    let equipped_reactor = reactor_of(equipped);
    if candidate_reactor.is_some() || equipped_reactor.is_some() {
        push_numeric_rows(
            &mut rows,
            candidate_reactor,
            equipped_reactor,
            &[("Power", |power| Some(power), 0, "/s", true)],
        );
    }

    let candidate_battery = battery_of(candidate);
    let equipped_battery = battery_of(equipped);
    if candidate_battery.is_some() || equipped_battery.is_some() {
        push_numeric_rows(
            &mut rows,
            candidate_battery,
            equipped_battery,
            &[("Battery", |capacity| Some(capacity), 0, "", true)],
        );
    }

    push_text_rows(
        &mut rows,
        candidate,
        equipped,
        &[("Tags", |module| tags_of(Some(module)))],
    );

    let current_build = db.build_ship(&ship.spawn).ok();
    let candidate_build = candidate.and_then(|module| {
        let mut spawn = ship.spawn.clone();
        spawn.loadout.retain(|fitting| fitting.mount != mount.id);
        spawn.loadout.push(MountFitting {
            mount: mount.id.clone(),
            module: module.id.clone(),
            group: None,
            autofire: None,
        });
        db.build_ship(&spawn).ok()
    });
    let current_stats = current_build.as_ref().map(ShipStats::from_build);
    let candidate_stats = candidate_build.as_ref().map(ShipStats::from_build);

    push_section(&mut rows, "PROJECTED SHIP");
    push_numeric_rows(
        &mut rows,
        candidate_stats,
        current_stats,
        &[
            ("Hull", |stats| Some(stats.hull), 0, "", true),
            ("Mass", |stats| Some(stats.mass), 1, "t", false),
            ("Shield", |stats| Some(stats.shield), 0, "", true),
            (
                "Acceleration",
                |stats| Some(stats.accel()),
                1,
                "u/s/s",
                true,
            ),
            (
                "Top speed",
                |stats| Some(finite_or_zero(stats.top_speed())),
                0,
                "u/s",
                true,
            ),
            (
                "Turn rate",
                |stats| Some(stats.turn_rate()),
                2,
                "rad/s",
                true,
            ),
            ("DPS", |stats| Some(stats.dps), 1, "", true),
            ("Reactor", |stats| Some(stats.reactor_output), 1, "/s", true),
            ("Battery", |stats| Some(stats.battery_capacity), 0, "", true),
            (
                "Sustained draw",
                |stats| Some(stats.sustained_draw),
                1,
                "/s",
                false,
            ),
            ("Alpha draw", |stats| Some(stats.alpha_draw), 1, "", false),
        ],
    );
    let candidate_empty = candidate_stats.and_then(|stats| stats.time_to_empty);
    let current_empty = current_stats.and_then(|stats| stats.time_to_empty);
    if candidate_empty.is_some() || current_empty.is_some() {
        push_numeric_rows(
            &mut rows,
            candidate_empty,
            current_empty,
            &[("Time to empty", |seconds| Some(seconds), 1, "s", true)],
        );
    }
    push_numeric_rows(
        &mut rows,
        candidate_stats,
        current_stats,
        &[("Systems", |stats| Some(stats.modules as f32), 0, "", true)],
    );
    // The region this mount plates, as it would be with each module fitted.
    if let Some(region_id) = mount.armor_region.as_deref() {
        let region = |build: Option<&ShipBuild>| {
            build.and_then(|build| {
                build
                    .armor_regions
                    .iter()
                    .find(|region| region.id == region_id)
                    .map(|region| (region.armor, region.health))
            })
        };
        push_numeric_rows(
            &mut rows,
            region(candidate_build.as_ref()),
            region(current_build.as_ref()),
            &[
                ("Region armour", |(armor, _)| Some(armor), 0, "", true),
                ("Region hp", |(_, health)| Some(health), 0, "", true),
            ],
        );
    }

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

type NumericRow<T> = (
    &'static str,
    fn(T) -> Option<f32>,
    usize,
    &'static str,
    bool,
);

type TextRow<T> = (&'static str, fn(T) -> Option<String>);

type WeaponNumericRow = (
    &'static str,
    fn(&WeaponDef, &ContentDb) -> Option<f32>,
    usize,
    &'static str,
    bool,
);

fn push_numeric_rows<T: Copy>(
    rows: &mut Vec<CompareRow>,
    candidate: Option<T>,
    equipped: Option<T>,
    table: &[NumericRow<T>],
) {
    for &(label, getter, precision, unit, higher_is_better) in table {
        push_numeric(
            rows,
            label,
            candidate.and_then(getter),
            equipped.and_then(getter),
            precision,
            unit,
            higher_is_better,
        );
    }
}

fn push_text_rows<T: Copy>(
    rows: &mut Vec<CompareRow>,
    candidate: Option<T>,
    equipped: Option<T>,
    table: &[TextRow<T>],
) {
    for &(label, getter) in table {
        push_text(
            rows,
            label,
            candidate.and_then(getter),
            equipped.and_then(getter),
        );
    }
}

fn push_weapon_numeric_rows(
    rows: &mut Vec<CompareRow>,
    db: &ContentDb,
    candidate: Option<&WeaponDef>,
    equipped: Option<&WeaponDef>,
    table: &[WeaponNumericRow],
) {
    for &(label, getter, precision, unit, higher_is_better) in table {
        push_numeric(
            rows,
            label,
            candidate.and_then(|weapon| getter(weapon, db)),
            equipped.and_then(|weapon| getter(weapon, db)),
            precision,
            unit,
            higher_is_better,
        );
    }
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

pub(super) fn weapon_of<'a>(
    db: &'a ContentDb,
    module: Option<&ModuleDef>,
) -> Option<&'a WeaponDef> {
    let id = module.and_then(|module| module.effect.weapon())?;
    db.weapon(id).map(|weapon| &weapon.def)
}

fn weapon_dps(weapon: &WeaponDef) -> f32 {
    crate::ship::weapon_spec(weapon).sustained_dps()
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
    if let Some(setting) = group_setting(ship, group) {
        return setting.priority;
    }
    db.build_ship(&ship.spawn)
        .map_or(AutofirePriority::Target, |build| {
            crate::ship::group_defaults(&build, group).1
        })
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

fn weapon_impulse(db: &ContentDb, weapon: &WeaponDef) -> f32 {
    db.combat().map_or(1.0, |combat| match weapon.damage_type {
        DamageType::Kinetic => combat.damage_types.kinetic.impulse,
        DamageType::Thermal => combat.damage_types.thermal.impulse,
        DamageType::Explosive => combat.damage_types.explosive.impulse,
        DamageType::Ion => combat.damage_types.ion.impulse,
    })
}

pub(super) fn weapon_range(weapon: &WeaponDef) -> f32 {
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
    weapon.energy.map_or(0.0, |energy| energy.per_shot)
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
