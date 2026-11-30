//! The player's purse and hold, and trading at a station.
//!
//! Trading goes through a [`Dock`], which only exists while the fleet is docked,
//! so "buy while flying" does not compile.

use crate::campaign::Campaign;
use crate::economy::Refusal;
use crate::economy::{Item, ItemQuote, ItemRefusal};
use crate::system::StationId;
use alpha_content::prelude::ContentDb;
use alpha_content::prelude::{FactionId, GoodId, ModuleId, ShipSpawn};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What the player owns. The only money in the simulation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub credits: i64,
    pub cargo: BTreeMap<GoodId, u32>,
    /// Spare modules, not fitted to any ship.
    pub modules: BTreeMap<ModuleId, u32>,
    /// Cargo volume the fleet can carry, from its hulls and fitted holds.
    pub capacity: f64,
    /// What the fleet's salvage rigs add up to, between 0 and 1 (see
    /// `Campaign::salvage_factor`); recomputed with the capacity.
    #[serde(default)]
    pub salvage: f64,
    /// Credits the player's trades have created (sales) and destroyed
    /// (purchases) so far: the faucet and drain the balance work will tune.
    pub earned: i64,
    pub spent: i64,
    /// Fatigue levels of the fleet from repeated fighting; they wear off over
    /// days (DECISIONS 0036).
    #[serde(default)]
    pub fatigue: f64,
    /// Standing with each faction (see `Campaign::standing`).
    #[serde(default)]
    pub standing: BTreeMap<FactionId, f64>,
    /// Standing trade has earned today with each faction, and the day it counts.
    #[serde(default)]
    pub traded_standing: BTreeMap<FactionId, f64>,
    #[serde(default)]
    pub trade_day: u64,
    /// Contracts the player has taken.
    #[serde(default)]
    pub contracts: Vec<crate::contracts::Contract>,
    /// Jobs the player keeps in view, held or only offered.
    #[serde(default)]
    pub pinned: Vec<crate::contracts::ContractId>,
    /// Offers seen on the boards of the stations the player docked at.
    #[serde(default)]
    pub seen: Vec<crate::contracts::Contract>,
}

