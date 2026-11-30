//! The inventory tab of the overworld window: the hold (used against
//! capacity, what overload does to the speed), the goods in it with buttons to
//! drop them, the spare modules and the salvage rigs' bonus. Dropping is how
//! an overloaded fleet gets its speed back in flight. The hold widgets are
//! shared with the salvage screen.

use alpha_campaign::Campaign;
use alpha_content::ContentDb;
use alpha_content::prelude::{GoodId, ModuleId};
use bevy::prelude::*;

use super::ActiveCampaign;
use super::overworld::{Overworld, Tab};
use crate::render::style;
use crate::ui::kit::{self, BAD, DIM, GOOD, VALUE, label};

/// Spare module rows shown at most; the rest are counted.
const MAX_MODULES: usize = 12;

/// What the tab shows, to build it again only when that changes.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct View {
    pub(super) cargo: Vec<(GoodId, u32)>,
    /// Units of each good in `cargo` that held jobs still need.
    pub(super) needs: Vec<u32>,
    modules: Vec<(ModuleId, u32)>,
    capacity: f64,
    salvage: f64,
}

pub(super) fn view_of(campaign: &Campaign) -> View {
    let cargo: Vec<(GoodId, u32)> = campaign
        .player
        .cargo
        .iter()
        .map(|(good, units)| (good.clone(), *units))
        .collect();
    View {
        needs: cargo
            .iter()
            .map(|(good, _)| campaign.contract_need(good))
            .collect(),
        cargo,
        modules: campaign
            .player
            .modules
            .iter()
            .map(|(module, count)| (module.clone(), *count))
            .collect(),
        capacity: campaign.player.capacity,
        salvage: campaign.player.salvage,
    }
}

/// A button that drops `units` of `good` (all of it for `u32::MAX`).
#[derive(Component)]
pub(super) struct Drop {
    good: GoodId,
    units: u32,
}

pub(super) struct InventoryPlugin;

impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_drop_click);
    }
}

fn on_drop_click(
    click: On<PointerClick>,
    drops: Query<&Drop>,
    overworld: Res<Overworld>,
    campaign: Option<ResMut<ActiveCampaign>>,
) {
    // Clicks happen on every screen, not only with a campaign running.
    let (Ok(Drop { good, units }), Some(mut campaign)) =
        (drops.get(click.event_target()), campaign)
    else {
        return;
    };
    if overworld.showing(Tab::Inventory) || campaign.0.wreckage().is_some() {
        campaign.0.jettison(good, *units);
    }
}

/// A small text button carrying `marker`.
pub(super) fn small_button(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    color: Color,
    marker: impl Bundle,
) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(7.0), px(2.0)),
                ..default()
            },
            BackgroundColor(kit::toggle_background(false)),
            Outline::new(px(1.0), px(0.0), kit::toggle_outline(false)),
            marker,
            Pickable::default(),
        ))
        .with_child(label(text, kit::size::SMALL, color));
}

pub(super) fn good_name(db: &ContentDb, good: &GoodId) -> String {
    db.good(good)
        .map_or_else(|| good.to_string(), |good| good.name.clone())
}

pub(super) fn module_name(db: &ContentDb, module: &ModuleId) -> String {
    db.module(module)
        .map_or_else(|| module.to_string(), |module| module.name.clone())
}

