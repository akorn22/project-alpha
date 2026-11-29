//! The tracked list of the HUD: the jobs the player pinned (from the intel
//! screen), each as its sentence with the stations and fleets it names as
//! links (hover for a card, click to select), its reward and an `x` that
//! unpins it.

use alpha_campaign::contracts::ContractId;
use bevy::prelude::*;

use super::ActiveCampaign;
use super::hud::{self, BlocksMap, SMALL};
use super::links::spawn_job_text;
use crate::state::AppState;
use crate::ui::kit::{DIM, GOOD, label};

#[derive(Component)]
struct TrackedPanel;

#[derive(Component)]
struct TrackedRows;

#[derive(Component)]
struct Unpin(ContractId);

pub(super) struct TrackedPlugin;

impl Plugin for TrackedPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_click).add_systems(
            Update,
            sync.run_if(in_state(AppState::Campaign))
                .run_if(resource_exists::<ActiveCampaign>),
        );
    }
}

/// The panel, in the HUD column. It takes no room until something is pinned.
pub(super) fn spawn(column: &mut ChildSpawnerCommands) {
    let (mut node, background, outline) = hud::panel();
    node.display = Display::None;
    column
        .spawn((node, background, outline, BlocksMap, TrackedPanel))
        .with_children(|panel| {
            panel.spawn(label("Tracked jobs", SMALL, DIM));
            panel.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: px(4.0),
                    ..default()
                },
                TrackedRows,
                Pickable::IGNORE,
            ));
        });
}

/// What the rows show: the pinned jobs, whether each is held, and the place
/// (which decides what can be selected).
#[derive(PartialEq)]
struct Shown {
    jobs: Vec<(ContractId, bool)>,
    place: alpha_campaign::Location,
}

/// Build the rows again when what they show changes.
fn sync(
    mut commands: Commands,
    campaign: Res<ActiveCampaign>,
    mut panel: Query<&mut Node, With<TrackedPanel>>,
    rows: Query<(Entity, Option<&Children>), With<TrackedRows>>,
    mut shown: Local<Option<Shown>>,
) {
    let campaign = &campaign.0;
    let jobs = campaign.pinned_jobs();
    if let Ok(mut node) = panel.single_mut() {
        let display = if jobs.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
    }
    let Ok((container, children)) = rows.single() else {
        return;
    };
    let wanted = Shown {
        jobs: jobs
            .iter()
            .map(|job| {
                (
                    job.id,
                    campaign.contracts().iter().any(|held| held.id == job.id),
                )
            })
            .collect(),
        place: campaign.location(),
    };
    // The HUD is built again when the campaign state is entered again, which
    // leaves the container empty.
    if shown.as_ref() == Some(&wanted) && (jobs.is_empty() || children.is_some()) {
        return;
    }
    commands.entity(container).despawn_children();
    commands.entity(container).with_children(|list| {
        for (job, (_, held)) in jobs.iter().zip(&wanted.jobs) {
            list.spawn((
                Node {
                    width: percent(100.0),
                    align_items: AlignItems::FlexStart,
                    column_gap: px(5.0),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|row| {
                spawn_job_text(row, campaign, job, SMALL);
                let (reward, tint) = if *held {
                    (job.reward, GOOD)
                } else {
                    (job.reward, DIM)
                };
                row.spawn(label(format!("+{reward}"), SMALL, tint));
                row.spawn((
                    Node {
                        padding: UiRect::horizontal(px(3.0)),
                        ..default()
                    },
                    Unpin(job.id),
                    Pickable::default(),
                ))
                .with_child(label("x", SMALL, DIM));
            });
        }
    });
    *shown = Some(wanted);
}

fn on_click(
    click: On<PointerClick>,
    unpins: Query<&Unpin>,
    campaign: Option<ResMut<ActiveCampaign>>,
) {
    // Clicks happen on every screen, not only with a campaign running.
    let (Ok(Unpin(job)), Some(mut campaign)) = (unpins.get(click.event_target()), campaign) else {
        return;
    };
    campaign.0.toggle_pin(*job);
}
