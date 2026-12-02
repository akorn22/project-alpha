//! The campaign HUD. Top left, two panels: the world (the date, the time speed
//! and its buttons) and the player (money, hold, fleet state, with room for
//! more). Below them what the player is doing: where the fleet is, the
//! selected target and the buttons that act on it. The system list and the
//! log have their own modules.

use alpha_campaign::{BodyKind, Campaign, Location, Target, TimeSpeed};
use bevy::ecs::system::EntityCommands;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::ActiveCampaign;
use super::battle::CampaignNotice;
use crate::ship::flight::cursor_world;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, VALUE, label};

/// Text sizes of the campaign HUD: smaller than the menus', since it sits over
/// the map all the time.
pub(super) const TEXT: f32 = 11.0;
pub(super) const SMALL: f32 = 9.5;
const TITLE: f32 = 12.0;
/// Width of the HUD column on the left: the panel and the system list under it.
pub(super) const COLUMN: f32 = 240.0;

/// A panel with less padding than the menus' panels.
pub(super) fn panel() -> (Node, BackgroundColor, Outline) {
    let (mut node, background, outline) = kit::panel();
    node.padding = UiRect::all(px(7.0));
    node.row_gap = px(3.0);
    (node, background, outline)
}

/// Anything on the HUD that takes the pointer: the map ignores clicks and the
/// wheel while the pointer is over one.
#[derive(Component)]
pub(super) struct BlocksMap;

/// A clickable button of the HUD.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum HudButton {
    /// Switch flying to the target by itself on or off.
    AutoFlight,
    /// Jump out of the system; shown beyond its shell.
    JumpOut,
    /// Mine the belt the fleet is in; shown inside one.
    Mine,
    /// Look away from the fleet (pan with the middle mouse button).
    FreeCamera,
    /// Open or close the system list.
    List,
    /// Open or close the intel tab of the overworld window.
    Intel,
    /// Open or close its inventory tab.
    Inventory,
    /// Set the speed of time.
    Speed(TimeSpeed),
}

/// A line of text the HUD keeps up to date.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// System, date and time.
    Status,
    /// A row of the player panel, which takes no room when it has no line.
    PlayerRow(usize),
    /// The label and the value of a line of the player panel.
    PlayerLabel(usize),
    Player(usize),
    /// Where the fleet is, in words.
    Region,
    /// The selected target: its name, distance and trip time.
    Target,
    /// A notice, or what is under the pointer on the interstellar map.
    Notice,
    /// The text of a button.
    Button(HudButton),
}

/// Lines in the player panel.
const PLAYER_LINES: usize = 6;

pub(super) struct CampaignHudPlugin;

impl Plugin for CampaignHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::Campaign), spawn.after(super::start))
            .add_systems(
                Update,
                update
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            )
            .add_observer(on_button_click);
    }
}

