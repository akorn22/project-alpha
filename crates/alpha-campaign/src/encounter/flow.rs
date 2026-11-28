//! One encounter between the player's fleet and an NPC fleet (DECISIONS 0036):
//! a pre-battle phase where each side picks the ships that take part, rounds in
//! the arena, and the end. Either side can start one; the flow is the same.
//!
//! The phases are types: only an [`Encounter<PreBattle>`] can change who takes
//! part or start a round, and only an [`Encounter<Round>`] can take a round's
//! result. [`EncounterState`] holds whichever phase the campaign is in.

use super::{BattleResult, reinforcement, scenario};
use crate::campaign::{Campaign, TimeSpeed};
use crate::encounter::Aftermath;
use crate::fleets::FleetId;
use alpha_content::prelude::{ScenarioDef, ShipCondition, ShipSpawn};

/// The player can engage a fleet this close, in system units.
pub const ENGAGE_RADIUS: f64 = 120.0;

/// One side of an encounter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Player,
    Enemy,
}

/// Where one ship of a side stands in the encounter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Sits out the next round.
    Reserve,
    /// Takes part in the next round (or the one being fought).
    Deployed,
    Destroyed,
}

/// The state every phase shares. Statuses are by index into the player's
/// ships and the enemy fleet's ships, which stay in place (the destroyed
/// included) until the encounter ends.
#[derive(Debug, Clone, PartialEq)]
struct Core {
    fleet: FleetId,
    player_attacked: bool,
    player: Vec<Status>,
    enemy: Vec<Status>,
    rounds: u32,
}

/// Choosing who takes part, before the first round and between rounds.
#[derive(Debug, Clone, PartialEq)]
pub struct PreBattle;

/// A round being fought in the arena.
#[derive(Debug, Clone, PartialEq)]
pub struct Round {
    /// The side index of each arena slot: the scenario's player ship first,
    /// then its allies; the hostiles in order.
    player_slots: Vec<usize>,
    enemy_slots: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Encounter<P> {
    core: Core,
    phase: P,
}

/// The phase the campaign's encounter is in.
#[derive(Debug, Clone, PartialEq)]
pub enum EncounterState {
    PreBattle(Encounter<PreBattle>),
    Round(Encounter<Round>),
}

/// How one ship came out of a round.
#[derive(Debug, Clone, PartialEq)]
pub enum Fate {
    Destroyed,
    /// Still there, with the damage it carries (`None` for none).
    Survived(Option<ShipCondition>),
    /// Left the round at its side's edge, with the damage it carries.
    Retreated(Option<ShipCondition>),
}

/// What a round did to every ship in it, by arena slot (see [`Round`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RoundResult {
    pub player: Vec<Fate>,
    pub enemy: Vec<Fate>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EngageError {
    #[error("you are docked")]
    Docked,
    #[error("a fight is already under way")]
    Busy,
    #[error("that fleet is out of reach")]
    TooFar,
}

impl<P> Encounter<P> {
    /// The NPC fleet on the other side.
    #[must_use]
    pub fn fleet(&self) -> FleetId {
        self.core.fleet
    }

    /// Whether the player started it.
    #[must_use]
    pub fn player_attacked(&self) -> bool {
        self.core.player_attacked
    }

    #[must_use]
    pub fn player(&self) -> &[Status] {
        &self.core.player
    }

    #[must_use]
    pub fn enemy(&self) -> &[Status] {
        &self.core.enemy
    }

    /// Rounds fought so far.
    #[must_use]
    pub fn rounds(&self) -> u32 {
        self.core.rounds
    }
}

impl Encounter<PreBattle> {
    fn new(fleet: FleetId, player_attacked: bool, player: usize, enemy: usize) -> Self {
        Self {
            core: Core {
                fleet,
                player_attacked,
                player: vec![Status::Deployed; player],
                // shortcut: the NPC side deploys everything; keep cargo-only
                // hulls back once fleets mix haulers and warships.
                enemy: vec![Status::Deployed; enemy],
                rounds: 0,
            },
            phase: PreBattle,
        }
    }

