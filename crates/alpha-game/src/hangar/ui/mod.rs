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
//!
//! Screen parts:
//! * [`fleet`] — the fleet list on the left.
//! * [`stats`] — the selected ship's header, statistics cards and tooltip.
//! * [`drawer`] — the component picker and its comparison table.
//! * [`groups`] — the fire groups panel.
//! * [`confirmation`] — the reset confirmation dialog.
//! * [`input`] — clicks, hover and the keyboard.
//! * [`compare`] — the rows of the side-by-side comparison.
//! * [`values`] — reading numbers out of content definitions.
//! * [`widgets`] — the shared labels, panels, buttons and colours.

use alpha_content::defs::{
    AutofirePriority, DamageProfileDef, DamageType, ModuleDef, ModuleKind, MountDef, MountFitting,
    MountKind, ProjectileKind, UtilityEffect, WeaponDef,
};
use alpha_content::id::ModuleId;
use alpha_content::{ContentDb, ShipBuild};
use bevy::prelude::*;
use bevy::ui_widgets::ScrollArea;

use super::refit::{
    FleetRefit, RefitShip, ShipStats, loadout_differs, loadout_module, visible_modules,
};
use super::scene::{CLICK_SLOP, HangarView, Slot};
use super::{HangarExit, RefitMode};
use crate::campaign::ActiveCampaign;
use crate::content::GameContent;
use crate::ship::{group_color, priority_label};
use crate::state::{AppState, Paused};
use crate::ui::menu::SelectedScenario;

mod compare;
mod confirmation;
mod drawer;
mod fits;
mod fleet;
mod groups;
mod input;
mod legend;
mod stats;
mod values;
pub(crate) use values::module_summary;
mod widgets;

use confirmation::sync_confirmation;
use drawer::{sync_overlay, update_module_rows};
use fleet::{spawn_fleet_panel, update_fleet_rows};
use groups::sync_groups_overlay;
use input::{
    apply_selection_action, on_hangar_click, on_hangar_out, on_hangar_over, update_buttons,
    update_socket_tooltip,
};
use legend::{spawn_legend, update_legend};
use stats::{StatsKey, spawn_side_panel, sync_stats, update_panels};
use widgets::{DIM, VALUE, button_background, button_outline, label, spawn_action};

pub(crate) use values::{weapon_of, weapon_range};

pub(super) struct HangarUiPlugin;

impl Plugin for HangarUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HangarUi>()
            .init_resource::<fits::FitsUi>()
            .add_systems(OnEnter(AppState::Hangar), setup_hangar)
            .add_systems(
                Update,
                (
                    hangar_keys,
                    fits::update,
                    fits::sync_overlay,
                    sync_overlay,
                    sync_groups_overlay,
                    sync_confirmation,
                    update_fleet_rows,
                    update_module_rows,
                    update_buttons,
                    update_panels,
                    sync_stats,
                    update_socket_tooltip,
                    update_legend,
                )
                    .chain()
                    .run_if(in_state(AppState::Hangar)),
            )
            .add_observer(on_hangar_click)
            .add_observer(fits::on_click)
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
            RefitLayer::Engines => kind == MountKind::Thruster,
            RefitLayer::Systems => kind == MountKind::System,
        }
    }
}

#[derive(Resource, Default)]
#[allow(clippy::struct_excessive_bools)]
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
    /// The legend card is showing.
    legend_open: bool,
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
    Legend,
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
    mut images: ResMut<Assets<Image>>,
    mode: Res<RefitMode>,
    campaign: Option<Res<ActiveCampaign>>,
) {
    paused.0 = false;
    virtual_time.unpause();

    let Some(content) = content else {
        next.set(AppState::MainMenu);
        return;
    };
    let db = content.db();
    if *mode == RefitMode::Campaign {
        let Some(campaign) = campaign else {
            next.set(AppState::MainMenu);
            return;
        };
        let campaign = &campaign.0;
        *refit = FleetRefit::from_campaign(
            db,
            &campaign.ships,
            &campaign.player.modules,
            campaign.cargo_volume(),
        );
    } else {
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
    }
    *ui = HangarUi::default();
    commands.insert_resource(fits::FitsUi::default());
    // One small hull icon per ship of the fleet.
    let icons: Vec<Handle<Image>> = refit
        .ships
        .iter()
        .map(|ship| {
            let icon = db.ship(&ship.spawn.ship).map(|hull| {
                let faction = db.faction_color(ship.spawn.faction.as_ref());
                let color = Color::srgb_u8(faction[0], faction[1], faction[2]);
                crate::render::hull_icon::hull_icon(hull, color, 48)
            });
            images.add(icon.unwrap_or_default())
        })
        .collect();
    spawn_hangar_ui(&mut commands, &refit, &icons);
}

fn spawn_hangar_ui(commands: &mut Commands, refit: &FleetRefit, icons: &[Handle<Image>]) {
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
            spawn_fleet_panel(root, refit, icons);
            spawn_side_panel(root);
            spawn_action_bar(
                root,
                if refit.inventory.is_some() {
                    "DONE"
                } else {
                    "FINISH"
                },
            );
            spawn_legend(root, ACTION_BAR_HEIGHT + 28.0);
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
fn spawn_action_bar(parent: &mut ChildSpawnerCommands, finish_label: &str) {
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
            spawn_action(bar, "LEGEND", HangarAction::Legend, false);
            fits::spawn_fits_button(bar);
            spawn_action(bar, "FIRE GROUPS", HangarAction::OpenGroups, false);
            spawn_action(bar, finish_label, HangarAction::Finish, true);
        });
}

// --------------------------------------------------------------------------
// Keyboard
// --------------------------------------------------------------------------

fn hangar_keys(
    keys: Res<ButtonInput<KeyCode>>,
    content: Option<Res<GameContent>>,
    mut refit: ResMut<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    mut exit: HangarExit,
    fits: Res<fits::FitsUi>,
) {
    // The fits panel is typed into; it handles its own keys.
    if fits.is_open() {
        return;
    }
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
            exit.back();
        }
        return;
    }
    if keys.just_pressed(KeyCode::KeyI) {
        ui.legend_open = !ui.legend_open;
    }
    if keys.just_pressed(KeyCode::KeyL)
        && ui.selection.is_none()
        && ui.confirmation.is_none()
        && !ui.groups_open
    {
        exit.finish(&refit, content.as_deref().map(GameContent::db));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_content::defs::MountKind;

    #[test]
    fn layer_filter_matches_the_expected_mount_kinds() {
        assert!(RefitLayer::All.matches(MountKind::Weapon));
        assert!(RefitLayer::All.matches(MountKind::Thruster));
        assert!(RefitLayer::Weapons.matches(MountKind::Weapon));
        assert!(!RefitLayer::Weapons.matches(MountKind::Thruster));
        assert!(RefitLayer::Engines.matches(MountKind::Thruster));
        assert!(RefitLayer::Armour.matches(MountKind::Armor));
        assert!(RefitLayer::Systems.matches(MountKind::System));
        assert!(!RefitLayer::Systems.matches(MountKind::Weapon));
    }
}