fn spawn(mut commands: Commands) {
    commands
        .spawn((
            Name::new("campaign hud"),
            Node {
                width: percent(100.0),
                height: percent(100.0),
                padding: UiRect::all(px(10.0)),
                ..default()
            },
            Pickable::IGNORE,
            DespawnOnExit(AppState::Campaign),
        ))
        .with_children(|root| {
            // One column down the left: what is going on, then the system
            // list, all the same width.
            root.spawn((
                Name::new("hud column"),
                Node {
                    width: px(COLUMN),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(6.0),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|column| {
                let (mut node, background, outline) = panel();
                node.row_gap = px(5.0);
                column
                    .spawn((node, background, outline, BlocksMap))
                    .with_children(|panel| {
                        panel.spawn((label("", TITLE, VALUE), Slot::Status));
                        spawn_row(panel, 3.0).with_children(|row| {
                            for speed in [
                                TimeSpeed::Paused,
                                TimeSpeed::X1,
                                TimeSpeed::X10,
                                TimeSpeed::X100,
                            ] {
                                spawn_button(row, HudButton::Speed(speed));
                            }
                        });
                        panel.spawn(kit::divider());
                        // What the fleet has. Fuel and crew get their rows
                        // here once they exist.
                        for index in 0..PLAYER_LINES {
                            panel
                                .spawn((
                                    Node {
                                        width: percent(100.0),
                                        justify_content: JustifyContent::SpaceBetween,
                                        ..default()
                                    },
                                    Slot::PlayerRow(index),
                                    Pickable::IGNORE,
                                ))
                                .with_children(|row| {
                                    row.spawn((label("", TEXT, DIM), Slot::PlayerLabel(index)));
                                    row.spawn((label("", TEXT, VALUE), Slot::Player(index)));
                                });
                        }
                        panel.spawn(kit::divider());
                        // What the fleet is doing: where, towards what, and
                        // the controls.
                        panel.spawn((label("", TEXT, DIM), Slot::Region));
                        panel.spawn((label("", TEXT, VALUE), Slot::Target));
                        spawn_row(panel, 3.0).with_children(|row| {
                            spawn_button(row, HudButton::FreeCamera);
                            spawn_button(row, HudButton::AutoFlight);
                            spawn_button(row, HudButton::JumpOut);
                            spawn_button(row, HudButton::Mine);
                        });
                        spawn_row(panel, 3.0).with_children(|row| {
                            spawn_button(row, HudButton::Intel);
                            spawn_button(row, HudButton::Inventory);
                        });
                        panel.spawn((label("", TEXT, crate::render::style::WARNING), Slot::Notice));
                    });
                super::tracked::spawn(column);
                super::sidebar::spawn(column);
            });
        });
}

/// A full-width row of buttons.
fn spawn_row<'a>(parent: &'a mut ChildSpawnerCommands, gap: f32) -> EntityCommands<'a> {
    parent.spawn((
        Node {
            width: percent(100.0),
            column_gap: px(gap),
            ..default()
        },
        Pickable::IGNORE,
    ))
}

/// A button that shares its row with the others.
pub(super) fn spawn_button(row: &mut ChildSpawnerCommands, button: HudButton) {
    spawn_button_with(
        row,
        button,
        Node {
            flex_grow: 1.0,
            justify_content: JustifyContent::Center,
            padding: UiRect::axes(px(5.0), px(2.0)),
            ..default()
        },
    );
}

/// A button laid out by `node`; it starts hidden, the HUD shows it when it
/// applies.
pub(super) fn spawn_button_with(row: &mut ChildSpawnerCommands, button: HudButton, mut node: Node) {
    node.display = Display::None;
    row.spawn((
        node,
        BackgroundColor(kit::toggle_background(false)),
        Outline::new(px(1.0), px(0.0), kit::toggle_outline(false)),
        button,
        BlocksMap,
    ))
    .with_children(|node| {
        node.spawn((
            label("", TEXT, kit::toggle_text(false)),
            Slot::Button(button),
        ));
    });
}

#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn on_button_click(
    click: On<PointerClick>,
    buttons: Query<&HudButton>,
    mut campaign: Option<ResMut<ActiveCampaign>>,
    mut view: ResMut<super::map::MapView>,
    mut sidebar: ResMut<super::sidebar::Sidebar>,
    mut overworld: ResMut<super::overworld::Overworld>,
    mut resume: ResMut<super::ResumeSpeed>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Ok(button) = buttons.get(click.event_target()) else {
        return;
    };
    let Some(campaign) = campaign.as_mut() else {
        return;
    };
    let campaign = &mut campaign.0;
    match button {
        HudButton::AutoFlight => {
            let on = !campaign.fleet.auto_flight;
            campaign.set_auto_flight(on);
        }
        HudButton::FreeCamera => {
            let on = !view.free();
            view.set_free(on);
        }
        HudButton::List => sidebar.open = !sidebar.open,
        HudButton::Intel => overworld.toggle(super::overworld::Tab::Intel, campaign),
        HudButton::Inventory => overworld.toggle(super::overworld::Tab::Inventory, campaign),
        HudButton::Speed(speed) => {
            if *speed == TimeSpeed::Paused && campaign.speed != TimeSpeed::Paused {
                resume.0 = campaign.speed;
            }
            campaign.speed = *speed;
        }
        HudButton::Mine => super::mining::open(campaign),
        HudButton::JumpOut => {
            if campaign.jump().is_ok() {
                // Entering the state again rebuilds the map for the new place.
                next.set(AppState::Campaign);
            }
        }
    }
}

