//! Markets, production and population (see `docs/ECONOMY.md`).
//!
//! The simulation is physical: stations hold goods, produce and consume them
//! once per game hour, and their population follows how well fed they are.
//! Prices are only a signal derived from stock; no money lives in the world.

use crate::system::{StationId, System};
use alpha_content::prelude::{
    ContentDb, ContractsDef, EconomyDef, FactionId, GoodId, Ingredient, ModuleId, Relation, ShipId,
    ShipSpawn, StandingDef, YardsDef,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod yard;

const HOURS_PER_DAY: u64 = 24;
const HOURS_PER_DAY_F: f64 = 24.0;
/// Below this a rate or target counts as zero.
const EPSILON: f64 = 1e-9;

/// Content tuning for every market.
#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    pub food: GoodId,
    pub target_days: f64,
    pub exchange_target: f64,
    pub spread: f64,
    pub price_range: [f64; 2],
    pub throttle: [f64; 2],
    pub growth_per_day: f64,
    pub decline_per_day: f64,
    pub fed_ratio: f64,
    pub starving_ratio: f64,
    pub abandon_below: f64,
    /// Share of the ingredient cost a shipyard adds to an item's price.
    pub build_fee: f64,
    /// Multiplier on the spread at stations owned by a friendly faction.
    pub friendly_spread: f64,
    /// How the player's standing with factions starts and moves.
    pub standing: StandingDef,
    /// How stations post contracts.
    pub contracts: ContractsDef,
    /// How shipyards keep their shelves.
    pub yards: YardsDef,
}

impl Rules {
    fn from_def(def: &EconomyDef) -> Self {
        let pair = |[low, high]: [f32; 2]| [f64::from(low), f64::from(high)];
        Self {
            food: def.food.clone(),
            target_days: f64::from(def.target_days),
            exchange_target: f64::from(def.exchange_target),
            spread: f64::from(def.spread),
            price_range: pair(def.price_range),
            throttle: pair(def.throttle),
            growth_per_day: f64::from(def.growth_per_day),
            decline_per_day: f64::from(def.decline_per_day),
            fed_ratio: f64::from(def.fed_ratio),
            starving_ratio: f64::from(def.starving_ratio),
            abandon_below: f64::from(def.abandon_below),
            build_fee: f64::from(def.build_fee),
            friendly_spread: f64::from(def.friendly_spread),
            standing: def.standing,
            contracts: def.contracts,
            yards: def.yards,
        }
    }

    /// The price multiplier at stock ratio `s`: twice base when empty, base when
    /// balanced, cheaper in a glut, always within the configured range.
    #[must_use]
    pub fn multiplier(&self, s: f64) -> f64 {
        2.0_f64
            .powf(1.0 - s)
            .clamp(self.price_range[0], self.price_range[1])
    }

    /// The multipliers of `units` units in a row, the stock ratio starting at
    /// `s0` and moving by `d` per unit, added up. Between the two ends of the
    /// range the multiplier is a geometric series, so the sum is closed form.
    #[must_use]
    pub fn multiplier_run(&self, s0: f64, d: f64, units: u32) -> f64 {
        let [low, high] = self.price_range;
        let count = f64::from(units);
        if d.abs() < 1e-12 {
            return count * self.multiplier(s0);
        }
        // The multiplier is capped at `high` for ratios up to `at_high` and
        // floored at `low` from `at_low` on.
        let (at_high, at_low) = (1.0 - high.log2(), 1.0 - low.log2());
        let crossing = |edge: f64| (edge - s0) / d;
        let (first, last, before, after) = if d > 0.0 {
            (crossing(at_high), crossing(at_low), high, low)
        } else {
            (crossing(at_low), crossing(at_high), low, high)
        };
        let start = first.clamp(0.0, count).ceil();
        let end = last.clamp(0.0, count).ceil().max(start);
        let mut total = start * before + (count - end) * after;
        let between = end - start;
        if between > 0.0 {
            let ratio = (-d).exp2();
            let first_term = (1.0 - s0 - d * start).exp2();
            total += if (ratio - 1.0).abs() < 1e-12 {
                first_term * between
            } else {
                first_term * (1.0 - ratio.powf(between)) / (1.0 - ratio)
            };
        }
        total
    }

