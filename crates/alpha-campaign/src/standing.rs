//! The player's standing with each faction (DECISIONS 0036). It starts from the
//! faction's relation in the content, rises with trade at the faction's
//! stations, and falls when the player attacks or destroys its fleets.
//! Destroying a hostile faction's ships earns a little with every faction that
//! is not hostile. Standing is banded: the band, not the number, decides
//! docking, interception, the spread and the item tier gate, through the
//! economy's hostile and friendly sets.

use crate::campaign::Campaign;
use crate::system::StationId;
use alpha_content::prelude::{ContentDb, FactionId, Relation};
use std::collections::BTreeSet;

/// How a faction regards the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Band {
    Hostile,
    Neutral,
    Friendly,
}

impl Campaign {
    /// The player's standing with `faction` (0 for one it never met).
    #[must_use]
    pub fn standing(&self, faction: &FactionId) -> f64 {
        self.player.standing.get(faction).copied().unwrap_or(0.0)
    }

    /// The band `faction`'s standing falls in.
    #[must_use]
    pub fn band(&self, faction: &FactionId) -> Band {
        let rules = &self.here.economy.rules.standing;
        let standing = self.standing(faction);
        if standing < f64::from(rules.hostile_below) {
            Band::Hostile
        } else if standing >= f64::from(rules.friendly_from) {
            Band::Friendly
        } else {
            Band::Neutral
        }
    }

    /// Give every faction the player has no standing with yet its starting
    /// standing, then apply the bands. Run on a new campaign and on load.
    pub(crate) fn seed_standing(&mut self, db: &ContentDb) {
        let [hostile, neutral, friendly] = self.here.economy.rules.standing.start;
        for faction in db.factions() {
            let start = match faction.relation {
                Relation::Hostile => hostile,
                Relation::Neutral => neutral,
                Relation::Friendly => friendly,
            };
            self.player
                .standing
                .entry(faction.id.clone())
                .or_insert_with(|| f64::from(start));
        }
        self.apply_bands();
    }

    /// Change the standing with `faction` and apply the bands.
    pub(crate) fn change_standing(&mut self, faction: &FactionId, delta: f64) {
        *self.player.standing.entry(faction.clone()).or_insert(0.0) += delta;
        self.apply_bands();
    }

    fn apply_bands(&mut self) {
        let in_band = |band: Band| -> BTreeSet<FactionId> {
            self.player
                .standing
                .keys()
                .filter(|faction| self.band(faction) == band)
                .cloned()
                .collect()
        };
        let (hostile, friendly) = (in_band(Band::Hostile), in_band(Band::Friendly));
        for state in std::iter::once(&mut self.here).chain(&mut self.away) {
            state.economy.set_bands(hostile.clone(), friendly.clone());
        }
    }

    /// The player traded goods worth `credits` at `station`: its owner thinks a
    /// little better of the player, up to a daily cap.
    pub(crate) fn standing_from_trade(&mut self, station: StationId, credits: i64) {
        let rules = self.here.economy.rules.standing;
        let owner = self.here.economy.station(station).owner.clone();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let today = self.day.max(0.0) as u64;
        if self.player.trade_day != today {
            self.player.trade_day = today;
            self.player.traded_standing.clear();
        }
        let earned = self
            .player
            .traded_standing
            .entry(owner.clone())
            .or_insert(0.0);
        #[allow(clippy::cast_precision_loss)]
        let gain = (credits.unsigned_abs() as f64 * f64::from(rules.per_credit_traded))
            .min((f64::from(rules.trade_cap_per_day) - *earned).max(0.0));
        if gain > 0.0 {
            *earned += gain;
            self.change_standing(&owner, gain);
        }
    }

    /// The player attacked a fleet of `faction`.
    pub(crate) fn standing_from_attack(&mut self, faction: &FactionId) {
        if self.band(faction) != Band::Hostile {
            let penalty = f64::from(self.here.economy.rules.standing.attack_penalty);
            self.change_standing(faction, -penalty);
        }
    }