/// Whether a toggle is on.
fn is_lit(
    button: HudButton,
    campaign: &Campaign,
    view: &super::map::MapView,
    sidebar: &super::sidebar::Sidebar,
) -> bool {
    match button {
        HudButton::AutoFlight => campaign.fleet.auto_flight,
        HudButton::JumpOut | HudButton::Mine | HudButton::Intel | HudButton::Inventory => false,
        HudButton::FreeCamera => view.free(),
        HudButton::List => sidebar.open,
        HudButton::Speed(speed) => campaign.speed == speed,
    }
}

/// The lines of the player panel: a label, its value and the value's colour.
fn player_lines(campaign: &Campaign) -> Vec<(&'static str, String, Color)> {
    let mut lines = vec![
        ("Credits", campaign.player.credits.to_string(), VALUE),
        (
            "Hold",
            format!(
                "{:.0} / {:.0}",
                campaign.cargo_volume(),
                campaign.player.capacity
            ),
            VALUE,
        ),
    ];
    let ships = campaign.ships.len();
    let damaged = campaign
        .ships
        .iter()
        .filter(|ship| ship.condition.is_some())
        .count();
    lines.push(if damaged > 0 {
        (
            "Ships",
            format!("{ships}  ({damaged} damaged)"),
            crate::render::style::WARNING,
        )
    } else {
        ("Ships", ships.to_string(), VALUE)
    });
    if campaign.player.fatigue > 0.05 {
        lines.push((
            "Fatigue",
            format!("{:.1}", campaign.player.fatigue),
            crate::render::style::WARNING,
        ));
    }
    lines
}

/// The selected target as one line: what it is, how far, and how long the
/// flight takes at the current speed.
fn target_line(campaign: &Campaign) -> String {
    let Some(target) = campaign.fleet.target else {
        return String::new();
    };
    let name = match target {
        Target::Point(_) => "Waypoint".to_owned(),
        Target::Station(id) => campaign.here.system.station(id).name.clone(),
        Target::Fleet(id) => campaign
            .here
            .fleets
            .iter()
            .find(|fleet| fleet.id == id)
            .map_or_else(|| "Lost contact".to_owned(), |fleet| fleet.name.clone()),
        Target::System(id) => campaign
            .place(Location::System(id))
            .map_or_else(|| "A system".to_owned(), |state| state.system.name.clone()),
    };
    let Some((position, _)) = campaign.target_position() else {
        return name;
    };
    let distance = position.distance(campaign.fleet.position);
    let days = distance / campaign.cruise_speed();
    let state = if campaign.fleet.auto_flight {
        "flying"
    } else {
        "manual"
    };
    format!("{name}   {distance:.0} units   {days:.1} d   ({state})")
}

/// On the interstellar map: how long the trip to the system under `cursor`
/// takes if the fleet sets out now.
fn trip_readout(campaign: &alpha_campaign::Campaign, cursor: Vec2, reach: f32) -> Option<String> {
    if campaign.location() != Location::Interstellar {
        return None;
    }
    let space = &campaign.here.system;
    let (id, name) = space
        .bodies
        .iter()
        .filter_map(|body| match body.kind {
            BodyKind::StarSystem(id) => {
                let at = space.body_position(body.id, campaign.day).as_vec2();
                Some((id, &body.name, at.distance(cursor)))
            }
            _ => None,
        })
        .filter(|(_, _, distance)| *distance <= reach)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(id, name, _)| (id, name))?;
    Some(format!("{name}: {:.1} days", campaign.trip_days(id)?))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // the clock is never negative
