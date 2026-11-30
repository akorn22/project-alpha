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
        let mut lots = BTreeMap::new();
        let mut scrap: BTreeMap<GoodId, f64> = BTreeMap::new();
        let mut add_scrap = |item: &Item| {
            for (good, qty) in economy.recipe_goods(item) {
                *scrap.entry(good).or_insert(0.0) += SCRAP_SHARE * f64::from(qty);
            }
        };
        for (good, units) in cargo {
            let kept = (0..units).filter(|_| rng.chance(CARGO_SURVIVES)).count();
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
                if rng.chance(MODULE_SURVIVES) {
                    add_lot(&mut lots, Lot::Module(fitting.module.clone()), 1);
                }
            }
        }
        for (good, amount) in scrap {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            add_lot(&mut lots, Lot::Good(good), amount.round() as u32);
        }
        Wreckage { lots }
    }
}

fn add_lot(lots: &mut BTreeMap<Lot, u32>, lot: Lot, units: u32) {
    if units > 0 {
        *lots.entry(lot).or_insert(0) += units;
    }
}
