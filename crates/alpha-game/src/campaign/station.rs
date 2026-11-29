//! The station screen while docked, in tabs: goods, and at a shipyard modules,
//! ships and repairs, then jobs. Goods, modules, ships and jobs show two panes,
//! the player's side on the left and the station's on the right.
//!
//! Goods, modules and ships are not traded at once: moving one across (by
//! dragging it onto the other pane or onto the deal, or by selecting it and
//! pressing the action button or Enter) puts it into a deal below the panes,
//! priced as a whole; Confirm settles the deal, all or nothing. A move takes
//! one, ten with Shift, a hundred with Ctrl and everything with both. Repairs,
//! contracts and deliveries happen at once.

use std::collections::HashMap;

use alpha_campaign::contracts::{Contract, ContractId, Task};
use alpha_campaign::{Campaign, Deal, Dock, Item, ItemRefusal, Line, LogKind, StationId};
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
use crate::ui::hover::{Card, HoverCard};
use crate::ui::kit::{self, BAD, DIM, GOOD, VALUE, label};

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

    /// Whether moving things on this tab goes into the deal (only jobs do
    /// not).
    fn trades(self) -> bool {
        matches!(self, Tab::Goods | Tab::Modules | Tab::Ships | Tab::Repair)
    }
}

/// The order of a shipyard's shelf.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Sort {
    #[default]
    Price,
    Name,
    /// Modules by kind (weapons by class, defence, power, engines, support),
    /// hulls by class.
    Kind,
}

impl Sort {
    const ALL: [Sort; 3] = [Sort::Price, Sort::Name, Sort::Kind];

    fn label(self) -> &'static str {
        match self {
            Sort::Price => "Price",
            Sort::Name => "Name",
            Sort::Kind => "Type",
        }
    }
}

/// The kinds of module the shelf can be narrowed to.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Group {
    Weapons,
    Defence,
    Power,
    Engines,
    Support,
}

impl Group {
    const ALL: [Group; 5] = [
        Group::Weapons,
        Group::Defence,
        Group::Power,
        Group::Engines,
        Group::Support,
    ];

    fn of(module: &alpha_content::defs::ModuleDef) -> Group {
        use alpha_content::defs::ModuleKind;
        match module.effect {
            ModuleKind::Weapon { .. } => Group::Weapons,
            ModuleKind::Shield { .. } | ModuleKind::Armor { .. } => Group::Defence,
            ModuleKind::Reactor { .. } | ModuleKind::Battery { .. } => Group::Power,
            ModuleKind::Thruster { .. } => Group::Engines,
            ModuleKind::Utility { .. } => Group::Support,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Group::Weapons => "Weapons",
            Group::Defence => "Defence",
            Group::Power => "Power",
            Group::Engines => "Engines",
            Group::Support => "Support",
        }
    }
}

/// How the shelf lists are sorted and narrowed; kept while docked.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct Shelf {
    sort: Sort,
    /// Only modules of this kind (the hull shelf ignores it).
    group: Option<Group>,
    /// Only what the player can pay for now.
    affordable: bool,
}

/// The shelf's rows of modules (or of hulls), narrowed and sorted by
/// `shelf`; and whether anything was left out.
fn shelf_items(
    dock: &Dock<'_>,
    db: &ContentDb,
    shelf: Shelf,
    hulls: bool,
) -> (Vec<alpha_campaign::ItemRow>, bool) {
    #[allow(clippy::cast_precision_loss)] // credits are far below 2^52
    let purse = dock.campaign().player.credits as f64;
    let all: Vec<_> = dock
        .items()
        .into_iter()
        .filter(|row| matches!(row.item, Item::Hull(_)) == hulls)
        .collect();
    let count = all.len();
    let mut rows: Vec<_> = all
        .into_iter()
        .filter(|row| !shelf.affordable || row.price.as_ref().is_ok_and(|p| *p <= purse))
        .filter(|row| match (&row.item, shelf.group) {
            (Item::Module(id), Some(group)) => {
                db.module(id).is_some_and(|def| Group::of(def) == group)
            }
            _ => true,
        })
        .collect();
    let narrowed = rows.len() < count;
    let kind = |item: &Item| -> (u8, String) {
        match item {
            Item::Module(id) => db.module(id).map_or((u8::MAX, String::new()), |def| {
                (
                    Group::of(def) as u8,
                    crate::hangar::module_category(db, def),
                )
            }),
            Item::Hull(id) => db.ship(id).map_or((u8::MAX, String::new()), |def| {
                (def.class as u8, String::new())
            }),
        }
    };
    match shelf.sort {
        // `items()` comes cheapest first, what cannot be bought last.
        Sort::Price => {}
        Sort::Name => rows.sort_by_cached_key(|row| item_name(db, &row.item)),
        Sort::Kind => rows.sort_by_cached_key(|row| (kind(&row.item), item_name(db, &row.item))),
    }
    (rows, narrowed)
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
    /// A line of the deal.
    Deal,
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
    /// A crate tile for a good: its initials on its kind's colour, with a
    /// bright edge for advanced goods.
    Good {
        letters: String,
        color: Color,
        advanced: bool,
    },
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
    /// The price's colour, when it says more than the default: green
    /// for income, red for a cost.
    price_color: Option<Color>,
}