#[allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::too_many_lines
)]
fn update(
    campaign: Res<ActiveCampaign>,
    notice: Res<CampaignNotice>,
    time: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform, &Projection), With<Camera2d>>,
    view: Res<super::map::MapView>,
    sidebar: Res<super::sidebar::Sidebar>,
    mut texts: Query<(&Slot, &mut Text, &mut TextColor, &mut Node), Without<HudButton>>,
    mut rows: Query<(&Slot, &mut Node), (Without<Text>, Without<HudButton>)>,
    mut buttons: Query<(&HudButton, &mut Node, &mut BackgroundColor, &mut Outline), Without<Slot>>,
) {
    let campaign = &campaign.0;
    let whole_days = campaign.day.floor();
    let hour = ((campaign.day - whole_days) * 24.0).floor();
    let status = format!(
        "{} ({})   Day {}  {:02}:00",
        campaign.here.system.name,
        campaign.here.system.well.class.to_uppercase(),
        whole_days as u64,
        hour as u32,
    );
    let player = player_lines(campaign);
    let readout = match (window.single(), camera.single()) {
        (Ok(window), Ok((camera, transform, projection))) => {
            let scale = match projection {
                Projection::Orthographic(ortho) => ortho.scale,
                _ => 1.0,
            };
            cursor_world(window, camera, transform)
                .and_then(|cursor| trip_readout(campaign, cursor, 40.0 * scale))
        }
        _ => None,
    };
    let notice_line = if time.elapsed_secs() < notice.until {
        notice.text.clone()
    } else {
        readout.unwrap_or_default()
    };
    for (slot, mut text, mut color, mut node) in &mut texts {
        let (line, tint) = match *slot {
            Slot::Status => (status.clone(), VALUE),
            Slot::PlayerLabel(index) => (
                player
                    .get(index)
                    .map_or_else(String::new, |(name, _, _)| (*name).to_owned()),
                DIM,
            ),
            Slot::Player(index) => player
                .get(index)
                .map_or((String::new(), VALUE), |(_, value, tint)| {
                    (value.clone(), *tint)
                }),
            Slot::PlayerRow(_) => continue,
            Slot::Region => (campaign.region().to_string(), DIM),
            Slot::Target => (target_line(campaign), VALUE),
            Slot::Notice => (notice_line.clone(), crate::render::style::WARNING),
            Slot::Button(button) => (
                match button {
                    HudButton::AutoFlight if campaign.fleet.auto_flight => "Auto-flight: on",
                    HudButton::AutoFlight => "Auto-flight: off",
                    HudButton::JumpOut => "Jump out (J)",
                    HudButton::Mine => "Mine (M)",
                    HudButton::FreeCamera if view.free() => "Free camera: on",
                    HudButton::FreeCamera => "Free camera: off",
                    HudButton::Intel => "Intel (I)",
                    HudButton::Inventory => "Inventory (C)",
                    HudButton::List if sidebar.open => "<",
                    HudButton::List => ">",
                    HudButton::Speed(TimeSpeed::Paused) => "||",
                    HudButton::Speed(speed) => speed.label(),
                }
                .to_owned(),
                if button == HudButton::List {
                    DIM
                } else {
                    kit::toggle_text(is_lit(button, campaign, &view, &sidebar))
                },
            ),
        };
        if text.0 != line {
            text.0.clone_from(&line);
        }
        if color.0 != tint {
            color.0 = tint;
        }
        // An empty line takes no room.
        let display = if line.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
    }
    for (slot, mut node) in &mut rows {
        if let Slot::PlayerRow(index) = *slot {
            let display = if index < player.len() {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }
    }
    for (button, mut node, mut background, mut outline) in &mut buttons {
        let lit = is_lit(*button, campaign, &view, &sidebar);
        let shown = match *button {
            HudButton::AutoFlight => campaign.fleet.target.is_some(),
            HudButton::JumpOut => campaign.can_jump_out(),
            HudButton::Mine => campaign.can_mine(),
            _ => true,
        };
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
        if *button == HudButton::List {
            // The list's tab has no box of its own.
            background.0 = Color::NONE;
            outline.color = Color::NONE;
        } else {
            background.0 = kit::toggle_background(lit);
            outline.color = kit::toggle_outline(lit);
        }
    }
}