impl Player {
    #[must_use]
    pub fn new(credits: i64, capacity: f64) -> Self {
        Self {
            credits,
            cargo: BTreeMap::new(),
            modules: BTreeMap::new(),
            capacity,
            salvage: 0.0,
            earned: 0,
            spent: 0,
            fatigue: 0.0,
            standing: BTreeMap::new(),
            traded_standing: BTreeMap::new(),
            trade_day: 0,
            contracts: Vec::new(),
            pinned: Vec::new(),
            seen: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DockError {
    #[error("already docked")]
    AlreadyDocked,
    #[error("too far from the station")]
    TooFar,
    #[error("the station will not let you dock")]
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TradeError {
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("you cannot afford {0} credits")]
    CannotAfford(i64),
    #[error("the hold has space for only {0} more")]
    NoCargoSpace(u32),
    #[error("you are carrying only {0}")]
    NotCarrying(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ItemError {
    #[error(transparent)]
    Refused(#[from] ItemRefusal),
    #[error("you cannot afford {0} credits")]
    CannotAfford(i64),
    #[error("you have none of these to sell")]
    NotOwned,
    #[error("you cannot sell your last ship")]
    LastShip,
    #[error("repair the ship before selling it")]
    Damaged,
    #[error("the other ships cannot carry the cargo")]
    HoldTooSmall,
}

/// One kind of item on the shipyard's shelf, with what it costs the player.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemRow {
    pub item: Item,
    /// How many the yard holds.
    pub count: u32,
    pub price: Result<f64, ItemRefusal>,
}

/// One line of a station's market, as the player sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct MarketRow {
    pub good: GoodId,
    pub stock: f64,
    pub target: f64,
    /// Price of the next unit bought and of the next unit sold.
    pub buy: f64,
    pub sell: f64,
    pub carrying: u32,
}

/// A fleet docked at a station: the only way to trade.
pub struct Dock<'a> {
    campaign: &'a mut Campaign,
    station: StationId,
}

impl<'a> Dock<'a> {
    pub(crate) fn new(campaign: &'a mut Campaign, station: StationId) -> Self {
        Self { campaign, station }
    }

    #[must_use]
    pub fn station(&self) -> StationId {
        self.station
    }

    #[must_use]
    pub fn campaign(&self) -> &Campaign {
        self.campaign
    }

    pub(crate) fn campaign_mut(&mut self) -> &mut Campaign {
        self.campaign
    }

    /// The goods this station deals in, with prices.
    #[must_use]
    pub fn rows(&self) -> Vec<MarketRow> {
        let economy = &self.campaign.here.economy;
        let state = economy.station(self.station);
        state
            .stock
            .iter()
            .filter_map(|(good, stock)| {
                Some(MarketRow {
                    good: good.clone(),
                    stock: stock.amount,
                    target: state.target(good)?,
                    buy: economy.buy_price(self.station, good).ok()?,
                    sell: economy.sell_price(self.station, good).ok()?,
                    carrying: self.campaign.player.cargo.get(good).copied().unwrap_or(0),
                })
            })
            .collect()
    }

    /// What is on the shipyard's shelf, cheapest first among what the player
    /// may buy. Empty at a station without a shipyard.
    #[must_use]
    pub fn items(&self) -> Vec<ItemRow> {
        let economy = &self.campaign.here.economy;
        let mut rows: Vec<ItemRow> = economy
            .station(self.station)
            .items
            .iter()
            .map(|(item, count)| ItemRow {
                item: item.clone(),
                count: *count,
                price: economy.shelf_price(self.station, item),
            })
            .collect();
        // Buyable first, by price; the rest keep their catalogue order.
        rows.sort_by(|a, b| match (&a.price, &b.price) {
            (Ok(x), Ok(y)) => x.total_cmp(y),
            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
            (Err(_), Err(_)) => std::cmp::Ordering::Equal,
        });
        rows
    }

    /// Buy an item off the shipyard's shelf, returning what it cost. A module
    /// goes into the hold's spare modules; a hull joins the fleet, bare.
    ///
    /// # Errors
    /// When the yard has none or will not sell it, or the player is short of
    /// credits. Nothing changes then.
    pub fn buy_item(&mut self, item: &Item) -> Result<i64, ItemError> {
        let campaign = &mut *self.campaign;
        let cost = to_credits(campaign.here.economy.shelf_price(self.station, item)?);
        if cost > campaign.player.credits {
            return Err(ItemError::CannotAfford(cost));
        }
        campaign.here.economy.take_item(self.station, item);
        campaign.player.credits -= cost;
        campaign.player.spent += cost;
        match item {
            Item::Module(module) => {
                *campaign.player.modules.entry(module.clone()).or_insert(0) += 1;
            }
            Item::Hull(ship) => {
                let cargo = campaign.here.economy.items[item].cargo;
                let faction = campaign.ships.first().and_then(|ship| ship.faction.clone());
                campaign.ships.push(ShipSpawn {
                    ship: ship.clone(),
                    name: None,
                    loadout: Vec::new(),
                    position: glam::Vec2::ZERO,
                    heading: 0.0,
                    faction,
                    ai: None,
                    group_settings: Vec::new(),
                    condition: None,
                });
                campaign.player.capacity += cargo;
            }
        }
        Ok(cost)
    }

    /// What the yard would pay for one `item`.
    ///
    /// # Errors
    /// When the yard does not want it.
    pub fn resale_offer(&self, item: &Item) -> Result<i64, ItemRefusal> {
        self.campaign
            .here
            .economy
            .resale_offer(self.station, item)
            .map(to_credits)
    }

    /// Sell one spare module from the hold to the yard, returning what it paid.
    ///
    /// # Errors
    /// When the player has no spare one or the yard does not want it. Nothing
    /// changes then.
    pub fn sell_module(&mut self, module: &ModuleId) -> Result<i64, ItemError> {
        let item = Item::Module(module.clone());
        let spares = self
            .campaign
            .player
            .modules
            .get(module)
            .copied()
            .unwrap_or(0);
        if spares == 0 {
            return Err(ItemError::NotOwned);
        }
        let pay = self.resale_offer(&item)?;
        let campaign = &mut *self.campaign;
        if spares == 1 {
            campaign.player.modules.remove(module);
        } else {
            campaign.player.modules.insert(module.clone(), spares - 1);
        }
        campaign.here.economy.put_item(self.station, &item);
        campaign.player.credits += pay;
        campaign.player.earned += pay;
        Ok(pay)
    }

    /// Sell the player's ship at `index` to the yard, returning what it paid.
    /// Only the hull is sold: its fitted modules go into the hold's spares.
    ///
    /// # Errors
    /// For the last ship, a damaged one, one whose hold the rest of the fleet
    /// cannot take over, or a hull the yard does not want. Nothing changes
    /// then.
    pub fn sell_ship(&mut self, db: &ContentDb, index: usize) -> Result<i64, ItemError> {
        let campaign = &*self.campaign;
        let Some(ship) = campaign.ships.get(index) else {
            return Err(ItemError::NotOwned);
        };
        if campaign.ships.len() == 1 {
            return Err(ItemError::LastShip);
        }
        if ship.condition.is_some() {
            return Err(ItemError::Damaged);
        }
        let item = Item::Hull(ship.ship.clone());
        let pay = self.resale_offer(&item)?;
        let mut after = self.campaign.clone();
        let ship = after.ships.remove(index);
        if after.refresh_capacity(db).is_err()
            || after.cargo_volume() > after.player.capacity + 1e-9
        {
            return Err(ItemError::HoldTooSmall);
        }
        for fitting in ship.loadout {
            *after.player.modules.entry(fitting.module).or_insert(0) += 1;
        }
        after.here.economy.put_item(self.station, &item);
        after.player.credits += pay;
        after.player.earned += pay;
        *self.campaign = after;
        Ok(pay)
    }

    /// What repairing the player's ship at `index` would cost here; `Ok(None)`
    /// when it is undamaged (or there is no such ship).
    ///
    /// # Errors
    /// When this yard cannot repair it.
    pub fn repair_quote(&self, index: usize) -> Result<Option<ItemQuote>, ItemRefusal> {
        match self.campaign.ships.get(index) {
            Some(ship) => self.campaign.here.economy.repair_quote(self.station, ship),
            None => Ok(None),
        }
    }

    /// Repair the player's ship at `index` fully, returning what it cost (0 if
    /// it was not damaged).
    ///
    /// # Errors
    /// When the yard cannot repair it or the player is short of credits.
    /// Nothing changes then.
    pub fn repair(&mut self, index: usize) -> Result<i64, ItemError> {
        let Some(quote) = self.repair_quote(index)? else {
            return Ok(0);
        };
        let campaign = &mut *self.campaign;
        let cost = to_credits(quote.price);
        if cost > campaign.player.credits {
            return Err(ItemError::CannotAfford(cost));
        }
        campaign.here.economy.take_goods(self.station, &quote.goods);
        campaign.player.credits -= cost;
        campaign.player.spent += cost;
        campaign.ships[index].condition = None;
        Ok(cost)
    }

    /// Cargo volume in use.
    #[must_use]
    pub fn cargo_volume(&self) -> f64 {
        self.campaign.cargo_volume()
    }

    /// Most units of `good` the player could buy now: limited by stock, by hold
    /// space and by money.
    #[must_use]
    pub fn max_buy(&self, good: &GoodId) -> u32 {
        let campaign = &*self.campaign;
        let Some(info) = campaign.here.economy.goods.get(good) else {
            return 0;
        };
        let space = ((campaign.player.capacity - campaign.cargo_volume()) / info.volume)
            .floor()
            .max(0.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let mut high =
            space.min(f64::from(campaign.here.economy.max_buy(self.station, good))) as u32;
        let affordable = |units: u32| {
            campaign
                .here
                .economy
                .buy_cost(self.station, good, units)
                .is_ok_and(|cost| to_credits(cost) <= campaign.player.credits)
        };
        // Cost grows with the order, so the largest affordable one is found by
        // bisection.
        let mut low = 0;
        while low < high {
            let middle = low + (high - low).div_ceil(2);
            if affordable(middle) {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        low
    }

    /// Buy `units` of `good`, returning what they cost.
    ///
    /// # Errors
    /// When the station refuses, the hold is too small or the player is short of
    /// credits. Nothing changes then.
    pub fn buy(&mut self, good: &GoodId, units: u32) -> Result<i64, TradeError> {
        let campaign = &mut *self.campaign;
        let cost = to_credits(campaign.here.economy.buy_cost(self.station, good, units)?);
        let volume = campaign.here.economy.goods[good].volume * f64::from(units);
        if campaign.cargo_volume() + volume > campaign.player.capacity + 1e-9 {
            let free = campaign.player.capacity - campaign.cargo_volume();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let fits = (free / campaign.here.economy.goods[good].volume)
                .floor()
                .max(0.0) as u32;
            return Err(TradeError::NoCargoSpace(fits));
        }
        if cost > campaign.player.credits {
            return Err(TradeError::CannotAfford(cost));
        }
        campaign
            .here
            .economy
            .remove_stock(self.station, good, units);
        campaign.player.credits -= cost;
        campaign.player.spent += cost;
        *campaign.player.cargo.entry(good.clone()).or_insert(0) += units;
        campaign.standing_from_trade(self.station, cost);
        Ok(cost)
    }

    /// Sell `units` of `good` from the hold, returning what they paid.
    ///
    /// # Errors
    /// When the player does not carry that many or the station will not take
    /// them. Nothing changes then.
    pub fn sell(&mut self, good: &GoodId, units: u32) -> Result<i64, TradeError> {
        let campaign = &mut *self.campaign;
        let carrying = campaign.player.cargo.get(good).copied().unwrap_or(0);
        if units > carrying {
            return Err(TradeError::NotCarrying(carrying));
        }
        let income = to_credits(
            campaign
                .here
                .economy
                .sell_income(self.station, good, units)?,
        );
        campaign.here.economy.add_stock(self.station, good, units);
        campaign.player.credits += income;
        campaign.player.earned += income;
        if units == carrying {
            campaign.player.cargo.remove(good);
        } else {
            campaign.player.cargo.insert(good.clone(), carrying - units);
        }
        campaign.standing_from_trade(self.station, income);
        Ok(income)
    }

    /// Leave the station; the clock goes back to the speed it had.
    pub fn undock(self) {
        self.campaign.undock();
    }
}

#[allow(clippy::cast_possible_truncation)] // prices are nowhere near i64's range
fn to_credits(amount: f64) -> i64 {
    amount.round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::TimeSpeed;
    use crate::generate;

    use alpha_content::prelude::{ContentDb, Relation};
    use glam::DVec2;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    /// A campaign with the fleet parked beside station 0.
    fn campaign(db: &ContentDb, seed: u64) -> Campaign {
        let system = generate(db, seed).unwrap();
        Campaign::new(db, system, Some(StationId(0))).unwrap()
    }

    /// A good the station deals in, with plenty in stock and a modest price.
    fn cheap_good(dock: &Dock<'_>) -> GoodId {
        dock.rows()
            .into_iter()
            .find(|row| row.stock >= 20.0 && row.buy < 100.0)
            .expect("station 0 sells something cheap")
            .good
    }

    #[test]
    fn docking_needs_range_and_an_open_station_and_pauses_the_clock() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        campaign.speed = TimeSpeed::X10;
        let far = campaign.fleet.position + DVec2::new(5000.0, 0.0);
        let near = campaign.fleet.position;
        campaign.fleet.position = far;
        assert_eq!(campaign.dock(StationId(0)).err(), Some(DockError::TooFar));
        campaign.fleet.position = near;

        let dock = campaign.dock(StationId(0)).unwrap();
        assert_eq!(dock.station(), StationId(0));
        assert_eq!(campaign.speed, TimeSpeed::Paused);
        assert!(campaign.is_docked());
        assert_eq!(
            campaign.dock(StationId(0)).err(),
            Some(DockError::AlreadyDocked)
        );
        let day = campaign.day;
        campaign.step(DVec2::X);
        assert_eq!(campaign.day, day, "no time passes while docked");

        campaign.docked().unwrap().undock();
        assert_eq!(campaign.speed, TimeSpeed::X10);
        assert!(!campaign.is_docked());
    }

    #[test]
    fn hostile_and_abandoned_stations_refuse_the_player() {
        let db = db();
        let (mut hostile, mut abandoned) = (false, false);
        for seed in 0..60 {
            let mut campaign = campaign(&db, seed);
            for index in 0..campaign.here.system.stations.len() {
                let id = StationId(u16::try_from(index).unwrap());
                campaign.fleet.position = campaign.here.system.station_position(id, 0.0);
                let owner_hostile = db
                    .faction(&campaign.here.economy.station(id).owner)
                    .unwrap()
                    .relation
                    == Relation::Hostile;
                if owner_hostile {
                    assert_eq!(campaign.dock(id).err(), Some(DockError::Closed));
                    hostile = true;
                }
            }
            campaign.here.economy.stations[0].abandoned = true;
            campaign.fleet.position = campaign.here.system.station_position(StationId(0), 0.0);
            assert_eq!(campaign.dock(StationId(0)).err(), Some(DockError::Closed));
            abandoned = true;
        }
        assert!(hostile && abandoned);
    }

    #[test]
    fn buying_and_selling_move_goods_credits_and_prices() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let good = cheap_good(&dock);
        let before = dock.campaign().player.credits;
        let stock_before = dock
            .rows()
            .into_iter()
            .find(|r| r.good == good)
            .unwrap()
            .stock;
        let price_before = dock
            .rows()
            .into_iter()
            .find(|r| r.good == good)
            .unwrap()
            .buy;

        let cost = dock.buy(&good, 5).unwrap();
        let after = dock.campaign();
        assert_eq!(after.player.credits, before - cost);
        assert_eq!(after.player.cargo[&good], 5);
        assert_eq!(after.player.spent, cost);
        let row = dock.rows().into_iter().find(|r| r.good == good).unwrap();
        assert!((row.stock - (stock_before - 5.0)).abs() < 1e-9);
        assert!(row.buy > price_before, "buying makes the good dearer");

        // Selling it straight back loses money to the spread.
        let income = dock.sell(&good, 5).unwrap();
        assert!(income < cost, "{income} should be less than {cost}");
        assert!(!dock.campaign().player.cargo.contains_key(&good));
        assert_eq!(dock.campaign().player.earned, income);
    }

    #[test]
    fn trades_that_cannot_happen_change_nothing() {
        let db = db();
        let missing: GoodId = "base.good.nothing".parse().unwrap();

        // Too little money.
        let mut campaign = campaign(&db, 4);
        campaign.player.credits = 1;
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let good = cheap_good(&dock);
        let snapshot = dock.campaign().clone();
        assert!(matches!(
            dock.buy(&good, 5),
            Err(TradeError::CannotAfford(_))
        ));
        assert_eq!(dock.max_buy(&good), 0);
        assert_eq!(*dock.campaign(), snapshot);

        // A hold that is too small.
        let mut campaign = self::campaign(&db, 4);
        campaign.player.capacity = 1.0;
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let volume = dock.campaign().here.economy.goods[&good].volume;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let units = (1.0 / volume).floor() as u32;
        let snapshot = dock.campaign().clone();
        assert!(matches!(
            dock.buy(&good, units + 1),
            Err(TradeError::NoCargoSpace(fits)) if fits == units
        ));
        assert_eq!(*dock.campaign(), snapshot);

        // Things the station or the hold does not have.
        assert!(matches!(
            dock.sell(&good, 1),
            Err(TradeError::NotCarrying(0))
        ));
        assert!(matches!(
            dock.buy(&good, 1_000_000),
            Err(TradeError::NoCargoSpace(_) | TradeError::Refused(Refusal::NotEnoughStock(_)))
        ));
        assert!(matches!(
            dock.buy(&missing, 1),
            Err(TradeError::Refused(Refusal::NotDealt))
        ));
        assert_eq!(dock.max_buy(&missing), 0);
        assert_eq!(*dock.campaign(), snapshot);
    }

    #[test]
    fn max_buy_is_exactly_the_largest_order_that_works() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let good = cheap_good(&dock);
        let most = dock.max_buy(&good);
        assert!(most > 0);
        let snapshot = dock.campaign().clone();
        assert!(dock.buy(&good, most + 1).is_err(), "one more must not work");
        assert_eq!(
            *dock.campaign(),
            snapshot,
            "a refused order changes nothing"
        );
        assert!(dock.buy(&good, most).is_ok(), "max_buy must be buyable");
        assert_eq!(dock.max_buy(&good), 0, "nothing more fits or is affordable");
    }

    #[test]
    fn a_new_campaign_starts_from_the_content() {
        let db = db();
        let campaign = campaign(&db, 4);
        let start = db.campaign_start().unwrap();
        assert_eq!(campaign.player.credits, start.credits);
        assert_eq!(campaign.ships, start.ships);
        assert_eq!(campaign.player.modules["base.module.cargo_hold_small"], 2);
        // The tender carries 40 by itself and four small holds add 80.
        assert!((campaign.player.capacity - 120.0).abs() < 1e-3);
    }

    #[test]
    fn buying_takes_an_item_off_the_shelf_and_uses_no_goods() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        campaign.player.credits = 10_000_000;
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let row = dock
            .items()
            .into_iter()
            .find(|row| matches!(row.item, Item::Module(_)) && row.price.is_ok())
            .expect("the yard has a module for sale");
        let Item::Module(module) = row.item.clone() else {
            unreachable!()
        };
        let total = |dock: &Dock<'_>| dock.rows().iter().map(|row| row.stock).sum::<f64>();
        let (stock, credits) = (total(&dock), dock.campaign().player.credits);
        let spares = dock
            .campaign()
            .player
            .modules
            .get(&module)
            .copied()
            .unwrap_or(0);

        let cost = dock.buy_item(&row.item).unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let expected = row.price.unwrap().round() as i64;
        assert_eq!(cost, expected);
        assert_eq!(dock.campaign().player.credits, credits - cost);
        assert_eq!(dock.campaign().player.modules[&module], spares + 1);
        assert!((total(&dock) - stock).abs() < 1e-9, "no goods are used up");
        let held = dock.campaign().here.economy.held(StationId(0), &row.item);
        assert_eq!(held, row.count - 1);

        // Empty the shelf of it: then it cannot be bought.
        for _ in 0..held {
            dock.buy_item(&row.item).unwrap();
        }
        assert_eq!(
            dock.buy_item(&row.item),
            Err(ItemError::Refused(ItemRefusal::OutOfStock))
        );
    }

    #[test]
    fn selling_a_module_puts_it_on_the_shelf_for_a_share_of_its_price() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        let module: ModuleId = "base.module.cargo_hold_small".parse().unwrap();
        let item = Item::Module(module.clone());
        let mut dock = campaign.dock(StationId(0)).unwrap();
        while dock.campaign().here.economy.held(StationId(0), &item) > 0 {
            dock.campaign.here.economy.take_item(StationId(0), &item);
        }
        let offer = dock.resale_offer(&item).unwrap();
        let credits = dock.campaign().player.credits;
        assert_eq!(dock.sell_module(&module), Ok(offer));
        assert_eq!(dock.campaign().player.credits, credits + offer);
        assert_eq!(dock.campaign().player.modules[&module], 1);
        assert_eq!(dock.campaign().here.economy.held(StationId(0), &item), 1);
        #[allow(clippy::cast_possible_truncation)]
        let price = dock
            .campaign()
            .here
            .economy
            .shelf_price(StationId(0), &item)
            .unwrap()
            .round() as i64;
        assert!(offer < price, "{offer} should be below {price}");

        dock.sell_module(&module).unwrap();
        assert_eq!(dock.sell_module(&module), Err(ItemError::NotOwned));
    }

    #[test]
    fn selling_a_ship_sells_the_hull_and_keeps_its_modules() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        campaign.player.credits = 10_000_000;
        let mut dock = campaign.dock(StationId(0)).unwrap();
        assert_eq!(dock.sell_ship(&db, 0), Err(ItemError::LastShip));
        let hull = Item::Hull("base.ship.hornet".parse().unwrap());
        dock.campaign.here.economy.put_item(StationId(0), &hull);
        dock.buy_item(&hull).unwrap();

        // The first ship, with its fitted modules.
        let first = dock.campaign().ships[0].clone();
        let item = Item::Hull(first.ship.clone());
        while dock.campaign().here.economy.held(StationId(0), &item) > 0 {
            dock.campaign.here.economy.take_item(StationId(0), &item);
        }
        let spares: u32 = dock.campaign().player.modules.values().sum();
        let credits = dock.campaign().player.credits;
        let pay = dock.sell_ship(&db, 0).unwrap();
        let after = dock.campaign();
        assert_eq!(after.player.credits, credits + pay);
        assert_eq!(after.ships.len(), 1);
        assert_eq!(
            after.player.modules.values().sum::<u32>(),
            spares + u32::try_from(first.loadout.len()).unwrap()
        );
        assert!(
            (after.player.capacity - 4.0).abs() < 1e-3,
            "only the hornet is left"
        );
        assert_eq!(after.here.economy.held(StationId(0), &item), 1);
    }

