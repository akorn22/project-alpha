//! The station screen while docked, in tabs: goods, and at a shipyard modules,
//! ships and repairs, then jobs. Goods, modules, ships and jobs show two panes,
//! the player's side on the left and the station's on the right. Something
//! moves across (bought, sold, taken, handed over) by dragging it onto the
//! other pane, or by selecting it and pressing the action button or Enter.

use std::collections::HashMap;

use alpha_campaign::contracts::{Contract, ContractId, Task};
use alpha_campaign::{Campaign, Dock, Item, ItemRefusal, LogKind, StationId};
use alpha_content::prelude::{ContentDb, GoodId, ModuleId, ShipId};
use bevy::input::mouse::MouseScrollUnit;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::ActiveCampaign;
use crate::content::GameContent;
use crate::hangar::RefitMode;
use crate::render::glyphs::{Glyph, glyph_of};
use crate::render::hull_icon::hull_icon;
use crate::render::style;
use crate::state::AppState;
use crate::ui::kit::{self, BAD, DIM, GOOD, VALUE, label};

/// Quantities of goods one move takes; the last is "as many as possible".
const STEPS: [Option<u32>; 4] = [Some(1), Some(10), Some(100), None];
/// Scroll per wheel line, in logical pixels.
const LINE_PX: f32 = 28.0;
/// A price this far below (or above) the system's average is marked.
const MARK_BELOW: f64 = 0.85;
const MARK_ABOVE: f64 = 1.15;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Tab {
    #[default]
    Goods,
    Modules,
    Ships,
    Repair,
    Jobs,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Goods => "Goods",
            Tab::Modules => "Modules",
            Tab::Ships => "Ships",
            Tab::Repair => "Repair",
            Tab::Jobs => "Jobs",
        }
    }
}

/// The tabs a station shows: modules, ships and repairs only at a shipyard.
fn tabs(has_yard: bool) -> &'static [Tab] {
    if has_yard {
        &[Tab::Goods, Tab::Modules, Tab::Ships, Tab::Repair, Tab::Jobs]
    } else {
        &[Tab::Goods, Tab::Jobs]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Mine,
    Theirs,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Thing {
    Good(GoodId),
    Module(ModuleId),
    Hull(ShipId),
    /// One of the player's ships, by its index in the fleet.
    Ship(usize),
    Repair(usize),
    Job(ContractId),
}

/// A row that can be selected and moved to the other side.
#[derive(Component, Clone, PartialEq, Eq, Debug)]
struct Ware {
    side: Side,
    thing: Thing,
}

#[derive(Clone, PartialEq, Debug)]
enum Icon {
    None,
    /// Room for an icon, so rows of one list stay aligned.
    Blank,
    Glyph(Glyph),
    Hull(ShipId),
}

/// One line of a pane, as shown.
#[derive(Clone, PartialEq, Debug)]
struct Row {
    ware: Ware,
    icon: Icon,
    title: String,
    detail: String,
    /// The price, on the right.
    price: String,
    /// A short marker under the price: cheap, dear, not wanted.
    note: Option<(String, Color)>,
    /// Whether moving it across can work now.
    enabled: bool,
    /// The hull left, for the player's ships.
    bar: Option<f32>,
}

#[derive(Clone, PartialEq, Debug)]
struct Pane {
    title: &'static str,
    side: Side,
    rows: Vec<Row>,
    empty: &'static str,
}

/// Everything the screen shows; it is built again only when this changes.
#[derive(Clone, PartialEq, Debug)]
struct View {
    title: String,
    subtitle: String,
    purse: String,
    tabs: Vec<(Tab, bool)>,
    panes: Vec<Pane>,
    selected: Option<Ware>,
    action: Option<String>,
    step: Option<usize>,
    message: String,
    yard: bool,
}

/// What a button or a drop asked for, done by [`act`].
#[derive(Clone, Debug)]
enum Request {
    Move(Ware),
    Refit,
    Undock,
}

#[derive(Resource, Default)]
struct StationScreen {
    tab: Tab,
    selected: Option<Ware>,
    step: usize,
    message: String,
    scroll: [f32; 2],
    request: Option<Request>,
    dragging: Option<Ware>,
    shown: Option<View>,
}

#[derive(Component)]
struct StationRoot;

#[derive(Component)]
struct Panel;

/// The scrolling body of a pane, which takes drops.
#[derive(Component)]
struct PaneBody(Side);

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Button {
    Tab(Tab),
    Step(usize),
    Act,
    Refit,
    Undock,
}

#[derive(Component)]
struct Look {
    primary: bool,
}

/// The copy of a row that follows the pointer while it is dragged.
#[derive(Component)]
struct Ghost;

pub(super) struct StationPlugin;

impl Plugin for StationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StationScreen>()
            .add_observer(on_button_click)
            .add_observer(on_row_click)
            .add_observer(on_hover)
            .add_observer(on_leave)
            .add_observer(on_drag_start)
            .add_observer(on_drag_end)
            .add_observer(on_drop)
            .add_observer(on_scroll)
            .add_systems(Update, hide_under_menu)
            .add_systems(
                Update,
                (sync_screen, keys, act, render, follow_ghost)
                    .chain()
                    .after(super::input)
                    .run_if(|menu: Res<crate::ui::menu::PauseMenu>| !menu.is_open())
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            );
    }
}

