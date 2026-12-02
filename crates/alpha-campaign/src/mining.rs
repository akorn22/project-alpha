//! Mining runs: the player's fleet works a belt in an arena and comes back
//! with ore (DECISIONS 0038 once written; the design is in `docs/GALAXY.md`).
//!
//! The run itself happens in the arena. This module decides when one can start
//! and what the arena is made of, and applies what it brought back: the ore in
//! the hold, the time that passed, the damage the ships took.
//!
//! The phases are types: only a [`MiningRun<Ready>`] can change who takes part
//! or start the run, and only a [`MiningRun<Running>`] takes the outcome, which
//! consumes it, so a run cannot be settled twice. [`MiningState`] holds
//! whichever phase the campaign is in.

use crate::campaign::{Campaign, TimeSpeed};
use crate::encounter::{Fate, Status};
use crate::log::LogKind;
use crate::system::{BodyId, BodyKind};
use alpha_content::prelude::{
    AiOrder, AsteroidFieldDef, ContentDb, Difficulty, GoodId, MiningRulesDef, ScenarioDef,
    ScenarioId, ShipSpawn,
};
use glam::{DVec2, Vec2};

/// How far behind the flagship the other ships start, and the width of the
/// lanes they take.
const WING_OFFSET: f32 = 120.0;
const LANE: f32 = 150.0;

/// The mining rules of the loaded content, or the defaults.
fn mining_rules(db: &ContentDb) -> MiningRulesDef {
    db.combat().map(|combat| combat.mining).unwrap_or_default()
}

/// What a run starts from and keeps until it is settled.
#[derive(Debug, Clone, PartialEq)]
struct Core {
    belt: BodyId,
    belt_name: String,
    ore: GoodId,
    richness: f64,
    /// Units of ore the hold had room for when the run began. The run ends
    /// when it has collected that many.
    room: u32,
    /// By index into the player's ships.
    status: Vec<Status>,
}

/// Choosing who takes part, before the run starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Ready;

/// The run being flown in the arena.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    /// The index of each arena slot's ship in the player's ships: the
    /// flagship first, then the others.
    slots: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MiningRun<P> {
    core: Core,
    phase: P,
}

/// The phase the campaign's mining run is in.
#[derive(Debug, Clone, PartialEq)]
pub enum MiningState {
    Ready(MiningRun<Ready>),
    Running(MiningRun<Running>),
}

impl<P> MiningRun<P> {
    #[must_use]
    pub fn belt(&self) -> BodyId {
        self.core.belt
    }

    #[must_use]
    pub fn belt_name(&self) -> &str {
        &self.core.belt_name
    }

    #[must_use]
    pub fn ore(&self) -> &GoodId {
        &self.core.ore
    }

    /// The belt's rock density; 1 is average.
    #[must_use]
    pub fn richness(&self) -> f64 {
        self.core.richness
    }

    /// Units of ore the hold has room for; the run ends when they are
    /// collected.
    #[must_use]
    pub fn room(&self) -> u32 {
        self.core.room
    }

    /// Where each of the player's ships stands.
    #[must_use]
    pub fn status(&self) -> &[Status] {
        &self.core.status
    }
}

impl MiningRun<Ready> {
    /// Put the player's ship at `index` into the run or keep it back. Returns
    /// false for an unknown ship.
    pub fn set_deployed(&mut self, index: usize, deployed: bool) -> bool {
        match self.core.status.get_mut(index) {
            Some(status) => {
                *status = if deployed {
                    Status::Deployed
                } else {
                    Status::Reserve
                };
                true
            }
            None => false,
        }
    }

    /// At least one ship takes part.
    #[must_use]
    pub fn can_start(&self) -> bool {
        self.core.status.contains(&Status::Deployed)
    }

    /// Start the run with the deployed ships, or give the run back unchanged
    /// when none is deployed.
    ///
    /// # Errors
    /// When [`Self::can_start`] is false.
    pub fn start(self) -> Result<MiningRun<Running>, Self> {
        if !self.can_start() {
            return Err(self);
        }
        let slots = self
            .core
            .status
            .iter()
            .enumerate()
            .filter(|(_, status)| **status == Status::Deployed)
            .map(|(index, _)| index)
            .collect();
        Ok(MiningRun {
            core: self.core,
            phase: Running { slots },
        })
    }
}

impl MiningRun<Running> {
    /// The player's ship of each arena slot, by index into the player's ships.
    #[must_use]
    pub fn slots(&self) -> &[usize] {
        &self.phase.slots
    }
}