    /// Put the player's ship at `index` into the next round or keep it back.
    /// Returns false for a destroyed or unknown ship.
    pub fn set_deployed(&mut self, index: usize, deployed: bool) -> bool {
        match self.core.player.get_mut(index) {
            Some(status) if *status != Status::Destroyed => {
                *status = if deployed {
                    Status::Deployed
                } else {
                    Status::Reserve
                };
                true
            }
            _ => false,
        }
    }

    /// Both sides send at least one ship.
    #[must_use]
    pub fn can_fight(&self) -> bool {
        self.core.player.contains(&Status::Deployed) && self.core.enemy.contains(&Status::Deployed)
    }

    /// The player may still call off a fight they started and have not fought.
    #[must_use]
    pub fn can_withdraw(&self) -> bool {
        self.core.player_attacked && self.core.rounds == 0
    }

    /// Start a round with the deployed ships, or stay here if a side has none.
    ///
    /// # Errors
    /// Gives the encounter back unchanged when [`Self::can_fight`] is false.
    pub fn fight(mut self) -> Result<Encounter<Round>, Self> {
        if !self.can_fight() {
            return Err(self);
        }
        let deployed = |statuses: &[Status]| {
            statuses
                .iter()
                .enumerate()
                .filter(|(_, status)| **status == Status::Deployed)
                .map(|(index, _)| index)
                .collect()
        };
        self.core.rounds += 1;
        Ok(Encounter {
            phase: Round {
                player_slots: deployed(&self.core.player),
                enemy_slots: deployed(&self.core.enemy),
            },
            core: self.core,
        })
    }
}

/// Where an encounter goes after a round.
#[derive(Debug, Clone, PartialEq)]
enum AfterRound {
    /// Both sides have ships left: choose again.
    Again(Encounter<PreBattle>),
    /// A side has nothing left.
    Over(Core),
}

impl Encounter<Round> {
    #[must_use]
    pub fn player_slots(&self) -> &[usize] {
        &self.phase.player_slots
    }

    #[must_use]
    pub fn enemy_slots(&self) -> &[usize] {
        &self.phase.enemy_slots
    }

    /// The ships of `side` held back from this round.
    pub fn reserves(&self, side: Side) -> impl Iterator<Item = usize> + '_ {
        let statuses = match side {
            Side::Player => &self.core.player,
            Side::Enemy => &self.core.enemy,
        };
        statuses
            .iter()
            .enumerate()
            .filter(|(_, status)| **status == Status::Reserve)
            .map(|(index, _)| index)
    }

    /// Bring the reserve ship at `index` of `side` into the round. Returns its
    /// new arena slot, or `None` if it is not in reserve.
    fn deploy(&mut self, side: Side, index: usize) -> Option<usize> {
        let (statuses, slots) = match side {
            Side::Player => (&mut self.core.player, &mut self.phase.player_slots),
            Side::Enemy => (&mut self.core.enemy, &mut self.phase.enemy_slots),
        };
        if statuses.get(index) != Some(&Status::Reserve) {
            return None;
        }
        statuses[index] = Status::Deployed;
        slots.push(index);
        Some(slots.len() - 1)
    }

    /// Record which ships the round destroyed. Every survivor is available for
    /// the next round again.
    fn finish(mut self, result: &RoundResult) -> AfterRound {
        let mark = |statuses: &mut [Status], slots: &[usize], fates: &[Fate]| {
            for (slot, fate) in slots.iter().zip(fates) {
                if *fate == Fate::Destroyed {
                    statuses[*slot] = Status::Destroyed;
                }
            }
        };
        mark(
            &mut self.core.player,
            &self.phase.player_slots,
            &result.player,
        );
        mark(&mut self.core.enemy, &self.phase.enemy_slots, &result.enemy);
        let left = |statuses: &[Status]| statuses.iter().any(|status| *status != Status::Destroyed);
        if left(&self.core.player) && left(&self.core.enemy) {
            AfterRound::Again(Encounter {
                core: self.core,
                phase: PreBattle,
            })
        } else {
            AfterRound::Over(self.core)
        }
    }
}