/// The escape menu opens over the station screen; the screen steps aside.
fn hide_under_menu(
    menu: Res<crate::ui::menu::PauseMenu>,
    mut root: Query<&mut Visibility, With<StationRoot>>,
) {
    let wanted = if menu.is_open() {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut visibility in &mut root {
        visibility.set_if_neq(wanted);
    }
}

/// Open the screen when the fleet docks and close it when it leaves.
fn sync_screen(
    mut commands: Commands,
    mut campaign: ResMut<ActiveCampaign>,
    mut screen: ResMut<StationScreen>,
    existing: Query<Entity, With<StationRoot>>,
) {
    let docked = campaign.0.docked().is_some();
    match (docked, existing.single()) {
        (true, Err(_)) => {
            *screen = StationScreen::default();
            let root = super::prebattle::screen_root(&mut commands, "station screen");
            let (mut node, background, outline) = super::prebattle::screen_panel();
            node.flex_direction = FlexDirection::Column;
            node.width = px(920.0);
            commands
                .entity(root)
                .insert((StationRoot, GlobalZIndex(20)))
                .with_children(|root| {
                    root.spawn((node, background, outline, Panel));
                });
        }
        (false, Ok(root)) => commands.entity(root).despawn(),
        _ => {}
    }
}

fn keys(keys: Res<ButtonInput<KeyCode>>, mut screen: ResMut<StationScreen>) {
    let Some(view) = screen.shown.clone() else {
        return;
    };
    if keys.just_pressed(KeyCode::Tab) {
        let shown: Vec<Tab> = view.tabs.iter().map(|(tab, _)| *tab).collect();
        let at = shown.iter().position(|tab| *tab == screen.tab).unwrap_or(0);
        let next = shown[(at + 1) % shown.len()];
        switch_tab(&mut screen, next);
    }
    if keys.just_pressed(KeyCode::KeyR) && view.yard {
        screen.request = Some(Request::Refit);
    }
    if view.step.is_some() {
        if keys.just_pressed(KeyCode::ArrowRight) {
            screen.step = (screen.step + 1) % STEPS.len();
        }
        if keys.just_pressed(KeyCode::ArrowLeft) {
            screen.step = (screen.step + STEPS.len() - 1) % STEPS.len();
        }
    }
    let wares: Vec<&Ware> = view
        .panes
        .iter()
        .flat_map(|pane| pane.rows.iter().map(|row| &row.ware))
        .collect();
    if wares.is_empty() {
        return;
    }
    let at = view
        .selected
        .as_ref()
        .and_then(|selected| wares.iter().position(|ware| *ware == selected));
    let len = wares.len();
    let moved = if keys.just_pressed(KeyCode::ArrowDown) {
        Some(at.map_or(0, |at| (at + 1) % len))
    } else if keys.just_pressed(KeyCode::ArrowUp) {
        Some(at.map_or(len - 1, |at| (at + len - 1) % len))
    } else {
        None
    };
    if let Some(index) = moved {
        screen.selected = Some(wares[index].clone());
    }
    if keys.just_pressed(KeyCode::Enter)
        && let Some(selected) = view.selected
    {
        screen.request = Some(Request::Move(selected));
    }
}

fn switch_tab(screen: &mut StationScreen, tab: Tab) {
    if screen.tab != tab {
        screen.tab = tab;
        screen.selected = None;
        screen.message.clear();
        screen.scroll = [0.0; 2];
    }
}

/// Carry out what was asked for.
fn act(
    mut campaign: ResMut<ActiveCampaign>,
    mut screen: ResMut<StationScreen>,
    content: Res<GameContent>,
    mut mode: ResMut<RefitMode>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(request) = screen.request.take() else {
        return;
    };
    let Some(mut dock) = campaign.0.docked() else {
        return;
    };
    match request {
        Request::Refit => {
            *mode = RefitMode::Campaign;
            next.set(AppState::Hangar);
        }
        Request::Undock => dock.undock(),
        Request::Move(ware) => {
            let result = move_ware(&mut dock, content.db(), &ware, STEPS[screen.step]);
            screen.message = match result {
                Ok(text) => {
                    campaign.0.log(LogKind::Trade, text.clone(), None);
                    text
                }
                Err(text) => text,
            };
        }
    }
}

/// Buy, sell, repair, take or hand over `ware`, returning what happened for
/// the log, or why it did not.
fn move_ware(
    dock: &mut Dock<'_>,
    db: &ContentDb,
    ware: &Ware,
    units: Option<u32>,
) -> Result<String, String> {
    let error = |error: &dyn std::fmt::Display| capitalised(&error.to_string());
    match (&ware.thing, ware.side) {
        (Thing::Good(good), side) => {
            let name = good_name(db, good);
            if side == Side::Theirs {
                let units = units.unwrap_or_else(|| dock.max_buy(good));
                dock.buy(good, units)
                    .map(|cost| format!("Bought {units} {name} for {cost} cr"))
                    .map_err(|e| error(&e))
            } else {
                let carrying = dock.campaign().player.cargo.get(good).copied().unwrap_or(0);
                let units = units.map_or(carrying, |units| units.min(carrying));
                dock.sell(good, units)
                    .map(|pay| format!("Sold {units} {name} for {pay} cr"))
                    .map_err(|e| error(&e))
            }
        }
        (Thing::Module(module), Side::Theirs) => {
            let name = item_name(db, &Item::Module(module.clone()));
            dock.buy_item(&Item::Module(module.clone()))
                .map(|cost| format!("Bought {name} for {cost} cr"))
                .map_err(|e| error(&e))
        }
        (Thing::Module(module), Side::Mine) => {
            let name = item_name(db, &Item::Module(module.clone()));
            dock.sell_module(module)
                .map(|pay| format!("Sold {name} for {pay} cr"))
                .map_err(|e| error(&e))
        }
        (Thing::Hull(hull), _) => {
            let item = Item::Hull(hull.clone());
            let name = item_name(db, &item);
            dock.buy_item(&item)
                .map(|cost| format!("Bought a {name} for {cost} cr"))
                .map_err(|e| error(&e))
        }
        (Thing::Ship(index), _) => {
            let name = dock
                .campaign()
                .ships
                .get(*index)
                .map(|ship| ship_name(db, ship))
                .unwrap_or_default();
            dock.sell_ship(db, *index)
                .map(|pay| format!("Sold {name} for {pay} cr"))
                .map_err(|e| error(&e))
        }
        (Thing::Repair(index), _) => {
            let name = dock
                .campaign()
                .ships
                .get(*index)
                .map(|ship| ship_name(db, ship))
                .unwrap_or_default();
            match dock.repair(*index) {
                Ok(0) => Err(format!("{name} needs no repairs")),
                Ok(cost) => Ok(format!("Repaired {name} for {cost} cr")),
                Err(e) => Err(error(&e)),
            }
        }
        (Thing::Job(id), Side::Theirs) => dock
            .take_contract(*id)
            .map(|()| "Contract taken".to_owned())
            .map_err(|e| error(&e)),
        (Thing::Job(id), Side::Mine) => dock
            .deliver(*id)
            .map(|reward| format!("Delivery handed over, paid {reward} cr"))
            .map_err(|e| error(&e)),
    }
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The display name of one of the player's ships.
fn ship_name(db: &ContentDb, ship: &alpha_content::defs::ShipSpawn) -> String {
    ship.name.clone().unwrap_or_else(|| {
        db.ship(&ship.ship)
            .map_or_else(|| ship.ship.to_string(), |def| def.name.clone())
    })
}

fn good_name(db: &ContentDb, good: &GoodId) -> String {
    db.good(good)
        .map_or_else(|| good.to_string(), |def| def.name.clone())
}

/// The display name of an item.
fn item_name(db: &ContentDb, item: &Item) -> String {
    match item {
        Item::Module(id) => db
            .module(id)
            .map_or_else(|| id.to_string(), |def| def.name.clone()),
        Item::Hull(id) => db
            .ship(id)
            .map_or_else(|| id.to_string(), |def| def.name.clone()),
    }
}

/// A short reason the yard will not deal.
fn reason(refusal: &ItemRefusal) -> String {
    match refusal {
        ItemRefusal::TierTooHigh => "needs better standing".to_owned(),
        ItemRefusal::NotWanted => "not wanted here".to_owned(),
        ItemRefusal::Missing(what) => format!("yard lacks {what}"),
        other => other.to_string(),
    }
}

fn credits(amount: f64) -> String {
    format!("{amount:.0} cr")
}

/// The average of what `price` gives at the other open stations of the
/// system that deal in the good.
fn elsewhere(
    campaign: &Campaign,
    here: StationId,
    price: impl Fn(StationId) -> Option<f64>,
) -> Option<f64> {
    let prices: Vec<f64> = (0..campaign.here.system.stations.len())
        .map(|index| StationId(u16::try_from(index).unwrap_or(u16::MAX)))
        .filter(|id| *id != here)
        .filter_map(price)
        .collect();
    #[allow(clippy::cast_precision_loss)]
    let mean = prices.iter().sum::<f64>() / prices.len() as f64;
    (!prices.is_empty()).then_some(mean)
}

/// A marker for a price against the system's average: `low` and `high` are
/// the words for a price below and above it, and `low_good` says which is good
/// for the player.
fn mark(
    price: f64,
    mean: Option<f64>,
    low: &str,
    high: &str,
    low_good: bool,
) -> Option<(String, Color)> {
    let mean = mean?;
    let (good, bad) = (GOOD, BAD);
    if price <= mean * MARK_BELOW {
        Some((low.to_owned(), if low_good { good } else { bad }))
    } else if price >= mean * MARK_ABOVE {
        Some((high.to_owned(), if low_good { bad } else { good }))
    } else {
        None
    }
}

fn module_icon(db: &ContentDb, module: &ModuleId) -> Icon {
    db.module(module)
        .and_then(|def| {
            let class = def
                .effect
                .weapon()
                .and_then(|weapon| db.weapon(weapon))
                .map(|weapon| weapon.class);
            glyph_of(def, class)
        })
        .map_or(Icon::Blank, Icon::Glyph)
}

fn module_detail(db: &ContentDb, module: &ModuleId) -> String {
    db.module(module)
        .map(|def| crate::hangar::module_summary(db, def))
        .unwrap_or_default()
}

fn hull_detail(db: &ContentDb, hull: &ShipId) -> String {
    db.ship(hull).map_or_else(String::new, |def| {
        format!(
            "{}  |  hull {:.0}  |  cargo {:.0}  |  {} mounts",
            def.class.label(),
            def.hull,
            def.cargo,
            def.mounts.len()
        )
    })
}

fn goods_panes(dock: &Dock<'_>, db: &ContentDb) -> Vec<Pane> {
    let campaign = dock.campaign();
    let station = dock.station();
    let economy = &campaign.here.economy;
    let rows = dock.rows();
    let hold = campaign
        .player
        .cargo
        .iter()
        .map(|(good, units)| {
            let market = rows.iter().find(|row| &row.good == good);
            let (price, note, enabled) = match market {
                Some(row) => (
                    format!("sells {}", credits(row.sell)),
                    mark(
                        row.sell,
                        elsewhere(campaign, station, |id| economy.sell_price(id, good).ok()),
                        "pays poorly",
                        "pays well",
                        false,
                    ),
                    true,
                ),
                None => ("not traded here".to_owned(), None, false),
            };
            Row {
                ware: Ware {
                    side: Side::Mine,
                    thing: Thing::Good(good.clone()),
                },
                icon: Icon::None,
                title: good_name(db, good),
                detail: format!("{units} in the hold"),
                price,
                note,
                enabled,
                bar: None,
            }
        })
        .collect();
    let market = rows
        .iter()
        .map(|row| Row {
            ware: Ware {
                side: Side::Theirs,
                thing: Thing::Good(row.good.clone()),
            },
            icon: Icon::None,
            title: good_name(db, &row.good),
            detail: format!("stock {:.0} of {:.0}", row.stock, row.target),
            price: format!("buy {}", credits(row.buy)),
            note: mark(
                row.buy,
                elsewhere(campaign, station, |id| {
                    economy.buy_price(id, &row.good).ok()
                }),
                "cheap",
                "dear",
                true,
            ),
            enabled: row.stock >= 1.0,
            bar: None,
        })
        .collect();
    vec![
        Pane {
            title: "Your hold",
            side: Side::Mine,
            rows: hold,
            empty: "The hold is empty.",
        },
        Pane {
            title: "Market",
            side: Side::Theirs,
            rows: market,
            empty: "Nothing for sale.",
        },
    ]
}

fn module_panes(dock: &Dock<'_>, db: &ContentDb) -> Vec<Pane> {
    let spares = dock
        .campaign()
        .player
        .modules
        .iter()
        .map(|(module, count)| {
            let offer = dock.resale_offer(&Item::Module(module.clone()));
            Row {
                ware: Ware {
                    side: Side::Mine,
                    thing: Thing::Module(module.clone()),
                },
                icon: module_icon(db, module),
                title: format!("{}  x{count}", item_name(db, &Item::Module(module.clone()))),
                detail: module_detail(db, module),
                price: offer
                    .as_ref()
                    .map_or_else(|_| String::new(), |pay| format!("sells {pay} cr")),
                note: offer.as_ref().err().map(|refusal| (reason(refusal), DIM)),
                enabled: offer.is_ok(),
                bar: None,
            }
        })
        .collect();
    let shelf = dock
        .items()
        .into_iter()
        .filter_map(|row| {
            let Item::Module(module) = &row.item else {
                return None;
            };
            Some(Row {
                ware: Ware {
                    side: Side::Theirs,
                    thing: Thing::Module(module.clone()),
                },
                icon: module_icon(db, module),
                title: format!("{}  x{}", item_name(db, &row.item), row.count),
                detail: module_detail(db, module),
                price: row
                    .price
                    .as_ref()
                    .map_or_else(|_| String::new(), |p| credits(*p)),
                note: row
                    .price
                    .as_ref()
                    .err()
                    .map(|refusal| (reason(refusal), DIM)),
                enabled: row.price.is_ok(),
                bar: None,
            })
        })
        .collect();
    vec![
        Pane {
            title: "Spare modules",
            side: Side::Mine,
            rows: spares,
            empty: "No spare modules in the hold.",
        },
        Pane {
            title: "Yard shelf",
            side: Side::Theirs,
            rows: shelf,
            empty: "The yard has no modules on its shelf.",
        },
    ]
}

fn ship_panes(dock: &Dock<'_>, db: &ContentDb) -> Vec<Pane> {
    let campaign = dock.campaign();
    let last = campaign.ships.len() == 1;
    let fleet = campaign
        .ships
        .iter()
        .enumerate()
        .map(|(index, ship)| {
            let offer = if last {
                Err("your last ship".to_owned())
            } else if ship.condition.is_some() {
                Err("repair it first".to_owned())
            } else {
                dock.resale_offer(&Item::Hull(ship.ship.clone()))
                    .map_err(|refusal| reason(&refusal))
            };
            let damage = ship
                .condition
                .as_ref()
                .map_or(0.0, alpha_content::defs::ShipCondition::hull_damage);
            Row {
                ware: Ware {
                    side: Side::Mine,
                    thing: Thing::Ship(index),
                },
                icon: Icon::Hull(ship.ship.clone()),
                title: ship_name(db, ship),
                detail: format!(
                    "{}  |  {}",
                    item_name(db, &Item::Hull(ship.ship.clone())),
                    super::prebattle::damage_summary(ship.condition.as_ref())
                ),
                price: offer
                    .as_ref()
                    .map_or_else(|_| String::new(), |pay| format!("sells {pay} cr")),
                note: offer.as_ref().err().map(|why| (why.clone(), DIM)),
                enabled: offer.is_ok(),
                bar: Some(1.0 - damage),
            }
        })
        .collect();
    let shelf = dock
        .items()
        .into_iter()
        .filter_map(|row| {
            let Item::Hull(hull) = &row.item else {
                return None;
            };
            Some(Row {
                ware: Ware {
                    side: Side::Theirs,
                    thing: Thing::Hull(hull.clone()),
                },
                icon: Icon::Hull(hull.clone()),
                title: format!("{}  x{}", item_name(db, &row.item), row.count),
                detail: hull_detail(db, hull),
                price: row
                    .price
                    .as_ref()
                    .map_or_else(|_| String::new(), |p| credits(*p)),
                note: row
                    .price
                    .as_ref()
                    .err()
                    .map(|refusal| (reason(refusal), DIM)),
                enabled: row.price.is_ok(),
                bar: None,
            })
        })
        .collect();
    vec![
        Pane {
            title: "Your fleet",
            side: Side::Mine,
            rows: fleet,
            empty: "",
        },
        Pane {
            title: "Hulls for sale",
            side: Side::Theirs,
            rows: shelf,
            empty: "The yard has no hulls on its shelf.",
        },
    ]
}

fn repair_panes(dock: &Dock<'_>, db: &ContentDb) -> Vec<Pane> {
    let rows = dock
        .campaign()
        .ships
        .iter()
        .enumerate()
        .map(|(index, ship)| {
            let quote = dock.repair_quote(index);
            let (price, note, enabled) = match &quote {
                Ok(Some(quote)) => (credits(quote.price), None, true),
                Ok(None) => (String::new(), Some(("undamaged".to_owned(), DIM)), false),
                Err(refusal) => (String::new(), Some((reason(refusal), BAD)), false),
            };
            let damage = ship
                .condition
                .as_ref()
                .map_or(0.0, alpha_content::defs::ShipCondition::hull_damage);
            Row {
                ware: Ware {
                    side: Side::Mine,
                    thing: Thing::Repair(index),
                },
                icon: Icon::Hull(ship.ship.clone()),
                title: ship_name(db, ship),
                detail: super::prebattle::damage_summary(ship.condition.as_ref()),
                price,
                note,
                enabled,
                bar: Some(1.0 - damage),
            }
        })
        .collect();
    vec![Pane {
        title: "Your fleet (damaged modules stay fitted in a refit)",
        side: Side::Mine,
        rows,
        empty: "",
    }]
}

/// The task of a contract as the player reads it.
fn task_text(db: &ContentDb, campaign: &Campaign, contract: &Contract) -> String {
    let station = campaign.issuer_name(contract);
    match &contract.task {
        Task::Delivery { good, qty } => {
            format!("Deliver {qty} {} to {station}", good_name(db, good))
        }
        Task::Bounty { name, .. } => format!("Destroy {name} (for {station})"),
    }
}

fn job_row(
    db: &ContentDb,
    campaign: &Campaign,
    contract: &Contract,
    side: Side,
    enabled: bool,
    note: Option<(String, Color)>,
) -> Row {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let by = contract.deadline.max(0.0).floor() as u64;
    Row {
        ware: Ware {
            side,
            thing: Thing::Job(contract.id),
        },
        icon: Icon::None,
        title: task_text(db, campaign, contract),
        detail: format!("by day {by}  |  +{:.0} standing", contract.standing),
        price: format!("{} cr", contract.reward),
        note,
        enabled,
        bar: None,
    }
}

fn job_panes(dock: &Dock<'_>, db: &ContentDb) -> Vec<Pane> {
    let campaign = dock.campaign();
    let held = campaign
        .contracts()
        .iter()
        .map(|contract| {
            let (enabled, note) = match &contract.task {
                Task::Delivery { good, qty } if contract.issuer == dock.station() => {
                    let carrying = campaign.player.cargo.get(good).copied().unwrap_or(0);
                    if carrying >= *qty {
                        (true, Some(("hand over here".to_owned(), GOOD)))
                    } else {
                        (false, Some((format!("{carrying} of {qty} aboard"), DIM)))
                    }
                }
                Task::Delivery { .. } => (false, None),
                Task::Bounty { .. } => (false, Some(("in progress".to_owned(), DIM))),
            };
            job_row(db, campaign, contract, Side::Mine, enabled, note)
        })
        .collect();
    let board = dock
        .offers()
        .iter()
        .map(|contract| job_row(db, campaign, contract, Side::Theirs, true, None))
        .collect();
    vec![
        Pane {
            title: "Your contracts",
            side: Side::Mine,
            rows: held,
            empty: "You hold no contracts.",
        },
        Pane {
            title: "Board",
            side: Side::Theirs,
            rows: board,
            empty: "Nothing posted.",
        },
    ]
}

/// What the action button does with the selected row.
fn action_text(view_panes: &[Pane], selected: &Ware, step: usize) -> Option<String> {
    let row = view_panes
        .iter()
        .flat_map(|pane| &pane.rows)
        .find(|row| &row.ware == selected)?;
    let units = STEPS[step].map_or_else(|| "max".to_owned(), |units| units.to_string());
    let name = row.title.split("  x").next().unwrap_or(&row.title);
    Some(match (&selected.thing, selected.side) {
        (Thing::Good(_), Side::Theirs) => format!("Buy {units} {name}"),
        (Thing::Good(_), Side::Mine) => format!("Sell {units} {name}"),
        (Thing::Module(_), Side::Theirs) | (Thing::Hull(_), _) => format!("Buy {name}"),
        (Thing::Module(_) | Thing::Ship(_), _) => format!("Sell {name}"),
        (Thing::Repair(_), _) => format!("Repair {name}"),
        (Thing::Job(_), Side::Theirs) => "Take the contract".to_owned(),
        (Thing::Job(_), Side::Mine) => "Hand over the delivery".to_owned(),
    })
}

fn view(dock: &Dock<'_>, content: &GameContent, screen: &StationScreen) -> View {
    let db = content.db();
    let campaign = dock.campaign();
    let id = dock.station();
    let station = campaign.here.system.station(id);
    let state = campaign.here.economy.station(id);
    let owner = db
        .faction(&state.owner)
        .map_or("unknown", |faction| faction.name.as_str());
    let shown = tabs(state.shipyard);
    let tab = if shown.contains(&screen.tab) {
        screen.tab
    } else {
        Tab::Goods
    };
    let panes = match tab {
        Tab::Goods => goods_panes(dock, db),
        Tab::Modules => module_panes(dock, db),
        Tab::Ships => ship_panes(dock, db),
        Tab::Repair => repair_panes(dock, db),
        Tab::Jobs => job_panes(dock, db),
    };
    let selected = screen.selected.clone().filter(|selected| {
        panes
            .iter()
            .flat_map(|pane| &pane.rows)
            .any(|row| &row.ware == selected)
    });
    View {
        title: station.name.clone(),
        subtitle: format!(
            "{owner}  |  {}  |  size {:.1}, population {:.0}%{}",
            super::standing_text(campaign, &state.owner),
            state.size,
            state.population * 100.0,
            if state.shipyard { "  |  shipyard" } else { "" }
        ),
        purse: format!(
            "Credits {}   Hold {:.0} / {:.0}",
            campaign.player.credits,
            dock.cargo_volume(),
            campaign.player.capacity
        ),
        tabs: shown.iter().map(|t| (*t, *t == tab)).collect(),
        action: selected
            .as_ref()
            .and_then(|selected| action_text(&panes, selected, screen.step)),
        panes,
        selected,
        step: (tab == Tab::Goods).then_some(screen.step),
        message: screen.message.clone(),
        yard: state.shipyard,
    }
}

#[allow(clippy::too_many_arguments)]
fn render(
    mut commands: Commands,
    mut campaign: ResMut<ActiveCampaign>,
    mut screen: ResMut<StationScreen>,
    content: Res<GameContent>,
    mut images: ResMut<Assets<Image>>,
    mut icons: Local<HashMap<(ShipId, bool), Handle<Image>>>,
    panel: Query<Entity, With<Panel>>,
) {
    let Some(dock) = campaign.0.docked() else {
        return;
    };
    let Ok(panel) = panel.single() else {
        return;
    };
    let wanted = view(&dock, &content, &screen);
    if wanted.selected != screen.selected {
        screen.selected.clone_from(&wanted.selected);
    }
    if screen.shown.as_ref() == Some(&wanted) {
        return;
    }
    let db = content.db();
    let mut icon = |hull: &ShipId, theirs: bool| -> Handle<Image> {
        icons
            .entry((hull.clone(), theirs))
            .or_insert_with(|| {
                let tint = if theirs { DIM } else { style::ACCENT };
                db.ship(hull)
                    .map(|def| images.add(hull_icon(def, tint, 48)))
                    .unwrap_or_default()
            })
            .clone()
    };
    let scroll = screen.scroll;
    commands.entity(panel).despawn_children();
    commands.entity(panel).with_children(|panel| {
        panel.spawn(label(&wanted.title, kit::size::TITLE, VALUE));
        panel.spawn(label(&wanted.subtitle, kit::size::SMALL, DIM));
        panel
            .spawn(Node {
                column_gap: px(6.0),
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(|bar| {
                for (tab, on) in &wanted.tabs {
                    tab_button(bar, tab.label(), *on, Button::Tab(*tab));
                }
                bar.spawn(Node {
                    flex_grow: 1.0,
                    ..default()
                });
                bar.spawn(label(&wanted.purse, kit::size::BODY, VALUE));
            });
        panel
            .spawn(Node {
                column_gap: px(10.0),
                width: percent(100.0),
                ..default()
            })
            .with_children(|panes| {
                for pane in &wanted.panes {
                    let at = usize::from(pane.side == Side::Theirs);
                    spawn_pane(panes, pane, wanted.selected.as_ref(), scroll[at], &mut icon);
                }
            });
        panel.spawn((
            label(&wanted.message, kit::size::BODY, style::WARNING),
            Node {
                min_height: px(16.0),
                ..default()
            },
        ));
        panel
            .spawn(Node {
                column_gap: px(6.0),
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(|bar| {
                if let Some(step) = wanted.step {
                    for (index, units) in STEPS.iter().enumerate() {
                        let text =
                            units.map_or_else(|| "Max".to_owned(), |units| units.to_string());
                        tab_button(bar, &text, index == step, Button::Step(index));
                    }
                }
                bar.spawn(Node {
                    flex_grow: 1.0,
                    ..default()
                });
                let text = wanted.action.as_deref().unwrap_or("Select something");
                button(bar, text, wanted.action.is_some(), Button::Act);
                if wanted.yard {
                    button(bar, "Refit", false, Button::Refit);
                }
                button(bar, "Undock", false, Button::Undock);
            });
    });
    screen.shown = Some(wanted);
}

fn spawn_pane(
    parent: &mut ChildSpawnerCommands,
    pane: &Pane,
    selected: Option<&Ware>,
    scroll: f32,
    icon: &mut impl FnMut(&ShipId, bool) -> Handle<Image>,
) {
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            flex_basis: px(0.0),
            row_gap: px(4.0),
            ..default()
        })
        .with_children(|column| {
            column.spawn(label(pane.title, kit::size::HEADING, style::ACCENT));
            let position = ScrollPosition(Vec2::new(0.0, scroll));
            column
                .spawn((
                    Node {
                        height: vh(52.0),
                        overflow: Overflow::scroll_y(),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                    position,
                    BackgroundColor(Color::srgba(0.05, 0.085, 0.13, 0.6)),
                    Outline::new(px(1.0), px(0.0), Color::srgba(0.16, 0.28, 0.4, 0.6)),
                    PaneBody(pane.side),
                    Pickable::default(),
                ))
                .with_children(|body| {
                    body.spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            flex_shrink: 0.0,
                            width: percent(100.0),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|list| {
                        if pane.rows.is_empty() && !pane.empty.is_empty() {
                            list.spawn((
                                label(pane.empty, kit::size::BODY, DIM),
                                Node {
                                    margin: UiRect::all(px(10.0)),
                                    ..default()
                                },
                            ));
                        }
                        for row in &pane.rows {
                            spawn_row(list, row, selected == Some(&row.ware), icon);
                        }
                    });
                });
        });
}

fn row_background(selected: bool, hovered: bool) -> Color {
    let alpha = match (selected, hovered) {
        (true, _) => 0.85,
        (false, true) => 0.45,
        (false, false) => 0.0,
    };
    Color::srgba(0.12, 0.2, 0.3, alpha)
}

/// Whether a row is the selected one, for its hover look.
#[derive(Component)]
struct RowLook {
    selected: bool,
}

fn spawn_row(
    parent: &mut ChildSpawnerCommands,
    row: &Row,
    selected: bool,
    icon: &mut impl FnMut(&ShipId, bool) -> Handle<Image>,
) {
    let text_color = if row.enabled { VALUE } else { DIM };
    parent
        .spawn((
            Node {
                width: percent(100.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: px(8.0),
                padding: UiRect::axes(px(8.0), px(5.0)),
                ..default()
            },
            BackgroundColor(row_background(selected, false)),
            Outline::new(
                px(1.0),
                px(0.0),
                if selected {
                    kit::button_outline(true, true)
                } else {
                    Color::NONE
                },
            ),
            row.ware.clone(),
            RowLook { selected },
            Pickable::default(),
        ))
        .with_children(|line| {
            spawn_icon(line, &row.icon, row.ware.side == Side::Theirs, icon);
            line.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    flex_basis: px(0.0),
                    row_gap: px(1.0),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|text| {
                text.spawn(label(&row.title, kit::size::BODY, text_color));
                text.spawn(label(&row.detail, kit::size::SMALL, DIM));
                if let Some(fraction) = row.bar {
                    let color = match fraction {
                        f if f > 0.7 => GOOD,
                        f if f > 0.35 => style::WARNING,
                        _ => style::DANGER,
                    };
                    kit::bar(text, fraction, color);
                }
            });
            line.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::FlexEnd,
                    flex_shrink: 0.0,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|right| {
                right.spawn(label(&row.price, kit::size::BODY, text_color));
                if let Some((note, color)) = &row.note {
                    right.spawn(label(note, kit::size::SMALL, *color));
                }
            });
        });
}

fn spawn_icon(
    parent: &mut ChildSpawnerCommands,
    icon: &Icon,
    theirs: bool,
    hull: &mut impl FnMut(&ShipId, bool) -> Handle<Image>,
) {
    match icon {
        Icon::None => {}
        Icon::Blank => {
            parent.spawn((
                Node {
                    width: px(28.0),
                    flex_shrink: 0.0,
                    ..default()
                },
                Pickable::IGNORE,
            ));
        }
        Icon::Glyph(glyph) => kit::glyph_icon(parent, *glyph, 28.0),
        Icon::Hull(ship) => {
            parent.spawn((
                Node {
                    width: px(34.0),
                    height: px(34.0),
                    flex_shrink: 0.0,
                    ..default()
                },
                ImageNode::new(hull(ship, theirs)),
                Pickable::IGNORE,
            ));
        }
    }
}

/// A tab or quantity toggle.
fn tab_button(parent: &mut ChildSpawnerCommands, text: &str, on: bool, action: Button) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(12.0), px(5.0)),
                ..default()
            },
            BackgroundColor(kit::toggle_background(on)),
            Outline::new(px(1.0), px(0.0), kit::toggle_outline(on)),
            action,
            Pickable::default(),
        ))
        .with_child(label(text, kit::size::BODY, kit::toggle_text(on)));
}

