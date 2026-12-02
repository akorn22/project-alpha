//! The screens that open an encounter: the pre-battle screen (both fleets as
//! ship rows with icons and damage bars, the player choosing who takes part,
//! then the fight, a flight or, for an attack the player started, calling it
//! off) and the widgets it shares with the hail screen.

use alpha_campaign::{EncounterState, FightStart, HailOption, Side, Status};
use alpha_content::defs::{ShipCondition, ShipSpawn};
use bevy::prelude::*;
use std::fmt::Write as _;

use super::ActiveCampaign;
use super::battle::CampaignBattle;
use crate::content::GameContent;
use crate::render::hull_icon::hull_icon;
use crate::render::style;
use crate::state::AppState;
use crate::ui::kit::{self, BAD, DIM, GOOD, VALUE, label};

/// What the encounter's other fleet said when it hailed, kept for the
/// pre-battle screen.
#[derive(Resource, Default)]
pub(super) struct HailWords(pub String);

/// A button of an encounter screen.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    Fight,
    Flee,
    CallOff,
    Continue,
    Hail(HailOption),
    /// Start the mining run that is ready.
    StartRun,
    /// Call off the mining run that is ready.
    CancelRun,
}

/// The button the player clicked, for the screen's input system to act on.
#[derive(Resource, Default)]
pub(super) struct Requested(pub Option<Action>);

#[derive(Component)]
struct ButtonLook {
    primary: bool,
}

/// A button: `text`, drawn solid when `primary`.
pub(super) fn action_button(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    primary: bool,
    action: Action,
) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(14.0), px(8.0)),
                flex_grow: 1.0,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(kit::button_background(primary, false)),
            Outline::new(px(1.0), px(0.0), kit::button_outline(primary, false)),
            ButtonLook { primary },
            action,
            Pickable::default(),
        ))
        .with_child(label(text, kit::size::BODY + 1.0, VALUE));
}

fn on_action_click(
    click: On<PointerClick>,
    actions: Query<&Action>,
    mut requested: ResMut<Requested>,
) {
    if let Ok(action) = actions.get(click.event_target()) {
        requested.0 = Some(*action);
    }
}

fn on_button_hover(
    over: On<PointerOver>,
    mut buttons: Query<(&ButtonLook, &mut BackgroundColor, &mut Outline)>,
) {
    if let Ok((look, mut background, mut outline)) = buttons.get_mut(over.event_target()) {
        background.0 = kit::button_background(look.primary, true);
        outline.color = kit::button_outline(look.primary, true);
    }
}

fn on_button_leave(
    out: On<PointerOut>,
    mut buttons: Query<(&ButtonLook, &mut BackgroundColor, &mut Outline)>,
) {
    if let Ok((look, mut background, mut outline)) = buttons.get_mut(out.event_target()) {
        background.0 = kit::button_background(look.primary, false);
        outline.color = kit::button_outline(look.primary, false);
    }
}

/// A ship of a fleet that can be clicked to take part or sit out.
#[derive(Component)]
pub(super) struct ShipRow(pub usize);

/// One ship as a row: its icon, name, hull, damage bar and a tag.
pub(super) fn ship_row(
    parent: &mut ChildSpawnerCommands,
    images: &mut Assets<Image>,
    content: &GameContent,
    ship: &ShipSpawn,
    status: Status,
    enemy: bool,
    selected: Option<(usize, bool)>,
) {
    ship_row_tagged(parent, images, content, ship, status, enemy, selected, true);
}

