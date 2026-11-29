//! A deal: trades with a station collected first and settled together.
//!
//! Buying and selling one good back and forth loses the spread, so the player
//! puts a deal together first; a [`Deal`] keeps each good and module as one net
//! amount, so moving something back cancels it at no cost. [`Dock::quote`]
//! prices the whole deal and [`Dock::settle`] carries it out, all or nothing.

use crate::dock::{Dock, ItemError, TradeError};
use crate::economy::Item;
use alpha_content::prelude::{ContentDb, GoodId, ModuleId, ShipId};
use std::collections::{BTreeMap, BTreeSet};

/// What the player means to trade, not yet carried out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Deal {
    /// Units of each good: positive to buy, negative to sell.
    pub goods: BTreeMap<GoodId, i64>,
    /// Modules: positive to buy off the shelf, negative to sell from spares.
    pub modules: BTreeMap<ModuleId, i64>,
    /// Hulls to buy off the shelf.
    pub hulls: BTreeMap<ShipId, u32>,
    /// The player's ships to sell, by index in the fleet.
    pub ships: BTreeSet<usize>,
    /// The player's ships to repair fully, by index in the fleet.
    pub repairs: BTreeSet<usize>,
}

/// One trade of a deal, in the order a deal is settled: goods and modules sold
/// first, so their money pays for the rest; repairs before any ship is sold,
/// so the fleet's indices still hold (and a ship repaired in the deal can be
/// sold in it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    SellGood(GoodId, u32),
    SellModule(ModuleId, u32),
    Repair(usize),
    BuyHull(ShipId, u32),
    SellShip(usize),
    BuyModule(ModuleId, u32),
    BuyGood(GoodId, u32),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LineError {
    #[error(transparent)]
    Trade(#[from] TradeError),
    #[error(transparent)]
    Item(#[from] ItemError),
}

/// Why a deal cannot be settled: the first line that fails.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{error}")]
pub struct DealError {
    pub line: Line,
    pub error: LineError,
}

/// What a deal comes to: the credits of each line (negative for what is paid)
/// and their sum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settlement {
    pub lines: Vec<(Line, i64)>,
    pub total: i64,
}

fn add<K: Ord + Clone>(map: &mut BTreeMap<K, i64>, key: &K, units: i64) {
    let entry = map.entry(key.clone()).or_insert(0);
    *entry += units;
    if *entry == 0 {
        map.remove(key);
    }
}

impl Deal {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.goods.is_empty()
            && self.modules.is_empty()
            && self.hulls.is_empty()
            && self.ships.is_empty()
            && self.repairs.is_empty()
    }

    /// Buy (positive) or sell (negative) `units` more of `good`.
    pub fn add_good(&mut self, good: &GoodId, units: i64) {
        add(&mut self.goods, good, units);
    }

    /// Buy (positive) or sell (negative) `units` more of `module`.
    pub fn add_module(&mut self, module: &ModuleId, units: i64) {
        add(&mut self.modules, module, units);
    }

    /// Buy `units` more of `hull`, or with a negative count fewer.
    pub fn add_hull(&mut self, hull: &ShipId, units: i64) {
        let mut counts: BTreeMap<ShipId, i64> = self
            .hulls
            .iter()
            .map(|(hull, count)| (hull.clone(), i64::from(*count)))
            .collect();
        add(&mut counts, hull, units);
        self.hulls = counts
            .into_iter()
            .filter_map(|(hull, count)| Some((hull, u32::try_from(count).ok()?)))
            .filter(|(_, count)| *count > 0)
            .collect();
    }

    /// Put the player's ship at `index` in the deal, or take it out again.
    pub fn toggle_ship(&mut self, index: usize) {
        if !self.ships.remove(&index) {
            self.ships.insert(index);
        }
    }

    /// Put a full repair of the player's ship at `index` in the deal, or take
    /// it out again.
    pub fn toggle_repair(&mut self, index: usize) {
        if !self.repairs.remove(&index) {
            self.repairs.insert(index);
        }
    }

    /// Units of `good` the deal buys (positive) or sells (negative).
    #[must_use]
    pub fn good(&self, good: &GoodId) -> i64 {
        self.goods.get(good).copied().unwrap_or(0)
    }

    #[must_use]
    pub fn module(&self, module: &ModuleId) -> i64 {
        self.modules.get(module).copied().unwrap_or(0)
    }

    #[must_use]
    pub fn hull(&self, hull: &ShipId) -> u32 {
        self.hulls.get(hull).copied().unwrap_or(0)
    }

    /// The trades, in the order they are settled. Ships are sold from the last
    /// index down, so selling one does not move the next.
    #[must_use]
    pub fn lines(&self) -> Vec<Line> {
        let units = |count: i64| u32::try_from(count.unsigned_abs()).unwrap_or(u32::MAX);
        let mut lines: Vec<Line> = self
            .goods
            .iter()
            .filter(|(_, count)| **count < 0)
            .map(|(good, count)| Line::SellGood(good.clone(), units(*count)))
            .collect();
        lines.extend(
            self.modules
                .iter()
                .filter(|(_, count)| **count < 0)
                .map(|(module, count)| Line::SellModule(module.clone(), units(*count))),
        );
        lines.extend(self.repairs.iter().map(|index| Line::Repair(*index)));
        lines.extend(
            self.hulls
                .iter()
                .map(|(hull, count)| Line::BuyHull(hull.clone(), *count)),
        );
        lines.extend(self.ships.iter().rev().map(|index| Line::SellShip(*index)));
        lines.extend(
            self.modules
                .iter()
                .filter(|(_, count)| **count > 0)
                .map(|(module, count)| Line::BuyModule(module.clone(), units(*count))),
        );
        lines.extend(
            self.goods
                .iter()
                .filter(|(_, count)| **count > 0)
                .map(|(good, count)| Line::BuyGood(good.clone(), units(*count))),
        );
        lines
    }
}