impl Campaign {
    /// The encounter under way, if any.
    #[must_use]
    pub fn encounter(&self) -> Option<&EncounterState> {
        self.encounter.as_ref()
    }

    /// The round being fought, if the encounter is in one.
    #[must_use]
    pub fn round(&self) -> Option<&Encounter<Round>> {
        match &self.encounter {
            Some(EncounterState::Round(round)) => Some(round),
            _ => None,
        }
    }

    /// Send the reserve ship at `index` of `side` into the round being fought.
    /// Returns its arena slot and the ship, placed at its side's own edge of
    /// the arena; `None` when there is no round or the ship is not in reserve.
    pub fn reinforce(&mut self, side: Side, index: usize) -> Option<(usize, ShipSpawn)> {
        let Some(EncounterState::Round(round)) = &mut self.encounter else {
            return None;
        };
        let fleet = round.fleet();
        let slot = round.deploy(side, index)?;
        let ship = match side {
            Side::Player => self.ships.get(index)?,
            Side::Enemy => self
                .fleets
                .iter()
                .find(|f| f.id == fleet)?
                .ships
                .get(index)?,
        };
        Some((slot, reinforcement(ship.clone(), side, slot)))
    }

    /// The pre-battle phase, if the encounter is in it.
    pub fn pre_battle(&mut self) -> Option<&mut Encounter<PreBattle>> {
        match &mut self.encounter {
            Some(EncounterState::PreBattle(encounter)) => Some(encounter),
            _ => None,
        }
    }