fn button(parent: &mut ChildSpawnerCommands, text: &str, primary: bool, action: Button) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(14.0), px(7.0)),
                ..default()
            },
            BackgroundColor(kit::button_background(primary, false)),
            Outline::new(px(1.0), px(0.0), kit::button_outline(primary, false)),
            Look { primary },
            action,
            Pickable::default(),
        ))
        .with_child(label(text, kit::size::BODY, VALUE));
}

fn on_button_click(
    click: On<PointerClick>,
    buttons: Query<&Button>,
    mut screen: ResMut<StationScreen>,
) {
    let Ok(button) = buttons.get(click.event_target()) else {
        return;
    };
    match *button {
        Button::Tab(tab) => switch_tab(&mut screen, tab),
        Button::Step(step) => screen.step = step,
        Button::Act => {
            if let Some(selected) = screen.selected.clone() {
                screen.request = Some(Request::Move(selected));
            }
        }
        Button::Refit => screen.request = Some(Request::Refit),
        Button::Undock => screen.request = Some(Request::Undock),
    }
}

fn on_row_click(click: On<PointerClick>, rows: Query<&Ware>, mut screen: ResMut<StationScreen>) {
    if let Ok(ware) = rows.get(click.event_target()) {
        screen.selected = Some(ware.clone());
    }
}

