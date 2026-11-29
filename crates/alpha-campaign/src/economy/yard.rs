//! Shipyard shelves: the modules and hulls a yard has on hand.
//!
//! Nothing is built to order. Once a game day every yard rolls: each item on
//! the shelf may be taken apart (part of its recipe goes back into stock), and
//! for each item the shelf is short of its target one may arrive, mostly built
//! from the yard's own goods, sometimes a stray part from elsewhere. The rolls
//! are seeded by the system seed, the hour and the station, so the shelves
//! replay exactly and need no saved generator state.

use super::{Buyer, Economy, Item, ItemRefusal, StationState, whole};
use crate::system::StationId;
use alpha_content::prelude::{GoodId, Ingredient};
use alpha_sim::rng::Rng;

impl Economy {
    /// Items the yard keeps on its shelf at its current size and population.
    fn shelf_target(&self, station: &StationState) -> u32 {
        whole((f64::from(self.rules.yards.stock_per_size) * station.scale()).round())
    }

    fn yard_rng(&self, id: StationId, salt: u64) -> Rng {
        Rng::new(
            self.seed
                ^ self.hours.wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (u64::from(id.0) << 48)
                ^ salt,
        )
    }

    /// Fill every yard's shelf to its target from its own builds, without
    /// using up goods: the state of a fresh campaign.
    pub(super) fn stock_shelves(&mut self) {
        for index in 0..self.stations.len() {
            let id = StationId(u16::try_from(index).unwrap_or(u16::MAX));
            let station = self.station(id);
            if !station.shipyard || station.abandoned {
                continue;
            }
            let mut rng = self.yard_rng(id, 0x5E1F);
            for _ in 0..self.shelf_target(station) {
                if let Some(item) = self.pick_build(id, &mut rng) {
                    self.put_item(id, &item);
                }
            }
        }
    }

    /// One game day of a yard's shelf: take apart, then restock.
    pub(super) fn step_yard(&mut self, id: StationId) {
        let station = self.station(id);
        if !station.shipyard || station.abandoned {
            return;
        }
        let yards = self.rules.yards;
        let mut rng = self.yard_rng(id, 0);
        let held: Vec<(Item, u32)> = station
            .items
            .iter()
            .map(|(item, count)| (item.clone(), *count))
            .collect();
        for (item, count) in held {
            for _ in 0..count {
                if rng.chance(yards.dismantle_chance) {
                    self.dismantle(id, &item);
                }
            }
        }
        let station = self.station(id);
        let have: u32 = station.items.values().sum();
        for _ in have..self.shelf_target(station) {
            if !rng.chance(yards.arrival_chance) {
                continue;
            }
            let item = if rng.chance(yards.stray_share) {
                // shortcut: a stray part is any catalogue item; once factions
                // produce, it should come from what is made nearby.
                let index = below(&mut rng, self.items.len());
                let Some(item) = self.items.keys().nth(index).cloned() else {
                    continue;
                };
                if self.held(id, &item) >= yards.max_each {
                    continue;
                }
                item
            } else {
                let Some(item) = self.pick_build(id, &mut rng) else {
                    continue;
                };
                if let Ok(quote) = self.item_quote_as(id, &item, Buyer::Npc) {
                    self.take_goods(id, &quote.goods);
                }
                item
            };
            self.put_item(id, &item);
        }
    }

    /// An item the yard can build from its stock now, favouring what it holds
    /// fewer of; `None` when it can build nothing it has room for.
    fn pick_build(&self, id: StationId, rng: &mut Rng) -> Option<Item> {
        let max_each = self.rules.yards.max_each;
        let candidates: Vec<(&Item, f32)> = self
            .items
            .keys()
            .filter_map(|item| {
                let held = self.held(id, item);
                (held < max_each && self.item_quote_as(id, item, Buyer::Npc).is_ok()).then(|| {
                    (
                        item,
                        1.0 / (1.0 + f32::from(u16::try_from(held).unwrap_or(u16::MAX))),
                    )
                })
            })
            .collect();
        let total: f32 = candidates.iter().map(|(_, weight)| weight).sum();
        let mut roll = rng.f32() * total;
        for (item, weight) in &candidates {
            roll -= weight;
            if roll < 0.0 {
                return Some((*item).clone());
            }
        }
        candidates.last().map(|(item, _)| (*item).clone())
    }

    /// How many of `item` the station holds.
    #[must_use]
    pub fn held(&self, id: StationId, item: &Item) -> u32 {
        self.station(id).items.get(item).copied().unwrap_or(0)
    }

