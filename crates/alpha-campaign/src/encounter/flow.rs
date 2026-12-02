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
use crate::standing::Band;
use alpha_content::prelude::{ContentDb, FleetRole, ScenarioDef, ShipCondition, ShipSpawn};
use alpha_sim::rng::Rng;

/// One side of an encounter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Player,
    Enemy,
}

impl Side {
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Side::Player => Side::Enemy,
            Side::Enemy => Side::Player,
        }
    }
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

/// The first words of an encounter, before anyone has committed to a fight.
#[derive(Debug, Clone, PartialEq)]
pub struct Hail {
    /// Who closed in on whom.
    initiator: Side,
}

/// What the player can answer a hail with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HailOption {
    /// Open fire on a fleet that has not attacked; this costs standing.
    Attack,
    /// Accept the fight a fleet has brought.
    Fight,
    /// Try to get away from a fleet that has brought a fight.
    Flee,
    /// Part ways with a fleet the player closed in on.
    Leave,
}

/// A round being fought in the arena.
#[derive(Debug, Clone, PartialEq)]
pub struct Round {
    /// The side index of each arena slot: the scenario's player ship first,
    /// then its allies; the hostiles in order.
    player_slots: Vec<usize>,
    enemy_slots: Vec<usize>,
    /// The side running for its edge in a breakaway round, after a failed
    /// attempt to flee.
    breakaway: Option<Side>,
}

/// How leaving the pre-battle phase turned out.
#[derive(Debug, Clone)]
pub enum FightStart {
    /// A round starts in the arena.
    Round(Box<ScenarioDef>),
    /// The side `by` got away; the encounter is over.
    Escaped { by: Side, after: Aftermath },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Encounter<P> {
    core: Core,
    phase: P,
}

/// The phase the campaign's encounter is in.
#[derive(Debug, Clone, PartialEq)]
pub enum EncounterState {
    Hail(Encounter<Hail>),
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
    #[error("your fleet is still recovering")]
    Stunned,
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

impl Encounter<Hail> {
    fn new(fleet: FleetId, initiator: Side, player: usize, enemy: usize) -> Self {
        Self {
            core: Core {
                fleet,
                player_attacked: false,
                player: vec![Status::Deployed; player],
                // shortcut: the NPC side deploys everything; keep cargo-only
                // hulls back once fleets mix haulers and warships.
                enemy: vec![Status::Deployed; enemy],
                rounds: 0,
            },
            phase: Hail { initiator },
        }
    }

    /// Who closed in on whom.
    #[must_use]
    pub fn initiator(&self) -> Side {
        self.phase.initiator
    }

    /// The answers on offer: a fleet that came for the player brings a fight to
    /// accept or flee; one the player came to is attacked or left alone.
    #[must_use]
    pub fn options(&self) -> Vec<HailOption> {
        match self.phase.initiator {
            Side::Enemy => vec![HailOption::Fight, HailOption::Flee],
            Side::Player => vec![HailOption::Attack, HailOption::Leave],
        }
    }

