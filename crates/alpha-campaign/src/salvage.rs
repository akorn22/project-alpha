//! What a won fight leaves floating: part of the enemy hold, some fitted
//! modules of every ship that died on either side, and scrap goods from the
//! hulls and modules. The player picks what to take; the rest is lost.

use crate::campaign::Campaign;
use crate::economy::Item;
use crate::fleets::FleetId;
use alpha_content::prelude::{GoodId, ModuleId, ShipSpawn};
use alpha_sim::rng::Rng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Chance a unit of the enemy's cargo survived the fight.
const CARGO_SURVIVES: f32 = 0.6;
/// Chance a fitted module of a dead ship is still whole.
const MODULE_SURVIVES: f32 = 0.4;
/// Share of the goods a hull or module is made of that its wreck gives back.
const SCRAP_SHARE: f64 = 0.1;
/// What the salvage rigs can add at most: with every rig fitted they come
/// closer and closer to this share on top of the base amounts.
const MAX_RIG_BONUS: f64 = 1.0;

/// One kind of thing in the wreckage.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Lot {
    /// Cargo or scrap, taking hold volume.
    Good(GoodId),
    /// A module that goes to the spares; it takes no hold volume.
    Module(ModuleId),
}

/// The lots a fight left, with how many units of each.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Wreckage {
    pub lots: BTreeMap<Lot, u32>,
}

impl Wreckage {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lots.is_empty()
    }
}

impl Campaign {
    /// The wreckage waiting to be picked through, if any. The clock stands
    /// still until it is taken or left.
    #[must_use]
    pub fn wreckage(&self) -> Option<&Wreckage> {
        self.wreckage.as_ref()
    }

    /// What the wreckage rates are multiplied by: 1 with no salvage rigs, and
    /// up towards `1 + MAX_RIG_BONUS` as rigs are added, each adding less than
    /// the one before.
    #[must_use]
    pub fn salvage_factor(&self) -> f64 {
        1.0 + MAX_RIG_BONUS * self.player.salvage
    }

    /// Hold volume of one unit of `lot`.
    #[must_use]
    pub fn lot_volume(&self, lot: &Lot) -> f64 {
        match lot {
            Lot::Good(good) => self.here.economy.goods.get(good).map_or(0.0, |g| g.volume),
            Lot::Module(_) => 0.0,
        }
    }

    /// Take `picks` (units of each lot, clamped to what is there) into the hold
    /// and the spare modules, and leave the rest. The hold may end up over its
    /// capacity.
    pub fn take_wreckage(&mut self, picks: &BTreeMap<Lot, u32>) {
        let Some(wreckage) = self.wreckage.take() else {
            return;
        };
        for (lot, units) in wreckage.lots {
            let units = units.min(picks.get(&lot).copied().unwrap_or(0));
            if units == 0 {
                continue;
            }
            match lot {
                Lot::Good(good) => *self.player.cargo.entry(good).or_insert(0) += units,
                Lot::Module(module) => *self.player.modules.entry(module).or_insert(0) += units,
            }
        }
    }

    /// Leave all of the wreckage behind.
    pub fn leave_wreckage(&mut self) {
        self.wreckage = None;
    }

    /// The wreckage of a won fight: what is left of `cargo`, and what the dead
    /// `ships` give back. Seeded from the fight, so a reload cannot reroll it.
    pub(crate) fn make_wreckage<'a>(
        &self,
        fleet: FleetId,
        cargo: BTreeMap<GoodId, u32>,
        ships: impl Iterator<Item = &'a ShipSpawn>,
    ) -> Wreckage {
        let mut rng = Rng::new(self.galaxy_seed ^ self.day.to_bits() ^ (u64::from(fleet.0) << 40));
        let economy = &self.here.economy;
        let factor = self.salvage_factor();
        #[allow(clippy::cast_possible_truncation)]
        let (cargo_survives, module_survives) = (
            (f64::from(CARGO_SURVIVES) * factor) as f32,
            (f64::from(MODULE_SURVIVES) * factor) as f32,
        );
        let mut lots = BTreeMap::new();
        let mut scrap: BTreeMap<GoodId, f64> = BTreeMap::new();
        let mut add_scrap = |item: &Item| {
            for (good, qty) in economy.recipe_goods(item) {
                *scrap.entry(good).or_insert(0.0) += SCRAP_SHARE * f64::from(qty);
            }
        };
        for (good, units) in cargo {
            let kept = (0..units).filter(|_| rng.chance(cargo_survives)).count();
            add_lot(
                &mut lots,
                Lot::Good(good),
                u32::try_from(kept).unwrap_or(u32::MAX),
            );
        }
        for ship in ships {
            add_scrap(&Item::Hull(ship.ship.clone()));
            for fitting in &ship.loadout {
                add_scrap(&Item::Module(fitting.module.clone()));
                if rng.chance(module_survives) {
                    add_lot(&mut lots, Lot::Module(fitting.module.clone()), 1);
                }
            }
        }
        for (good, amount) in scrap {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            add_lot(&mut lots, Lot::Good(good), (amount * factor).round() as u32);
        }
        Wreckage { lots }
    }
}

