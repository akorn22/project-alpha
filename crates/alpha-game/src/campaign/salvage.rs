//! The salvage screen after a won fight: what the wreckage holds (part of the
//! enemy cargo, modules that survived from both sides, scrap goods), how much
//! of each to take, and the hold it goes into, so the player sees the capacity
//! after any losses and what taking too much does to the speed. Taking more
//! than fits is allowed; the rest is left behind. The existing cargo can be
//! dropped here too. The clock is stopped by the campaign while wreckage waits.

use std::collections::BTreeMap;

use alpha_campaign::{Campaign, Lot};
use alpha_content::ContentDb;
use bevy::prelude::*;

use super::ActiveCampaign;
use super::inventory::{self, good_name, module_name, small_button};
use super::prebattle::{screen_panel, screen_root};
use crate::content::GameContent;
use crate::state::AppState;
use crate::ui::kit::{self, BAD, DIM, GOOD, VALUE, label};

/// How many units of each lot to take, while the screen is up.
#[derive(Resource, Default)]
struct Picks(Option<BTreeMap<Lot, u32>>);

/// A change to how much of a lot is taken.
#[derive(Component, Clone, PartialEq, Eq)]
struct Step {
    lot: Lot,
    change: Change,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    By(i64),
    All,
    None,
}

/// The two ways out of the screen.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Finish {
    Take,
    Leave,
}

#[derive(Component)]
struct Root;

/// What the screen shows, to build it again only when that changes.
#[derive(Debug, Clone, PartialEq)]
struct View {
    lots: Vec<(Lot, u32)>,
    picks: BTreeMap<Lot, u32>,
    hold: inventory::View,
}

pub(super) struct SalvagePlugin;

impl Plugin for SalvagePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Picks>()
            .add_observer(on_step_click)
            .add_observer(on_finish_click)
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

/// What to take at first: every module, then goods by value for their
/// volume, as far as the free room goes.
fn default_picks(campaign: &Campaign) -> BTreeMap<Lot, u32> {
    let Some(wreckage) = campaign.wreckage() else {
        return BTreeMap::new();
    };
    let value = |lot: &Lot| match lot {
        Lot::Good(good) => campaign
            .here
            .economy
            .goods
            .get(good)
            .map_or(0.0, |info| info.base_value / info.volume.max(1e-9)),
        Lot::Module(_) => f64::INFINITY,
    };
    let mut lots: Vec<(&Lot, u32)> = wreckage.lots.iter().map(|(lot, n)| (lot, *n)).collect();
    lots.sort_by(|a, b| value(b.0).total_cmp(&value(a.0)));
    let mut free = (campaign.player.capacity - campaign.cargo_volume()).max(0.0);
    let mut picks = BTreeMap::new();
    for (lot, units) in lots {
        let volume = campaign.lot_volume(lot);
        let take = if volume <= 0.0 {
            units
        } else {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let fits = (free / volume).floor().max(0.0) as u32;
            let take = fits.min(units);
            free -= f64::from(take) * volume;
            take
        };
        if take > 0 {
            picks.insert(lot.clone(), take);
        }
    }
    picks
}

fn picked_volume(campaign: &Campaign, picks: &BTreeMap<Lot, u32>) -> f64 {
    picks
        .iter()
        .map(|(lot, units)| campaign.lot_volume(lot) * f64::from(*units))
        .sum()
}

fn input(
    keys: Res<ButtonInput<KeyCode>>,
    mut picks: ResMut<Picks>,
    mut campaign: ResMut<ActiveCampaign>,
    report: Res<super::report::Report>,
) {
    if report.is_open() || campaign.0.wreckage().is_none() {
        return;
    }
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
        take(&mut picks, &mut campaign.0);
    }
}

fn take(picks: &mut Picks, campaign: &mut Campaign) {
    if let Some(chosen) = picks.0.take() {
        campaign.take_wreckage(&chosen);
    }
}

fn on_step_click(
    click: On<PointerClick>,
    steps: Query<&Step>,
    mut picks: ResMut<Picks>,
    campaign: Option<Res<ActiveCampaign>>,
) {
    let (Ok(step), Some(campaign)) = (steps.get(click.event_target()), campaign) else {
        return;
    };
    let Some(available) = campaign
        .0
        .wreckage()
        .and_then(|wreckage| wreckage.lots.get(&step.lot).copied())
    else {
        return;
    };
    let Some(picks) = picks.0.as_mut() else {
        return;
    };
    let now = i64::from(picks.get(&step.lot).copied().unwrap_or(0));
    let next = match step.change {
        Change::By(delta) => (now + delta).clamp(0, i64::from(available)),
        Change::All => i64::from(available),
        Change::None => 0,
    };
    let next = u32::try_from(next).unwrap_or(0);
    if next == 0 {
        picks.remove(&step.lot);
    } else {
        picks.insert(step.lot.clone(), next);
    }
}

fn on_finish_click(
    click: On<PointerClick>,
    buttons: Query<&Finish>,
    mut picks: ResMut<Picks>,
    campaign: Option<ResMut<ActiveCampaign>>,
) {
    let (Ok(finish), Some(mut campaign)) = (buttons.get(click.event_target()), campaign) else {
        return;
    };
    match finish {
        Finish::Take => take(&mut picks, &mut campaign.0),
        Finish::Leave => {
            picks.0 = None;
            campaign.0.leave_wreckage();
        }
    }
}