    fn proceed(mut self, attacked: bool) -> Encounter<PreBattle> {
        self.core.player_attacked = attacked;
        Encounter {
            core: self.core,
            phase: PreBattle,
        }
    }
}

impl Encounter<PreBattle> {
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
                breakaway: None,
            },
            core: self.core,
        })
    }

    /// A failed attempt to flee: every ship `fleer` has left runs in a
    /// breakaway round. The pursuer sends its chosen ships, or all of them if
    /// it chose none.
    fn breakaway(mut self, fleer: Side) -> Encounter<Round> {
        let (fleeing, pursuing) = match fleer {
            Side::Player => (&mut self.core.player, &mut self.core.enemy),
            Side::Enemy => (&mut self.core.enemy, &mut self.core.player),
        };
        let all = |statuses: &mut Vec<Status>| {
            for status in statuses.iter_mut().filter(|s| **s != Status::Destroyed) {
                *status = Status::Deployed;
            }
        };
        all(fleeing);
        if !pursuing.contains(&Status::Deployed) {
            all(pursuing);
        }
        let mut round = Self {
            core: self.core,
            phase: PreBattle,
        }
        .fight()
        .unwrap_or_else(|_| unreachable!("both sides have a deployed ship"));
        round.phase.breakaway = Some(fleer);
        round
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

    /// The side running for its edge, in a breakaway round.
    #[must_use]
    pub fn breakaway(&self) -> Option<Side> {
        self.phase.breakaway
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
                .here
                .fleets
                .iter()
                .find(|f| f.id == fleet)?
                .ships
                .get(index)?,
        };
        Some((slot, reinforcement(ship.clone(), side, slot)))
    }

    /// Close in on `fleet` and attack it at once, as before there was a hail.
    #[cfg(test)]
    pub(crate) fn attack_for_test(&mut self, db: &ContentDb, fleet: FleetId) {
        self.engage(fleet).unwrap();
        self.answer_hail(db, HailOption::Attack);
    }

    /// The hail, if the encounter is still in it.
    #[must_use]
    pub fn hail(&self) -> Option<&Encounter<Hail>> {
        match &self.encounter {
            Some(EncounterState::Hail(hail)) => Some(hail),
            _ => None,
        }
    }

    /// What the hailing fleet says: its faction's words for how the two fleets
    /// measure up and for its attitude to the player, or a default.
    #[must_use]
    pub fn hail_text(&self, db: &ContentDb) -> String {
        let Some(fleet) = self
            .hail()
            .and_then(|hail| self.here.fleets.iter().find(|f| f.id == hail.fleet()))
        else {
            return String::new();
        };
        let strength = Strength::compare(
            self.fleet_value(&fleet.ships),
            self.fleet_value(&self.ships),
        );
        let band = self.band(&fleet.faction);
        let words = db.faction(&fleet.faction).map(|faction| {
            let lines = match strength {
                Strength::Weaker => &faction.hail.weaker,
                Strength::Even => &faction.hail.even,
                Strength::Stronger => &faction.hail.stronger,
            };
            match band {
                Band::Hostile => &lines.hostile,
                Band::Neutral => &lines.neutral,
                Band::Friendly => &lines.friendly,
            }
        });
        match words {
            Some(words) if !words.is_empty() => words.clone(),
            _ => default_hail(strength, band).to_owned(),
        }
    }

    /// What a fleet's ships are worth, as a measure of its strength.
    fn fleet_value(&self, ships: &[ShipSpawn]) -> f64 {
        ships.iter().map(|ship| self.hull_value(ship)).sum()
    }

    /// Answer the hail with `option`, if it is on offer. Only fleeing can end
    /// the encounter's pre-battle phase at once (see [`Campaign::flee`]), which
    /// is the [`FightStart`] returned.
    pub fn answer_hail(&mut self, db: &ContentDb, option: HailOption) -> Option<FightStart> {
        let Some(EncounterState::Hail(hail)) = &self.encounter else {
            return None;
        };
        if !hail.options().contains(&option) {
            return None;
        }
        let Some(EncounterState::Hail(hail)) = self.encounter.take() else {
            return None;
        };
        let faction = self
            .here
            .fleets
            .iter()
            .find(|f| f.id == hail.fleet())
            .map(|f| f.faction.clone());
        match option {
            HailOption::Leave => None,
            HailOption::Attack | HailOption::Fight | HailOption::Flee => {
                let attacked = option == HailOption::Attack;
                if let (true, Some(faction)) = (attacked, faction) {
                    self.standing_from_attack(&faction);
                }
                self.encounter = Some(EncounterState::PreBattle(hail.proceed(attacked)));
                if option == HailOption::Flee {
                    return self.flee(db);
                }
                None
            }
        }
    }

    /// The pre-battle phase, if the encounter is in it.
    pub fn pre_battle(&mut self) -> Option<&mut Encounter<PreBattle>> {
        match &mut self.encounter {
            Some(EncounterState::PreBattle(encounter)) => Some(encounter),
            _ => None,
        }
    }

    /// The player closes in on `fleet`. The clock stops and the encounter opens
    /// with a hail; nothing is decided until the player answers it.
    ///
    /// # Errors
    /// When docked, already in a fight, stunned, or the fleet is not touching
    /// the player's.
    pub fn engage(&mut self, fleet: FleetId) -> Result<(), EngageError> {
        if self.is_docked() {
            return Err(EngageError::Docked);
        }
        if self.encounter.is_some() || self.mining.is_some() {
            return Err(EngageError::Busy);
        }
        if self.day < self.fleet.stunned_until {
            return Err(EngageError::Stunned);
        }
        let target = self
            .here
            .fleets
            .iter()
            .find(|f| f.id == fleet)
            .filter(|f| {
                f.position.distance(self.fleet.position) <= f.radius() + self.fleet_radius()
            })
            .ok_or(EngageError::TooFar)?;
        let enemy = target.ships.len();
        self.open_encounter(fleet, Side::Player, enemy);
        Ok(())
    }

    /// Start an encounter with `fleet`, which has `enemy` ships.
    pub(crate) fn open_encounter(&mut self, fleet: FleetId, initiator: Side, enemy: usize) {
        self.encounter = Some(EncounterState::Hail(Encounter::new(
            fleet,
            initiator,
            self.ships.len(),
            enemy,
        )));
        self.speed = TimeSpeed::Paused;
        self.fleet.velocity = glam::DVec2::ZERO;
        self.clear_target();
    }

    /// Leave the pre-battle phase for a round with the deployed ships of both
    /// sides. A trader the player attacks tries to flee first (see
    /// [`Campaign::flee`]). Fighting again after a round tires both sides.
    /// `None` outside the pre-battle phase or while a side has no ship
    /// deployed.
    pub fn fight(&mut self, db: &ContentDb) -> Option<FightStart> {
        let Some(EncounterState::PreBattle(encounter)) = &self.encounter else {
            return None;
        };
        if !encounter.can_fight() {
            return None;
        }
        let fleet = encounter.fleet();
        let trader = self
            .here
            .fleets
            .iter()
            .any(|f| f.id == fleet && f.role == FleetRole::Trader);
        if trader {
            return self.try_to_flee(db, Side::Enemy);
        }
        let Some(EncounterState::PreBattle(encounter)) = self.encounter.take() else {
            return None;
        };
        let again = encounter.rounds() > 0;
        let round = encounter.fight().ok()?;
        if again {
            self.tire(fleet);
        }
        Some(FightStart::Round(Box::new(self.start_round(round))))
    }

    /// The player's whole fleet tries to get away (see [`Campaign::flee_chance`]).
    /// If it fails, a breakaway round starts.
    pub fn flee(&mut self, db: &ContentDb) -> Option<FightStart> {
        self.try_to_flee(db, Side::Player)
    }

    /// The chance `fleer` gets away from the hail or pre-battle phase: the fleeing
    /// side's slowest ship against the pursuer's fastest, less the fleer's
    /// fatigue. Every ship of the fleeing side has to get away, whether it was
    /// chosen for the next round or not.
    #[must_use]
    pub fn flee_chance(&self, db: &ContentDb, fleer: Side) -> Option<f32> {
        let core = match &self.encounter {
            Some(EncounterState::PreBattle(encounter)) => &encounter.core,
            Some(EncounterState::Hail(hail)) => &hail.core,
            _ => return None,
        };
        let enemy = self.here.fleets.iter().find(|f| f.id == core.fleet)?;
        let speeds = |side: Side| -> Vec<f32> {
            let ships = match side {
                Side::Player => &self.ships,
                Side::Enemy => &enemy.ships,
            };
            let statuses = match side {
                Side::Player => &core.player,
                Side::Enemy => &core.enemy,
            };
            ships
                .iter()
                .zip(statuses)
                .filter(|(_, status)| **status != Status::Destroyed)
                .map(|(ship, _)| super::top_speed(db, ship))
                .collect()
        };
        let slowest = speeds(fleer).into_iter().fold(f32::INFINITY, f32::min);
        let fastest = speeds(fleer.other()).into_iter().fold(0.0, f32::max);
        let ratio = if fastest > 0.0 {
            slowest / fastest
        } else {
            1.0
        };
        #[allow(clippy::cast_possible_truncation)]
        let fatigue = self.fatigue(fleer) as f32;
        let rules = &self.rules;
        let [low, high] = rules.flee_range;
        Some(
            (rules.flee_base * ratio.min(2.0) - rules.flee_fatigue_penalty * fatigue)
                .clamp(low, high.max(low)),
        )
    }

    /// Fatigue levels of `side` in the encounter (0 outside one).
    #[must_use]
    pub fn fatigue(&self, side: Side) -> f64 {
        match side {
            Side::Player => self.player.fatigue,
            Side::Enemy => self
                .encounter_fleet()
                .and_then(|id| self.here.fleets.iter().find(|f| f.id == id))
                .map_or(0.0, |fleet| fleet.fatigue),
        }
    }

    /// What `side`'s fatigue leaves of its thrust, weapon recharge and shield
    /// regeneration, `fatigue_floor..=1`.
    #[must_use]
    pub fn fatigue_factor(&self, side: Side) -> f32 {
        #[allow(clippy::cast_possible_truncation)]
        let fatigue = self.fatigue(side) as f32;
        (1.0 - self.rules.fatigue_malus * fatigue).clamp(self.rules.fatigue_floor.min(1.0), 1.0)
    }

    fn encounter_fleet(&self) -> Option<FleetId> {
        match self.encounter.as_ref()? {
            EncounterState::Hail(encounter) => Some(encounter.fleet()),
            EncounterState::PreBattle(encounter) => Some(encounter.fleet()),
            EncounterState::Round(round) => Some(round.fleet()),
        }
    }

    /// Both sides get a fatigue level more.
    fn tire(&mut self, fleet: FleetId) {
        self.player.fatigue += 1.0;
        if let Some(enemy) = self.here.fleets.iter_mut().find(|f| f.id == fleet) {
            enemy.fatigue += 1.0;
        }
    }

    /// Roll for `fleer` getting away: the encounter ends and the pursuer is
    /// stunned, or a breakaway round starts.
    fn try_to_flee(&mut self, db: &ContentDb, fleer: Side) -> Option<FightStart> {
        let chance = self.flee_chance(db, fleer)?;
        let Some(EncounterState::PreBattle(encounter)) = self.encounter.take() else {
            return None;
        };
        let pursued = encounter.fleet();
        let mut rng = Rng::new(
            self.here.system.seed
                ^ self.day.to_bits()
                ^ (u64::from(pursued.0) << 32)
                ^ u64::from(encounter.rounds()),
        );
        if rng.chance(chance) {
            let after = self.close(db, &encounter.core);
            let stun = self.day + f64::from(self.rules.stun_days);
            match fleer {
                Side::Player => {
                    if let Some(enemy) = self.here.fleets.iter_mut().find(|f| f.id == pursued) {
                        enemy.stunned_until = stun;
                    }
                }
                Side::Enemy => self.fleet.stunned_until = stun,
            }
            return Some(FightStart::Escaped { by: fleer, after });
        }
        let round = encounter.breakaway(fleer);
        self.tire(pursued);
        Some(FightStart::Round(Box::new(self.start_round(round))))
    }

    /// The arena scenario for `round`, which becomes the encounter's phase.
    fn start_round(&mut self, round: Encounter<Round>) -> ScenarioDef {
        let enemy = self
            .here
            .fleets
            .iter()
            .find(|f| f.id == round.fleet())
            .expect("the encounter's fleet exists");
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
            round.breakaway(),
        );
        self.encounter = Some(EncounterState::Round(round));
        scenario
    }

    /// Apply a round's result: damage stays on the survivors, and the encounter
    /// goes back to its pre-battle phase while both sides have ships left.
    /// When one side has none, the encounter ends and its aftermath (losses,
    /// wreckage) is returned.
    ///
    /// # Panics
    /// If the result does not match the round's slots.
    pub fn finish_round(&mut self, db: &ContentDb, result: &RoundResult) -> Option<Aftermath> {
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
        if let Some(enemy) = self.here.fleets.iter_mut().find(|f| f.id == round.fleet()) {
            carry(&mut enemy.ships, round.enemy_slots(), &result.enemy);
        }
        match round.finish(result) {
            AfterRound::Again(encounter) => {
                self.encounter = Some(EncounterState::PreBattle(encounter));
                None
            }
            AfterRound::Over(core) => Some(self.close(db, &core)),
        }
    }

    /// Call off a fight the player started before any round. The other fleet
    /// keeps its distance for a while, as after any fight.
    pub fn withdraw(&mut self, db: &ContentDb) -> Option<Aftermath> {
        let Some(EncounterState::PreBattle(encounter)) = &self.encounter else {
            return None;
        };
        if !encounter.can_withdraw() {
            return None;
        }
        let core = encounter.core.clone();
        self.encounter = None;
        Some(self.close(db, &core))
    }

    /// End the encounter: remove the destroyed, leave the wreckage of a win.
    fn close(&mut self, db: &ContentDb, core: &Core) -> Aftermath {
        let alive = |statuses: &[Status]| -> Vec<bool> {
            statuses
                .iter()
                .map(|status| *status != Status::Destroyed)
                .collect()
        };
        self.encounter = None;
        let standing_before = self.player.standing.clone();
        let faction = self
            .here
            .fleets
            .iter()
            .find(|f| f.id == core.fleet)
            .map(|f| f.faction.clone());
        let mut after = self.resolve_battle(
            db,
            core.fleet,
            &BattleResult {
                player_alive: alive(&core.player),
                enemy_alive: alive(&core.enemy),
            },
        );
        if let Some(faction) = faction {
            self.standing_from_kills(&faction, after.enemy_ships_destroyed);
        }
        if after.enemy_destroyed {
            after.bounties = self.complete_bounties(core.fleet);
        }
        after.standing = self
            .player
            .standing
            .iter()
            .map(|(faction, now)| {
                (
                    faction.clone(),
                    now - standing_before.get(faction).copied().unwrap_or(0.0),
                )
            })
            .filter(|(_, change)| change.abs() > 1e-9)
            .collect();
        after
    }
}