#[derive(Clone, PartialEq, Debug)]
struct Pane {
    title: &'static str,
    side: Side,
    rows: Vec<Row>,
    empty: &'static str,
}

/// The deal as shown: its lines, what it comes to, and whether it can be
/// settled.
#[derive(Clone, PartialEq, Debug)]
struct DealView {
    rows: Vec<Row>,
    total: String,
    total_color: Color,
    ready: bool,
}

/// Everything the screen shows; it is built again only when this changes.
#[derive(Clone, PartialEq, Debug)]
struct View {
    title: String,
    subtitle: String,
    purse: String,
    tabs: Vec<(Tab, bool)>,
    panes: Vec<Pane>,
    deal: Option<DealView>,
    /// The shelf's sort and filter, on the tabs with a shelf, and whether the
    /// module kinds are offered.
    shelf: Option<(Shelf, bool)>,
    message: String,
    yard: bool,
}

/// What a button or a drop asked for, done by [`act`].
#[derive(Clone, Debug)]
enum Request {
    /// Move a row across: into the deal, out of it, or for repairs and jobs
    /// straight away. `None` units is everything.
    Move(Ware, Option<u32>),
    /// Take units of a thing back out of the deal.
    TakeBack(Thing, Option<u32>),
    Confirm,
    Clear,
    Refit,
    Undock,
}

#[derive(Resource, Default)]
struct StationScreen {
    tab: Tab,
    shelf: Shelf,
    message: String,
    scroll: [f32; 3],
    request: Option<Request>,
    dragging: Option<Ware>,
    hovered: Option<Ware>,
    deal: Deal,
    /// The deal's price, worked out again only when the deal or the
    /// campaign changes.
    quote: Option<Result<alpha_campaign::Settlement, alpha_campaign::DealError>>,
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
    Sort(Sort),
    Group(Option<Group>),
    Affordable,
    Confirm,
    Clear,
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
                (sync_screen, keys, act, render, follow_ghost, hover_card)
                    .chain()
                    .after(super::input)
                    .run_if(|menu: Res<crate::ui::menu::PauseMenu>| !menu.is_open())
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            );
    }
}