    /// Stock ratio at which a market refuses more.
    #[must_use]
    pub fn stock_cap(&self) -> f64 {
        self.throttle[1]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoodInfo {
    pub base_value: f64,
    pub volume: f64,
    pub family: Option<String>,
    pub grade: u8,
}

/// Who is trading: the player is turned away from hostile stations, NPC
/// fleets are not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Buyer {
    Player,
    Npc,
}

/// Something a shipyard can build.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Item {
    Module(ModuleId),
    Hull(ShipId),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemInfo {
    pub recipe: Vec<Ingredient>,
    pub tier: u8,
    /// Cargo volume a hull brings by itself (0 for modules).
    pub cargo: f64,
}

/// What an item costs here and which goods building it uses up.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemQuote {
    pub price: f64,
    pub goods: Vec<(GoodId, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ItemRefusal {
    #[error("this is not sold anywhere")]
    NotSold,
    #[error("this station has no shipyard")]
    NoShipyard,
    #[error("the station is closed to you")]
    Closed,
    #[error("the station will not sell this to you yet")]
    TierTooHigh,
    #[error("the yard lacks {0}")]
    Missing(String),
    #[error("the yard has none on its shelf")]
    OutOfStock,
    #[error("the yard does not want this")]
    NotWanted,
}

#[derive(Debug, Clone, PartialEq)]
struct Flow {
    good: GoodId,
    /// Units per game day for a station of size 1.
    rate: f64,
}

/// One good at one station.
#[derive(Debug, Clone, PartialEq)]
pub struct Stock {
    pub amount: f64,
    /// Target stock for size 1 and full population.
    base_target: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StationState {
    pub owner: FactionId,
    pub size: f64,
    /// Fraction of the station's capacity that is populated, `0..=1`.
    pub population: f64,
    pub abandoned: bool,
    /// Builds and sells hulls and modules.
    pub shipyard: bool,
    /// Efficiency of the last production tick, `0..=1`.
    pub efficiency: f64,
    produces: Vec<Flow>,
    consumes: Vec<Flow>,
    pub stock: BTreeMap<GoodId, Stock>,
    /// The modules and hulls on a shipyard's shelf (empty elsewhere).
    pub items: BTreeMap<Item, u32>,
}

impl StationState {
    /// Size times population: the multiplier on flows and targets.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.size * self.population
    }

    #[must_use]
    pub fn target(&self, good: &GoodId) -> Option<f64> {
        self.stock
            .get(good)
            .map(|stock| stock.base_target * self.scale())
    }

    /// Stock ratio `stock / target` (1 when the target is nil).
    #[must_use]
    pub fn ratio(&self, good: &GoodId) -> Option<f64> {
        let stock = self.stock.get(good)?;
        let target = stock.base_target * self.scale();
        Some(if target > EPSILON {
            stock.amount / target
        } else {
            1.0
        })
    }

    /// The goods the station uses up.
    pub fn consumed(&self) -> impl Iterator<Item = &GoodId> {
        self.consumes.iter().map(|flow| &flow.good)
    }

    fn consumes_food(&self, food: &GoodId) -> bool {
        self.consumes.iter().any(|flow| &flow.good == food)
    }

    /// Run one game hour of production.
    fn produce(&mut self, rules: &Rules) {
        if self.abandoned {
            self.efficiency = 0.0;
            return;
        }
        let hour_scale = self.scale() / HOURS_PER_DAY_F;
        let [throttle_start, cap] = rules.throttle;
        let mut efficiency = 1.0_f64;
        for flow in &self.consumes {
            let need = flow.rate * hour_scale;
            if need > EPSILON {
                efficiency = efficiency.min(self.stock[&flow.good].amount / need);
            }
        }
        for flow in &self.produces {
            let make = flow.rate * hour_scale;
            if make > EPSILON {
                let stock = &self.stock[&flow.good];
                let target = stock.base_target * self.scale();
                let ratio = if target > EPSILON {
                    stock.amount / target
                } else {
                    1.0
                };
                let throttle = (cap - ratio) / (cap - throttle_start);
                let room = (cap * target - stock.amount) / make;
                efficiency = efficiency.min(throttle).min(room);
            }
        }
        let efficiency = efficiency.clamp(0.0, 1.0);
        for flow in &self.consumes {
            let used = flow.rate * hour_scale * efficiency;
            if let Some(stock) = self.stock.get_mut(&flow.good) {
                stock.amount = (stock.amount - used).max(0.0);
            }
        }
        for flow in &self.produces {
            let made = flow.rate * hour_scale * efficiency;
            if let Some(stock) = self.stock.get_mut(&flow.good) {
                stock.amount += made;
            }
        }
        self.efficiency = efficiency;
    }

    /// Move the population one game day: grow when fed, shrink when starving.
    fn step_population(&mut self, rules: &Rules) {
        if self.abandoned || !self.consumes_food(&rules.food) {
            return;
        }
        let ratio = self.ratio(&rules.food).unwrap_or(1.0);
        let p = self.population;
        self.population = if ratio >= rules.fed_ratio {
            p + rules.growth_per_day * p * (1.0 - p)
        } else if ratio < rules.starving_ratio {
            p - rules.decline_per_day * p
        } else {
            p
        }
        .clamp(0.0, 1.0);
        if self.population < rules.abandon_below {
            self.abandoned = true;
        }
    }
}

/// Why a trade did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("this station does not deal in that good")]
    NotDealt,
    #[error("the station is closed to you")]
    Closed,
    #[error("only {0} in stock")]
    NotEnoughStock(u32),
    #[error("the station has room for only {0} more")]
    NoRoom(u32),
}

#[derive(Debug, thiserror::Error)]
pub enum EconomyError {
    #[error(transparent)]
    Generate(#[from] crate::generate::GenError),
    #[error("the content set has no economy tuning")]
    NoEconomy,
    #[error("the content set has no campaign start")]
    NoStart,
    #[error("the campaign start is invalid: {0}")]
    BadStart(String),
}

/// Every hull and module a shipyard could build.
fn catalogue(db: &ContentDb) -> BTreeMap<Item, ItemInfo> {
    let mut items = BTreeMap::new();
    for module in db.modules().filter(|module| !module.recipe.is_empty()) {
        items.insert(
            Item::Module(module.id.clone()),
            ItemInfo {
                recipe: module.recipe.clone(),
                tier: module.tier,
                cargo: 0.0,
            },
        );
    }
    for ship in db.ships().filter(|ship| !ship.recipe.is_empty()) {
        items.insert(
            Item::Hull(ship.id.clone()),
            ItemInfo {
                recipe: ship.recipe.clone(),
                tier: ship.tier,
                cargo: f64::from(ship.cargo),
            },
        );
    }
    items
}

#[derive(Debug, Clone, PartialEq)]
pub struct Economy {
    pub rules: Rules,
    pub goods: BTreeMap<GoodId, GoodInfo>,
    pub stations: Vec<StationState>,
    hostile: BTreeSet<FactionId>,
    friendly: BTreeSet<FactionId>,
    /// Every hull and module with a recipe.
    pub items: BTreeMap<Item, ItemInfo>,
    /// Game hours simulated so far.
    pub hours: u64,
    /// The system's seed: with the hour it seeds the yards' daily rolls, so
    /// no generator state needs saving.
    seed: u64,
}

impl Economy {
    /// Fresh markets for `system`: every station at full population with stock
    /// at its target.
    ///
    /// # Errors
    /// When the content has no economy tuning.
    ///
    /// # Panics
    /// If `system` names a station archetype that is not in `db`; generation
    /// only places known ones.
    pub fn new(db: &ContentDb, system: &System) -> Result<Self, EconomyError> {
        let rules = Rules::from_def(db.economy().ok_or(EconomyError::NoEconomy)?);
        let goods: BTreeMap<_, _> = db
            .goods()
            .map(|good| {
                (
                    good.id.clone(),
                    GoodInfo {
                        base_value: f64::from(good.base_value),
                        volume: f64::from(good.volume),
                        family: good.family.clone(),
                        grade: good.grade,
                    },
                )
            })
            .collect();
        let flows = |flows: &[alpha_content::prelude::GoodFlow]| -> Vec<Flow> {
            flows
                .iter()
                .map(|flow| Flow {
                    good: flow.good.clone(),
                    rate: f64::from(flow.rate),
                })
                .collect()
        };
        let stations = system
            .stations
            .iter()
            .map(|station| {
                let archetype = db
                    .station_archetype(&station.archetype)
                    .expect("generation only places known archetypes");
                let (produces, consumes) = (flows(&archetype.produces), flows(&archetype.consumes));
                let mut stock = BTreeMap::new();
                let dealt: Vec<&GoodId> = if archetype.exchange {
                    goods.keys().collect()
                } else {
                    produces
                        .iter()
                        .chain(&consumes)
                        .map(|flow| &flow.good)
                        .collect()
                };
                for good in dealt {
                    let throughput = produces
                        .iter()
                        .chain(&consumes)
                        .filter(|flow| &flow.good == good)
                        .map(|flow| flow.rate)
                        .fold(0.0, f64::max);
                    let base_target = if throughput > EPSILON {
                        rules.target_days * throughput
                    } else {
                        rules.exchange_target
                    };
                    stock.insert(
                        good.clone(),
                        Stock {
                            amount: base_target * station.size,
                            base_target,
                        },
                    );
                }
                StationState {
                    owner: station.faction.clone(),
                    size: station.size,
                    population: 1.0,
                    abandoned: false,
                    shipyard: archetype.shipyard,
                    efficiency: 1.0,
                    produces,
                    consumes,
                    stock,
                    items: BTreeMap::new(),
                }
            })
            .collect();
        let hostile = db
            .factions()
            .filter(|faction| faction.relation == Relation::Hostile)
            .map(|faction| faction.id.clone())
            .collect();
        let friendly = db
            .factions()
            .filter(|faction| faction.relation == Relation::Friendly)
            .map(|faction| faction.id.clone())
            .collect();
        let items = catalogue(db);
        let mut economy = Self {
            rules,
            goods,
            stations,
            hostile,
            friendly,
            items,
            hours: 0,
            seed: system.seed,
        };
        economy.stock_shelves();
        Ok(economy)
    }