fn sync(
    mut commands: Commands,
    mut picks: ResMut<Picks>,
    campaign: Res<ActiveCampaign>,
    content: Res<GameContent>,
    report: Res<super::report::Report>,
    existing: Query<Entity, With<Root>>,
    mut shown: Local<Option<View>>,
) {
    let campaign = &campaign.0;
    let Some(wreckage) = campaign.wreckage().filter(|_| !report.is_open()) else {
        for root in &existing {
            commands.entity(root).despawn();
        }
        *shown = None;
        return;
    };
    let chosen = picks
        .0
        .get_or_insert_with(|| default_picks(campaign))
        .clone();
    let view = View {
        lots: wreckage
            .lots
            .iter()
            .map(|(lot, n)| (lot.clone(), *n))
            .collect(),
        picks: chosen,
        hold: inventory::view_of(campaign),
    };
    if shown.as_ref() == Some(&view) && !existing.is_empty() {
        return;
    }
    for root in &existing {
        commands.entity(root).despawn();
    }
    let root = screen_root(&mut commands, "salvage screen");
    commands.entity(root).insert((Root, GlobalZIndex(80)));
    commands.entity(root).with_children(|root| {
        let (mut node, background, outline) = screen_panel();
        node.width = px(940.0);
        root.spawn((node, background, outline, super::hud::BlocksMap))
            .with_children(|panel| build(panel, campaign, content.db(), &view));
    });
    *shown = Some(view);
}

fn build(panel: &mut ChildSpawnerCommands, campaign: &Campaign, db: &ContentDb, view: &View) {
    panel.spawn(label("Wreckage", kit::size::TITLE, VALUE));
    panel.spawn(label(
        "Choose what to take. Whatever you leave is lost. You can carry more than the hold fits, but you will fly slower.",
        kit::size::SMALL,
        DIM,
    ));
    panel.spawn(kit::divider());
    panel
        .spawn(Node {
            column_gap: px(24.0),
            align_items: AlignItems::FlexStart,
            ..default()
        })
        .with_children(|columns| {
            columns
                .spawn(Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.4,
                    flex_basis: px(0.0),
                    row_gap: px(4.0),
                    ..default()
                })
                .with_children(|list| {
                    list.spawn(label("Found", kit::size::HEADING, kit::ACCENT));
                    for (lot, available) in &view.lots {
                        lot_row(
                            list,
                            db,
                            lot,
                            *available,
                            view.picks.get(lot).copied().unwrap_or(0),
                        );
                    }
                });
            columns
                .spawn(Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    flex_basis: px(0.0),
                    row_gap: px(4.0),
                    ..default()
                })
                .with_children(|hold| {
                    hold.spawn(label("Your hold", kit::size::HEADING, kit::ACCENT));
                    let volume = campaign.cargo_volume() + picked_volume(campaign, &view.picks);
                    inventory::hold_summary(hold, campaign, volume);
                    hold.spawn(label(
                        "Already aboard (drop to make room):",
                        kit::size::SMALL,
                        DIM,
                    ));
                    inventory::cargo_rows(hold, campaign, db, &view.hold);
                });
        });
    panel.spawn(kit::divider());
    panel
        .spawn(Node {
            column_gap: px(8.0),
            ..default()
        })
        .with_children(|buttons| {
            for (text, primary, finish) in [
                ("Take selected  (Enter)", true, Finish::Take),
                ("Leave everything", false, Finish::Leave),
            ] {
                buttons
                    .spawn((
                        Node {
                            padding: UiRect::axes(px(14.0), px(8.0)),
                            flex_grow: 1.0,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        BackgroundColor(kit::button_background(primary, false)),
                        Outline::new(px(1.0), px(0.0), kit::button_outline(primary, false)),
                        finish,
                        Pickable::default(),
                    ))
                    .with_child(label(text, kit::size::BODY + 1.0, VALUE));
            }
        });
}

fn lot_row(
    list: &mut ChildSpawnerCommands,
    db: &ContentDb,
    lot: &Lot,
    available: u32,
    picked: u32,
) {
    let (name, tint) = match lot {
        Lot::Good(good) => (good_name(db, good), VALUE),
        Lot::Module(module) => (module_name(db, module), GOOD),
    };
    list.spawn(Node {
        width: percent(100.0),
        align_items: AlignItems::Center,
        column_gap: px(8.0),
        ..default()
    })
    .with_children(|row| {
        row.spawn((
            label(name, kit::size::BODY, tint),
            Node {
                min_width: px(150.0),
                ..default()
            },
        ));
        row.spawn((
            label(
                format!("{picked} / {available}"),
                kit::size::BODY,
                if picked == 0 { DIM } else { VALUE },
            ),
            Node {
                min_width: px(70.0),
                ..default()
            },
        ));
        row.spawn(Node {
            column_gap: px(3.0),
            ..default()
        })
        .with_children(|buttons| {
            for (text, change) in [
                ("-10", Change::By(-10)),
                ("-1", Change::By(-1)),
                ("+1", Change::By(1)),
                ("+10", Change::By(10)),
                ("All", Change::All),
                ("None", Change::None),
            ] {
                small_button(
                    buttons,
                    text,
                    if change == Change::None {
                        BAD
                    } else {
                        kit::toggle_text(false)
                    },
                    Step {
                        lot: lot.clone(),
                        change,
                    },
                );
            }
        });
    });
}