/// How many one move takes, from the modifier keys held: one, ten with Shift,
/// a hundred with Ctrl, everything (`None`) with both.
fn units_held(keys: &ButtonInput<KeyCode>) -> Option<u32> {
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    match (shift, ctrl) {
        (true, true) => None,
        (false, true) => Some(100),
        (true, false) => Some(10),
        (false, false) => Some(1),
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

/// Open the screen when the fleet docks and close it when it leaves. A deal
/// not confirmed is dropped.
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
}

fn switch_tab(screen: &mut StationScreen, tab: Tab) {
    if screen.tab != tab {
        screen.tab = tab;
        screen.message.clear();
        screen.scroll = [0.0; 3];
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
    let db = content.db();
    let Some(mut dock) = campaign.0.docked() else {
        return;
    };
    match request {
        Request::Refit => {
            *mode = RefitMode::Campaign;
            next.set(AppState::Hangar);
        }
        Request::Undock => dock.undock(),
        Request::Clear => {
            screen.deal = Deal::default();
            screen.quote = None;
            screen.message.clear();
        }
        Request::Confirm => {
            let deal = std::mem::take(&mut screen.deal);
            match dock.settle(db, &deal) {
                Ok(settled) => {
                    let texts: Vec<String> = settled
                        .lines
                        .iter()
                        .map(|(line, credits)| done_text(&dock, db, line, *credits))
                        .collect();
                    screen.message = format!("Deal done: {}", signed(settled.total));
                    for text in texts {
                        campaign.0.log(LogKind::Trade, text, None);
                    }
                }
                Err(error) => {
                    screen.message = capitalised(&error.to_string());
                    screen.deal = deal;
                }
            }
            screen.quote = None;
        }
        Request::Move(ware, units) => {
            let result = match ware.side {
                Side::Deal => Ok(take_back(&mut screen.deal, &ware.thing, units)),
                _ => match &ware.thing {
                    Thing::Job(_) => {
                        let done = move_now(&mut dock, &ware);
                        if let Ok(text) = &done {
                            campaign.0.log(LogKind::Trade, text.clone(), None);
                        }
                        done.map(|text| {
                            screen.message = text;
                            None
                        })
                    }
                    _ => Ok(put_in(&dock, &mut screen.deal, &ware, units)),
                },
            };
            match result {
                Ok(Some(note)) => screen.message = note,
                Ok(None) => {}
                Err(text) => screen.message = text,
            }
            screen.quote = None;
        }
        Request::TakeBack(thing, units) => {
            take_back(&mut screen.deal, &thing, units);
            screen.quote = None;
        }
    }
}

/// The side a deal line's thing came from: what is bought comes from the
/// station, what is sold from the player.
fn source(deal: &Deal, thing: &Thing) -> Side {
    let bought = match thing {
        Thing::Good(good) => deal.good(good) > 0,
        Thing::Module(module) => deal.module(module) > 0,
        Thing::Hull(_) => true,
        Thing::Ship(_) | Thing::Repair(_) | Thing::Job(_) => false,
    };
    if bought { Side::Theirs } else { Side::Mine }
}

/// Put `units` (`None`: all there is) of `ware` into the deal; a note when
/// nothing more could go in.
fn put_in(dock: &Dock<'_>, deal: &mut Deal, ware: &Ware, units: Option<u32>) -> Option<String> {
    let campaign = dock.campaign();
    let station = dock.station();
    let economy = &campaign.here.economy;
    let take = |left: i64| -> i64 {
        units
            .map_or(left, |units| i64::from(units).min(left))
            .max(0)
    };
    let moved = match (&ware.thing, ware.side) {
        (Thing::Good(good), Side::Theirs) => {
            let pending = deal.good(good).max(0);
            let stock = dock
                .rows()
                .iter()
                .find(|row| &row.good == good)
                .map_or(0, |row| whole(row.stock));
            let mut left = stock - pending;
            if units.is_none() {
                left = left.min(i64::from(dock.max_buy(good)) - pending);
            }
            let units = take(left);
            deal.add_good(good, units);
            units
        }
        (Thing::Good(good), Side::Mine) => {
            let carrying = i64::from(campaign.player.cargo.get(good).copied().unwrap_or(0));
            let units = take(carrying - (-deal.good(good)).max(0));
            deal.add_good(good, -units);
            units
        }
        (Thing::Module(module), Side::Theirs) => {
            let held = i64::from(economy.held(station, &Item::Module(module.clone())));
            let units = take(held - deal.module(module).max(0));
            deal.add_module(module, units);
            units
        }
        (Thing::Module(module), Side::Mine) => {
            let spares = i64::from(campaign.player.modules.get(module).copied().unwrap_or(0));
            let units = take(spares - (-deal.module(module)).max(0));
            deal.add_module(module, -units);
            units
        }
        (Thing::Hull(hull), _) => {
            let held = i64::from(economy.held(station, &Item::Hull(hull.clone())));
            let units = take(held - i64::from(deal.hull(hull)));
            deal.add_hull(hull, units);
            units
        }
        (Thing::Ship(index), _) => {
            if deal.ships.contains(index) {
                0
            } else {
                deal.toggle_ship(*index);
                1
            }
        }
        (Thing::Repair(index), _) => {
            let damaged = campaign
                .ships
                .get(*index)
                .is_some_and(|ship| ship.condition.is_some());
            if damaged && !deal.repairs.contains(index) {
                deal.toggle_repair(*index);
                1
            } else {
                0
            }
        }
        _ => 0,
    };
    (moved == 0).then(|| "Nothing more of that can go into the deal".to_owned())
}

/// Take `units` (`None`: all) of a deal line back out of the deal.
fn take_back(deal: &mut Deal, thing: &Thing, units: Option<u32>) -> Option<String> {
    let toward_zero = |net: i64| -> i64 {
        let units = units.map_or(net.abs(), |units| i64::from(units).min(net.abs()));
        -net.signum() * units
    };
    match thing {
        Thing::Good(good) => deal.add_good(good, toward_zero(deal.good(good))),
        Thing::Module(module) => deal.add_module(module, toward_zero(deal.module(module))),
        Thing::Hull(hull) => deal.add_hull(hull, toward_zero(i64::from(deal.hull(hull)))),
        Thing::Ship(index) => {
            if deal.ships.contains(index) {
                deal.toggle_ship(*index);
            }
        }
        Thing::Repair(index) => {
            if deal.repairs.contains(index) {
                deal.toggle_repair(*index);
            }
        }
        Thing::Job(_) => {}
    }
    None
}

#[allow(clippy::cast_possible_truncation)] // stock is far below i64's range
fn whole(amount: f64) -> i64 {
    amount.max(0.0).floor() as i64
}

/// Take a contract or hand over a delivery: these do not wait for a deal.
fn move_now(dock: &mut Dock<'_>, ware: &Ware) -> Result<String, String> {
    let error = |error: &dyn std::fmt::Display| capitalised(&error.to_string());
    match (&ware.thing, ware.side) {
        (Thing::Job(id), Side::Theirs) => dock
            .take_contract(*id)
            .map(|()| "Contract taken".to_owned())
            .map_err(|e| error(&e)),
        (Thing::Job(id), _) => dock
            .deliver(*id)
            .map(|reward| format!("Delivery handed over, paid {reward} cr"))
            .map_err(|e| error(&e)),
        _ => Err(String::new()),
    }
}

/// A deal line as the log reads it once done.
fn done_text(dock: &Dock<'_>, db: &ContentDb, line: &Line, credits: i64) -> String {
    let (verb, what) = line_words(dock.campaign(), db, line);
    let verb = match verb {
        "Buy" => "Bought",
        "Repair" => "Repaired",
        _ => "Sold",
    };
    format!("{verb} {what} for {} cr", credits.abs())
}

/// The verb and the object of a deal line: `("Buy", "10 Food")`.
fn line_words(campaign: &Campaign, db: &ContentDb, line: &Line) -> (&'static str, String) {
    let module = |module: &ModuleId| item_name(db, &Item::Module(module.clone()));
    let hull = |hull: &ShipId| item_name(db, &Item::Hull(hull.clone()));
    let ship = |index: usize| {
        campaign
            .ships
            .get(index)
            .map(|ship| ship_name(db, ship))
            .unwrap_or_default()
    };
    match line {
        Line::BuyGood(good, units) => ("Buy", format!("{units} {}", good_name(db, good))),
        Line::SellGood(good, units) => ("Sell", format!("{units} {}", good_name(db, good))),
        Line::BuyModule(id, units) => ("Buy", format!("{units} {}", module(id))),
        Line::SellModule(id, units) => ("Sell", format!("{units} {}", module(id))),
        Line::BuyHull(id, units) => ("Buy", format!("{units} {}", hull(id))),
        Line::SellShip(index) => ("Sell", ship(*index)),
        Line::Repair(index) => ("Repair", ship(*index)),
    }
}

fn line_thing(line: &Line) -> Thing {
    match line {
        Line::BuyGood(good, _) | Line::SellGood(good, _) => Thing::Good(good.clone()),
        Line::BuyModule(module, _) | Line::SellModule(module, _) => Thing::Module(module.clone()),
        Line::BuyHull(hull, _) => Thing::Hull(hull.clone()),
        Line::SellShip(index) => Thing::Ship(*index),
        Line::Repair(index) => Thing::Repair(*index),
    }
}

fn line_icon(campaign: &Campaign, db: &ContentDb, line: &Line) -> Icon {
    match line {
        Line::BuyGood(good, _) | Line::SellGood(good, _) => good_icon(db, good),
        Line::BuyModule(module, _) | Line::SellModule(module, _) => module_icon(db, module),
        Line::BuyHull(hull, _) => Icon::Hull(hull.clone()),
        Line::SellShip(index) | Line::Repair(index) => campaign
            .ships
            .get(*index)
            .map_or(Icon::Blank, |ship| Icon::Hull(ship.ship.clone())),
    }
}

/// Credits with their sign: `+272 cr`, `-187 cr`.
fn signed(credits: i64) -> String {
    if credits > 0 {
        format!("+{credits} cr")
    } else {
        format!("{credits} cr")
    }
}

/// How a goods line's price per unit compares with the system's other
/// stations: buying cheap or dear, selling for a price that pays well or
/// poorly.
fn market_mark(dock: &Dock<'_>, line: &Line, credits: i64) -> Option<(String, Color)> {
    let (good, units, buying) = match line {
        Line::BuyGood(good, units) => (good, *units, true),
        Line::SellGood(good, units) => (good, *units, false),
        _ => return None,
    };
    #[allow(clippy::cast_precision_loss)] // credits are far below 2^52
    let unit = credits.unsigned_abs() as f64 / f64::from(units.max(1));
    let economy = &dock.campaign().here.economy;
    let mean = elsewhere(dock.campaign(), dock.station(), |id| {
        if buying {
            economy.buy_price(id, good).ok()
        } else {
            economy.sell_price(id, good).ok()
        }
    });
    if buying {
        mark(unit, mean, "cheap", "dear", true)
    } else {
        mark(unit, mean, "pays poorly", "pays well", false)
    }
}

fn deal_view(dock: &Dock<'_>, db: &ContentDb, screen: &StationScreen) -> Option<DealView> {
    if screen.deal.is_empty() && !screen.tab.trades() {
        return None;
    }
    let campaign = dock.campaign();
    let quote = screen.quote.as_ref();
    let rows = screen
        .deal
        .lines()
        .into_iter()
        .map(|line| {
            let (verb, what) = line_words(campaign, db, &line);
            let credits = quote
                .and_then(|quote| quote.as_ref().ok())
                .and_then(|settled| settled.lines.iter().find(|(l, _)| *l == line))
                .map(|(_, credits)| *credits);
            let failed = quote
                .and_then(|quote| quote.as_ref().err())
                .filter(|error| error.line == line)
                .map(|error| (capitalised(&error.error.to_string()), BAD));
            let note =
                failed.or_else(|| credits.and_then(|credits| market_mark(dock, &line, credits)));
            Row {
                ware: Ware {
                    side: Side::Deal,
                    thing: line_thing(&line),
                },
                icon: line_icon(campaign, db, &line),
                title: format!("{verb} {what}"),
                detail: String::new(),
                price: credits.map_or_else(String::new, signed),
                note,
                enabled: true,
                bar: None,
                price_color: credits.map(|credits| if credits >= 0 { GOOD } else { BAD }),
            }
        })
        .collect();
    let (total, total_color, ready) = match quote {
        Some(Ok(settled)) if !screen.deal.is_empty() => (
            format!(
                "Total {}  |  credits after {}",
                signed(settled.total),
                campaign.player.credits + settled.total
            ),
            if settled.total >= 0 { GOOD } else { BAD },
            true,
        ),
        Some(Err(error)) => (capitalised(&error.to_string()), BAD, false),
        _ => (String::new(), DIM, false),
    };
    Some(DealView {
        rows,
        total,
        total_color,
        ready,
    })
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
    if price <= mean * MARK_BELOW {
        Some((low.to_owned(), if low_good { GOOD } else { BAD }))
    } else if price >= mean * MARK_ABOVE {
        Some((high.to_owned(), if low_good { BAD } else { GOOD }))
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

/// A good's tile: its initials ("Food" as `Fo`, "Advanced electronics" as
/// `AE`) on the colour of its kind.
fn good_icon(db: &ContentDb, good: &GoodId) -> Icon {
    let Some(def) = db.good(good) else {
        return Icon::Blank;
    };
    let words: Vec<&str> = def.name.split_whitespace().collect();
    let letters: String = if words.len() > 1 {
        words
            .iter()
            .take(2)
            .filter_map(|word| word.chars().next())
            .flat_map(char::to_uppercase)
            .collect()
    } else {
        def.name.chars().take(2).collect()
    };
    let tagged = |tag: &str| def.tags.iter().any(|t| t == tag);
    let color = if tagged("raw") {
        Color::srgb(0.45, 0.32, 0.22)
    } else if tagged("refined") {
        Color::srgb(0.38, 0.42, 0.48)
    } else if tagged("manufactured") {
        Color::srgb(0.17, 0.38, 0.42)
    } else if tagged("consumable") {
        Color::srgb(0.25, 0.42, 0.22)
    } else {
        Color::srgb(0.3, 0.3, 0.38)
    };
    Icon::Good {
        letters,
        color,
        advanced: tagged("advanced"),
    }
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

fn goods_panes(dock: &Dock<'_>, db: &ContentDb, deal: &Deal) -> Vec<Pane> {
    let campaign = dock.campaign();
    let station = dock.station();
    let economy = &campaign.here.economy;
    let rows = dock.rows();
    let hold = campaign
        .player
        .cargo
        .iter()
        .filter_map(|(good, units)| {
            let left = i64::from(*units) - (-deal.good(good)).max(0);
            if left <= 0 {
                return None;
            }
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
            Some(Row {
                ware: Ware {
                    side: Side::Mine,
                    thing: Thing::Good(good.clone()),
                },
                icon: good_icon(db, good),
                title: good_name(db, good),
                detail: format!("{left} in the hold"),
                price,
                note,
                enabled,
                bar: None,
                price_color: None,
            })
        })
        .collect();
    let market = rows
        .iter()
        .map(|row| {
            let left = whole(row.stock) - deal.good(&row.good).max(0);
            Row {
                ware: Ware {
                    side: Side::Theirs,
                    thing: Thing::Good(row.good.clone()),
                },
                icon: good_icon(db, &row.good),
                title: good_name(db, &row.good),
                detail: format!("stock {left} of {:.0}", row.target),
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
                enabled: left >= 1,
                bar: None,
                price_color: None,
            }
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

fn module_panes(dock: &Dock<'_>, db: &ContentDb, deal: &Deal, shelf: Shelf) -> Vec<Pane> {
    let (items, narrowed) = shelf_items(dock, db, shelf, false);
    let spares = dock
        .campaign()
        .player
        .modules
        .iter()
        .filter_map(|(module, count)| {
            let left = i64::from(*count) - (-deal.module(module)).max(0);
            if left <= 0 {
                return None;
            }
            let offer = dock.resale_offer(&Item::Module(module.clone()));
            Some(Row {
                ware: Ware {
                    side: Side::Mine,
                    thing: Thing::Module(module.clone()),
                },
                icon: module_icon(db, module),
                title: format!("{}  x{left}", item_name(db, &Item::Module(module.clone()))),
                detail: module_detail(db, module),
                price: offer
                    .as_ref()
                    .map_or_else(|_| String::new(), |pay| format!("sells {pay} cr")),
                note: offer.as_ref().err().map(|refusal| (reason(refusal), DIM)),
                enabled: offer.is_ok(),
                bar: None,
                price_color: None,
            })
        })
        .collect();
    let shelf = items
        .into_iter()
        .filter_map(|row| {
            let Item::Module(module) = &row.item else {
                return None;
            };
            let left = i64::from(row.count) - deal.module(module).max(0);
            (left > 0).then(|| Row {
                ware: Ware {
                    side: Side::Theirs,
                    thing: Thing::Module(module.clone()),
                },
                icon: module_icon(db, module),
                title: format!("{}  x{left}", item_name(db, &row.item)),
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
                price_color: None,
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
            empty: if narrowed {
                "Nothing on the shelf matches."
            } else {
                "The yard has no modules on its shelf."
            },
        },
    ]
}

fn ship_panes(dock: &Dock<'_>, db: &ContentDb, deal: &Deal, shelf: Shelf) -> Vec<Pane> {
    let (items, narrowed) = shelf_items(dock, db, shelf, true);
    let campaign = dock.campaign();
    // Selling in a deal leaves at least one ship.
    let last = campaign.ships.len() - deal.ships.len() <= 1;
    let fleet = campaign
        .ships
        .iter()
        .enumerate()
        .filter(|(index, _)| !deal.ships.contains(index))
        .map(|(index, ship)| {
            let offer = if last {
                Err("your last ship".to_owned())
            } else if ship.condition.is_some() && !deal.repairs.contains(&index) {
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
                price_color: None,
            }
        })
        .collect();
    let shelf = items
        .into_iter()
        .filter_map(|row| {
            let Item::Hull(hull) = &row.item else {
                return None;
            };
            let left = row.count.saturating_sub(deal.hull(hull));
            (left > 0).then(|| Row {
                ware: Ware {
                    side: Side::Theirs,
                    thing: Thing::Hull(hull.clone()),
                },
                icon: Icon::Hull(hull.clone()),
                title: format!("{}  x{left}", item_name(db, &row.item)),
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
                price_color: None,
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
            empty: if narrowed {
                "Nothing on the shelf matches."
            } else {
                "The yard has no hulls on its shelf."
            },
        },
    ]
}

fn repair_panes(dock: &Dock<'_>, db: &ContentDb, deal: &Deal) -> Vec<Pane> {
    let rows = dock
        .campaign()
        .ships
        .iter()
        .enumerate()
        .filter(|(index, _)| !deal.repairs.contains(index))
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
                price_color: None,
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

/// The day a contract runs out.
fn deadline_day(contract: &Contract) -> u64 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let by = contract.deadline.max(0.0).floor() as u64;
    by
}

fn job_row(
    db: &ContentDb,
    campaign: &Campaign,
    contract: &Contract,
    side: Side,
    enabled: bool,
    note: Option<(String, Color)>,
) -> Row {
    Row {
        ware: Ware {
            side,
            thing: Thing::Job(contract.id),
        },
        icon: Icon::None,
        title: task_text(db, campaign, contract),
        detail: format!(
            "by day {}  |  +{:.0} standing",
            deadline_day(contract),
            contract.standing
        ),
        price: format!("{} cr", contract.reward),
        note,
        enabled,
        bar: None,
        price_color: None,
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
    let deal = &screen.deal;
    let panes = match tab {
        Tab::Goods => goods_panes(dock, db, deal),
        Tab::Modules => module_panes(dock, db, deal, screen.shelf),
        Tab::Ships => ship_panes(dock, db, deal, screen.shelf),
        Tab::Repair => repair_panes(dock, db, deal),
        Tab::Jobs => job_panes(dock, db),
    };
    let deal = deal_view(dock, db, screen);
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
        panes,
        deal,
        message: screen.message.clone(),
        shelf: matches!(tab, Tab::Modules | Tab::Ships)
            .then_some((screen.shelf, tab == Tab::Modules)),
        yard: state.shipyard,
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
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
    let db = content.db();
    if screen.quote.is_none() && !screen.deal.is_empty() {
        screen.quote = Some(dock.quote(db, &screen.deal));
    }
    let wanted = view(&dock, &content, &screen);
    if screen.shown.as_ref() == Some(&wanted) {
        return;
    }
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
    let pane_height = if wanted.deal.is_some() { 36.0 } else { 52.0 };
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
        if let Some((shelf, groups)) = wanted.shelf {
            spawn_shelf_bar(panel, shelf, groups);
        }
        panel
            .spawn(Node {
                column_gap: px(10.0),
                width: percent(100.0),
                ..default()
            })
            .with_children(|panes| {
                for pane in &wanted.panes {
                    spawn_pane(
                        panes,
                        pane.title,
                        pane.side,
                        &pane.rows,
                        pane.empty,
                        scroll[slot(pane.side)],
                        pane_height,
                        &mut icon,
                    );
                }
            });
        if let Some(deal) = &wanted.deal {
            panel
                .spawn(Node {
                    width: percent(100.0),
                    ..default()
                })
                .with_children(|strip| {
                    spawn_pane(
                        strip,
                        "Deal",
                        Side::Deal,
                        &deal.rows,
                        "Nothing in the deal yet.",
                        scroll[slot(Side::Deal)],
                        14.0,
                        &mut icon,
                    );
                });
            panel
                .spawn(Node {
                    column_gap: px(6.0),
                    align_items: AlignItems::Center,
                    ..default()
                })
                .with_children(|bar| {
                    bar.spawn(label(&deal.total, kit::size::BODY, deal.total_color));
                    bar.spawn(Node {
                        flex_grow: 1.0,
                        ..default()
                    });
                    if !deal.rows.is_empty() {
                        button(bar, "Clear", false, Button::Clear);
                    }
                    button(bar, "Confirm", deal.ready, Button::Confirm);
                });
        }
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
                bar.spawn(Node {
                    flex_grow: 1.0,
                    ..default()
                });
                if wanted.yard {
                    button(bar, "Refit", false, Button::Refit);
                }
                button(bar, "Undock", false, Button::Undock);
            });
    });
    screen.shown = Some(wanted);
}

/// The scroll slot of a pane.
fn slot(side: Side) -> usize {
    match side {
        Side::Mine => 0,
        Side::Theirs => 1,
        Side::Deal => 2,
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_pane(
    parent: &mut ChildSpawnerCommands,
    title: &str,
    side: Side,
    rows: &[Row],
    empty: &str,
    scroll: f32,
    height: f32,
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
            column.spawn(label(title, kit::size::HEADING, style::ACCENT));
            column
                .spawn((
                    Node {
                        height: vh(height),
                        overflow: Overflow::scroll_y(),
                        // Room for the rows' outlines, which the scroll clip would cut.
                        padding: UiRect::all(px(1.0)),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                    ScrollPosition(Vec2::new(0.0, scroll)),
                    BackgroundColor(Color::srgba(0.05, 0.085, 0.13, 0.6)),
                    Outline::new(px(1.0), px(0.0), Color::srgba(0.16, 0.28, 0.4, 0.6)),
                    PaneBody(side),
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
                        if rows.is_empty() && !empty.is_empty() {
                            list.spawn((
                                label(empty, kit::size::BODY, DIM),
                                Node {
                                    margin: UiRect::all(px(10.0)),
                                    ..default()
                                },
                            ));
                        }
                        for row in rows {
                            spawn_row(list, row, icon);
                        }
                    });
                });
        });
}

fn row_background(hovered: bool) -> Color {
    Color::srgba(0.12, 0.2, 0.3, if hovered { 0.45 } else { 0.0 })
}

fn spawn_row(
    parent: &mut ChildSpawnerCommands,
    row: &Row,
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
            BackgroundColor(row_background(false)),
            row.ware.clone(),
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
                if !row.detail.is_empty() {
                    text.spawn(label(&row.detail, kit::size::SMALL, DIM));
                }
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
                right.spawn(label(
                    &row.price,
                    kit::size::BODY,
                    row.price_color.unwrap_or(text_color),
                ));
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
        Icon::Good {
            letters,
            color,
            advanced,
        } => {
            parent
                .spawn((
                    Node {
                        width: px(28.0),
                        height: px(28.0),
                        flex_shrink: 0.0,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    BackgroundColor(*color),
                    Outline::new(
                        px(1.0),
                        px(0.0),
                        if *advanced {
                            Color::srgb(0.95, 0.8, 0.4)
                        } else {
                            Color::srgba(1.0, 1.0, 1.0, 0.18)
                        },
                    ),
                    Pickable::IGNORE,
                ))
                .with_child(label(letters, kit::size::SMALL, VALUE));
        }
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

/// The shelf's sort and filter chips, over the right-hand pane; the module
/// kinds only when `groups`.
fn spawn_shelf_bar(parent: &mut ChildSpawnerCommands, shelf: Shelf, groups: bool) {
    parent
        .spawn(Node {
            width: percent(100.0),
            column_gap: px(4.0),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::FlexEnd,
            flex_wrap: FlexWrap::Wrap,
            row_gap: px(4.0),
            ..default()
        })
        .with_children(|bar| {
            bar.spawn(label("Sort", kit::size::SMALL, DIM));
            for sort in Sort::ALL {
                chip(bar, sort.label(), shelf.sort == sort, Button::Sort(sort));
            }
            if groups {
                bar.spawn((
                    label("Show", kit::size::SMALL, DIM),
                    Node {
                        margin: UiRect::left(px(10.0)),
                        ..default()
                    },
                ));
                chip(bar, "All", shelf.group.is_none(), Button::Group(None));
                for group in Group::ALL {
                    chip(
                        bar,
                        group.label(),
                        shelf.group == Some(group),
                        Button::Group(Some(group)),
                    );
                }
            }
            bar.spawn(Node {
                width: px(10.0),
                ..default()
            });
            chip(bar, "Affordable", shelf.affordable, Button::Affordable);
        });
}

/// A small toggle for the shelf bar.
fn chip(parent: &mut ChildSpawnerCommands, text: &str, on: bool, action: Button) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(8.0), px(3.0)),
                ..default()
            },
            BackgroundColor(kit::toggle_background(on)),
            Outline::new(px(1.0), px(0.0), kit::toggle_outline(on)),
            action,
            Pickable::default(),
        ))
        .with_child(label(text, kit::size::SMALL, kit::toggle_text(on)));
}

/// A tab toggle.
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
    if click.button != PointerButton::Primary {
        return;
    }
    match *button {
        Button::Tab(tab) => switch_tab(&mut screen, tab),
        Button::Confirm => {
            let ready = screen
                .shown
                .as_ref()
                .and_then(|view| view.deal.as_ref())
                .is_some_and(|deal| deal.ready);
            if ready {
                screen.request = Some(Request::Confirm);
            }
        }
        Button::Sort(sort) => screen.shelf.sort = sort,
        Button::Group(group) => screen.shelf.group = group,
        Button::Affordable => screen.shelf.affordable = !screen.shelf.affordable,
        Button::Clear => screen.request = Some(Request::Clear),
        Button::Refit => screen.request = Some(Request::Refit),
        Button::Undock => screen.request = Some(Request::Undock),
    }
}

/// A left click moves a row: into the deal (a deal line: more of it), or for
/// repairs and jobs at once. A right click takes it back out of the deal.
fn on_row_click(
    click: On<PointerClick>,
    rows: Query<&Ware>,
    keys: Res<ButtonInput<KeyCode>>,
    mut screen: ResMut<StationScreen>,
) {
    let Ok(ware) = rows.get(click.event_target()) else {
        return;
    };
    let units = units_held(&keys);
    screen.request = match click.button {
        PointerButton::Primary => {
            let side = match ware.side {
                Side::Deal => source(&screen.deal, &ware.thing),
                side => side,
            };
            Some(Request::Move(
                Ware {
                    side,
                    thing: ware.thing.clone(),
                },
                units,
            ))
        }
        PointerButton::Secondary => Some(Request::TakeBack(ware.thing.clone(), units)),
        PointerButton::Middle => return,
    };
}

fn on_hover(
    over: On<PointerOver>,
    mut rows: Query<(&Ware, &mut BackgroundColor), Without<Look>>,
    mut buttons: Query<(&Look, &mut BackgroundColor, &mut Outline)>,
    screen: Option<ResMut<StationScreen>>,
) {
    let target = over.event_target();
    if let Ok((ware, mut background)) = rows.get_mut(target) {
        background.0 = row_background(true);
        if let Some(mut screen) = screen {
            screen.hovered = Some(ware.clone());
        }
    }
    if let Ok((look, mut background, mut outline)) = buttons.get_mut(target) {
        background.0 = kit::button_background(look.primary, true);
        outline.color = kit::button_outline(look.primary, true);
    }
}

fn on_leave(
    out: On<PointerOut>,
    mut rows: Query<(&Ware, &mut BackgroundColor), Without<Look>>,
    mut buttons: Query<(&Look, &mut BackgroundColor, &mut Outline)>,
    screen: Option<ResMut<StationScreen>>,
) {
    let target = out.event_target();
    if let Ok((ware, mut background)) = rows.get_mut(target) {
        background.0 = row_background(false);
        if let Some(mut screen) = screen
            && screen.hovered.as_ref() == Some(ware)
        {
            screen.hovered = None;
        }
    }
    if let Ok((look, mut background, mut outline)) = buttons.get_mut(target) {
        background.0 = kit::button_background(look.primary, false);
        outline.color = kit::button_outline(look.primary, false);
    }
}

/// The card for the row under the pointer, unless something is being dragged.
fn hover_card(
    mut campaign: ResMut<ActiveCampaign>,
    screen: Res<StationScreen>,
    content: Res<GameContent>,
    mut card: ResMut<HoverCard>,
) {
    let (Some(ware), None) = (&screen.hovered, &screen.dragging) else {
        return;
    };
    let Some(dock) = campaign.0.docked() else {
        return;
    };
    if let Some(found) = ware_card(&dock, content.db(), &ware.thing) {
        card.show(found);
    }
}

fn ware_card(dock: &Dock<'_>, db: &ContentDb, thing: &Thing) -> Option<Card> {
    let campaign = dock.campaign();
    let station = dock.station();
    let economy = &campaign.here.economy;
    Some(match thing {
        Thing::Good(good) => {
            let def = db.good(good)?;
            let mut card = Card::new(&def.name, VALUE)
                .dim(def.description.clone())
                .line(format!(
                    "base value {:.0} cr  |  volume {}",
                    def.base_value, def.volume
                ));
            if let Some(row) = dock.rows().into_iter().find(|row| &row.good == good) {
                card = card.line(format!(
                    "here: buy {}  |  sell {}",
                    credits(row.buy),
                    credits(row.sell)
                ));
            }
            if let Some(mean) = elsewhere(campaign, station, |id| economy.buy_price(id, good).ok())
            {
                card = card.dim(format!("elsewhere in the system: buy {}", credits(mean)));
            }
            card
        }
        Thing::Module(module) => {
            let def = db.module(module)?;
            Card::new(&def.name, VALUE)
                .dim(def.description.clone())
                .line(crate::hangar::module_summary(db, def))
                .line(format!("mass {}  |  tier {}", def.mass, def.tier))
        }
        Thing::Hull(hull) => {
            let def = db.ship(hull)?;
            Card::new(&def.name, VALUE)
                .dim(def.description.clone())
                .line(hull_detail(db, hull))
                .line(format!("mass {}  |  tier {}", def.mass, def.tier))
        }
        Thing::Ship(index) | Thing::Repair(index) => {
            let ship = campaign.ships.get(*index)?;
            let fitted = kit::counted_list(
                ship.loadout
                    .iter()
                    .map(|fitting| item_name(db, &Item::Module(fitting.module.clone()))),
            );
            Card::new(ship_name(db, ship), VALUE)
                .line(format!(
                    "{}  |  {}",
                    item_name(db, &Item::Hull(ship.ship.clone())),
                    super::prebattle::damage_summary(ship.condition.as_ref())
                ))
                .dim(if fitted.is_empty() {
                    "nothing fitted".to_owned()
                } else {
                    fitted
                })
        }
        Thing::Job(id) => {
            let contract = campaign
                .contracts()
                .iter()
                .chain(&dock.offers())
                .find(|contract| contract.id == *id)?
                .clone();
            Card::new(task_text(db, campaign, &contract), VALUE)
                .line(format!(
                    "pays {} cr and {:.0} standing",
                    contract.reward, contract.standing
                ))
                .dim(format!("due by day {}", deadline_day(&contract)))
        }
    })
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
                .chain(view.deal.iter().flat_map(|deal| &deal.rows))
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

/// A row dropped elsewhere moves: a pane's row onto the other pane or the
/// deal goes into the deal, a deal line onto a pane comes back out.
fn on_drop(
    drop: On<PointerDragDrop>,
    panes: Query<&PaneBody>,
    rows: Query<&Ware>,
    keys: Res<ButtonInput<KeyCode>>,
    mut screen: ResMut<StationScreen>,
) {
    let (Ok(pane), Ok(ware)) = (panes.get(drop.event_target()), rows.get(drop.dropped)) else {
        return;
    };
    let moves = match ware.side {
        Side::Deal => pane.0 != Side::Deal,
        side => pane.0 != side,
    };
    if moves {
        screen.request = Some(Request::Move(ware.clone(), units_held(&keys)));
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
    screen.scroll[slot(pane.0)] = position.y;
}
