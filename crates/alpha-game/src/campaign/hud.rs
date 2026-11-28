//! The campaign HUD: system name, date, time speed, the selected target and
//! the buttons that act on it.

use alpha_campaign::{BodyKind, Campaign, Location, Target};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::ActiveCampaign;
use super::battle::CampaignNotice;
use crate::ship::flight::cursor_world;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, VALUE, label};

#[derive(Component)]
struct StatusText;

#[derive(Component)]
struct WarningText;

#[derive(Component)]
struct PurseText;

/// The selected target: its name, distance and trip time.
#[derive(Component)]
struct TargetText;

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
    /// Look away from the fleet (pan with the middle mouse button).
    FreeCamera,
    /// Open or close the system list.
    List,
}

#[derive(Component)]
struct ButtonLabel(HudButton);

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
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::SpaceBetween,
                padding: UiRect::all(px(14.0)),
                ..default()
            },
            Pickable::IGNORE,
            DespawnOnExit(AppState::Campaign),
        ))
        .with_children(|root| {
            let (mut node, background, outline) = kit::panel();
            node.align_self = AlignSelf::FlexStart;
            node.row_gap = px(3.0);
            root.spawn((node, background, outline, Pickable::IGNORE))
                .with_children(|panel| {
                    panel.spawn((label("", kit::size::BODY + 3.0, VALUE), StatusText));
                    panel.spawn((label("", kit::size::BODY, DIM), PurseText));
                    panel.spawn((label("", kit::size::BODY, VALUE), TargetText));
                    panel
                        .spawn(Node {
                            column_gap: px(6.0),
                            ..default()
                        })
                        .with_children(|row| {
                            spawn_button(row, HudButton::List);
                            spawn_button(row, HudButton::FreeCamera);
                            spawn_button(row, HudButton::AutoFlight);
                            spawn_button(row, HudButton::JumpOut);
                        });
                    panel.spawn((
                        label("", kit::size::BODY, crate::render::style::WARNING),
                        WarningText,
                    ));
                });
            super::sidebar::spawn(root);
        });
}

fn spawn_button(row: &mut ChildSpawnerCommands, button: HudButton) {
    row.spawn((
        Node {
            padding: UiRect::axes(px(9.0), px(5.0)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(kit::button_background(false, false)),
        Outline::new(px(1.0), px(0.0), kit::button_outline(false, false)),
        button,
        BlocksMap,
    ))
    .with_children(|node| {
        node.spawn((label("", kit::size::BODY, VALUE), ButtonLabel(button)));
    });
}

#[allow(clippy::needless_pass_by_value)]
fn on_button_click(
    click: On<PointerClick>,
    buttons: Query<&HudButton>,
    mut campaign: Option<ResMut<ActiveCampaign>>,
    mut view: ResMut<super::map::MapView>,
    mut sidebar: ResMut<super::sidebar::Sidebar>,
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
        HudButton::JumpOut => {
            if campaign.jump().is_ok() {
                // Entering the state again rebuilds the map for the new place.
                next.set(AppState::Campaign);
            }
        }
    }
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
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update(
    campaign: Res<ActiveCampaign>,
    notice: Res<CampaignNotice>,
    time: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform, &Projection), With<Camera2d>>,
    mut status: Query<
        &mut Text,
        (
            With<StatusText>,
            Without<WarningText>,
            Without<PurseText>,
            Without<ButtonLabel>,
        ),
    >,
    mut purse: Query<
        &mut Text,
        (
            With<PurseText>,
            Without<WarningText>,
            Without<StatusText>,
            Without<ButtonLabel>,
        ),
    >,
    mut warning: Query<
        &mut Text,
        (
            With<WarningText>,
            Without<StatusText>,
            Without<PurseText>,
            Without<ButtonLabel>,
        ),
    >,
    mut target_text: Query<
        &mut Text,
        (
            With<TargetText>,
            Without<WarningText>,
            Without<StatusText>,
            Without<PurseText>,
            Without<ButtonLabel>,
        ),
    >,
    view: Res<super::map::MapView>,
    sidebar: Res<super::sidebar::Sidebar>,
    mut buttons: Query<(&HudButton, &mut Node, &mut BackgroundColor, &mut Outline)>,
    mut button_labels: Query<(&ButtonLabel, &mut Text)>,
) {
    let campaign = &campaign.0;
    let whole_days = campaign.day.floor();
    let hour = ((campaign.day - whole_days) * 24.0).floor();
    if let Ok(mut text) = status.single_mut() {
        let line = format!(
            "{} ({})   Day {}  {:02}:00   {}",
            campaign.here.system.name,
            campaign.here.system.well.class.to_uppercase(),
            whole_days as u64,
            hour as u32,
            campaign.speed.label(),
        );
        if text.0 != line {
            text.0 = line;
        }
    }
    if let Ok(mut text) = purse.single_mut() {
        let line = format!(
            "Credits {}   Hold {:.0}/{:.0}",
            campaign.player.credits,
            campaign.cargo_volume(),
            campaign.player.capacity
        );
        if text.0 != line {
            text.0 = line;
        }
    }
    if let Ok(mut text) = target_text.single_mut() {
        let line = target_line(campaign);
        if text.0 != line {
            text.0 = line;
        }
    }
    for (button, mut node, mut background, mut outline) in &mut buttons {
        let (shown, lit) = match button {
            HudButton::AutoFlight => (campaign.fleet.target.is_some(), campaign.fleet.auto_flight),
            HudButton::JumpOut => (campaign.can_jump_out(), false),
            HudButton::FreeCamera => (true, view.free()),
            HudButton::List => (true, sidebar.open),
        };
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
        background.0 = kit::button_background(lit, lit);
        outline.color = kit::button_outline(lit, lit);
    }
    for (button, mut text) in &mut button_labels {
        let line = match button.0 {
            HudButton::AutoFlight if campaign.fleet.auto_flight => "Auto-flight: on",
            HudButton::AutoFlight => "Auto-flight: off",
            HudButton::JumpOut => "Jump out (J)",
            HudButton::FreeCamera if view.free() => "Free camera: on",
            HudButton::FreeCamera => "Free camera: off",
            HudButton::List if sidebar.open => "List (L): on",
            HudButton::List => "List (L): off",
        };
        if text.0 != line {
            line.clone_into(&mut text.0);
        }
    }
    if let Ok(mut text) = warning.single_mut() {
        let beyond = campaign.distance_from_star() > campaign.here.system.edge_radius;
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
        let line = if time.elapsed_secs() < notice.until {
            notice.text.clone()
        } else if let Some(prompt) = readout {
            prompt
        } else if beyond {
            "Beyond the edge of the galaxy. There is nothing out here.".to_owned()
        } else {
            String::new()
        };
        if text.0 != line {
            text.0 = line;
        }
    }
}