    /// The nearest NPC fleet the player could engage now.
    #[must_use]
    pub fn engage_target(&self) -> Option<FleetId> {
        if self.is_docked() || self.encounter.is_some() {
            return None;
        }
        self.fleets
            .iter()
            .map(|fleet| (fleet.id, fleet.position.distance(self.fleet.position)))
            .filter(|(_, distance)| *distance <= ENGAGE_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    /// The player attacks `fleet`. The clock stops and the encounter opens in
    /// its pre-battle phase.
    ///
    /// # Errors
    /// When docked, already in a fight, or the fleet is not within
    /// [`ENGAGE_RADIUS`].
    pub fn engage(&mut self, fleet: FleetId) -> Result<(), EngageError> {
        if self.is_docked() {
            return Err(EngageError::Docked);
        }
        if self.encounter.is_some() {
            return Err(EngageError::Busy);
        }
        let target = self
            .fleets
            .iter()
            .find(|f| f.id == fleet)
            .filter(|f| f.position.distance(self.fleet.position) <= ENGAGE_RADIUS)
            .ok_or(EngageError::TooFar)?;
        let enemy = target.ships.len();
        self.open_encounter(fleet, true, enemy);
        Ok(())
    }

    /// Start an encounter with `fleet`, which has `enemy` ships.
    pub(crate) fn open_encounter(&mut self, fleet: FleetId, player_attacked: bool, enemy: usize) {
        self.encounter = Some(EncounterState::PreBattle(Encounter::new(
            fleet,
            player_attacked,
            self.ships.len(),
            enemy,
        )));
        self.speed = TimeSpeed::Paused;
        self.fleet.velocity = glam::DVec2::ZERO;
        self.fleet.order = None;
    }

    /// Leave the pre-battle phase for a round: the arena scenario with the
    /// deployed ships of both sides. `None` outside the pre-battle phase or
    /// while a side has no ship deployed.
    pub fn fight(&mut self) -> Option<ScenarioDef> {
        let Some(EncounterState::PreBattle(encounter)) = self.encounter.take() else {
            return None;
        };
        let round = match encounter.fight() {
            Ok(round) => round,
            Err(encounter) => {
                self.encounter = Some(EncounterState::PreBattle(encounter));
                return None;
            }
        };
        let enemy = self.fleets.iter().find(|f| f.id == round.fleet())?;
        let pick = |ships: &[ShipSpawn], slots: &[usize]| -> Vec<ShipSpawn> {
            slots.iter().map(|index| ships[*index].clone()).collect()
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let day = self.day.max(0.0) as u64;
        let id = format!(
            "campaign.encounter.{}.{day}.{}",
            round.fleet().0,
            round.rounds()
        );
        let scenario = scenario(
            &id,
            &pick(&self.ships, round.player_slots()),
            &pick(&enemy.ships, round.enemy_slots()),
            &enemy.name,
        );
        self.encounter = Some(EncounterState::Round(round));
        Some(scenario)
    }

    /// Apply a round's result: damage stays on the survivors, and the encounter
    /// goes back to its pre-battle phase while both sides have ships left.
    /// When one side has none, the encounter ends and its aftermath (losses,
    /// salvage, loot) is returned. The caller recomputes the hold with
    /// [`Campaign::refresh_capacity`] afterwards.
    ///
    /// # Panics
    /// If the result does not match the round's slots.
    pub fn finish_round(&mut self, result: &RoundResult) -> Option<Aftermath> {
        let Some(EncounterState::Round(round)) = self.encounter.take() else {
            return None;
        };
        assert_eq!(
            result.player.len(),
            round.player_slots().len(),
            "player slots"
        );
        assert_eq!(result.enemy.len(), round.enemy_slots().len(), "enemy slots");
        let carry = |ships: &mut [ShipSpawn], slots: &[usize], fates: &[Fate]| {
            for (slot, fate) in slots.iter().zip(fates) {
                if let Fate::Survived(condition) | Fate::Retreated(condition) = fate {
                    ships[*slot].condition.clone_from(condition);
                }
            }
        };
        carry(&mut self.ships, round.player_slots(), &result.player);
        if let Some(enemy) = self.fleets.iter_mut().find(|f| f.id == round.fleet()) {
            carry(&mut enemy.ships, round.enemy_slots(), &result.enemy);
        }
        match round.finish(result) {
            AfterRound::Again(encounter) => {
                self.encounter = Some(EncounterState::PreBattle(encounter));
                None
            }
            AfterRound::Over(core) => Some(self.close(&core)),
        }
    }

    /// Call off a fight the player started before any round. The other fleet
    /// keeps its distance for a while, as after any fight.
    pub fn withdraw(&mut self) -> Option<Aftermath> {
        let Some(EncounterState::PreBattle(encounter)) = &self.encounter else {
            return None;
        };
        if !encounter.can_withdraw() {
            return None;
        }
        let core = encounter.core.clone();
        self.encounter = None;
        Some(self.close(&core))
    }

    /// End the encounter: remove the destroyed, pay salvage, take loot.
    fn close(&mut self, core: &Core) -> Aftermath {
        let alive = |statuses: &[Status]| -> Vec<bool> {
            statuses
                .iter()
                .map(|status| *status != Status::Destroyed)
                .collect()
        };
        self.encounter = None;
        self.resolve_battle(
            core.fleet,
            &BattleResult {
                player_alive: alive(&core.player),
                enemy_alive: alive(&core.enemy),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate;
    use alpha_content::load_mods;
    use alpha_content::prelude::{ContentDb, FleetRole};
    use std::path::Path;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
    }

    /// A campaign whose player has two ships, parked on top of a pirate fleet.
    fn beside_pirate(db: &ContentDb) -> (Campaign, FleetId) {
        for seed in 0..60 {
            let mut campaign = Campaign::new(db, generate(db, seed).unwrap(), None).unwrap();
            let Some(pirate) = campaign.fleets.iter().find(|f| f.role == FleetRole::Pirate) else {
                continue;
            };
            let (id, position) = (pirate.id, pirate.position);
            campaign.fleet.position = position;
            let extra = campaign.ships[0].clone();
            campaign.ships.push(extra);
            return (campaign, id);
        }
        panic!("no seed has a pirate");
    }

    fn enemy_ships(campaign: &Campaign, fleet: FleetId) -> usize {
        campaign
            .fleets
            .iter()
            .find(|f| f.id == fleet)
            .map_or(0, |f| f.ships.len())
    }

    fn survived(n: usize) -> Vec<Fate> {
        vec![Fate::Survived(None); n]
    }

    #[test]
    fn engaging_opens_a_pre_battle_and_stops_the_clock() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.speed = TimeSpeed::X1;
        assert_eq!(campaign.engage_target(), Some(pirate));
        campaign.engage(pirate).unwrap();
        assert_eq!(campaign.speed, TimeSpeed::Paused);
        assert_eq!(campaign.engage(pirate), Err(EngageError::Busy));
        let encounter = campaign.pre_battle().unwrap();
        assert!(encounter.player_attacked() && encounter.can_fight());
        assert_eq!(encounter.player(), &[Status::Deployed, Status::Deployed]);

        // The clock stays stopped for the whole encounter.
        campaign.speed = TimeSpeed::X1;
        let day = campaign.day;
        campaign.step(glam::DVec2::ZERO);
        assert!((campaign.day - day).abs() < f64::EPSILON);
    }

    #[test]
    fn a_far_fleet_cannot_be_engaged() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.fleet.position.x += ENGAGE_RADIUS * 2.0;
        assert_eq!(campaign.engage(pirate), Err(EngageError::TooFar));
        assert!(campaign.encounter().is_none());
    }

    #[test]
    fn only_deployed_ships_fight_and_slots_map_back() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.engage(pirate).unwrap();
        assert!(campaign.pre_battle().unwrap().set_deployed(0, false));
        let scenario = campaign.fight().unwrap();
        assert!(scenario.allies.is_empty(), "one player ship deployed");
        assert_eq!(scenario.hostiles.len(), enemy_ships(&campaign, pirate));
        let Some(EncounterState::Round(round)) = campaign.encounter() else {
            panic!("a round is under way");
        };
        assert_eq!(round.player_slots(), &[1]);

        // The reserve ship takes no damage; the deployed one keeps its own.
        let hurt = ShipCondition {
            structure: 0.3,
            armor: Vec::new(),
            modules: Vec::new(),
        };
        let enemies = enemy_ships(&campaign, pirate);
        let mut enemy = survived(enemies);
        enemy[0] = Fate::Destroyed;
        let after = campaign.finish_round(&RoundResult {
            player: vec![Fate::Survived(Some(hurt.clone()))],
            enemy,
        });
        assert_eq!(campaign.ships[0].condition, None);
        assert_eq!(campaign.ships[1].condition, Some(hurt));
        if enemies > 1 {
            assert!(after.is_none(), "both sides have ships left");
            let encounter = campaign.pre_battle().unwrap();
            assert_eq!(encounter.enemy()[0], Status::Destroyed);
            assert_eq!(encounter.rounds(), 1);
        }
    }

    #[test]
    fn a_side_with_nothing_left_ends_the_encounter() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.engage(pirate).unwrap();
        campaign.fight().unwrap();
        let enemies = enemy_ships(&campaign, pirate);
        let credits = campaign.player.credits;
        let after = campaign
            .finish_round(&RoundResult {
                player: vec![Fate::Destroyed, Fate::Survived(None)],
                enemy: vec![Fate::Destroyed; enemies],
            })
            .expect("the pirates are gone");
        assert!(after.enemy_destroyed && after.ships_lost == 1 && !after.fleet_lost);
        assert!(campaign.player.credits > credits, "salvage");
        assert_eq!(campaign.ships.len(), 1);
        assert!(campaign.encounter().is_none());
    }

    #[test]
    fn a_survivor_left_out_of_a_lost_round_can_fight_again() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.engage(pirate).unwrap();
        campaign.pre_battle().unwrap().set_deployed(1, false);
        campaign.fight().unwrap();
        let enemies = enemy_ships(&campaign, pirate);
        let after = campaign.finish_round(&RoundResult {
            player: vec![Fate::Destroyed],
            enemy: survived(enemies),
        });
        assert!(after.is_none());
        let encounter = campaign.pre_battle().unwrap();
        assert_eq!(encounter.player(), &[Status::Destroyed, Status::Reserve]);
        assert!(!encounter.can_fight(), "nobody deployed yet");
        assert!(!encounter.set_deployed(0, true), "the destroyed stay down");
        assert!(encounter.set_deployed(1, true) && encounter.can_fight());
        assert!(!encounter.can_withdraw(), "a round was fought");
        assert_eq!(campaign.withdraw(), None);
    }

