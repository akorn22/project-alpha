//! The intel screen: what the player knows, which for now is the jobs held and
//! the offers seen on station boards. A job reads as a sentence whose stations
//! and fleets are links (hover for a card, click to select, which closes the
//! screen), and a job can be pinned to the HUD's tracked list. The clock stops
//! while the screen is open.

use alpha_campaign::contracts::{Contract, ContractId};
use alpha_campaign::{Campaign, Location, TimeSpeed};
use bevy::prelude::*;

use super::ActiveCampaign;
use super::links::spawn_job_text;
use super::prebattle::{screen_panel, screen_root};
use crate::state::AppState;
use crate::ui::kit::{self, BAD, DIM, GOOD, VALUE, label};

/// Offers shown at most; the rest are counted.
const MAX_OFFERS: usize = 10;

/// Whether the screen is open, and the clock speed it stopped.
#[derive(Resource, Default)]
pub(super) struct Intel {
    open: bool,
    resume: Option<TimeSpeed>,
}

impl Intel {
    #[must_use]
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Open the screen and stop the clock, or close it and give the clock back.
    /// It does not open while docked or in an encounter.
    pub(super) fn toggle(&mut self, campaign: &mut Campaign) {
        if self.open {
            self.close(campaign);
        } else if !campaign.is_docked() && campaign.encounter().is_none() {
            self.open = true;
            self.resume = (campaign.speed != TimeSpeed::Paused).then_some(campaign.speed);
            campaign.speed = TimeSpeed::Paused;
        }
    }

    fn close(&mut self, campaign: &mut Campaign) {
        self.open = false;
        if let Some(speed) = self.resume.take() {
            campaign.speed = speed;
        }
    }
}

/// The pin toggle of a job.
#[derive(Component)]
struct PinButton(ContractId);

#[derive(Component)]
struct Root;

/// What the screen shows, to build it again only when that changes.
#[derive(Debug, Clone, PartialEq)]
struct View {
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
        app.init_resource::<Intel>()
            .add_observer(on_click)
            .add_systems(
                Update,
                (input, sync)
                    .chain()
                    .after(super::input)
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            );
    }
}

fn input(
    keys: Res<ButtonInput<KeyCode>>,
    mut intel: ResMut<Intel>,
    mut campaign: ResMut<ActiveCampaign>,
    pause: Res<crate::ui::menu::PauseMenu>,
    report: Res<super::report::Report>,
) {
    if intel.open {
        if keys.any_just_pressed([KeyCode::Escape, KeyCode::KeyI]) {
            intel.close(&mut campaign.0);
        }
    } else if keys.just_pressed(KeyCode::KeyI) && !pause.is_open() && !report.is_open() {
        intel.toggle(&mut campaign.0);
    }
}

fn view_of(campaign: &Campaign) -> View {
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

fn sync(
    mut commands: Commands,
    intel: Res<Intel>,
    campaign: Res<ActiveCampaign>,
    existing: Query<Entity, With<Root>>,
    mut shown: Local<Option<View>>,
) {
    if !intel.open {
        for root in &existing {
            commands.entity(root).despawn();
        }
        *shown = None;
        return;
    }
    let campaign = &campaign.0;
    let view = view_of(campaign);
    if shown.as_ref() == Some(&view) && !existing.is_empty() {
        return;
    }
    for root in &existing {
        commands.entity(root).despawn();
    }
    let root = screen_root(&mut commands, "intel screen");
    commands.entity(root).insert((Root, GlobalZIndex(80)));
    commands.entity(root).with_children(|root| {
        let (mut node, background, outline) = screen_panel();
        node.min_width = px(640.0);
        root.spawn((node, background, outline, super::hud::BlocksMap))
            .with_children(|panel| {
                panel.spawn(label("Intel", kit::size::TITLE, VALUE));
                panel.spawn(label(
                    "Jobs you hold and the offers you have seen. Click a place to select it, pin a job to track it. Esc or I closes.",
                    kit::size::SMALL,
                    DIM,
                ));
                panel.spawn(kit::divider());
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
            });
    });
    *shown = Some(view);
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
    intel: Res<Intel>,
    campaign: Option<ResMut<ActiveCampaign>>,
) {
    // Clicks happen on every screen, not only with a campaign running.
    let (Ok(PinButton(job)), Some(mut campaign)) = (buttons.get(click.event_target()), campaign)
    else {
        return;
    };
    if intel.open {
        campaign.0.toggle_pin(*job);
    }
}