    #[test]
    fn a_damaged_ship_or_one_carrying_the_cargo_cannot_be_sold() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        campaign.player.credits = 10_000_000;
        let hull = Item::Hull("base.ship.hornet".parse().unwrap());
        let mut dock = campaign.dock(StationId(0)).unwrap();
        dock.campaign.here.economy.put_item(StationId(0), &hull);
        dock.buy_item(&hull).unwrap();
        let good = cheap_good(&dock);
        dock.buy(&good, 10).unwrap();
        let before = dock.campaign().clone();
        assert_eq!(dock.sell_ship(&db, 0), Err(ItemError::HoldTooSmall));
        assert_eq!(*dock.campaign(), before);
        dock.undock();

        wrecked(&mut campaign);
        let mut dock = campaign.dock(StationId(0)).unwrap();
        assert_eq!(dock.sell_ship(&db, 0), Err(ItemError::Damaged));
    }

    #[test]
    fn buying_a_hull_adds_a_bare_ship_and_its_cargo() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        campaign.player.credits = 10_000_000;
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let hull = Item::Hull("base.ship.hornet".parse().unwrap());
        dock.campaign.here.economy.put_item(StationId(0), &hull);
        let ships = dock.campaign().ships.len();
        let capacity = dock.campaign().player.capacity;
        dock.buy_item(&hull).unwrap();
        let after = dock.campaign();
        assert_eq!(after.ships.len(), ships + 1);
        assert_eq!(after.ships.last().unwrap().loadout, Vec::new());
        assert!(
            (after.player.capacity - capacity - 4.0).abs() < 1e-3,
            "a hornet carries 4"
        );
    }

    #[test]
    fn items_cannot_be_bought_without_money_or_a_yard() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        campaign.player.credits = 5;
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let hold = Item::Module("base.module.cargo_hold_small".parse().unwrap());
        dock.campaign.here.economy.put_item(StationId(0), &hold);
        let snapshot = dock.campaign().clone();
        assert!(matches!(
            dock.buy_item(&hold),
            Err(ItemError::CannotAfford(_))
        ));
        assert_eq!(*dock.campaign(), snapshot);
        assert_ne!(dock.items().len(), 0);
        dock.undock();

        // A station without a yard sells nothing.
        let mut campaign = self::campaign(&db, 4);
        let plain = (0..campaign.here.system.stations.len())
            .map(|index| StationId(u16::try_from(index).unwrap()))
            .find(|id| {
                !campaign.here.economy.station(*id).shipyard && campaign.here.economy.is_open(*id)
            })
            .expect("a system has a station without a yard");
        campaign.fleet.position = campaign.here.system.station_position(plain, 0.0);
        let mut dock = campaign.dock(plain).unwrap();
        assert_eq!(dock.items().len(), 0);
        assert_eq!(
            dock.buy_item(&hold),
            Err(ItemError::Refused(ItemRefusal::NoShipyard))
        );
    }

    fn wrecked(campaign: &mut Campaign) {
        let ship = &mut campaign.ships[0];
        let fitting = ship.loadout[0].clone();
        ship.condition = Some(alpha_content::prelude::ShipCondition {
            structure: 0.5,
            armor: Vec::new(),
            modules: vec![alpha_content::prelude::ModuleCondition {
                mount: fitting.mount,
                module: fitting.module,
                health: 0.0,
                offline: true,
            }],
        });
    }

    #[test]
    fn repairs_use_up_the_yards_goods_and_cost_credits() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        campaign.player.credits = 10_000_000;
        let mut dock = campaign.dock(StationId(0)).unwrap();
        assert_eq!(dock.repair_quote(0), Ok(None), "an undamaged ship");
        assert_eq!(dock.repair(0), Ok(0));
        dock.undock();

        wrecked(&mut campaign);
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let quote = dock.repair_quote(0).unwrap().unwrap();
        assert!(quote.price > 0.0 && !quote.goods.is_empty());
        // Half a hull costs less than a new one.
        let hull = Item::Hull(dock.campaign().ships[0].ship.clone());
        let new = dock
            .campaign()
            .here
            .economy
            .item_quote(StationId(0), &hull)
            .unwrap();
        let hull_only = {
            let mut ship = dock.campaign().ships[0].clone();
            ship.condition.as_mut().unwrap().modules.clear();
            dock.campaign()
                .here
                .economy
                .repair_quote(StationId(0), &ship)
                .unwrap()
                .unwrap()
        };
        assert!(hull_only.price < new.price && hull_only.price > 0.3 * new.price);

        let total = |dock: &Dock<'_>| dock.rows().iter().map(|row| row.stock).sum::<f64>();
        let (stock, credits) = (total(&dock), dock.campaign().player.credits);
        let cost = dock.repair(0).unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let expected = quote.price.round() as i64;
        assert_eq!(cost, expected);
        assert_eq!(dock.campaign().player.credits, credits - cost);
        let used: u32 = quote.goods.iter().map(|(_, units)| units).sum();
        assert!((total(&dock) - (stock - f64::from(used))).abs() < 1e-6);
        assert_eq!(dock.campaign().ships[0].condition, None);
    }

    #[test]
    fn a_repair_without_the_money_changes_nothing() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        wrecked(&mut campaign);
        campaign.player.credits = 1;
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let before = dock.campaign().clone();
        assert!(matches!(dock.repair(0), Err(ItemError::CannotAfford(_))));
        assert_eq!(*dock.campaign(), before);
    }

    #[test]
    fn the_economy_runs_on_the_campaign_clock() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        campaign.speed = TimeSpeed::X100;
        // Out of every fleet's sight, so no fight stops the clock.
        campaign.fleet.position = DVec2::new(1.0e7, 0.0);
        for _ in 0..5000 {
            campaign.step(DVec2::ZERO);
        }
        assert!(campaign.day > 10.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let expected = (campaign.day * 24.0).floor() as u64;
        assert_eq!(campaign.here.economy.hours, expected);
    }
}
