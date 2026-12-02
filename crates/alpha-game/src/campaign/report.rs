//! The after-battle report: a modal panel at the end of an encounter (a won or
//! lost fight, a flight, a called-off attack) that says who was lost and
//! destroyed, what the survivors carry, what it paid and what it did to
//! standing. The same facts go to the log as one line. Losing the whole fleet
//! shows the report before the campaign ends.

use alpha_campaign::{Aftermath, Campaign, LogKind};
use alpha_content::defs::ShipSpawn;
use bevy::prelude::*;

use super::ActiveCampaign;
use super::battle::aftermath_text;
use super::prebattle::{
    Action, Requested, action_button, screen_panel, screen_root, ship_row_tagged,
};
use crate::content::GameContent;
use crate::render::style;
use crate::state::AppState;
use crate::ui::kit::{self, BAD, DIM, GOOD, VALUE, label};
use alpha_campaign::Status;

struct Shown {
    title: String,
    after: Aftermath,
    /// Lines to show in place of what a fight paid; empty for a fight.
    extra: Vec<(String, Color)>,
}

/// The report on screen, if any.
#[derive(Resource, Default)]
pub(super) struct Report(Option<Shown>);

impl Report {
    #[must_use]
    pub(super) fn is_open(&self) -> bool {
        self.0.is_some()
    }

    /// Write `after` to the log as one line opened by `lead` and put the
    /// report on screen.
    pub(super) fn open(&mut self, campaign: &mut Campaign, lead: &str, after: Aftermath) {
        let lead = if after.fleet_lost {
            "Your fleet was lost."
        } else {
            lead
        };
        let text = aftermath_text(lead, &after);
        campaign.log(LogKind::Combat, text, None);
        let title = if after.fleet_lost {
            "Your fleet was lost".to_owned()
        } else if after.enemy_destroyed {
            "Victory".to_owned()
        } else {
            lead.trim_end_matches('.').to_owned()
        };
        self.0 = Some(Shown {
            title,
            after,
            extra: Vec::new(),
        });
    }

    /// Put the report of a mining run on screen: `lines` say what it brought.
    /// The log already has its line.
    pub(super) fn open_mining(
        &mut self,
        title: &str,
        after: Aftermath,
        lines: Vec<(String, Color)>,
    ) {
        self.0 = Some(Shown {
            title: title.to_owned(),
            after,
            extra: lines,
        });
    }
}

#[derive(Component)]
struct Root;

pub(super) struct ReportPlugin;

impl Plugin for ReportPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Report>().add_systems(
            Update,
            (input, sync)
                .chain()
                .after(super::input)
                .run_if(in_state(AppState::Campaign))
                .run_if(resource_exists::<ActiveCampaign>),
        );
    }
}

/// Enter, Esc, Space or the button closes the report; after the loss of the
/// whole fleet the campaign ends with it.
fn input(
    keys: Res<ButtonInput<KeyCode>>,
    mut requested: ResMut<Requested>,
    mut report: ResMut<Report>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(shown) = &report.0 else {
        return;
    };
    let clicked = requested.0 == Some(Action::Continue);
    if clicked {
        requested.0 = None;
    }
    if !(clicked
        || keys.any_just_pressed([
            KeyCode::Enter,
            KeyCode::NumpadEnter,
            KeyCode::Escape,
            KeyCode::Space,
        ]))
    {
        return;
    }
    if shown.after.fleet_lost {
        // Entering the title screen drops the campaign.
        info!("the whole fleet was lost; the campaign is over");
        next.set(AppState::MainMenu);
    }
    report.0 = None;
}

fn sync(
    mut commands: Commands,
    report: Res<Report>,
    campaign: Res<ActiveCampaign>,
    content: Res<GameContent>,
    mut images: ResMut<Assets<Image>>,
    existing: Query<Entity, With<Root>>,
    mut built: Local<bool>,
) {
    let Some(shown) = &report.0 else {
        for root in &existing {
            commands.entity(root).despawn();
        }
        *built = false;
        return;
    };
    if *built && !existing.is_empty() {
        return;
    }
    *built = true;
    let after = &shown.after;
    let db = content.db();
    let root = screen_root(&mut commands, "report screen");
    commands.entity(root).insert(Root);
    commands.entity(root).with_children(|root| {
        let (node, background, outline) = screen_panel();
        root.spawn((node, background, outline))
            .with_children(|panel| {
                let color = if after.fleet_lost {
                    BAD
                } else if after.enemy_destroyed {
                    GOOD
                } else {
                    VALUE
                };
                panel.spawn(label(shown.title.clone(), kit::size::TITLE, color));
                panel.spawn(kit::divider());
                panel
                    .spawn(Node {
                        column_gap: px(18.0),
                        align_items: AlignItems::FlexStart,
                        ..default()
                    })
                    .with_children(|columns| {
                        let mut section =
                            |title: &str, tint: Color, ships: &[ShipSpawn], lost: bool| {
                                columns
                                    .spawn(Node {
                                        flex_direction: FlexDirection::Column,
                                        flex_grow: 1.0,
                                        flex_basis: px(0.0),
                                        row_gap: px(4.0),
                                        ..default()
                                    })
                                    .with_children(|list| {
                                        list.spawn(label(title, kit::size::HEADING, tint));
                                        if ships.is_empty() {
                                            list.spawn(label("None", kit::size::BODY, DIM));
                                        }
                                        for ship in ships {
                                            let status = if lost {
                                                Status::Destroyed
                                            } else {
                                                Status::Deployed
                                            };
                                            ship_row_tagged(
                                                list,
                                                &mut images,
                                                &content,
                                                ship,
                                                status,
                                                false,
                                                None,
                                                false,
                                            );
                                        }
                                    });
                            };
                        section("Your fleet", style::ACCENT, &after.survivors, false);
                        section("Lost", BAD, &after.lost, true);
                        if shown.extra.is_empty() {
                            section("Enemy destroyed", style::WARNING, &after.destroyed, true);
                        }
                    });
                panel.spawn(kit::divider());
                let lines = if shown.extra.is_empty() {
                    gains(&campaign.0, db, after)
                } else {
                    shown.extra.clone()
                };
                for line in lines {
                    panel.spawn(label(line.0, kit::size::BODY, line.1));
                }
                panel.spawn(kit::divider());
                panel
                    .spawn(Node {
                        column_gap: px(8.0),
                        ..default()
                    })
                    .with_children(|buttons| {
                        let text = if after.fleet_lost {
                            "Continue  (Enter)"
                        } else {
                            "Back to the map  (Enter)"
                        };
                        action_button(buttons, text, true, Action::Continue);
                    });
            });
    });
}

/// What the fight paid and changed, a line each.
fn gains(
    campaign: &Campaign,
    db: &alpha_content::ContentDb,
    after: &Aftermath,
) -> Vec<(String, Color)> {
    let mut lines = Vec::new();
    if after.wreckage {
        lines.push(("Wreckage   to pick through next".to_owned(), GOOD));
    }
    for (what, reward) in &after.bounties {
        lines.push((format!("Bounty     +{reward} cr   {what}"), GOOD));
    }
    for (faction, change) in &after.standing {
        let name = db
            .faction(faction)
            .map_or_else(|| faction.to_string(), |faction| faction.name.clone());
        let now = campaign.standing(faction);
        let color = if *change >= 0.0 { GOOD } else { BAD };
        lines.push((
            format!("Standing   {name} {change:+.0}  (now {now:.0})"),
            color,
        ));
    }
    if lines.is_empty() {
        lines.push(("Nothing gained, nothing changed.".to_owned(), DIM));
    }
    lines
}
