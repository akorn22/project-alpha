//! The intel tab of the overworld window: what the player knows, which for now
//! is the jobs held and the offers seen on station boards. A job reads as a
//! sentence whose stations and fleets are links (hover for a card, click to
//! select, which closes the window), and a job can be pinned to the HUD's
//! tracked list.

use alpha_campaign::contracts::{Contract, ContractId};
use alpha_campaign::{Campaign, Location};
use bevy::prelude::*;

use super::ActiveCampaign;
use super::links::spawn_job_text;
use super::overworld::{Overworld, Tab};
use crate::ui::kit::{self, BAD, DIM, GOOD, label};

/// Offers shown at most; the rest are counted.
const MAX_OFFERS: usize = 10;

/// The pin toggle of a job.
#[derive(Component)]
struct PinButton(ContractId);

/// What the screen shows, to build it again only when that changes.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct View {
    /// The jobs, each with whether it is pinned.
    held: Vec<(ContractId, bool)>,
    offers: Vec<(ContractId, bool)>,
    more: usize,
    /// The place decides which links can be selected.
    place: Location,
}

pub(super) struct IntelPlugin;

impl Plugin for IntelPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_click);
    }
}

pub(super) fn view_of(campaign: &Campaign) -> View {
    let pinned = |job: &Contract| (job.id, campaign.is_pinned(job.id));
    let offers = campaign.offers_seen();
    View {
        held: campaign.contracts().iter().map(pinned).collect(),
        offers: offers
            .iter()
            .take(MAX_OFFERS)
            .map(|job| pinned(job))
            .collect(),
        more: offers.len().saturating_sub(MAX_OFFERS),
        place: campaign.location(),
    }
}

/// The tab's content, below the window's tab strip.
pub(super) fn content(panel: &mut ChildSpawnerCommands, campaign: &Campaign, view: &View) {
    panel.spawn(label(
        "Jobs you hold and the offers you have seen. Click a place to select it, pin a job to track it.",
        kit::size::SMALL,
        DIM,
    ));
    section(panel, campaign, "Jobs held", &view.held, "No jobs held.");
    panel.spawn(kit::divider());
    section(
        panel,
        campaign,
        "Offers seen",
        &view.offers,
        "No offers seen yet. Dock at a station to read its board.",
    );
    if view.more > 0 {
        panel.spawn(label(
            format!("...and {} more", view.more),
            kit::size::SMALL,
            DIM,
        ));
    }
}

fn section(
    panel: &mut ChildSpawnerCommands,
    campaign: &Campaign,
    title: &str,
    jobs: &[(ContractId, bool)],
    none: &str,
) {
    panel.spawn(label(title, kit::size::HEADING, kit::ACCENT));
    if jobs.is_empty() {
        panel.spawn(label(none, kit::size::BODY, DIM));
    }
    for (id, pinned) in jobs {
        let Some(job) = campaign.job(*id) else {
            continue;
        };
        panel
            .spawn(Node {
                align_items: AlignItems::FlexStart,
                column_gap: px(10.0),
                padding: UiRect::vertical(px(3.0)),
                ..default()
            })
            .with_children(|entry| {
                spawn_job_text(entry, campaign, job, kit::size::BODY);
                entry.spawn(label(format!("+{} cr", job.reward), kit::size::BODY, GOOD));
                entry
                    .spawn((
                        Node {
                            padding: UiRect::axes(px(7.0), px(2.0)),
                            ..default()
                        },
                        BackgroundColor(kit::toggle_background(*pinned)),
                        Outline::new(px(1.0), px(0.0), kit::toggle_outline(*pinned)),
                        PinButton(*id),
                        Pickable::default(),
                    ))
                    .with_child(label(
                        if *pinned { "Unpin" } else { "Pin" },
                        kit::size::SMALL,
                        if *pinned {
                            BAD
                        } else {
                            kit::toggle_text(false)
                        },
                    ));
            });
    }
}

fn on_click(
    click: On<PointerClick>,
    buttons: Query<&PinButton>,
    overworld: Res<Overworld>,
    campaign: Option<ResMut<ActiveCampaign>>,
) {
    // Clicks happen on every screen, not only with a campaign running.
    let (Ok(PinButton(job)), Some(mut campaign)) = (buttons.get(click.event_target()), campaign)
    else {
        return;
    };
    if overworld.showing(Tab::Intel) {
        campaign.0.toggle_pin(*job);
    }
}