/// What the arena reports when the run ends.
#[derive(Debug, Clone, PartialEq)]
pub struct MiningOutcome {
    /// Ore the ships collected, in units.
    pub ore: f32,
    /// How long the run lasted, in seconds.
    pub seconds: f32,
    /// What became of each ship, by arena slot.
    pub fates: Vec<Fate>,
}

/// What a run changed.
#[derive(Debug, Clone, PartialEq)]
pub struct MiningAftermath {
    /// Units of ore now in the hold.
    pub ore: u32,
    /// Units collected that the hold had no room for after all.
    pub ore_lost: u32,
    /// Game days the run took.
    pub days: f64,
    pub ships_lost: usize,
    /// The ships that were lost, as they were.
    pub lost: Vec<ShipSpawn>,
    /// Every one of the player's ships is gone: the campaign is over.
    pub fleet_lost: bool,
    /// A hostile fleet caught the player's while the time passed.
    pub contact: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MiningError {
    #[error("you are docked")]
    Docked,
    #[error("something else is going on")]
    Busy,
    #[error("the fleet is not in an asteroid belt")]
    NotInBelt,
    #[error("there is no ore in this belt")]
    NoOre,
    #[error("the hold is full")]
    HoldFull,
}

/// The arena scenario for a run of `ships` in a belt of `richness`.
///
/// # Panics
/// If `ships` is empty, or the generated id is not a valid id.
fn scenario(
    id: &str,
    belt: &str,
    ships: &[ShipSpawn],
    richness: f64,
    rules: &MiningRulesDef,
) -> ScenarioDef {
    let placed = |mut ship: ShipSpawn, x: f32, y: f32, ai: Option<AiOrder>| {
        ship.position = Vec2::new(x, y);
        ship.heading = 0.0;
        ship.ai = ai;
        ship
    };
    let mut ships = ships.iter().cloned().enumerate().map(|(index, ship)| {
        if index == 0 {
            return placed(ship, 0.0, 0.0, None);
        }
        // Alternate either side of the flagship, a little behind it. The
        // others only hold station until they learn to mine.
        let step = i32::try_from(index).unwrap_or(0);
        let slot = (step + 1) / 2;
        let sign = if step % 2 == 1 { 1.0 } else { -1.0 };
        #[allow(clippy::cast_precision_loss)]
        let y = slot as f32 * LANE * sign;
        placed(ship, -WING_OFFSET, y, Some(AiOrder::Hold))
    });
    let player = ships.next().expect("a mining run has a ship");
    let allies = ships.collect();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = ((f64::from(rules.rocks) * richness).round() as u32).max(1);
    ScenarioDef {
        id: ScenarioId::new(id).expect("a valid mining id"),
        name: format!("Mining in {belt}"),
        description: String::new(),
        difficulty: Difficulty::Easy,
        player,
        allies,
        hostiles: Vec::new(),
        arena: Some(Vec2::from(rules.arena)),
        asteroids: Some(AsteroidFieldDef {
            count,
            radius: rules.rock_radius,
            flow: rules.flow,
        }),
    }
}

impl Campaign {
    /// The mining run under way, if any.
    #[must_use]
    pub fn mining(&self) -> Option<&MiningState> {
        self.mining.as_ref()
    }

    /// The run, if it has not started yet.
    pub fn mining_ready(&mut self) -> Option<&mut MiningRun<Ready>> {
        match &mut self.mining {
            Some(MiningState::Ready(run)) => Some(run),
            _ => None,
        }
    }