    #[test]
    fn the_attacker_can_withdraw_before_the_first_round() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.engage(pirate).unwrap();
        let after = campaign.withdraw().unwrap();
        assert!(!after.enemy_destroyed && after.ships_lost == 0);
        assert!(campaign.encounter().is_none());
        let fleet = campaign.fleets.iter().find(|f| f.id == pirate).unwrap();
        assert!(
            fleet.engaged_until > campaign.day,
            "it leaves the player be"
        );
    }

    #[test]
    fn a_reserve_joins_the_round_at_its_own_edge() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.engage(pirate).unwrap();
        campaign.pre_battle().unwrap().set_deployed(1, false);
        let scenario = campaign.fight().unwrap();
        assert_eq!(
            campaign
                .round()
                .unwrap()
                .reserves(Side::Player)
                .collect::<Vec<_>>(),
            vec![1]
        );
        assert_eq!(
            campaign.reinforce(Side::Player, 0),
            None,
            "already fighting"
        );
        assert_eq!(
            campaign.reinforce(Side::Enemy, 0),
            None,
            "no enemy reserves"
        );
        let (slot, ship) = campaign.reinforce(Side::Player, 1).unwrap();
        assert_eq!(slot, 1);
        assert!(
            ship.position.x < scenario.player.position.x,
            "behind the line"
        );
        assert_eq!(campaign.reinforce(Side::Player, 1), None, "only once");
        let round = campaign.round().unwrap();
        assert_eq!(round.player_slots(), &[0, 1]);
        assert_eq!(round.reserves(Side::Player).count(), 0);

        // The result covers the reinforcement's slot too.
        let enemies = enemy_ships(&campaign, pirate);
        let after = campaign.finish_round(&RoundResult {
            player: vec![Fate::Survived(None), Fate::Destroyed],
            enemy: vec![Fate::Destroyed; enemies],
        });
        assert_eq!(after.unwrap().ships_lost, 1);
    }

    #[test]
    fn a_fleet_that_retreats_comes_back_to_the_pre_battle_screen() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.engage(pirate).unwrap();
        campaign.fight().unwrap();
        let enemies = enemy_ships(&campaign, pirate);
        let hurt = ShipCondition {
            structure: 0.5,
            armor: Vec::new(),
            modules: Vec::new(),
        };
        let after = campaign.finish_round(&RoundResult {
            player: vec![Fate::Retreated(Some(hurt.clone())), Fate::Destroyed],
            enemy: survived(enemies),
        });
        assert!(after.is_none(), "the retreated ship can fight again");
        assert_eq!(campaign.ships[0].condition, Some(hurt));
        let encounter = campaign.pre_battle().unwrap();
        assert_eq!(encounter.player(), &[Status::Deployed, Status::Destroyed]);
        assert!(encounter.can_fight());
    }
}
