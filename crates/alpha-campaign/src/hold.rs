//! The hold: how far over capacity the fleet is, what that does to its speed,
//! and dropping cargo to fix it.

use crate::campaign::Campaign;
use crate::contracts::Task;
use alpha_content::prelude::GoodId;

/// How hard overload slows the fleet: at 50% over capacity the fleet flies at
/// half speed. A placeholder to tune.
const OVERLOAD_SLOWDOWN: f64 = 2.0;
/// The slowest an overloaded fleet gets, as a share of its cruise speed: a
/// crawl, but never stranded.
const MIN_SPEED_FACTOR: f64 = 0.05;

impl Campaign {
    /// How far over capacity the hold is, as a share of the capacity (0 when it
    /// fits).
    #[must_use]
    pub fn overload(&self) -> f64 {
        self.overload_at(self.cargo_volume())
    }

    /// [`Campaign::overload`] if the hold held `volume`.
    #[must_use]
    pub fn overload_at(&self, volume: f64) -> f64 {
        let capacity = self.player.capacity;
        ((volume - capacity) / capacity.max(1.0)).max(0.0)
    }

    /// Share of its cruise speed the fleet can fly at: 1 with a hold that
    /// fits, less the more it is over. Fuel use can follow the same factor.
    #[must_use]
    pub fn speed_factor(&self) -> f64 {
        self.speed_factor_at(self.cargo_volume())
    }

    /// [`Campaign::speed_factor`] if the hold held `volume`.
    #[must_use]
    pub fn speed_factor_at(&self, volume: f64) -> f64 {
        (1.0 / (1.0 + OVERLOAD_SLOWDOWN * self.overload_at(volume))).max(MIN_SPEED_FACTOR)
    }

    /// Units of `good` the contracts the player holds still need delivered.
    #[must_use]
    pub fn contract_need(&self, good: &GoodId) -> u32 {
        self.player
            .contracts
            .iter()
            .filter_map(|contract| match &contract.task {
                Task::Delivery { good: wanted, qty } if wanted == good => Some(*qty),
                _ => None,
            })
            .sum()
    }

    /// Throw up to `units` of `good` out of the hold; they are gone. Returns how
    /// many left. Nothing is dropped while docked (sell instead) or in a fight.
    pub fn jettison(&mut self, good: &GoodId, units: u32) -> u32 {
        if self.docked.is_some() || self.encounter.is_some() || self.mining.is_some() {
            return 0;
        }
        let Some(held) = self.player.cargo.get_mut(good) else {
            return 0;
        };
        let dropped = units.min(*held);
        *held -= dropped;
        if *held == 0 {
            self.player.cargo.remove(good);
        }
        dropped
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

    fn ore() -> GoodId {
        "base.good.ore".parse().unwrap()
    }

    #[test]
    fn overload_slows_the_fleet_down_to_a_floor_and_dropping_cargo_restores_it() {
        let db = db();
        let mut campaign = Campaign::new(&db, generate(&db, 3).unwrap(), None).unwrap();
        let free = campaign.cruise_speed();
        campaign.player.capacity = 100.0;
        campaign.player.cargo.insert(ore(), 50); // ore takes 2 volume a unit
        assert_eq!((campaign.overload(), campaign.speed_factor()), (0.0, 1.0));

        let mut last = 1.0;
        for units in [60, 80, 150, 1000, 100_000] {
            campaign.player.cargo.insert(ore(), units);
            let factor = campaign.speed_factor();
            assert!(
                factor <= last && factor >= MIN_SPEED_FACTOR,
                "{units}: {factor}"
            );
            last = factor;
        }
        assert_eq!(last, MIN_SPEED_FACTOR);
        campaign.player.cargo.insert(ore(), 60);
        assert!(
            campaign.speed_factor() < 1.0,
            "any overload slows the fleet"
        );

        campaign.player.cargo.insert(ore(), 75); // 50% over
        assert!((campaign.speed_factor() - 0.5).abs() < 1e-9);
        assert!((campaign.cruise_speed() - 0.5 * free).abs() < 1e-9);
        assert_eq!(campaign.jettison(&ore(), 25), 25);
        assert_eq!(campaign.speed_factor(), 1.0);
        assert_eq!(campaign.cruise_speed(), free);
    }

    #[test]
    fn jettison_drops_at_most_what_is_held_and_not_while_docked() {
        let db = db();
        let mut campaign = Campaign::new(&db, generate(&db, 3).unwrap(), None).unwrap();
        campaign.player.cargo.insert(ore(), 5);
        assert_eq!(campaign.jettison(&ore(), 99), 5);
        assert!(campaign.player.cargo.is_empty());
        assert_eq!(campaign.jettison(&ore(), 1), 0);

        campaign.player.cargo.insert(ore(), 5);
        campaign.docked = Some(crate::system::StationId(0));
        assert_eq!(campaign.jettison(&ore(), 5), 0);
    }
}