    #[must_use]
    pub fn station(&self, id: StationId) -> &StationState {
        &self.stations[usize::from(id.0)]
    }

    /// Whether the player may dock and trade at the station.
    #[must_use]
    pub fn is_open(&self, id: StationId) -> bool {
        let station = self.station(id);
        !station.abandoned && !self.hostile.contains(&station.owner)
    }

    /// Simulate one game hour: production everywhere, and once a day the
    /// population step.
    pub fn tick(&mut self) {
        for station in &mut self.stations {
            station.produce(&self.rules);
        }
        self.hours += 1;
        if self.hours.is_multiple_of(HOURS_PER_DAY) {
            for station in &mut self.stations {
                station.step_population(&self.rules);
            }
            for index in 0..self.stations.len() {
                self.step_yard(StationId(u16::try_from(index).unwrap_or(u16::MAX)));
            }
        }
    }

    /// The goods `item` is made of, with what `price` says one unit of each
    /// costs. A family ingredient is the good of that family, at its grade or
    /// better, that `price` rates cheapest; one no good fills is left out.
    /// `None` when there is no such item.
    fn recipe_priced(
        &self,
        item: &Item,
        price: impl Fn(&GoodId) -> f64,
    ) -> Option<Vec<(GoodId, u32, f64)>> {
        let info = self.items.get(item)?;
        Some(
            info.recipe
                .iter()
                .filter_map(|ingredient| {
                    let good = match ingredient {
                        Ingredient::Good { good, .. } => good.clone(),
                        Ingredient::Family {
                            family, min_grade, ..
                        } => self
                            .goods
                            .iter()
                            .filter(|(_, good)| {
                                good.family.as_deref() == Some(family.as_str())
                                    && good.grade >= *min_grade
                            })
                            .map(|(id, _)| (id, price(id)))
                            .min_by(|a, b| a.1.total_cmp(&b.1))?
                            .0
                            .clone(),
                    };
                    let unit = price(&good);
                    Some((good, ingredient.qty(), unit))
                })
                .collect(),
        )
    }

