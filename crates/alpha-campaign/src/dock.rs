//! The player's purse and hold, and trading at a station.
//!
//! Trading goes through a [`Dock`], which only exists while the fleet is docked,
//! so "buy while flying" does not compile.

use crate::campaign::Campaign;
use crate::economy::Refusal;
use crate::system::StationId;
use alpha_content::prelude::GoodId;
use std::collections::BTreeMap;

/// The fleet can dock at a station this close, in system units.
pub const DOCK_RADIUS: f64 = 25.0;
/// Placeholder start: hulls and cargo holds replace these in C4.
pub const START_CREDITS: i64 = 2_000;
pub const START_CAPACITY: f64 = 60.0;

/// What the player owns. The only money in the simulation.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub credits: i64,
    pub cargo: BTreeMap<GoodId, u32>,
    /// Cargo volume the fleet can carry.
    pub capacity: f64,
    /// Credits the player's trades have created (sales) and destroyed
    /// (purchases) so far: the faucet and drain the balance work will tune.
    pub earned: i64,
    pub spent: i64,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            credits: START_CREDITS,
            cargo: BTreeMap::new(),
            capacity: START_CAPACITY,
            earned: 0,
            spent: 0,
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

    /// The goods this station deals in, with prices.
    #[must_use]
    pub fn rows(&self) -> Vec<MarketRow> {
        let economy = &self.campaign.economy;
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
        let Some(info) = campaign.economy.goods.get(good) else {
            return 0;
        };
        let space = ((campaign.player.capacity - campaign.cargo_volume()) / info.volume)
            .floor()
            .max(0.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let mut high = space.min(f64::from(campaign.economy.max_buy(self.station, good))) as u32;
        let affordable = |units: u32| {
            campaign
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
        let cost = to_credits(campaign.economy.buy_cost(self.station, good, units)?);
        let volume = campaign.economy.goods[good].volume * f64::from(units);
        if campaign.cargo_volume() + volume > campaign.player.capacity + 1e-9 {
            let free = campaign.player.capacity - campaign.cargo_volume();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let fits = (free / campaign.economy.goods[good].volume)
                .floor()
                .max(0.0) as u32;
            return Err(TradeError::NoCargoSpace(fits));
        }
        if cost > campaign.player.credits {
            return Err(TradeError::CannotAfford(cost));
        }
        campaign.economy.remove_stock(self.station, good, units);
        campaign.player.credits -= cost;
        campaign.player.spent += cost;
        *campaign.player.cargo.entry(good.clone()).or_insert(0) += units;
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
        let income = to_credits(campaign.economy.sell_income(self.station, good, units)?);
        campaign.economy.add_stock(self.station, good, units);
        campaign.player.credits += income;
        campaign.player.earned += income;
        if units == carrying {
            campaign.player.cargo.remove(good);
        } else {
            campaign.player.cargo.insert(good.clone(), carrying - units);
        }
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
    use alpha_content::load_mods;
    use alpha_content::prelude::{ContentDb, Relation};
    use glam::DVec2;
    use std::path::Path;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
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
        assert_eq!(campaign.station_in_range(), Some(StationId(0)));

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
            for index in 0..campaign.system.stations.len() {
                let id = StationId(u16::try_from(index).unwrap());
                campaign.fleet.position = campaign.system.station_position(id, 0.0);
                let owner_hostile = db
                    .faction(&campaign.economy.station(id).owner)
                    .unwrap()
                    .relation
                    == Relation::Hostile;
                if owner_hostile {
                    assert_eq!(campaign.dock(id).err(), Some(DockError::Closed));
                    hostile = true;
                }
            }
            campaign.economy.stations[0].abandoned = true;
            campaign.fleet.position = campaign.system.station_position(StationId(0), 0.0);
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
        let volume = dock.campaign().economy.goods[&good].volume;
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
    fn the_economy_runs_on_the_campaign_clock() {
        let db = db();
        let mut campaign = campaign(&db, 4);
        campaign.speed = TimeSpeed::X100;
        for _ in 0..5000 {
            campaign.step(DVec2::ZERO);
        }
        assert!(campaign.day > 10.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let expected = (campaign.day * 24.0).floor() as u64;
        assert_eq!(campaign.economy.hours, expected);
    }
}