impl Dock<'_> {
    /// What `deal` would come to if settled now, or the first line that would
    /// fail. Nothing changes.
    ///
    /// # Errors
    /// When a line of the deal cannot be carried out.
    pub fn quote(&self, db: &ContentDb, deal: &Deal) -> Result<Settlement, DealError> {
        let mut trial = self.campaign().clone();
        let station = self.station();
        let mut dock = Dock::new(&mut trial, station);
        dock.settle(db, deal)
    }

    /// Carry out `deal`, returning what each line came to. All or nothing:
    /// when a line fails nothing changes.
    ///
    /// # Errors
    /// When a line of the deal cannot be carried out.
    pub fn settle(&mut self, db: &ContentDb, deal: &Deal) -> Result<Settlement, DealError> {
        let mut after = self.campaign().clone();
        let mut dock = Dock::new(&mut after, self.station());
        let mut lines = Vec::new();
        for line in deal.lines() {
            let credits = dock.carry_out(db, &line).map_err(|error| DealError {
                line: line.clone(),
                error,
            })?;
            lines.push((line, credits));
        }
        let total = lines.iter().map(|(_, credits)| credits).sum();
        *self.campaign_mut() = after;
        Ok(Settlement { lines, total })
    }

    fn carry_out(&mut self, db: &ContentDb, line: &Line) -> Result<i64, LineError> {
        Ok(match line {
            Line::SellGood(good, units) => self.sell(good, *units)?,
            Line::BuyGood(good, units) => -self.buy(good, *units)?,
            Line::SellModule(module, units) => {
                let mut pay = 0;
                for _ in 0..*units {
                    pay += self.sell_module(module)?;
                }
                pay
            }
            Line::BuyModule(module, units) => {
                let mut cost = 0;
                for _ in 0..*units {
                    cost += self.buy_item(&Item::Module(module.clone()))?;
                }
                -cost
            }
            Line::BuyHull(hull, units) => {
                let mut cost = 0;
                for _ in 0..*units {
                    cost += self.buy_item(&Item::Hull(hull.clone()))?;
                }
                -cost
            }
            Line::SellShip(index) => self.sell_ship(db, *index)?,
            Line::Repair(index) => -self.repair(*index)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::Campaign;
    use crate::generate;
    use crate::system::StationId;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    fn campaign(db: &ContentDb) -> Campaign {
        Campaign::new(db, generate(db, 4).unwrap(), Some(StationId(0))).unwrap()
    }

    fn cheap_good(dock: &Dock<'_>) -> GoodId {
        dock.rows()
            .into_iter()
            .find(|row| row.stock >= 20.0 && row.buy < 100.0)
            .unwrap()
            .good
    }

    #[test]
    fn moving_something_back_cancels_it() {
        let mut deal = Deal::default();
        let good: GoodId = "base.good.food".parse().unwrap();
        deal.add_good(&good, 10);
        deal.add_good(&good, -10);
        deal.toggle_ship(1);
        deal.toggle_ship(1);
        deal.toggle_repair(0);
        deal.toggle_repair(0);
        let hull: ShipId = "base.ship.hornet".parse().unwrap();
        deal.add_hull(&hull, 2);
        deal.add_hull(&hull, -2);
        assert!(deal.is_empty());
    }

    #[test]
    fn a_deal_settles_like_its_trades_and_its_quote() {
        let db = db();
        let mut campaign = campaign(&db);
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let good = cheap_good(&dock);
        let spare: ModuleId = "base.module.cargo_hold_small".parse().unwrap();
        let mut deal = Deal::default();
        deal.add_good(&good, 5);
        deal.add_module(&spare, -1);

        let quote = dock.quote(&db, &deal).unwrap();
        let before = dock.campaign().clone();
        let mut alone = before.clone();
        let mut solo = alone.docked().unwrap();
        let pay = solo.sell_module(&spare).unwrap();
        let cost = solo.buy(&good, 5).unwrap();
        assert_eq!(quote.total, pay - cost);
        assert_eq!(*dock.campaign(), before, "a quote changes nothing");

        let settled = dock.settle(&db, &deal).unwrap();
        assert_eq!(settled, quote);
        assert_eq!(*dock.campaign(), alone);
    }

    #[test]
    fn a_deal_that_fails_anywhere_changes_nothing() {
        let db = db();
        let mut campaign = campaign(&db);
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let good = cheap_good(&dock);
        let mut deal = Deal::default();
        deal.add_good(&good, 5);
        deal.add_module(&"base.module.nothing_owned".parse().unwrap(), -1);
        let before = dock.campaign().clone();
        let error = dock.settle(&db, &deal).unwrap_err();
        assert!(matches!(error.line, Line::SellModule(..)));
        assert_eq!(*dock.campaign(), before);
    }

    #[test]
    fn a_ship_repaired_in_a_deal_can_be_sold_in_it() {
        let db = db();
        let mut campaign = campaign(&db);
        campaign.player.credits = 10_000_000;
        let hull = Item::Hull("base.ship.hornet".parse().unwrap());
        let mut dock = campaign.dock(StationId(0)).unwrap();
        dock.campaign_mut()
            .here
            .economy
            .put_item(StationId(0), &hull);
        dock.buy_item(&hull).unwrap();
        let ship = &mut dock.campaign_mut().ships[1];
        ship.condition = Some(alpha_content::prelude::ShipCondition {
            structure: 0.5,
            armor: Vec::new(),
            modules: Vec::new(),
        });
        let quote = dock.repair_quote(1).unwrap().unwrap();
        let mut deal = Deal::default();
        deal.toggle_repair(1);
        deal.toggle_ship(1);
        let settled = dock.settle(&db, &deal).unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let cost = quote.price.round() as i64;
        assert_eq!(settled.lines[0], (Line::Repair(1), -cost));
        assert!(matches!(settled.lines[1], (Line::SellShip(1), pay) if pay > 0));
        assert_eq!(dock.campaign().ships.len(), 1);
    }

    #[test]
    fn what_is_sold_pays_for_what_is_bought() {
        let db = db();
        let mut campaign = campaign(&db);
        campaign.player.credits = 0;
        let mut dock = campaign.dock(StationId(0)).unwrap();
        let good = cheap_good(&dock);
        let spare: ModuleId = "base.module.cargo_hold_small".parse().unwrap();
        let item = Item::Module(spare.clone());
        while dock
            .campaign_mut()
            .here
            .economy
            .take_item(StationId(0), &item)
        {}
        let mut deal = Deal::default();
        deal.add_module(&spare, -2);
        deal.add_good(&good, 1);
        let settled = dock.settle(&db, &deal).unwrap();
        assert!(settled.total > 0);
        assert_eq!(dock.campaign().player.credits, settled.total);
    }
}