    /// The player destroyed `ships` ships of `faction`.
    pub(crate) fn standing_from_kills(&mut self, faction: &FactionId, ships: usize) {
        if ships == 0 {
            return;
        }
        let rules = self.here.economy.rules.standing;
        #[allow(clippy::cast_precision_loss)]
        let ships = ships as f64;
        // shortcut: "hostile to the player" stands in for "an enemy of the other
        // factions"; with relations between factions, reward the victim's
        // enemies instead.
        if self.band(faction) == Band::Hostile {
            let lawful: Vec<FactionId> = self
                .player
                .standing
                .keys()
                .filter(|other| *other != faction && self.band(other) != Band::Hostile)
                .cloned()
                .collect();
            for other in lawful {
                self.change_standing(&other, f64::from(rules.kill_reward) * ships);
            }
        } else {
            self.change_standing(faction, -f64::from(rules.kill_penalty) * ships);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::{Fate, FightStart, RoundResult};
    use crate::generate;
    use alpha_content::load_mods;
    use alpha_content::prelude::FleetRole;
    use std::path::Path;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
    }

    /// A campaign with a fleet of `role` and its id.
    fn with(db: &ContentDb, role: FleetRole) -> (Campaign, crate::fleets::FleetId) {
        for seed in 0..60 {
            let campaign = Campaign::new(db, generate(db, seed).unwrap(), None).unwrap();
            if let Some(fleet) = campaign.here.fleets.iter().find(|f| f.role == role) {
                let id = fleet.id;
                return (campaign, id);
            }
        }
        panic!("no seed has a {role:?}");
    }

    fn faction_of(campaign: &Campaign, id: crate::fleets::FleetId) -> FactionId {
        campaign
            .here
            .fleets
            .iter()
            .find(|f| f.id == id)
            .unwrap()
            .faction
            .clone()
    }

    #[test]
    fn standing_starts_from_the_relation_and_bands_follow_it() {
        let db = db();
        let (campaign, pirate) = with(&db, FleetRole::Pirate);
        let pirates = faction_of(&campaign, pirate);
        assert_eq!(campaign.band(&pirates), Band::Hostile);
        assert!(campaign.here.economy.is_hostile(&pirates));
        for faction in db.factions() {
            assert!(campaign.player.standing.contains_key(&faction.id));
        }
    }

    #[test]
    fn trade_raises_standing_up_to_a_daily_cap() {
        let db = db();
        let (mut campaign, _) = with(&db, FleetRole::Trader);
        let station = StationId(0);
        let owner = campaign.here.economy.station(station).owner.clone();
        let before = campaign.standing(&owner);
        campaign.standing_from_trade(station, 500);
        let gained = campaign.standing(&owner) - before;
        assert!(gained > 0.0);
        campaign.standing_from_trade(station, 10_000_000);
        let cap = f64::from(campaign.here.economy.rules.standing.trade_cap_per_day);
        assert!((campaign.standing(&owner) - before - cap).abs() < 1e-9);
        // A new day, a new allowance.
        campaign.day += 1.0;
        campaign.standing_from_trade(station, 10_000_000);
        assert!((campaign.standing(&owner) - before - 2.0 * cap).abs() < 1e-9);
    }

    #[test]
    fn attacking_a_neutral_trader_makes_its_faction_hostile() {
        let db = db();
        let (mut campaign, trader) = with(&db, FleetRole::Trader);
        let faction = faction_of(&campaign, trader);
        assert_ne!(
            campaign.band(&faction),
            Band::Hostile,
            "traders are not hostile"
        );
        let position = campaign
            .here
            .fleets
            .iter()
            .find(|f| f.id == trader)
            .unwrap()
            .position;
        campaign.fleet.position = position;
        let before = campaign.standing(&faction);
        campaign.attack_for_test(&db, trader);
        assert!(
            campaign.standing(&faction) < before,
            "attacking costs standing"
        );

        // Destroying it costs more, enough to turn the faction hostile. The
        // trader tries to flee and fails, so a breakaway round starts.
        campaign.here.economy.rules.standing.kill_penalty = 100.0;
        campaign.rules.flee_range = [0.0, 0.0];
        let ships = campaign
            .here
            .fleets
            .iter()
            .find(|f| f.id == trader)
            .unwrap()
            .ships
            .len();
        assert!(matches!(campaign.fight(&db), Some(FightStart::Round(_))));
        let fleeing = campaign.round().unwrap().player_slots().len();
        campaign.finish_round(&RoundResult {
            player: vec![Fate::Survived(None); fleeing],
            enemy: vec![Fate::Destroyed; ships],
        });
        assert_eq!(campaign.band(&faction), Band::Hostile);
        assert!(campaign.here.economy.is_hostile(&faction));
        // Hostile stations of that faction now refuse the player.
        if let Some(station) = (0..campaign.here.system.stations.len())
            .map(|i| StationId(u16::try_from(i).unwrap()))
            .find(|id| campaign.here.economy.station(*id).owner == faction)
        {
            assert!(!campaign.here.economy.is_open(station));
        }
    }

    #[test]
    fn destroying_pirates_earns_standing_with_the_others() {
        let db = db();
        let (mut campaign, pirate) = with(&db, FleetRole::Pirate);
        let pirates = faction_of(&campaign, pirate);
        let others: Vec<FactionId> = campaign
            .player
            .standing
            .keys()
            .filter(|f| **f != pirates)
            .cloned()
            .collect();
        let before: Vec<f64> = others.iter().map(|f| campaign.standing(f)).collect();
        campaign.standing_from_kills(&pirates, 2);
        for (faction, was) in others.iter().zip(before) {
            assert!(campaign.standing(faction) > was);
        }
    }
}