pub(super) fn content(
    panel: &mut ChildSpawnerCommands,
    campaign: &Campaign,
    db: &ContentDb,
    view: &View,
) {
    panel.spawn(label(
        "The hold. Drop cargo to fly faster when you are over capacity.",
        kit::size::SMALL,
        DIM,
    ));
    hold_summary(panel, campaign, campaign.cargo_volume());
    panel.spawn(kit::divider());
    panel.spawn(label("Cargo", kit::size::HEADING, kit::ACCENT));
    cargo_rows(panel, campaign, db, view);
    panel.spawn(kit::divider());
    panel.spawn(label("Spare modules", kit::size::HEADING, kit::ACCENT));
    if view.modules.is_empty() {
        panel.spawn(label("None.", kit::size::BODY, DIM));
    }
    for (module, count) in view.modules.iter().take(MAX_MODULES) {
        panel.spawn(label(
            format!("{count} x {}", module_name(db, module)),
            kit::size::BODY,
            VALUE,
        ));
    }
    if view.modules.len() > MAX_MODULES {
        panel.spawn(label(
            format!("...and {} more kinds", view.modules.len() - MAX_MODULES),
            kit::size::SMALL,
            DIM,
        ));
    }
    if view.salvage > 0.0 {
        panel.spawn(kit::divider());
        panel.spawn(label(
            format!(
                "Salvage rigs: wreckage rates x{:.2}",
                campaign.salvage_factor()
            ),
            kit::size::BODY,
            GOOD,
        ));
    }
}

/// The hold as it would be with `volume` in it: the figures, a bar, and what
/// being over capacity does to the speed.
pub(super) fn hold_summary(panel: &mut ChildSpawnerCommands, campaign: &Campaign, volume: f64) {
    let capacity = campaign.player.capacity;
    let over = campaign.overload_at(volume);
    let color = if over > 0.0 { BAD } else { VALUE };
    panel
        .spawn(Node {
            width: percent(100.0),
            justify_content: JustifyContent::SpaceBetween,
            ..default()
        })
        .with_children(|row| {
            row.spawn(label("Hold", kit::size::BODY, DIM));
            row.spawn(label(
                format!("{volume:.0} / {capacity:.0}"),
                kit::size::BODY,
                color,
            ));
        });
    #[allow(clippy::cast_possible_truncation)]
    kit::bar(
        panel,
        (volume / capacity.max(1.0)) as f32,
        if over > 0.0 { BAD } else { kit::ACCENT },
    );
    let speed = campaign.speed_factor_at(volume);
    let (text, tint) = if over > 0.0 {
        (
            format!(
                "Over capacity by {:.0}%: the fleet flies at {:.0}% speed.",
                over * 100.0,
                speed * 100.0
            ),
            style::WARNING,
        )
    } else {
        ("Full speed.".to_owned(), DIM)
    };
    panel.spawn(label(text, kit::size::SMALL, tint));
}

/// A row for each good in the hold, with its drop buttons and a note when a
/// held job still needs it.
pub(super) fn cargo_rows(
    panel: &mut ChildSpawnerCommands,
    campaign: &Campaign,
    db: &ContentDb,
    view: &View,
) {
    if view.cargo.is_empty() {
        panel.spawn(label("Empty.", kit::size::BODY, DIM));
    }
    for ((good, units), need) in view.cargo.iter().zip(&view.needs) {
        let volume =
            campaign.lot_volume(&alpha_campaign::Lot::Good(good.clone())) * f64::from(*units);
        panel
            .spawn(Node {
                width: percent(100.0),
                align_items: AlignItems::Center,
                column_gap: px(10.0),
                ..default()
            })
            .with_children(|row| {
                row.spawn((
                    label(
                        format!("{units} x {}", good_name(db, good)),
                        kit::size::BODY,
                        VALUE,
                    ),
                    Node {
                        min_width: px(190.0),
                        ..default()
                    },
                ));
                row.spawn((
                    label(format!("{volume:.0} vol"), kit::size::SMALL, DIM),
                    Node {
                        min_width: px(60.0),
                        ..default()
                    },
                ));
                if *need > 0 {
                    row.spawn(label(
                        format!("a job needs {need}"),
                        kit::size::SMALL,
                        style::WARNING,
                    ));
                }
                row.spawn(Node {
                    margin: UiRect::left(Val::Auto),
                    column_gap: px(4.0),
                    ..default()
                })
                .with_children(|buttons| {
                    for (text, units) in [("Drop 1", 1), ("Drop 10", 10), ("Drop all", u32::MAX)] {
                        small_button(
                            buttons,
                            text,
                            BAD,
                            Drop {
                                good: good.clone(),
                                units,
                            },
                        );
                    }
                });
            });
    }
}