    /// What `item`'s recipe costs with each good at `price`; `None` when there
    /// is no such item.
    pub(crate) fn recipe_value(&self, item: &Item, price: impl Fn(&GoodId) -> f64) -> Option<f64> {
        self.recipe_priced(item, price).map(|goods| {
            goods
                .iter()
                .map(|(_, qty, unit)| unit * f64::from(*qty))
                .sum()
        })
    }

    /// The goods `item` is made of, a family ingredient as the good of that
    /// family at its grade or better with the lowest base value.
    #[must_use]
    pub fn recipe_goods(&self, item: &Item) -> Vec<(GoodId, u32)> {
        self.recipe_priced(item, |good| self.base_value(good))
            .unwrap_or_default()
            .into_iter()
            .filter(|(good, _, _)| self.goods.contains_key(good))
            .map(|(good, qty, _)| (good, qty))
            .collect()
    }

    /// What one unit of `good` is worth by itself, 0 for an unknown good.
    pub(crate) fn base_value(&self, good: &GoodId) -> f64 {
        self.goods.get(good).map_or(0.0, |info| info.base_value)
    }

    /// Price of one unit when the station holds `amount` of `good`.
    fn unit_price(&self, station: &StationState, good: &GoodId, amount: f64, buying: bool) -> f64 {
        self.run_price(station, good, amount, buying, 1.0, 1)
    }

    /// Price of `units` units in a row, one at a time as the stock moves by
    /// `step` per unit from `amount`. The lookups are done once for the run,
    /// since traders price whole holds.
    fn run_price(
        &self,
        station: &StationState,
        good: &GoodId,
        amount: f64,
        buying: bool,
        step: f64,
        units: u32,
    ) -> f64 {
        // A bought unit is priced at the stock it leaves behind, so selling
        // it back hits the same stock level and never pays more.
        let amount = if buying { amount - 1.0 } else { amount };
        let target = station.stock[good].base_target * station.scale();
        let friendly = self.friendly.contains(&station.owner);
        let half_spread = self.rules.spread
            * if friendly {
                self.rules.friendly_spread
            } else {
                1.0
            }
            / 2.0;
        let side = if buying {
            1.0 + half_spread
        } else {
            1.0 - half_spread
        };
        let value = self.goods[good].base_value * side;
        let multipliers = if target > EPSILON {
            self.rules
                .multiplier_run(amount / target, step / target, units)
        } else {
            f64::from(units) * self.rules.multiplier(1.0)
        };
        value * multipliers
    }

    fn checked(&self, id: StationId, good: &GoodId, by: Buyer) -> Result<&StationState, Refusal> {
        let open = match by {
            Buyer::Player => self.is_open(id),
            // NPC fleets trade with every station that still has people.
            Buyer::Npc => !self.station(id).abandoned,
        };
        if !open {
            return Err(Refusal::Closed);
        }
        let station = self.station(id);
        if station.stock.contains_key(good) {
            Ok(station)
        } else {
            Err(Refusal::NotDealt)
        }
    }

    /// The price of the next unit the player could buy.
    ///
    /// # Errors
    /// When the station is closed or does not deal in the good.
    pub fn buy_price(&self, id: StationId, good: &GoodId) -> Result<f64, Refusal> {
        let station = self.checked(id, good, Buyer::Player)?;
        Ok(self.unit_price(station, good, station.stock[good].amount, true))
    }

    /// The price the player would get for the next unit sold.
    ///
    /// # Errors
    /// When the station is closed or does not deal in the good.
    pub fn sell_price(&self, id: StationId, good: &GoodId) -> Result<f64, Refusal> {
        let station = self.checked(id, good, Buyer::Player)?;
        Ok(self.unit_price(station, good, station.stock[good].amount, false))
    }

    /// The price of the next unit bought and of the next unit sold, for either
    /// kind of buyer.
    ///
    /// # Errors
    /// When the station is closed to that buyer or does not deal in the good.
    pub fn quote_as(&self, id: StationId, good: &GoodId, by: Buyer) -> Result<(f64, f64), Refusal> {
        let station = self.checked(id, good, by)?;
        let amount = station.stock[good].amount;
        Ok((
            self.unit_price(station, good, amount, true),
            self.unit_price(station, good, amount, false),
        ))
    }

    /// Most units the player can buy: what is on hand.
    #[must_use]
    pub fn max_buy(&self, id: StationId, good: &GoodId) -> u32 {
        self.max_buy_as(id, good, Buyer::Player)
    }

    /// Most units the station will take before it is full.
    #[must_use]
    pub fn max_sell(&self, id: StationId, good: &GoodId) -> u32 {
        self.max_sell_as(id, good, Buyer::Player)
    }

    /// What buying `units` costs, each unit priced as the stock drops.
    ///
    /// # Errors
    /// When the trade is not possible.
    pub fn buy_cost(&self, id: StationId, good: &GoodId, units: u32) -> Result<f64, Refusal> {
        self.buy_cost_as(id, good, units, Buyer::Player)
    }

    /// What selling `units` pays, each unit priced as the stock rises.
    ///
    /// # Errors
    /// When the trade is not possible.
    pub fn sell_income(&self, id: StationId, good: &GoodId, units: u32) -> Result<f64, Refusal> {
        self.sell_income_as(id, good, units, Buyer::Player)
    }