fn add_lot(lots: &mut BTreeMap<Lot, u32>, lot: Lot, units: u32) {
    if units > 0 {
        *lots.entry(lot).or_insert(0) += units;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate;
    use alpha_content::prelude::ContentDb;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    /// A campaign whose flagship carries `rigs` heavy-duty suits in its
    /// support mounts, in place of cargo holds.
    fn rigged(db: &ContentDb, rigs: usize) -> Campaign {
        let mut campaign = Campaign::new(db, generate(db, 3).unwrap(), None).unwrap();
        let suits: ModuleId = "base.module.heavy_duty_suits".parse().unwrap();
        for index in 1..=rigs {
            let mount = format!("support_{index}");
            let fitting = campaign.ships[0]
                .loadout
                .iter_mut()
                .find(|fitting| fitting.mount == mount)
                .expect("the tender has four support mounts");
            fitting.module = suits.clone();
        }
        campaign.refresh_capacity(db).unwrap();
        campaign
    }

    #[test]
    fn rigs_stack_with_diminishing_returns_and_never_pass_the_cap() {
        let db = db();
        let factors: Vec<f64> = (0..=4)
            .map(|rigs| rigged(&db, rigs).salvage_factor())
            .collect();
        assert_eq!(factors[0], 1.0);
        assert!((factors[1] - 1.15).abs() < 1e-6, "one rig is its own bonus");
        let gains: Vec<f64> = factors.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(
            gains
                .windows(2)
                .all(|pair| pair[1] < pair[0] && pair[1] > 0.0),
            "each rig adds less than the last: {gains:?}"
        );
        assert!(factors[4] < 1.0 + MAX_RIG_BONUS);
    }

    #[test]
    fn rigs_save_more_cargo_and_scrap_from_the_same_fight() {
        let db = db();
        let ore: GoodId = "base.good.ore".parse().unwrap();
        let wreck = |campaign: &Campaign| {
            let dead = campaign.ships.clone();
            campaign.make_wreckage(
                FleetId(0),
                BTreeMap::from([(ore.clone(), 400)]),
                dead.iter(),
            )
        };
        let (bare, rigged) = (wreck(&rigged(&db, 0)), wreck(&rigged(&db, 3)));
        let units = |wreckage: &Wreckage| -> u32 {
            wreckage
                .lots
                .iter()
                .filter(|(lot, _)| matches!(lot, Lot::Good(_)))
                .map(|(_, units)| units)
                .sum()
        };
        assert!(
            units(&rigged) > units(&bare),
            "{} vs {}",
            units(&rigged),
            units(&bare)
        );
        assert!(rigged.lots[&Lot::Good(ore.clone())] >= bare.lots[&Lot::Good(ore)]);
    }

    #[test]
    fn losing_the_ship_with_the_rig_loses_the_bonus() {
        let db = db();
        let mut campaign = rigged(&db, 2);
        assert!(campaign.salvage_factor() > 1.0);
        campaign.ships.push(campaign.ships[0].clone());
        campaign.ships.remove(0);
        campaign.ships[0].loadout.iter_mut().for_each(|fitting| {
            if fitting.module.to_string().ends_with("heavy_duty_suits") {
                fitting.module = "base.module.cargo_hold_small".parse().unwrap();
            }
        });
        campaign.refresh_capacity(&db).unwrap();
        assert_eq!(campaign.salvage_factor(), 1.0);
    }
}
