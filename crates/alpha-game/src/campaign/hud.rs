//! The campaign HUD: system name, date, time speed and the controls.

use alpha_campaign::{BodyKind, JumpTarget, Location};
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

pub(super) struct CampaignHudPlugin;

impl Plugin for CampaignHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::Campaign), spawn.after(super::start))
            .add_systems(
                Update,
                update
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            );
    }
}

const HINTS: &str = "WASD fly | RMB move to | E dock | G engage | J jump | wheel zoom | Tab overview | Space pause | 1/2/3 speed | F6 save | Esc leave";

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
                    panel.spawn((
                        label("", kit::size::BODY, crate::render::style::WARNING),
                        WarningText,
                    ));
                });
            root.spawn((
                label(HINTS, kit::size::SMALL, DIM),
                Node {
                    align_self: AlignSelf::Center,
                    ..default()
                },
            ));
        });
}

/// What the player should know about the station in docking range, if any.
fn dock_prompt(campaign: &alpha_campaign::Campaign) -> Option<String> {
    if campaign.is_docked() || campaign.encounter().is_some() {
        return None;
    }
    let id = campaign.station_in_range()?;
    let name = &campaign.here.system.station(id).name;
    let state = campaign.here.economy.station(id);
    Some(if state.abandoned {
        format!("{name} is abandoned.")
    } else if campaign.here.economy.is_open(id) {
        format!("E: dock at {name}")
    } else {
        format!("{name} is hostile; you cannot dock.")
    })
}

/// The fleet the player could engage, if one is in reach.
fn engage_prompt(campaign: &alpha_campaign::Campaign) -> Option<String> {
    let id = campaign.engage_target()?;
    let fleet = campaign.here.fleets.iter().find(|fleet| fleet.id == id)?;
    Some(if campaign.here.economy.is_hostile(&fleet.faction) {
        format!("G: engage {}", fleet.name)
    } else {
        format!(
            "G: engage {} (they are not hostile: it costs standing)",
            fleet.name
        )
    })
}

/// Where J would take the fleet.
fn jump_prompt(campaign: &alpha_campaign::Campaign) -> Option<String> {
    if campaign.is_docked() || campaign.encounter().is_some() {
        return None;
    }
    Some(match campaign.jump_target()? {
        JumpTarget::Out => "J: jump to interstellar space".to_owned(),
        JumpTarget::In(id) => {
            let name = campaign
                .place(Location::System(id))
                .map_or("the system", |state| state.system.name.as_str());
            format!("J: enter {name}")
        }
    })
}

/// On the interstellar map: how long the trip to the system under `cursor`
/// takes now, and when it is shortest.
fn window_readout(campaign: &alpha_campaign::Campaign, cursor: Vec2, reach: f32) -> Option<String> {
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
    let window = campaign.window(id)?;
    Some(if window.wait < 1.0 || window.now - window.best < 0.1 {
        format!("{name}: {:.1} days, as short as it gets", window.now)
    } else {
        format!(
            "{name}: {:.1} days now, {:.1} days if you leave in {:.0} days",
            window.now, window.best, window.wait
        )
    })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // the clock is never negative
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update(
    campaign: Res<ActiveCampaign>,
    notice: Res<CampaignNotice>,
    time: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform, &Projection), With<Camera2d>>,
    mut status: Query<&mut Text, (With<StatusText>, Without<WarningText>, Without<PurseText>)>,
    mut purse: Query<&mut Text, (With<PurseText>, Without<WarningText>, Without<StatusText>)>,
    mut warning: Query<&mut Text, (With<WarningText>, Without<StatusText>, Without<PurseText>)>,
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
    if let Ok(mut text) = warning.single_mut() {
        let beyond = campaign.distance_from_star() > campaign.here.system.edge_radius;
        let readout = match (window.single(), camera.single()) {
            (Ok(window), Ok((camera, transform, projection))) => {
                let scale = match projection {
                    Projection::Orthographic(ortho) => ortho.scale,
                    _ => 1.0,
                };
                cursor_world(window, camera, transform)
                    .and_then(|cursor| window_readout(campaign, cursor, 40.0 * scale))
            }
            _ => None,
        };
        let line = if time.elapsed_secs() < notice.until {
            notice.text.clone()
        } else if let Some(prompt) = dock_prompt(campaign)
            .or_else(|| jump_prompt(campaign))
            .or_else(|| engage_prompt(campaign))
            .or(readout)
        {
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
