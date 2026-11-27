//! The campaign HUD: system name, date, time speed and the controls.

use bevy::prelude::*;

use super::ActiveCampaign;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, VALUE, label};

#[derive(Component)]
struct StatusText;

#[derive(Component)]
struct WarningText;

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

const HINTS: &str =
    "WASD fly | RMB move to | wheel zoom | Tab overview | Space pause | 1/2/3 speed | Esc leave";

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

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // the clock is never negative
fn update(
    campaign: Res<ActiveCampaign>,
    mut status: Query<&mut Text, (With<StatusText>, Without<WarningText>)>,
    mut warning: Query<&mut Text, (With<WarningText>, Without<StatusText>)>,
) {
    let campaign = &campaign.0;
    let whole_days = campaign.day.floor();
    let hour = ((campaign.day - whole_days) * 24.0).floor();
    if let Ok(mut text) = status.single_mut() {
        let line = format!(
            "{} ({})   Day {}  {:02}:00   {}",
            campaign.system.name,
            campaign.system.well.class.to_uppercase(),
            whole_days as u64,
            hour as u32,
            campaign.speed.label(),
        );
        if text.0 != line {
            text.0 = line;
        }
    }
    if let Ok(mut text) = warning.single_mut() {
        let beyond = campaign.distance_from_star() > campaign.system.edge_radius;
        let line = if beyond {
            "Beyond the system edge. There is nothing out here."
        } else {
            ""
        };
        if text.0 != line {
            text.0 = line.into();
        }
    }
}