    /// [`Economy::max_buy`] for either kind of buyer.
    #[must_use]
    pub fn max_buy_as(&self, id: StationId, good: &GoodId, by: Buyer) -> u32 {
        self.checked(id, good, by)
            .map_or(0, |station| whole(station.stock[good].amount))
    }

    /// [`Economy::max_sell`] for either kind of buyer.
    #[must_use]
    pub fn max_sell_as(&self, id: StationId, good: &GoodId, by: Buyer) -> u32 {
        self.checked(id, good, by).map_or(0, |station| {
            let stock = &station.stock[good];
            whole(self.rules.stock_cap() * stock.base_target * station.scale() - stock.amount)
        })
    }

    /// [`Economy::buy_cost`] for either kind of buyer.
    ///
    /// # Errors
    /// When the trade is not possible.
    pub fn buy_cost_as(
        &self,
        id: StationId,
        good: &GoodId,
        units: u32,
        by: Buyer,
    ) -> Result<f64, Refusal> {
        let station = self.checked(id, good, by)?;
        let available = whole(station.stock[good].amount);
        if units > available {
            return Err(Refusal::NotEnoughStock(available));
        }
        let amount = station.stock[good].amount;
        Ok(self.run_price(station, good, amount, true, -1.0, units))
    }

    /// [`Economy::sell_income`] for either kind of buyer.
    ///
    /// # Errors
    /// When the trade is not possible.
    pub fn sell_income_as(
        &self,
        id: StationId,
        good: &GoodId,
        units: u32,
        by: Buyer,
    ) -> Result<f64, Refusal> {
        let station = self.checked(id, good, by)?;
        let room = self.max_sell_as(id, good, by);
        if units > room {
            return Err(Refusal::NoRoom(room));
        }
        let amount = station.stock[good].amount;
        Ok(self.run_price(station, good, amount, false, 1.0, units))
    }

    /// Highest item tier the station's owner lets the player buy.
    fn max_tier(&self, owner: &FactionId) -> u8 {
        if self.friendly.contains(owner) { 2 } else { 1 }
    }