fn on_hover(
    over: On<PointerOver>,
    mut rows: Query<(&RowLook, &mut BackgroundColor), Without<Look>>,
    mut buttons: Query<(&Look, &mut BackgroundColor, &mut Outline)>,
) {
    let target = over.event_target();
    if let Ok((look, mut background)) = rows.get_mut(target) {
        background.0 = row_background(look.selected, true);
    }
    if let Ok((look, mut background, mut outline)) = buttons.get_mut(target) {
        background.0 = kit::button_background(look.primary, true);
        outline.color = kit::button_outline(look.primary, true);
    }
}

fn on_leave(
    out: On<PointerOut>,
    mut rows: Query<(&RowLook, &mut BackgroundColor), Without<Look>>,
    mut buttons: Query<(&Look, &mut BackgroundColor, &mut Outline)>,
) {
    let target = out.event_target();
    if let Ok((look, mut background)) = rows.get_mut(target) {
        background.0 = row_background(look.selected, false);
    }
    if let Ok((look, mut background, mut outline)) = buttons.get_mut(target) {
        background.0 = kit::button_background(look.primary, false);
        outline.color = kit::button_outline(look.primary, false);
    }
}

/// Dragging a row shows a copy of its title under the pointer.
fn on_drag_start(
    start: On<PointerDragStart>,
    rows: Query<&Ware>,
    mut screen: ResMut<StationScreen>,
    mut commands: Commands,
) {
    if start.button != PointerButton::Primary {
        return;
    }
    let Ok(ware) = rows.get(start.event_target()) else {
        return;
    };
    let title = screen
        .shown
        .as_ref()
        .and_then(|view| {
            view.panes
                .iter()
                .flat_map(|pane| &pane.rows)
                .find(|row| &row.ware == ware)
        })
        .map(|row| row.title.clone())
        .unwrap_or_default();
    screen.dragging = Some(ware.clone());
    let (mut node, background, outline) = kit::panel();
    node.position_type = PositionType::Absolute;
    node.padding = UiRect::axes(px(10.0), px(5.0));
    commands.spawn((
        Name::new("dragged ware"),
        node,
        background,
        outline,
        GlobalZIndex(50),
        Pickable::IGNORE,
        Ghost,
        DespawnOnExit(AppState::Campaign),
        children![label(title, kit::size::BODY, VALUE)],
    ));
}

