//! The campaign HUD: system name, date, time speed and the controls.

use bevy::prelude::*;

use super::ActiveCampaign;
use super::battle::CampaignNotice;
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

const HINTS: &str = "WASD fly | RMB move to | E dock | G engage | wheel zoom | Tab overview | Space pause | 1/2/3 speed | F6 save | Esc leave";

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

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // the clock is never negative
#[allow(clippy::type_complexity)]
fn update(
    campaign: Res<ActiveCampaign>,
    notice: Res<CampaignNotice>,
    time: Res<Time<Real>>,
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
        let line = if time.elapsed_secs() < notice.until {
            notice.text.clone()
        } else if let Some(prompt) = dock_prompt(campaign).or_else(|| engage_prompt(campaign)) {
            prompt
        } else if beyond {
            "Beyond the system edge. There is nothing out here.".to_owned()
        } else {
            String::new()
        };
        if text.0 != line {
            text.0 = line;
        }
    }
}