/// As [`ship_row`], with the tag on the right (takes part, reserve, lost) only
/// when `tag` is set.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
pub(super) fn ship_row_tagged(
    parent: &mut ChildSpawnerCommands,
    images: &mut Assets<Image>,
    content: &GameContent,
    ship: &ShipSpawn,
    status: Status,
    enemy: bool,
    selected: Option<(usize, bool)>,
    tag: bool,
) {
    let def = content.db().ship(&ship.ship);
    let hull = def.map_or_else(|| ship.ship.to_string(), |def| def.name.clone());
    let name = ship.name.clone().unwrap_or_else(|| hull.clone());
    let tint = match (status, enemy) {
        (Status::Destroyed, _) => Color::srgb(0.3, 0.33, 0.37),
        (Status::Reserve, _) => Color::srgb(0.45, 0.55, 0.65),
        (_, true) => style::WARNING,
        (_, false) => style::ACCENT,
    };
    let (tag_text, tag_color) = match status {
        Status::Deployed => ("takes part", if enemy { style::WARNING } else { GOOD }),
        Status::Reserve => ("reserve", DIM),
        Status::Destroyed => ("lost", BAD),
    };
    let damage = ship
        .condition
        .as_ref()
        .map_or(0.0, ShipCondition::hull_damage);
    let bar = match damage {
        d if d < 0.3 => GOOD,
        d if d < 0.65 => style::WARNING,
        _ => style::DANGER,
    };
    let mut row = parent.spawn((
        Node {
            width: percent(100.0),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            column_gap: px(10.0),
            padding: UiRect::axes(px(8.0), px(5.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(
            0.08,
            0.13,
            0.19,
            if selected.is_some() { 0.7 } else { 0.0 },
        )),
        Outline::new(
            px(1.0),
            px(0.0),
            match selected {
                Some((_, true)) => kit::button_outline(true, true),
                _ => Color::NONE,
            },
        ),
        Pickable::default(),
    ));
    if let Some((index, _)) = selected {
        row.insert(ShipRow(index));
    }
    row.with_children(|row| {
        let icon = def.map(|def| images.add(hull_icon(def, tint, 48)));
        row.spawn((
            Node {
                width: px(40.0),
                height: px(40.0),
                flex_shrink: 0.0,
                ..default()
            },
            ImageNode::new(icon.unwrap_or_default()),
            Pickable::IGNORE,
        ));
        row.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: px(0.0),
                row_gap: px(2.0),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|text| {
            text.spawn((
                Node {
                    justify_content: JustifyContent::SpaceBetween,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|line| {
                let name_color = if status == Status::Destroyed {
                    DIM
                } else {
                    VALUE
                };
                line.spawn(label(name, kit::size::BODY, name_color));
                if tag {
                    line.spawn(label(tag_text, kit::size::SMALL, tag_color));
                }
            });
            let state = if status == Status::Destroyed {
                hull
            } else {
                format!("{hull}  |  {}", damage_summary(ship.condition.as_ref()))
            };
            text.spawn(label(state, kit::size::SMALL, DIM));
            if status != Status::Destroyed {
                kit::bar(text, 1.0 - damage, bar);
            }
        });
    });
}

/// The panel every encounter screen sits in, over a veil.
pub(super) fn screen_root(commands: &mut Commands, name: &'static str) -> Entity {
    commands
        .spawn((
            Name::new(name),
            Node {
                width: percent(100.0),
                height: percent(100.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
            DespawnOnExit(AppState::Campaign),
        ))
        .id()
}

pub(super) fn screen_panel() -> (Node, BackgroundColor, Outline) {
    let (mut node, background, outline) = kit::panel();
    node.row_gap = px(8.0);
    node.min_width = px(760.0);
    node.max_width = percent(96.0);
    node.max_height = percent(94.0);
    node.padding = UiRect::all(px(18.0));
    (node, background, outline)
}

/// The faction's name and the player's standing with it, e.g. `Corsairs, standing
/// -50 (hostile)`.
pub(super) fn faction_line(
    campaign: &alpha_campaign::Campaign,
    content: &GameContent,
    fleet: &alpha_campaign::NpcFleet,
) -> String {
    let faction = content
        .db()
        .faction(&fleet.faction)
        .map_or("unknown", |faction| faction.name.as_str());
    format!(
        "{faction}  |  {}",
        super::standing_text(campaign, &fleet.faction)
    )
}

/// What the screen showed last, so it is only built again when that changes.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    player: Vec<Status>,
    enemy: Vec<Status>,
    selected: usize,
    message: String,
    flee: Option<u32>,
    rounds: u32,
    words: String,
}

#[derive(Resource, Default)]
struct Screen {
    selected: usize,
    message: String,
    shown: Option<Shown>,
}

#[derive(Component)]
struct Root;

pub(super) struct PreBattlePlugin;

impl Plugin for PreBattlePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Screen>()
            .init_resource::<Requested>()
            .init_resource::<HailWords>()
            .add_observer(on_action_click)
            .add_observer(on_button_hover)
            .add_observer(on_button_leave)
            .add_observer(on_ship_click)
            .add_systems(
                Update,
                (screen_input, sync_screen)
                    .chain()
                    .after(super::input)
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            );
    }
}

fn on_ship_click(
    click: On<PointerClick>,
    rows: Query<&ShipRow>,
    mut screen: ResMut<Screen>,
    // Observers see clicks on every screen, outside a campaign too.
    campaign: Option<ResMut<ActiveCampaign>>,
) {
    let (Ok(row), Some(mut campaign)) = (rows.get(click.event_target()), campaign) else {
        return;
    };
    screen.selected = row.0;
    if let Some(encounter) = campaign.0.pre_battle() {
        toggle(encounter, row.0, &mut screen);
    }
}

fn toggle(
    encounter: &mut alpha_campaign::Encounter<alpha_campaign::PreBattle>,
    index: usize,
    screen: &mut Screen,
) {
    let deployed = encounter.player().get(index) == Some(&Status::Deployed);
    if !encounter.set_deployed(index, !deployed) {
        "That ship is lost.".clone_into(&mut screen.message);
    }
}

#[allow(clippy::too_many_arguments)]
fn screen_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut requested: ResMut<Requested>,
    mut commands: Commands,
    mut campaign: ResMut<ActiveCampaign>,
    content: Res<GameContent>,
    mut screen: ResMut<Screen>,
    mut report: ResMut<super::report::Report>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(encounter) = campaign.0.pre_battle() else {
        return;
    };
    let action = match requested.0 {
        Some(action @ (Action::Fight | Action::Flee | Action::CallOff)) => {
            requested.0.take().map(|_| action)
        }
        _ => None,
    };
    let len = encounter.player().len();
    if keys.just_pressed(KeyCode::ArrowUp) {
        screen.selected = (screen.selected + len - 1) % len;
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        screen.selected = (screen.selected + 1) % len;
    }
    screen.selected = screen.selected.min(len - 1);
    if keys.just_pressed(KeyCode::Space) {
        let index = screen.selected;
        toggle(encounter, index, &mut screen);
    }
    let call_off = keys.just_pressed(KeyCode::Escape) || action == Some(Action::CallOff);
    if call_off && encounter.can_withdraw() {
        if let Some(after) = campaign.0.withdraw(content.db()) {
            report.open(&mut campaign.0, "You called off the attack.", after);
        }
        return;
    }
    let start = if keys.just_pressed(KeyCode::Enter) || action == Some(Action::Fight) {
        let start = campaign.0.fight(content.db());
        if start.is_none() {
            "Send at least one ship.".clone_into(&mut screen.message);
        }
        start
    } else if keys.just_pressed(KeyCode::KeyF) || action == Some(Action::Flee) {
        campaign.0.flee(content.db())
    } else {
        None
    };
    begin(start, &mut commands, &mut campaign, &mut report, &mut next);
}

/// Act on how leaving a phase turned out: a round in the arena, or a flight.
pub(super) fn begin(
    start: Option<FightStart>,
    commands: &mut Commands,
    campaign: &mut ActiveCampaign,
    report: &mut super::report::Report,
    next: &mut NextState<AppState>,
) {
    match start {
        Some(FightStart::Round(scenario)) => {
            let breakaway = campaign
                .0
                .round()
                .and_then(alpha_campaign::Encounter::breakaway);
            info!(scenario = %scenario.id, ?breakaway, "round starts");
            commands.insert_resource(CampaignBattle {
                scenario: *scenario,
                breakaway,
            });
            next.set(AppState::Combat);
        }
        Some(FightStart::Escaped { by, after }) => {
            let lead = match by {
                Side::Player => "You got away.",
                Side::Enemy => "They got away.",
            };
            report.open(&mut campaign.0, lead, after);
        }
        None => {}
    }
}

/// Build the screen when the fleet enters pre-battle, build it again when what
/// it shows changes, and take it down when the phase ends.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn sync_screen(
    mut commands: Commands,
    campaign: Res<ActiveCampaign>,
    content: Res<GameContent>,
    mut images: ResMut<Assets<Image>>,
    mut screen: ResMut<Screen>,
    mut words: ResMut<HailWords>,
    existing: Query<Entity, With<Root>>,
) {
    let campaign = &campaign.0;
    let Some(EncounterState::PreBattle(encounter)) = campaign.encounter() else {
        for root in &existing {
            commands.entity(root).despawn();
        }
        *screen = Screen::default();
        if campaign.encounter().is_none() {
            words.0.clear();
        }
        return;
    };
    let Some(enemy) = campaign
        .here
        .fleets
        .iter()
        .find(|f| f.id == encounter.fleet())
    else {
        return;
    };
    let wanted = Shown {
        player: encounter.player().to_vec(),
        enemy: encounter.enemy().to_vec(),
        selected: screen.selected,
        message: screen.message.clone(),
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        flee: campaign
            .flee_chance(content.db(), Side::Player)
            .map(|chance| (chance * 100.0).round() as u32),
        rounds: encounter.rounds(),
        words: words.0.clone(),
    };
    if screen.shown.as_ref() == Some(&wanted) && !existing.is_empty() {
        return;
    }
    for root in &existing {
        commands.entity(root).despawn();
    }
    let root = screen_root(&mut commands, "pre-battle screen");
    commands.entity(root).insert(Root);
    commands.entity(root).with_children(|root| {
        let (node, background, outline) = screen_panel();
        root.spawn((node, background, outline))
            .with_children(|panel| {
                let who = if encounter.player_attacked() {
                    format!("You engage {}", enemy.name)
                } else {
                    format!("{} attacks you", enemy.name)
                };
                let title = if encounter.rounds() == 0 {
                    who
                } else {
                    format!("{who}   after round {}", encounter.rounds())
                };
                panel.spawn(label(title, kit::size::TITLE, VALUE));
                panel.spawn(label(
                    faction_line(campaign, &content, enemy),
                    kit::size::SMALL,
                    DIM,
                ));
                if encounter.rounds() == 0 && !wanted.words.is_empty() {
                    panel.spawn(label(
                        format!("\"{}\"", wanted.words),
                        kit::size::BODY,
                        style::TEXT,
                    ));
                }
                panel.spawn(kit::divider());
                panel
                    .spawn(Node {
                        column_gap: px(18.0),
                        align_items: AlignItems::FlexStart,
                        ..default()
                    })
                    .with_children(|columns| {
                        let column = |columns: &mut ChildSpawnerCommands| {
                            columns
                                .spawn((Node {
                                    flex_direction: FlexDirection::Column,
                                    flex_grow: 1.0,
                                    flex_basis: px(0.0),
                                    row_gap: px(4.0),
                                    ..default()
                                },))
                                .id()
                        };
                        let left = column(columns);
                        let right = column(columns);
                        let fatigue = |side: Side| {
                            let level = campaign.fatigue(side);
                            if level >= 0.05 {
                                format!("   fatigue {level:.1}")
                            } else {
                                String::new()
                            }
                        };
                        columns.commands().entity(left).with_children(|list| {
                            list.spawn(label(
                                format!("Your fleet{}", fatigue(Side::Player)),
                                kit::size::HEADING,
                                style::ACCENT,
                            ));
                            for (index, (ship, status)) in
                                campaign.ships.iter().zip(encounter.player()).enumerate()
                            {
                                ship_row(
                                    list,
                                    &mut images,
                                    &content,
                                    ship,
                                    *status,
                                    false,
                                    Some((index, index == wanted.selected)),
                                );
                            }
                        });
                        columns.commands().entity(right).with_children(|list| {
                            list.spawn(label(
                                format!("{}{}", enemy.name, fatigue(Side::Enemy)),
                                kit::size::HEADING,
                                style::WARNING,
                            ));
                            for (ship, status) in enemy.ships.iter().zip(encounter.enemy()) {
                                ship_row(list, &mut images, &content, ship, *status, true, None);
                            }
                        });
                    });
                panel.spawn(kit::divider());
                if !wanted.message.is_empty() {
                    panel.spawn(label(
                        wanted.message.clone(),
                        kit::size::BODY,
                        style::WARNING,
                    ));
                }
                panel
                    .spawn(Node {
                        column_gap: px(8.0),
                        ..default()
                    })
                    .with_children(|buttons| {
                        action_button(buttons, "Fight  (Enter)", true, Action::Fight);
                        if let Some(chance) = wanted.flee {
                            action_button(
                                buttons,
                                &format!("Flee {chance}%  (F)"),
                                false,
                                Action::Flee,
                            );
                        }
                        if encounter.can_withdraw() {
                            action_button(buttons, "Call off  (Esc)", false, Action::CallOff);
                        }
                    });
                panel.spawn(label(
                    "Up/Down or click a ship, Space to take part or sit out",
                    kit::size::SMALL,
                    DIM,
                ));
            });
    });
    screen.shown = Some(wanted);
}

/// A short account of a ship's damage.
pub(super) fn damage_summary(condition: Option<&ShipCondition>) -> String {
    let Some(condition) = condition else {
        return "undamaged".to_owned();
    };
    let down = condition
        .modules
        .iter()
        .filter(|module| module.offline)
        .count();
    let mut text = format!(
        "hull {:.0}% damaged, {} module(s) damaged",
        condition.hull_damage() * 100.0,
        condition.modules.len()
    );
    if down > 0 {
        let _ = write!(text, ", {down} down");
    }
    text
}