fn on_drag_end(
    _end: On<PointerDragEnd>,
    mut screen: ResMut<StationScreen>,
    ghosts: Query<Entity, With<Ghost>>,
    mut commands: Commands,
) {
    screen.dragging = None;
    for ghost in &ghosts {
        commands.entity(ghost).despawn();
    }
}

/// A row dropped on the other pane moves across.
fn on_drop(
    drop: On<PointerDragDrop>,
    panes: Query<&PaneBody>,
    rows: Query<&Ware>,
    mut screen: ResMut<StationScreen>,
) {
    let (Ok(pane), Ok(ware)) = (panes.get(drop.event_target()), rows.get(drop.dropped)) else {
        return;
    };
    if pane.0 != ware.side {
        screen.selected = Some(ware.clone());
        screen.request = Some(Request::Move(ware.clone()));
    }
}

fn follow_ghost(
    window: Query<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    mut ghosts: Query<&mut Node, With<Ghost>>,
) {
    let Some(at) = window.single().ok().and_then(Window::cursor_position) else {
        return;
    };
    for mut node in &mut ghosts {
        node.left = px(at.x / ui_scale.0 + 12.0);
        node.top = px(at.y / ui_scale.0 + 6.0);
    }
}

/// The wheel scrolls a pane; where it is stays across rebuilds.
fn on_scroll(
    scroll: On<PointerScroll>,
    mut panes: Query<(&PaneBody, &mut ScrollPosition, &ComputedNode, &Children)>,
    sizes: Query<&ComputedNode>,
    mut screen: ResMut<StationScreen>,
) {
    let Ok((pane, mut position, node, children)) = panes.get_mut(scroll.event_target()) else {
        return;
    };
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.y,
        MouseScrollUnit::Pixel => scroll.y / 40.0,
    };
    let content = children
        .first()
        .and_then(|child| sizes.get(*child).ok())
        .map_or(0.0, |content| {
            content.size().y * content.inverse_scale_factor()
        });
    let visible = node.size().y * node.inverse_scale_factor();
    let most = (content - visible).max(0.0);
    position.y = (position.y - lines * LINE_PX).clamp(0.0, most);
    screen.scroll[usize::from(pane.0 == Side::Theirs)] = position.y;
}