    /// How many units of `good` the hold has room for.
    fn room_for(&self, good: &GoodId) -> u32 {
        let Some(info) = self.here.economy.goods.get(good) else {
            return 0;
        };
        let free = (self.player.capacity - self.cargo_volume()).max(0.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let units = (free / info.volume.max(f64::EPSILON)).floor() as u32;
        units
    }

    /// What a run would start from, if the fleet could mine here.
    fn mining_core(&self) -> Result<Core, MiningError> {
        if self.is_docked() {
            return Err(MiningError::Docked);
        }
        if self.encounter.is_some() || self.wreckage.is_some() || self.mining.is_some() {
            return Err(MiningError::Busy);
        }
        let distance = self.fleet.position.length();
        let belt = self
            .here
            .system
            .bodies
            .iter()
            .find(|body| {
                matches!(body.kind, BodyKind::Belt { inner, outer } if (inner..=outer).contains(&distance))
            })
            .ok_or(MiningError::NotInBelt)?;
        let ore = belt.ore.as_ref().ok_or(MiningError::NoOre)?;
        let room = self.room_for(&ore.good);
        if room == 0 {
            return Err(MiningError::HoldFull);
        }
        Ok(Core {
            belt: belt.id,
            belt_name: belt.name.clone(),
            ore: ore.good.clone(),
            richness: ore.richness,
            room,
            status: vec![Status::Deployed; self.ships.len()],
        })
    }

    /// Whether [`Campaign::begin_mining`] would open a run here.
    #[must_use]
    pub fn can_mine(&self) -> bool {
        self.mining_core().is_ok()
    }

    /// Open a mining run in the belt the fleet is in. The clock stops and the
    /// fleet halts; nothing starts until the player starts the run.
    ///
    /// # Errors
    /// When docked, busy with something else, not in a belt, in a belt with no
    /// ore, or with no room in the hold.
    pub fn begin_mining(&mut self) -> Result<(), MiningError> {
        let core = self.mining_core()?;
        self.mining = Some(MiningState::Ready(MiningRun { core, phase: Ready }));
        self.speed = TimeSpeed::Paused;
        self.fleet.velocity = DVec2::ZERO;
        self.clear_target();
        Ok(())
    }

    /// Call off a run that has not started.
    pub fn cancel_mining(&mut self) -> bool {
        if matches!(self.mining, Some(MiningState::Ready(_))) {
            self.mining = None;
            return true;
        }
        false
    }

    /// Start the run with the deployed ships and return the arena scenario.
    /// `None` outside the ready phase or while no ship is deployed.
    pub fn start_mining(&mut self, db: &ContentDb) -> Option<ScenarioDef> {
        let Some(MiningState::Ready(run)) = self.mining.take() else {
            return None;
        };
        let run = match run.start() {
            Ok(run) => run,
            Err(run) => {
                self.mining = Some(MiningState::Ready(run));
                return None;
            }
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let day = self.day.max(0.0) as u64;
        let ships: Vec<ShipSpawn> = run
            .slots()
            .iter()
            .map(|index| self.ships[*index].clone())
            .collect();
        let scenario = scenario(
            &format!("campaign.mining.{}.{day}", run.belt().0),
            run.belt_name(),
            &ships,
            run.richness(),
            &mining_rules(db),
        );
        self.mining = Some(MiningState::Running(run));
        Some(scenario)
    }

    /// Apply the outcome of the run: the ore goes into the hold as far as it
    /// fits, damage stays on the ships and the lost ones are gone, and the time
    /// the run took passes in the world. `None` outside a running run.
    ///
    /// # Panics
    /// If the outcome does not have one fate per slot of the run.
    pub fn finish_mining(
        &mut self,
        db: &ContentDb,
        outcome: &MiningOutcome,
    ) -> Option<MiningAftermath> {
        let Some(MiningState::Running(run)) = self.mining.take() else {
            return None;
        };
        assert_eq!(outcome.fates.len(), run.slots().len(), "mining slots");
        let mut gone = vec![false; self.ships.len()];
        for (slot, fate) in run.slots().iter().zip(&outcome.fates) {
            match fate {
                Fate::Destroyed => gone[*slot] = true,
                Fate::Survived(condition) | Fate::Retreated(condition) => {
                    self.ships[*slot].condition.clone_from(condition);
                }
            }
        }
        let lost: Vec<ShipSpawn> = self
            .ships
            .iter()
            .zip(&gone)
            .filter(|(_, gone)| **gone)
            .map(|(ship, _)| ship.clone())
            .collect();
        let mut alive = gone.iter().map(|gone| !gone);
        self.ships.retain(|_| alive.next().unwrap_or(true));
        let mut after = MiningAftermath {
            ore: 0,
            ore_lost: 0,
            days: 0.0,
            ships_lost: lost.len(),
            lost,
            fleet_lost: self.ships.is_empty(),
            contact: false,
        };
        if after.fleet_lost {
            self.log(
                LogKind::World,
                format!("Every ship was lost mining in {}.", run.belt_name()),
                None,
            );
            return Some(after);
        }
        if let Err(error) = self.refresh_capacity(db) {
            self.log(
                LogKind::World,
                format!("The hold could not be recomputed after mining: {error}"),
                None,
            );
        }

        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let collected = outcome.ore.max(0.0).floor() as u32;
        after.ore = collected.min(self.room_for(run.ore()));
        after.ore_lost = collected - after.ore;
        if after.ore > 0 {
            *self.player.cargo.entry(run.ore().clone()).or_insert(0) += after.ore;
        }

        // The world goes on while the fleet works; in steps as long as the
        // fastest time speed takes. Something catching the fleet ends it.
        let rules = mining_rules(db);
        after.days = f64::from(outcome.seconds.max(0.0)) * f64::from(rules.days_per_second);
        let step = TimeSpeed::X100.step_days();
        let mut left = after.days;
        while left > 0.0 && self.encounter.is_none() {
            let dt = left.min(step);
            self.advance_world(dt);
            left -= dt;
        }
        after.contact = self.encounter.is_some();

        let name = db
            .good(run.ore())
            .map_or_else(|| run.ore().to_string(), |good| good.name.clone());
        let overflow = if after.ore_lost > 0 {
            format!(" {} more did not fit.", after.ore_lost)
        } else {
            String::new()
        };
        let text = format!(
            "Mined {} {name} in {} ({:.1} days).{overflow}",
            after.ore,
            run.belt_name(),
            after.days
        );
        self.log(LogKind::World, text, None);
        Some(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate;

    fn db() -> ContentDb {
        alpha_content::fixtures::db()
    }

    /// A campaign with the fleet in the middle of a belt that has ore.
    fn in_a_belt(db: &ContentDb) -> Campaign {
        for seed in 0..200 {
            let mut campaign = Campaign::new(db, generate(db, seed).unwrap(), None).unwrap();
            let belt =
                campaign
                    .here
                    .system
                    .bodies
                    .iter()
                    .find_map(|body| match (body.kind, &body.ore) {
                        (BodyKind::Belt { inner, outer }, Some(_)) => Some(inner.midpoint(outer)),
                        _ => None,
                    });
            if let Some(middle) = belt {
                campaign.fleet.position = DVec2::new(middle, 0.0);
                return campaign;
            }
        }
        panic!("no seed has a belt with ore");
    }

    fn survived(count: usize) -> Vec<Fate> {
        vec![Fate::Survived(None); count]
    }

    fn ready(campaign: &mut Campaign) -> &mut MiningRun<Ready> {
        campaign.mining_ready().expect("the run is ready")
    }

    #[test]
    fn a_run_opens_only_in_a_belt_with_room_in_the_hold() {
        let db = db();
        let mut campaign = Campaign::new(&db, generate(&db, 3).unwrap(), None).unwrap();
        // Next to the star there is no belt.
        campaign.fleet.position = DVec2::ZERO;
        assert_eq!(campaign.begin_mining(), Err(MiningError::NotInBelt));

        let mut campaign = in_a_belt(&db);
        let ore = campaign
            .here
            .system
            .bodies
            .iter()
            .find_map(|body| body.ore.clone())
            .unwrap();
        // A full hold has no room for more.
        campaign.player.capacity = 0.0;
        assert_eq!(campaign.begin_mining(), Err(MiningError::HoldFull));
        campaign.refresh_capacity(&db).unwrap();

        campaign.begin_mining().unwrap();
        let run = ready(&mut campaign);
        assert_eq!(run.ore(), &ore.good);
        assert!(run.room() > 0);
        assert!(run.status().iter().all(|s| *s == Status::Deployed));
        assert_eq!(campaign.begin_mining(), Err(MiningError::Busy));

        // Nothing else moves while the run is open.
        campaign.speed = TimeSpeed::X1;
        let day = campaign.day;
        campaign.step(DVec2::X);
        assert_eq!(campaign.day, day);
        assert!(campaign.cancel_mining());
        assert!(campaign.mining().is_none());
    }

    #[test]
    fn the_run_starts_with_the_deployed_ships_and_cannot_start_twice() {
        let db = db();
        let mut campaign = in_a_belt(&db);
        campaign.begin_mining().unwrap();
        let ships = campaign.ships.len();

        for index in 0..ships {
            assert!(ready(&mut campaign).set_deployed(index, false));
        }
        assert!(campaign.start_mining(&db).is_none(), "no ship deployed");
        assert!(campaign.mining_ready().is_some(), "still ready");

        assert!(ready(&mut campaign).set_deployed(0, true));
        let scenario = campaign.start_mining(&db).expect("the run starts");
        assert!(scenario.hostiles.is_empty() && scenario.allies.is_empty());
        let field = scenario.asteroids.expect("a field of rocks");
        assert!(field.count > 0);
        db.build_ship(&scenario.player).expect("the ship builds");
        assert!(matches!(
            campaign.mining(),
            Some(MiningState::Running(run)) if run.slots() == [0]
        ));
        assert!(campaign.start_mining(&db).is_none());
        assert!(
            !campaign.cancel_mining(),
            "a running run cannot be called off"
        );
    }

    #[test]
    fn a_richer_belt_has_more_rocks_and_the_others_hold_station() {
        let db = db();
        let rules = MiningRulesDef::default();
        let campaign = in_a_belt(&db);
        let mut ships = campaign.ships.clone();
        ships.push(ships[0].clone());
        let poor = scenario("campaign.mining.t", "Belt", &ships, 0.5, &rules);
        let rich = scenario("campaign.mining.t", "Belt", &ships, 1.5, &rules);
        assert!(rich.asteroids.unwrap().count > poor.asteroids.unwrap().count);
        assert_eq!(poor.allies.len(), 1);
        assert_eq!(poor.allies[0].ai, Some(AiOrder::Hold));
        assert_eq!(poor.player.ai, None);
    }

    #[test]
    fn finishing_puts_ore_in_the_hold_and_lets_the_time_pass() {
        let db = db();
        let mut campaign = in_a_belt(&db);
        campaign.begin_mining().unwrap();
        let ore = ready(&mut campaign).ore().clone();
        campaign.start_mining(&db).unwrap();
        let ships = campaign.ships.len();
        let (day, before) = (campaign.day, campaign.player.cargo.get(&ore).copied());

        let outcome = MiningOutcome {
            ore: 7.9,
            seconds: 90.0,
            fates: survived(ships),
        };
        let after = campaign.finish_mining(&db, &outcome).expect("settled");
        assert_eq!((after.ore, after.ore_lost), (7, 0));
        assert_eq!(
            campaign.player.cargo.get(&ore).copied().unwrap_or(0),
            before.unwrap_or(0) + 7
        );
        let days = 90.0 * f64::from(MiningRulesDef::default().days_per_second);
        assert!((after.days - days).abs() < 1e-9);
        assert!(
            (campaign.day - day - days).abs() < 1e-6,
            "{}",
            campaign.day - day
        );
        assert!(!after.fleet_lost && after.ships_lost == 0);
        assert!(campaign.mining().is_none());
        assert!(
            campaign
                .log_entries()
                .iter()
                .any(|entry| entry.text.starts_with("Mined 7 "))
        );
        // A run settles once.
        assert!(campaign.finish_mining(&db, &outcome).is_none());
    }

    #[test]
    fn ore_that_does_not_fit_is_lost_and_a_destroyed_ship_is_gone() {
        let db = db();
        let mut campaign = in_a_belt(&db);
        campaign.begin_mining().unwrap();
        let room = ready(&mut campaign).room();
        let ore = ready(&mut campaign).ore().clone();
        campaign.start_mining(&db).unwrap();
        let ships = campaign.ships.len();
        let mut fates = survived(ships);
        fates[0] = Fate::Destroyed;
        let lost_ship = campaign.ships[0].clone();

        #[allow(clippy::cast_precision_loss)]
        let outcome = MiningOutcome {
            ore: (room + 25) as f32,
            seconds: 10.0,
            fates,
        };
        let after = campaign.finish_mining(&db, &outcome).unwrap();
        assert_eq!(after.ships_lost, 1);
        assert_eq!(after.lost, vec![lost_ship]);
        assert_eq!(after.fleet_lost, ships == 1);
        if ships > 1 {
            assert_eq!(campaign.ships.len(), ships - 1);
            // Losing a ship can shrink the hold, so less than `room` may fit.
            assert!(after.ore <= room);
            assert_eq!(after.ore + after.ore_lost, room + 25);
            assert!(campaign.player.cargo.get(&ore).copied().unwrap_or(0) >= after.ore);
        }
    }

    #[test]
    fn damage_stays_on_the_survivors() {
        let db = db();
        let mut campaign = in_a_belt(&db);
        campaign.begin_mining().unwrap();
        campaign.start_mining(&db).unwrap();
        let ships = campaign.ships.len();
        let hurt = alpha_content::prelude::ShipCondition {
            structure: 0.5,
            armor: Vec::new(),
            modules: Vec::new(),
        };
        let mut fates = survived(ships);
        fates[0] = Fate::Survived(Some(hurt.clone()));
        let outcome = MiningOutcome {
            ore: 0.0,
            seconds: 1.0,
            fates,
        };
        campaign.finish_mining(&db, &outcome).unwrap();
        assert_eq!(campaign.ships[0].condition, Some(hurt));
    }
}
