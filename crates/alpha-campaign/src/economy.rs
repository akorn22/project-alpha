//! Markets, production and population (see `docs/ECONOMY.md`).
//!
//! The simulation is physical: stations hold goods, produce and consume them
//! once per game hour, and their population follows how well fed they are.
//! Prices are only a signal derived from stock; no money lives in the world.

use crate::system::{StationId, System};
use alpha_content::prelude::{ContentDb, EconomyDef, FactionId, GoodId, Relation};
use std::collections::{BTreeMap, BTreeSet};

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
    /// Efficiency of the last production tick, `0..=1`.
    pub efficiency: f64,
    produces: Vec<Flow>,
    consumes: Vec<Flow>,
    pub stock: BTreeMap<GoodId, Stock>,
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
    #[error("the content set has no economy tuning")]
    NoEconomy,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Economy {
    pub rules: Rules,
    pub goods: BTreeMap<GoodId, GoodInfo>,
    pub stations: Vec<StationState>,
    hostile: BTreeSet<FactionId>,
    /// Game hours simulated so far.
    pub hours: u64,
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
                    efficiency: 1.0,
                    produces,
                    consumes,
                    stock,
                }
            })
            .collect();
        let hostile = db
            .factions()
            .filter(|faction| faction.relation == Relation::Hostile)
            .map(|faction| faction.id.clone())
            .collect();
        Ok(Self {
            rules,
            goods,
            stations,
            hostile,
            hours: 0,
        })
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
        }
    }

    /// Price of one unit when the station holds `amount` of `good`.
    fn unit_price(&self, station: &StationState, good: &GoodId, amount: f64, buying: bool) -> f64 {
        let stock = &station.stock[good];
        let target = stock.base_target * station.scale();
        let ratio = if target > EPSILON {
            amount / target
        } else {
            1.0
        };
        let half_spread = self.rules.spread / 2.0;
        let side = if buying {
            1.0 + half_spread
        } else {
            1.0 - half_spread
        };
        self.goods[good].base_value * self.rules.multiplier(ratio) * side
    }

    fn checked(&self, id: StationId, good: &GoodId) -> Result<&StationState, Refusal> {
        if !self.is_open(id) {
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
        let station = self.checked(id, good)?;
        Ok(self.unit_price(station, good, station.stock[good].amount, true))
    }

    /// The price the player would get for the next unit sold.
    ///
    /// # Errors
    /// When the station is closed or does not deal in the good.
    pub fn sell_price(&self, id: StationId, good: &GoodId) -> Result<f64, Refusal> {
        let station = self.checked(id, good)?;
        Ok(self.unit_price(station, good, station.stock[good].amount, false))
    }

    /// Most units the player can buy: what is on hand.
    #[must_use]
    pub fn max_buy(&self, id: StationId, good: &GoodId) -> u32 {
        self.checked(id, good)
            .map_or(0, |station| whole(station.stock[good].amount))
    }

    /// Most units the station will take before it is full.
    #[must_use]
    pub fn max_sell(&self, id: StationId, good: &GoodId) -> u32 {
        self.checked(id, good).map_or(0, |station| {
            let stock = &station.stock[good];
            whole(self.rules.stock_cap() * stock.base_target * station.scale() - stock.amount)
        })
    }

    /// What buying `units` costs, each unit priced as the stock drops.
    ///
    /// # Errors
    /// When the trade is not possible.
    pub fn buy_cost(&self, id: StationId, good: &GoodId, units: u32) -> Result<f64, Refusal> {
        let station = self.checked(id, good)?;
        let available = whole(station.stock[good].amount);
        if units > available {
            return Err(Refusal::NotEnoughStock(available));
        }
        let amount = station.stock[good].amount;
        Ok((0..units)
            .map(|taken| self.unit_price(station, good, amount - f64::from(taken), true))
            .sum())
    }

    /// What selling `units` pays, each unit priced as the stock rises.
    ///
    /// # Errors
    /// When the trade is not possible.
    pub fn sell_income(&self, id: StationId, good: &GoodId, units: u32) -> Result<f64, Refusal> {
        let station = self.checked(id, good)?;
        let room = self.max_sell(id, good);
        if units > room {
            return Err(Refusal::NoRoom(room));
        }
        let amount = station.stock[good].amount;
        Ok((0..units)
            .map(|added| self.unit_price(station, good, amount + f64::from(added), false))
            .sum())
    }

    /// Take `units` out of the station's stock. The caller has checked
    /// [`Economy::buy_cost`] first.
    pub(crate) fn remove_stock(&mut self, id: StationId, good: &GoodId, units: u32) {
        if let Some(stock) = self.stations[usize::from(id.0)].stock.get_mut(good) {
            stock.amount = (stock.amount - f64::from(units)).max(0.0);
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
    use alpha_content::load_mods;
    use std::path::Path;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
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