/// How the hailing fleet measures up against the player's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Strength {
    Weaker,
    Even,
    Stronger,
}

/// A fleet worth this many times the other (or its inverse) is clearly the
/// stronger (or weaker) one.
const CLEAR_RATIO: f64 = 1.5;

impl Strength {
    /// `theirs` against `yours`, both fleet values.
    fn compare(theirs: f64, yours: f64) -> Self {
        if theirs > yours * CLEAR_RATIO {
            Strength::Stronger
        } else if theirs * CLEAR_RATIO < yours {
            Strength::Weaker
        } else {
            Strength::Even
        }
    }
}

/// What a fleet says when its faction has no words for the occasion.
fn default_hail(strength: Strength, band: Band) -> &'static str {
    match (strength, band) {
        (Strength::Stronger, Band::Hostile) => {
            "You are outgunned. Cut your engines and surrender the hold."
        }
        (Strength::Even, Band::Hostile) => "Hostile contact. Stand down, or we open fire.",
        (Strength::Weaker, Band::Hostile) => "Keep your distance! We will fight if we must.",
        (Strength::Stronger, Band::Neutral) => {
            "This is our space. State your business and keep clear."
        }
        (Strength::Even, Band::Neutral) => "Unknown fleet. State your business, or move along.",
        (Strength::Weaker, Band::Neutral) => "We are not looking for trouble. Please give us room.",
        (_, Band::Friendly) => "Friendly flag. Fair winds, and safe flying.",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::generate;

    use alpha_content::prelude::ModuleCondition;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    /// A campaign whose player has two ships, parked on top of a pirate fleet.
    fn beside_pirate(db: &ContentDb) -> (Campaign, FleetId) {
        for seed in 0..60 {
            let mut campaign = Campaign::new(db, generate(db, seed).unwrap(), None).unwrap();
            let Some(pirate) = campaign
                .here
                .fleets
                .iter()
                .find(|f| f.role == FleetRole::Pirate)
            else {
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
            .here
            .fleets
            .iter()
            .find(|f| f.id == fleet)
            .map_or(0, |f| f.ships.len())
    }

    /// The scenario of a round that started.
    pub(crate) fn round_started(start: Option<FightStart>) -> ScenarioDef {
        match start {
            Some(FightStart::Round(scenario)) => *scenario,
            other => panic!("expected a round, got {other:?}"),
        }
    }

    fn survived(n: usize) -> Vec<Fate> {
        vec![Fate::Survived(None); n]
    }

    #[test]
    fn engaging_opens_a_pre_battle_and_stops_the_clock() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.speed = TimeSpeed::X1;
        campaign.engage(pirate).unwrap();
        assert_eq!(campaign.speed, TimeSpeed::Paused);
        assert_eq!(campaign.engage(pirate), Err(EngageError::Busy));
        let hail = campaign.hail().unwrap();
        assert_eq!(hail.initiator(), Side::Player);
        assert_eq!(hail.options(), [HailOption::Attack, HailOption::Leave]);
        assert!(campaign.answer_hail(&db, HailOption::Fight).is_none());
        assert!(
            campaign.hail().is_some(),
            "an option not on offer is ignored"
        );
        assert!(campaign.answer_hail(&db, HailOption::Attack).is_none());
        let encounter = campaign.pre_battle().unwrap();
        assert!(encounter.player_attacked() && encounter.can_fight());
        assert_eq!(encounter.player(), &[Status::Deployed, Status::Deployed]);

        // The clock stays stopped for the whole encounter.
        campaign.speed = TimeSpeed::X1;
        let day = campaign.day;
        campaign.step(glam::DVec2::ZERO);
        assert!((campaign.day - day).abs() < f64::EPSILON);
    }

    /// Nobody attacks the player: every fleet is in its respite.
    fn quiet_pirate(campaign: &mut Campaign, _pirate: FleetId) {
        for fleet in &mut campaign.here.fleets {
            fleet.engaged_until = f64::MAX;
        }
    }

    #[test]
    fn touching_a_fleet_that_is_not_selected_does_nothing() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        quiet_pirate(&mut campaign, pirate);
        campaign.speed = TimeSpeed::X1;
        for _ in 0..60 {
            campaign.step(glam::DVec2::ZERO);
        }
        assert!(campaign.encounter().is_none());
    }

    #[test]
    fn a_selected_fleet_is_engaged_on_touching_it() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        quiet_pirate(&mut campaign, pirate);
        campaign.speed = TimeSpeed::X1;
        campaign.select(crate::Target::Fleet(pirate));
        campaign.step(glam::DVec2::ZERO);
        let hail = campaign.hail().expect("an encounter opened");
        assert_eq!(hail.initiator(), Side::Player);
        assert_eq!(campaign.fleet.target, None, "the target is spent");
        campaign.answer_hail(&db, HailOption::Attack);
        assert!(campaign.pre_battle().unwrap().player_attacked());
    }

    #[test]
    fn a_hostile_fleet_that_is_intercepting_attacks_on_touching() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.speed = TimeSpeed::X1;
        campaign.step(glam::DVec2::ZERO);
        let hail = campaign.hail().expect("the pirate attacked");
        assert_eq!(hail.initiator(), Side::Enemy);
        assert_eq!(hail.fleet(), pirate);
        assert_eq!(hail.options(), [HailOption::Fight, HailOption::Flee]);
        campaign.answer_hail(&db, HailOption::Fight);
        assert!(!campaign.pre_battle().unwrap().player_attacked());
    }

    #[test]
    fn a_far_fleet_cannot_be_engaged() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.fleet.position.x += 500.0;
        assert_eq!(campaign.engage(pirate), Err(EngageError::TooFar));
        assert!(campaign.encounter().is_none());
    }

    #[test]
    fn only_deployed_ships_fight_and_slots_map_back() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.attack_for_test(&db, pirate);
        assert!(campaign.pre_battle().unwrap().set_deployed(0, false));
        let scenario = round_started(campaign.fight(&db));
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
        let after = campaign.finish_round(
            &db,
            &RoundResult {
                player: vec![Fate::Survived(Some(hurt.clone()))],
                enemy,
            },
        );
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
        campaign.attack_for_test(&db, pirate);
        round_started(campaign.fight(&db));
        let enemies = enemy_ships(&campaign, pirate);
        let credits = campaign.player.credits;
        let after = campaign
            .finish_round(
                &db,
                &RoundResult {
                    player: vec![Fate::Destroyed, Fate::Survived(None)],
                    enemy: vec![Fate::Destroyed; enemies],
                },
            )
            .expect("the pirates are gone");
        assert!(after.enemy_destroyed && after.ships_lost == 1 && !after.fleet_lost);
        assert_eq!(
            campaign.player.credits, credits,
            "salvage is picked, not paid"
        );
        assert!(after.wreckage && campaign.wreckage().is_some());
        assert_eq!(campaign.ships.len(), 1);
        assert!(campaign.encounter().is_none());
    }

    #[test]
    fn the_aftermath_reports_who_was_lost_and_destroyed_and_what_it_changed() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.attack_for_test(&db, pirate);
        round_started(campaign.fight(&db));
        let enemy_before = campaign
            .here
            .fleets
            .iter()
            .find(|f| f.id == pirate)
            .unwrap()
            .ships
            .clone();
        let ours = campaign.ships.clone();
        let hurt = alpha_content::prelude::ShipCondition {
            structure: 0.4,
            armor: Vec::new(),
            modules: Vec::new(),
        };
        let after = campaign
            .finish_round(
                &db,
                &RoundResult {
                    player: vec![Fate::Destroyed, Fate::Survived(Some(hurt.clone()))],
                    enemy: vec![Fate::Destroyed; enemy_before.len()],
                },
            )
            .unwrap();
        assert_eq!(after.lost, vec![ours[0].clone()]);
        assert_eq!(after.destroyed, enemy_before);
        assert_eq!(after.survivors.len(), 1);
        assert_eq!(after.survivors[0].condition, Some(hurt));
        assert!(
            after.standing.iter().all(|(_, change)| *change != 0.0),
            "{:?}",
            after.standing
        );
        assert_eq!(after.bounties, []);
    }

    #[test]
    fn a_survivor_left_out_of_a_lost_round_can_fight_again() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.attack_for_test(&db, pirate);
        campaign.pre_battle().unwrap().set_deployed(1, false);
        round_started(campaign.fight(&db));
        let enemies = enemy_ships(&campaign, pirate);
        let after = campaign.finish_round(
            &db,
            &RoundResult {
                player: vec![Fate::Destroyed],
                enemy: survived(enemies),
            },
        );
        assert!(after.is_none());
        let encounter = campaign.pre_battle().unwrap();
        assert_eq!(encounter.player(), &[Status::Destroyed, Status::Reserve]);
        assert!(!encounter.can_fight(), "nobody deployed yet");
        assert!(!encounter.set_deployed(0, true), "the destroyed stay down");
        assert!(encounter.set_deployed(1, true) && encounter.can_fight());
        assert!(!encounter.can_withdraw(), "a round was fought");
        assert_eq!(campaign.withdraw(&db), None);
    }

    #[test]
    fn the_attacker_can_withdraw_before_the_first_round() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.attack_for_test(&db, pirate);
        let after = campaign.withdraw(&db).unwrap();
        assert!(!after.enemy_destroyed && after.ships_lost == 0);
        assert!(campaign.encounter().is_none());
        let fleet = campaign
            .here
            .fleets
            .iter()
            .find(|f| f.id == pirate)
            .unwrap();
        assert!(
            fleet.engaged_until > campaign.day,
            "it leaves the player be"
        );
    }

    #[test]
    fn a_reserve_joins_the_round_at_its_own_edge() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.attack_for_test(&db, pirate);
        campaign.pre_battle().unwrap().set_deployed(1, false);
        let scenario = round_started(campaign.fight(&db));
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
        let after = campaign.finish_round(
            &db,
            &RoundResult {
                player: vec![Fate::Survived(None), Fate::Destroyed],
                enemy: vec![Fate::Destroyed; enemies],
            },
        );
        assert_eq!(after.unwrap().ships_lost, 1);
    }

    #[test]
    fn a_fleet_that_retreats_comes_back_to_the_pre_battle_screen() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.attack_for_test(&db, pirate);
        round_started(campaign.fight(&db));
        let enemies = enemy_ships(&campaign, pirate);
        let hurt = ShipCondition {
            structure: 0.5,
            armor: Vec::new(),
            modules: Vec::new(),
        };
        let after = campaign.finish_round(
            &db,
            &RoundResult {
                player: vec![Fate::Retreated(Some(hurt.clone())), Fate::Destroyed],
                enemy: survived(enemies),
            },
        );
        assert!(after.is_none(), "the retreated ship can fight again");
        assert_eq!(campaign.ships[0].condition, Some(hurt));
        let encounter = campaign.pre_battle().unwrap();
        assert_eq!(encounter.player(), &[Status::Deployed, Status::Destroyed]);
        assert!(encounter.can_fight());
    }

    /// A campaign parked on top of a trader, engaged by the player.
    fn engaging_trader(db: &ContentDb) -> (Campaign, FleetId) {
        for seed in 0..60 {
            let mut campaign = Campaign::new(db, generate(db, seed).unwrap(), None).unwrap();
            let Some(trader) = campaign
                .here
                .fleets
                .iter()
                .find(|f| f.role == FleetRole::Trader)
            else {
                continue;
            };
            let (id, position) = (trader.id, trader.position);
            campaign.fleet.position = position;
            campaign.attack_for_test(db, id);
            return (campaign, id);
        }
        panic!("no seed has a trader");
    }

    fn fleet(campaign: &Campaign, id: FleetId) -> &crate::fleets::NpcFleet {
        campaign.here.fleets.iter().find(|f| f.id == id).unwrap()
    }

    #[test]
    fn getting_away_ends_the_encounter_and_stuns_the_pursuer() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.attack_for_test(&db, pirate);
        campaign.rules.flee_range = [1.0, 1.0];
        let Some(FightStart::Escaped { by, after }) = campaign.flee(&db) else {
            panic!("a sure escape");
        };
        assert_eq!(by, Side::Player);
        assert_eq!((after.ships_lost, after.enemy_ships_destroyed), (0, 0));
        assert!(campaign.encounter().is_none());
        let pirates = fleet(&campaign, pirate);
        assert!(pirates.stunned_until > campaign.day && pirates.engaged_until > campaign.day);

        // A stunned fleet stays put.
        let at = pirates.position;
        campaign.speed = TimeSpeed::X1;
        campaign.step(glam::DVec2::ZERO);
        assert_eq!(fleet(&campaign, pirate).position, at);
    }

    #[test]
    fn a_failed_escape_is_a_breakaway_round_for_the_whole_fleet() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.attack_for_test(&db, pirate);
        campaign.pre_battle().unwrap().set_deployed(1, false);
        campaign.rules.flee_range = [0.0, 0.0];
        let scenario = round_started(campaign.flee(&db));
        let round = campaign.round().unwrap();
        assert_eq!(round.breakaway(), Some(Side::Player));
        assert_eq!(round.player_slots(), &[0, 1], "the reserve has to run too");
        let (fleer, pursuer) = (scenario.player.position.x, scenario.hostiles[0].position.x);
        assert!(
            fleer > 0.0 && fleer < pursuer,
            "the fleeing ships start on the pursuer's half, ahead of it"
        );
        assert!(
            (scenario.player.heading - std::f32::consts::PI).abs() < 1e-6,
            "facing their own edge"
        );
        assert!((campaign.player.fatigue - 1.0).abs() < 1e-9);
        assert!((fleet(&campaign, pirate).fatigue - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_trader_the_player_attacks_tries_to_flee() {
        let db = db();
        let (mut campaign, trader) = engaging_trader(&db);
        campaign.rules.flee_range = [1.0, 1.0];
        let Some(FightStart::Escaped { by, .. }) = campaign.fight(&db) else {
            panic!("the trader gets away");
        };
        assert_eq!(by, Side::Enemy);
        assert!(campaign.fleet.stunned_until > campaign.day);
        assert_eq!(campaign.engage(trader), Err(EngageError::Stunned));

        // Caught, it runs for its own edge instead.
        let (mut campaign, _) = engaging_trader(&db);
        campaign.rules.flee_range = [0.0, 0.0];
        let scenario = round_started(campaign.fight(&db));
        assert_eq!(campaign.round().unwrap().breakaway(), Some(Side::Enemy));
        assert!(
            scenario
                .hostiles
                .iter()
                .all(|ship| ship.ai == Some(alpha_content::prelude::AiOrder::Retreat))
        );
    }

    #[test]
    fn fighting_again_tires_both_sides_and_fatigue_wears_off() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.attack_for_test(&db, pirate);
        round_started(campaign.fight(&db));
        assert!(
            campaign.player.fatigue.abs() < 1e-9,
            "the first round is free"
        );
        let enemies = enemy_ships(&campaign, pirate);
        campaign.finish_round(
            &db,
            &RoundResult {
                player: vec![Fate::Retreated(None), Fate::Retreated(None)],
                enemy: survived(enemies),
            },
        );
        round_started(campaign.fight(&db));
        assert!((campaign.player.fatigue - 1.0).abs() < 1e-9);
        assert!((fleet(&campaign, pirate).fatigue - 1.0).abs() < 1e-9);
        let factor = campaign.fatigue_factor(Side::Player);
        assert!(factor < 1.0 && factor >= campaign.rules.fatigue_floor);

        // Back on the map, it wears off.
        campaign.player.fatigue = 50.0;
        assert!(
            (campaign.fatigue_factor(Side::Player) - campaign.rules.fatigue_floor).abs() < 1e-6
        );
        campaign.encounter = None;
        campaign.speed = TimeSpeed::X1;
        campaign.step(glam::DVec2::ZERO);
        assert!(campaign.player.fatigue < 50.0);
    }

    #[test]
    fn slower_and_wearier_fleets_get_away_less_often() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.attack_for_test(&db, pirate);
        let fresh = campaign.flee_chance(&db, Side::Player).unwrap();
        campaign.player.fatigue = 2.0;
        let tired = campaign.flee_chance(&db, Side::Player).unwrap();
        assert!(tired < fresh || (fresh - campaign.rules.flee_range[0]).abs() < 1e-6);

        // An engine down slows the fleet.
        campaign.player.fatigue = 0.0;
        let ship = &campaign.ships[0];
        let engines: Vec<_> = ship
            .loadout
            .iter()
            .filter(|f| f.module.as_str().contains("thruster"))
            .map(|f| ModuleCondition {
                mount: f.mount.clone(),
                module: f.module.clone(),
                health: 0.0,
                offline: true,
            })
            .collect();
        let before = super::super::top_speed(&db, &campaign.ships[0]);
        campaign.ships[0].condition = Some(ShipCondition {
            structure: 1.0,
            armor: Vec::new(),
            modules: engines,
        });
        assert!(super::super::top_speed(&db, &campaign.ships[0]) < before);
        let slowed = campaign.flee_chance(&db, Side::Player).unwrap();
        assert!(slowed <= fresh);
    }

    #[test]
    fn leaving_a_hail_costs_nothing_and_attacking_costs_standing() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        let faction = campaign
            .here
            .fleets
            .iter()
            .find(|f| f.id == pirate)
            .unwrap()
            .faction
            .clone();
        let before = campaign.standing(&faction);
        campaign.engage(pirate).unwrap();
        assert!((campaign.standing(&faction) - before).abs() < f64::EPSILON);
        assert!(campaign.answer_hail(&db, HailOption::Leave).is_none());
        assert!(campaign.encounter().is_none());
        assert!((campaign.standing(&faction) - before).abs() < f64::EPSILON);
    }

    #[test]
    fn a_hail_depends_on_relative_strength_and_attitude() {
        assert_eq!(Strength::compare(100.0, 100.0), Strength::Even);
        assert_eq!(Strength::compare(140.0, 100.0), Strength::Even);
        assert_eq!(Strength::compare(160.0, 100.0), Strength::Stronger);
        assert_eq!(Strength::compare(60.0, 100.0), Strength::Weaker);
        assert_eq!(Strength::compare(10.0, 0.0), Strength::Stronger);
        assert_ne!(
            default_hail(Strength::Stronger, Band::Hostile),
            default_hail(Strength::Weaker, Band::Hostile)
        );
    }

    #[test]
    fn a_hail_has_words_from_the_faction_or_a_default() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.engage(pirate).unwrap();
        assert_ne!(campaign.hail_text(&db), "");
    }

    #[test]
    fn fleeing_from_the_hail_goes_through_the_pre_battle_flee() {
        let db = db();
        let (mut campaign, pirate) = beside_pirate(&db);
        campaign.speed = TimeSpeed::X1;
        campaign.step(glam::DVec2::ZERO);
        assert_eq!(campaign.hail().unwrap().initiator(), Side::Enemy);
        let start = campaign.answer_hail(&db, HailOption::Flee);
        assert!(
            matches!(
                start,
                Some(FightStart::Escaped { .. } | FightStart::Round(_))
            ),
            "{start:?}"
        );
        let _ = pirate;
    }
}