    pub(crate) fn put_item(&mut self, id: StationId, item: &Item) {
        *self.stations[usize::from(id.0)]
            .items
            .entry(item.clone())
            .or_insert(0) += 1;
    }

    /// Take one `item` off the shelf; false when there is none.
    pub(crate) fn take_item(&mut self, id: StationId, item: &Item) -> bool {
        let items = &mut self.stations[usize::from(id.0)].items;
        match items.get_mut(item) {
            Some(count) if *count > 1 => *count -= 1,
            Some(_) => {
                items.remove(item);
            }
            None => return false,
        }
        true
    }

    /// Take one `item` apart: a share of its recipe goes back into stock.
    fn dismantle(&mut self, id: StationId, item: &Item) {
        if !self.take_item(id, item) {
            return;
        }
        let Some(info) = self.items.get(item) else {
            return;
        };
        let share = f64::from(self.rules.yards.dismantle_return);
        let back: Vec<(GoodId, u32)> = info
            .recipe
            .iter()
            .filter_map(|ingredient| {
                let qty = whole(f64::from(ingredient.qty()) * share);
                let good = self.ingredient_good(self.station(id), ingredient)?;
                // What does not fit under the stock cap is scrapped.
                let qty = qty.min(self.max_sell_as(id, &good, Buyer::Npc));
                (qty > 0).then_some((good, qty))
            })
            .collect();
        for (good, qty) in back {
            self.add_stock(id, &good, qty);
        }
    }

    /// The good the station deals in that stands for `ingredient`: the good
    /// itself, or the cheapest of the family at the grade or better.
    fn ingredient_good(&self, station: &StationState, ingredient: &Ingredient) -> Option<GoodId> {
        match ingredient {
            Ingredient::Good { good, .. } => station.stock.contains_key(good).then(|| good.clone()),
            Ingredient::Family {
                family, min_grade, ..
            } => self
                .goods
                .iter()
                .filter(|(good, info)| {
                    info.family.as_deref() == Some(family.as_str())
                        && info.grade >= *min_grade
                        && station.stock.contains_key(*good)
                })
                .min_by(|a, b| a.1.base_value.total_cmp(&b.1.base_value))
                .map(|(good, _)| good.clone()),
        }
    }

    /// What one unit of `good` is worth here: the price of the next unit
    /// bought, or its base value where the station does not deal in it.
    fn unit_value(&self, station: &StationState, good: &GoodId) -> f64 {
        match station.stock.get(good) {
            Some(stock) => self.unit_price(station, good, stock.amount, true),
            None => self.goods.get(good).map_or(0.0, |info| info.base_value),
        }
    }

    /// What `item` is worth at the station: its recipe at the local price of
    /// one unit of each ingredient, plus the build fee. Unlike a build quote
    /// it needs no stock, so an item on the shelf always has a price.
    fn item_value(&self, id: StationId, item: &Item) -> Option<f64> {
        let station = self.station(id);
        let info = self.items.get(item)?;
        let total: f64 = info
            .recipe
            .iter()
            .map(|ingredient| {
                let unit = match ingredient {
                    Ingredient::Good { good, .. } => self.unit_value(station, good),
                    Ingredient::Family {
                        family, min_grade, ..
                    } => self
                        .goods
                        .iter()
                        .filter(|(_, info)| {
                            info.family.as_deref() == Some(family.as_str())
                                && info.grade >= *min_grade
                        })
                        .map(|(good, _)| self.unit_value(station, good))
                        .fold(f64::INFINITY, f64::min),
                };
                if unit.is_finite() {
                    unit * f64::from(ingredient.qty())
                } else {
                    0.0
                }
            })
            .sum();
        Some(total * (1.0 + self.rules.build_fee))
    }

    /// What the player pays for one `item` off the shelf.
    ///
    /// # Errors
    /// When the station has no open yard, holds none, or will not sell it to
    /// the player at the current standing.
    pub fn shelf_price(&self, id: StationId, item: &Item) -> Result<f64, ItemRefusal> {
        let info = self.yard_item(id, item, Buyer::Player)?;
        if self.held(id, item) == 0 {
            return Err(ItemRefusal::OutOfStock);
        }
        if info.tier > self.max_tier(&self.station(id).owner) {
            return Err(ItemRefusal::TierTooHigh);
        }
        self.item_value(id, item).ok_or(ItemRefusal::NotSold)
    }