    /// The cheapest good of `family` at `min_grade` or better that the yard has
    /// at least `qty` of.
    fn cheapest_of_family(
        &self,
        id: StationId,
        family: &str,
        min_grade: u8,
        qty: u32,
        by: Buyer,
    ) -> Result<GoodId, ItemRefusal> {
        self.goods
            .iter()
            .filter(|(_, info)| info.family.as_deref() == Some(family) && info.grade >= min_grade)
            .filter_map(|(good, _)| Some((good, self.buy_cost_as(id, good, qty, by).ok()?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(good, _)| good.clone())
            .ok_or_else(|| ItemRefusal::Missing(format!("{family} of grade {min_grade}")))
    }

    /// What `item` would cost at the station and which goods it would use up.
    ///
    /// The price is the cost of buying the ingredients here (so it moves with
    /// stock) plus the build fee.
    ///
    /// # Errors
    /// When the station cannot or will not sell it.
    pub fn item_quote(&self, id: StationId, item: &Item) -> Result<ItemQuote, ItemRefusal> {
        self.item_quote_as(id, item, Buyer::Player)
    }

    /// [`Economy::item_quote`] for either kind of buyer. An NPC faction builds
    /// at its own yards whatever the player's standing there is.
    ///
    /// # Errors
    /// When the station cannot or will not sell it.
    pub fn item_quote_as(
        &self,
        id: StationId,
        item: &Item,
        by: Buyer,
    ) -> Result<ItemQuote, ItemRefusal> {
        let info = self.yard_item(id, item, by)?;
        if by == Buyer::Player && info.tier > self.max_tier(&self.station(id).owner) {
            return Err(ItemRefusal::TierTooHigh);
        }
        self.share_quote(id, &[(&info.recipe, 1.0)], by)
    }

    /// What repairing `ship` costs the player here, or `None` when it is not
    /// damaged. Each damaged part uses up its share of the part's recipe (the
    /// hull for structure and armour, a module for its own damage) plus the
    /// build fee. The tier gate does not apply: the player already owns it.
    ///
    /// # Errors
    /// When the station cannot repair it: no yard, closed, or short of goods.
    pub fn repair_quote(
        &self,
        id: StationId,
        ship: &ShipSpawn,
    ) -> Result<Option<ItemQuote>, ItemRefusal> {
        let Some(condition) = &ship.condition else {
            return Ok(None);
        };
        let mut parts = vec![(Item::Hull(ship.ship.clone()), condition.hull_damage())];
        for fitting in &ship.loadout {
            if let Some(module) = condition.module(&fitting.mount, &fitting.module) {
                parts.push((Item::Module(fitting.module.clone()), 1.0 - module.health));
            }
        }
        let mut recipes = Vec::new();
        for (item, share) in parts {
            if share > 0.0 {
                let info = self.yard_item(id, &item, Buyer::Player)?;
                recipes.push((&info.recipe, f64::from(share.min(1.0))));
            }
        }
        self.share_quote(id, &recipes, Buyer::Player).map(Some)
    }

    /// The catalogue entry of `item` if this station's yard deals with `by`.
    fn yard_item(&self, id: StationId, item: &Item, by: Buyer) -> Result<&ItemInfo, ItemRefusal> {
        let station = self.station(id);
        let open = match by {
            Buyer::Player => self.is_open(id),
            Buyer::Npc => !station.abandoned,
        };
        if !open {
            return Err(ItemRefusal::Closed);
        }
        if !station.shipyard {
            return Err(ItemRefusal::NoShipyard);
        }
        self.items.get(item).ok_or(ItemRefusal::NotSold)
    }

    /// The cost of a share of each recipe, bought here as one order (every
    /// ingredient rounded up to whole units), plus the build fee, and the goods
    /// it uses up.
    fn share_quote(
        &self,
        id: StationId,
        recipes: &[(&Vec<Ingredient>, f64)],
        by: Buyer,
    ) -> Result<ItemQuote, ItemRefusal> {
        let mut need: BTreeMap<GoodId, u32> = BTreeMap::new();
        for (ingredient, share) in recipes
            .iter()
            .flat_map(|(recipe, share)| recipe.iter().map(move |ingredient| (ingredient, *share)))
        {
            let qty = whole((f64::from(ingredient.qty()) * share).ceil());
            if qty == 0 {
                continue;
            }
            let good = match ingredient {
                Ingredient::Good { good, .. } => good.clone(),
                Ingredient::Family {
                    family, min_grade, ..
                } => self.cheapest_of_family(id, family, *min_grade, qty, by)?,
            };
            *need.entry(good).or_insert(0) += qty;
        }
        let mut cost = 0.0;
        for (good, qty) in &need {
            cost += self
                .buy_cost_as(id, good, *qty, by)
                .map_err(|_| ItemRefusal::Missing(good.to_string()))?;
        }
        Ok(ItemQuote {
            price: cost * (1.0 + self.rules.build_fee),
            goods: need.into_iter().collect(),
        })
    }

    /// Whether `faction` is one the player is at odds with.
    #[must_use]
    pub fn is_hostile(&self, faction: &FactionId) -> bool {
        self.hostile.contains(faction)
    }

    /// Whether `faction` is friendly to the player.
    #[must_use]
    pub fn is_friendly(&self, faction: &FactionId) -> bool {
        self.friendly.contains(faction)
    }

    /// Which factions are hostile and friendly to the player, from the player's
    /// standing (see `Campaign::standing`).
    pub(crate) fn set_bands(
        &mut self,
        hostile: BTreeSet<FactionId>,
        friendly: BTreeSet<FactionId>,
    ) {
        self.hostile = hostile;
        self.friendly = friendly;
    }

    /// Take `units` out of the station's stock. The caller has checked
    /// [`Economy::buy_cost`] first.
    pub(crate) fn remove_stock(&mut self, id: StationId, good: &GoodId, units: u32) {
        if let Some(stock) = self.stations[usize::from(id.0)].stock.get_mut(good) {
            stock.amount = (stock.amount - f64::from(units)).max(0.0);
        }
    }

    /// Use up the ingredients of a quoted item.
    pub(crate) fn take_goods(&mut self, id: StationId, goods: &[(GoodId, u32)]) {
        for (good, units) in goods {
            self.remove_stock(id, good, *units);
        }
    }

    pub(crate) fn add_stock(&mut self, id: StationId, good: &GoodId, units: u32) {
        if let Some(stock) = self.stations[usize::from(id.0)].stock.get_mut(good) {
            stock.amount += f64::from(units);
        }
    }
}

/// Whole units in a (possibly fractional or negative) amount.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(amount: f64) -> u32 {
    amount.max(0.0).min(f64::from(u32::MAX)).floor() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    #[test]
    fn a_run_of_prices_adds_up_like_pricing_each_unit() {
        let db = db();
        let (_, economy) = economy(&db, 1);
        let rules = &economy.rules;
        for s0 in [-1.0, 0.0, 0.3, 1.0, 1.8, 2.5, 3.0, 5.0] {
            for d in [-0.05, -0.002, -1e-9, 0.0, 1e-9, 0.002, 0.05, 1.5] {
                for units in [0, 1, 2, 17, 400] {
                    let each: f64 = (0..units)
                        .map(|unit| rules.multiplier(s0 + d * f64::from(unit)))
                        .sum();
                    let run = rules.multiplier_run(s0, d, units);
                    assert!(
                        (each - run).abs() <= 1e-6 * each.max(1.0),
                        "s0 {s0} d {d} units {units}: {each} vs {run}"
                    );
                }
            }
        }
    }

    fn economy(db: &ContentDb, seed: u64) -> (System, Economy) {
        let system = generate(db, seed).unwrap();
        let economy = Economy::new(db, &system).unwrap();
        (system, economy)
    }

    fn id(name: &str) -> GoodId {
        format!("base.good.{name}").parse().unwrap()
    }

    /// A one-station economy built by hand from the shipped content.
    fn lone(db: &ContentDb, archetype: &str, size: f64) -> Economy {
        let (system, mut economy) = economy(db, 1);
        let wanted: alpha_content::prelude::StationArchetypeId =
            format!("base.station.{archetype}").parse().unwrap();
        let index = system
            .stations
            .iter()
            .position(|s| s.archetype == wanted)
            .expect("seed 1 has the archetype");
        let mut station = economy.stations[index].clone();
        station.size = size;
        for stock in station.stock.values_mut() {
            stock.amount = stock.base_target * size;
        }
        economy.stations = vec![station];
        economy
    }

    #[test]
    fn the_price_curve_hits_its_marks_and_stays_in_range() {
        let rules = economy(&db(), 1).1.rules;
        assert!((rules.multiplier(0.0) - 2.0).abs() < 1e-12);
        assert!((rules.multiplier(1.0) - 1.0).abs() < 1e-12);
        assert!((rules.multiplier(1.5) - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-9);
        assert!((rules.multiplier(50.0) - 0.4).abs() < 1e-6);
        let mut last = f64::MAX;
        for step in 0..100 {
            let price = rules.multiplier(f64::from(step) * 0.05);
            assert!(price <= last && (0.4..=2.0).contains(&price));
            last = price;
        }
    }

    #[test]
    fn big_orders_cost_more_per_unit_and_selling_pays_less_than_buying() {
        let db = db();
        let economy = lone(&db, "refinery", 2.0);
        let metal = id("metal");
        let first = economy.buy_cost(StationId(0), &metal, 1).unwrap();
        assert!(first > 0.0);
        let (ten, twenty) = (
            economy.buy_cost(StationId(0), &metal, 10).unwrap(),
            economy.buy_cost(StationId(0), &metal, 20).unwrap(),
        );
        assert!(ten > 10.0 * first);
        assert!(
            twenty - ten > ten,
            "the second ten cost {} against {ten} for the first",
            twenty - ten
        );
        let income = economy.sell_income(StationId(0), &metal, 10).unwrap();
        assert!(
            income < ten,
            "selling {income} should pay less than buying {ten}"
        );
        assert_eq!(
            economy.buy_cost(StationId(0), &metal, 0).unwrap(),
            0.0,
            "an empty order is free"
        );
    }

    #[test]
    fn buying_and_selling_back_never_earns_money() {
        let db = db();
        let metal = id("metal");
        for size in [0.01, 0.05, 0.2, 0.5, 1.0, 2.0] {
            for friendly in [false, true] {
                let mut economy = lone(&db, "refinery", size);
                if friendly {
                    let owner = economy.stations[0].owner.clone();
                    economy.friendly.insert(owner);
                }
                for fill in [0.3, 0.7, 1.0, 1.5] {
                    let stock = economy.stations[0].stock.get_mut(&metal).unwrap();
                    stock.amount = stock.base_target * size * fill;
                    let available = economy.max_buy(StationId(0), &metal);
                    for units in [1, 2, 5, 40] {
                        if units > available {
                            continue;
                        }
                        let paid = economy.buy_cost(StationId(0), &metal, units).unwrap();
                        let mut after = economy.clone();
                        after.stations[0].stock.get_mut(&metal).unwrap().amount -= f64::from(units);
                        let got = after.sell_income(StationId(0), &metal, units).unwrap();
                        assert!(
                            got <= paid,
                            "size {size} friendly {friendly} fill {fill}: bought {units} for {paid}, sold back for {got}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn trades_respect_stock_and_room() {
        let db = db();
        let economy = lone(&db, "refinery", 1.0);
        let metal = id("metal");
        let stock = economy.max_buy(StationId(0), &metal);
        assert_eq!(stock, 400);
        assert_eq!(
            economy.buy_cost(StationId(0), &metal, stock + 1),
            Err(Refusal::NotEnoughStock(stock))
        );
        // Room is up to 3x target.
        assert_eq!(economy.max_sell(StationId(0), &metal), 800);
        assert_eq!(
            economy.sell_income(StationId(0), &metal, 801),
            Err(Refusal::NoRoom(800))
        );
        assert_eq!(
            economy.buy_price(StationId(0), &id("electronics")),
            Err(Refusal::NotDealt)
        );
    }

    #[test]
    fn a_refinery_turns_ore_into_metal_at_its_rates() {
        let db = db();
        let mut economy = lone(&db, "refinery", 1.0);
        let (ore, metal) = (id("ore"), id("metal"));
        let before = |e: &Economy, g: &GoodId| e.station(StationId(0)).stock[g].amount;
        let (ore0, metal0) = (before(&economy, &ore), before(&economy, &metal));
        economy.tick();
        // 40 metal a day from 50 ore a day, over one hour.
        assert!((before(&economy, &metal) - metal0 - 40.0 / 24.0).abs() < 1e-9);
        assert!((ore0 - before(&economy, &ore) - 50.0 / 24.0).abs() < 1e-9);
    }

    #[test]
    fn missing_inputs_stop_production_and_a_full_warehouse_does_too() {
        let db = db();
        let mut economy = lone(&db, "refinery", 1.0);
        economy.stations[0]
            .stock
            .get_mut(&id("ore"))
            .unwrap()
            .amount = 0.0;
        economy.tick();
        assert_eq!(economy.station(StationId(0)).efficiency, 0.0);

        let mut economy = lone(&db, "refinery", 1.0);
        let metal = economy.stations[0].stock.get_mut(&id("metal")).unwrap();
        metal.amount = 3.0 * metal.base_target; // at the cap
        economy.tick();
        assert_eq!(economy.station(StationId(0)).efficiency, 0.0);
        // Halfway up the throttle band it runs at half speed.
        let mut economy = lone(&db, "refinery", 1.0);
        let metal = economy.stations[0].stock.get_mut(&id("metal")).unwrap();
        metal.amount = 2.5 * metal.base_target;
        economy.tick();
        assert!((economy.station(StationId(0)).efficiency - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_starved_station_shrinks_and_is_eventually_abandoned() {
        let db = db();
        let mut economy = lone(&db, "mining_outpost", 1.0);
        let food = id("food");
        economy.stations[0].stock.get_mut(&food).unwrap().amount = 0.0;
        for _ in 0..30 * 24 {
            economy.tick();
        }
        let p = economy.station(StationId(0)).population;
        // 3 % a day for 30 days leaves about 40 %.
        assert!((0.35..0.45).contains(&p), "population {p}");
        for _ in 0..200 * 24 {
            economy.tick();
        }
        assert!(economy.station(StationId(0)).abandoned);
        assert!(!economy.is_open(StationId(0)));
        assert_eq!(economy.buy_price(StationId(0), &food), Err(Refusal::Closed));
    }

    #[test]
    fn a_fed_station_recovers() {
        let db = db();
        let mut economy = lone(&db, "mining_outpost", 1.0);
        economy.stations[0].population = 0.5;
        let food = id("food");
        for _ in 0..100 {
            // Keep the food stock well above target.
            let stock = economy.stations[0].stock.get_mut(&food).unwrap();
            stock.amount = stock.base_target * 2.0;
            for _ in 0..24 {
                economy.tick();
            }
        }
        let p = economy.station(StationId(0)).population;
        assert!(p > 0.6 && p <= 1.0, "population {p}");
    }

    /// A one-station economy whose station is a shipyard (the hub or core).
    fn yard(db: &ContentDb) -> Economy {
        let (system, mut economy) = economy(db, 4);
        let index = economy
            .stations
            .iter()
            .position(|station| station.shipyard)
            .expect("seed 4 has a shipyard");
        let _ = system;
        let station = economy.stations[index].clone();
        economy.stations = vec![station];
        economy
    }

    fn module(name: &str) -> Item {
        Item::Module(format!("base.module.{name}").parse().unwrap())
    }

    #[test]
    fn item_prices_come_from_the_ingredients_plus_the_fee() {
        let db = db();
        let economy = yard(&db);
        let quote = economy
            .item_quote(StationId(0), &module("cargo_hold_small"))
            .unwrap();
        // Two components and eight metal.
        let expected = (economy
            .buy_cost(StationId(0), &id("components"), 2)
            .unwrap()
            + economy.buy_cost(StationId(0), &id("metal"), 8).unwrap())
            * (1.0 + economy.rules.build_fee);
        assert!((quote.price - expected).abs() < 1e-9);
        assert_eq!(quote.goods, vec![(id("components"), 2), (id("metal"), 8)]);
    }

    #[test]
    fn grades_gate_what_a_yard_can_build_and_standing_gates_tiers() {
        let db = db();
        let mut economy = yard(&db);
        let spinal = module("spinal_mass_driver"); // tier 2, grade 2 parts
        assert!(economy.item_quote(StationId(0), &spinal).is_ok());

        // Without grade 2 goods in stock the yard cannot build it...
        let mut poor = economy.clone();
        for good in ["advanced_electronics", "pristine_ship_parts"] {
            poor.stations[0].stock.get_mut(&id(good)).unwrap().amount = 0.0;
        }
        assert!(matches!(
            poor.item_quote(StationId(0), &spinal),
            Err(ItemRefusal::Missing(_))
        ));
        // ...but a grade 1 item is unaffected.
        assert!(
            poor.item_quote(StationId(0), &module("pulse_laser"))
                .is_ok()
        );

        // A yard whose owner is not friendly will not sell tier 2.
        let owner = economy.stations[0].owner.clone();
        economy.friendly.remove(&owner);
        assert_eq!(
            economy.item_quote(StationId(0), &spinal),
            Err(ItemRefusal::TierTooHigh)
        );
        assert!(economy.item_quote(StationId(0), &module("railgun")).is_ok());
    }

    #[test]
    fn a_family_ingredient_takes_the_cheaper_grade_on_offer() {
        let db = db();
        let mut economy = yard(&db);
        let item = module("pulse_laser"); // electronics of grade 1 or better
        let quote = economy.item_quote(StationId(0), &item).unwrap();
        assert!(
            quote
                .goods
                .iter()
                .any(|(good, _)| good == &id("electronics"))
        );
        // Make plain electronics scarce and advanced ones a glut: the yard
        // should now take the advanced ones, which stand in for plain ones.
        economy.stations[0]
            .stock
            .get_mut(&id("electronics"))
            .unwrap()
            .amount = 0.0;
        let quote = economy.item_quote(StationId(0), &item).unwrap();
        assert!(
            quote
                .goods
                .iter()
                .any(|(good, _)| good == &id("advanced_electronics"))
        );
    }

    #[test]
    fn markets_are_sound_and_deterministic_over_years() {
        let db = db();
        for seed in 0..25 {
            let (system, mut a) = economy(&db, seed);
            let mut b = a.clone();
            for hour in 0..(5 * 365 * 24) {
                a.tick();
                b.tick();
                if hour % 97 == 0 {
                    for (station, state) in system.stations.iter().zip(&a.stations) {
                        assert!((0.0..=1.0).contains(&state.population));
                        for (good, stock) in &state.stock {
                            let ceiling = a.rules.stock_cap() * stock.base_target * station.size;
                            assert!(
                                stock.amount.is_finite()
                                    && stock.amount >= 0.0
                                    && stock.amount <= ceiling + 1e-6,
                                "seed {seed} hour {hour}: {} {good} = {}",
                                station.name,
                                stock.amount
                            );
                        }
                    }
                }
            }
            assert_eq!(a, b, "seed {seed} diverged");
        }
    }
}