    /// What the yard pays the player for one `item`: a share of its price.
    /// It buys only what it would sell itself (tier and grades allowed), and
    /// only while it holds fewer than the most it keeps of one item.
    ///
    /// # Errors
    /// When the station has no open yard or does not want the item.
    pub fn resale_offer(&self, id: StationId, item: &Item) -> Result<f64, ItemRefusal> {
        let info = self.yard_item(id, item, Buyer::Player)?;
        let station = self.station(id);
        let builds = info
            .recipe
            .iter()
            .all(|ingredient| self.ingredient_good(station, ingredient).is_some());
        if !builds
            || info.tier > self.max_tier(&station.owner)
            || self.held(id, item) >= self.rules.yards.max_each
        {
            return Err(ItemRefusal::NotWanted);
        }
        let value = self.item_value(id, item).ok_or(ItemRefusal::NotSold)?;
        Ok(value * f64::from(self.rules.yards.resale))
    }
}

/// A uniform index below `len` (0 when `len` is 0).
fn below(rng: &mut Rng, len: usize) -> usize {
    #[allow(clippy::cast_possible_truncation)]
    let index = (rng.next_u64() % (len.max(1) as u64)) as usize;
    index
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate;
    use alpha_content::prelude::ContentDb;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    /// A fresh economy and one of its open yards.
    fn yard(db: &ContentDb) -> (Economy, StationId) {
        for seed in 0..40 {
            let system = generate(db, seed).unwrap();
            let economy = Economy::new(db, &system).unwrap();
            let found = (0..economy.stations.len())
                .map(|index| StationId(u16::try_from(index).unwrap()))
                .find(|id| economy.station(*id).shipyard && economy.is_open(*id));
            if let Some(id) = found {
                return (economy, id);
            }
        }
        panic!("no open yard in 40 systems");
    }

    #[test]
    fn a_fresh_yard_has_a_full_shelf_of_what_it_builds() {
        let db = db();
        let (economy, id) = yard(&db);
        let station = economy.station(id);
        let held: u32 = station.items.values().sum();
        assert_eq!(held, economy.shelf_target(station));
        assert!(held > 0);
        for (item, count) in &station.items {
            assert!(*count <= economy.rules.yards.max_each);
            assert!(economy.item_quote_as(id, item, Buyer::Npc).is_ok());
        }
        // Stations without a yard hold nothing.
        assert!(
            economy
                .stations
                .iter()
                .filter(|station| !station.shipyard)
                .all(|station| station.items.is_empty())
        );
    }

    #[test]
    fn shelves_turn_over_and_refill_day_by_day() {
        let db = db();
        let (mut economy, id) = yard(&db);
        let start = economy.station(id).items.clone();
        let target = economy.shelf_target(economy.station(id));
        let mut lows = 0;
        for _ in 0..(24 * 120) {
            economy.tick();
            let held: u32 = economy.station(id).items.values().sum();
            assert!(held <= target.max(1) * 2, "the shelf does not overflow");
            if held < target {
                lows += 1;
            }
        }
        assert_ne!(economy.station(id).items, start, "items came and went");
        assert!(lows < 24 * 120, "the shelf refills");
    }

    #[test]
    fn dismantling_gives_back_part_of_the_recipe() {
        let db = db();
        let (mut economy, id) = yard(&db);
        let item = economy.station(id).items.keys().next().unwrap().clone();
        let total = |economy: &Economy| {
            economy
                .station(id)
                .stock
                .values()
                .map(|stock| stock.amount)
                .sum::<f64>()
        };
        let before = total(&economy);
        let held = economy.held(id, &item);
        economy.dismantle(id, &item);
        assert_eq!(economy.held(id, &item), held - 1);
        assert!(total(&economy) > before, "some goods come back");
    }

    #[test]
    fn a_yard_buys_only_what_it_wants_for_less_than_it_sells() {
        let db = db();
        let (mut economy, id) = yard(&db);
        let item = economy.station(id).items.keys().next().unwrap().clone();
        let price = economy.shelf_price(id, &item).unwrap();
        let offer = economy.resale_offer(id, &item);
        if economy.held(id, &item) < economy.rules.yards.max_each {
            assert!(offer.unwrap() < price);
        }
        while economy.held(id, &item) < economy.rules.yards.max_each {
            economy.put_item(id, &item);
        }
        assert_eq!(
            economy.resale_offer(id, &item),
            Err(ItemRefusal::NotWanted),
            "a full shelf of it"
        );
        while economy.take_item(id, &item) {}
        assert_eq!(economy.shelf_price(id, &item), Err(ItemRefusal::OutOfStock));
    }
}
