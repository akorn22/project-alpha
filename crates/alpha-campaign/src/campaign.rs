//! The running campaign: the system, the clock and the player's fleet.
//!
//! Everything advances in fixed steps through [`Campaign::step`], so the same
//! seed and the same inputs always give the same state, and pausing is exact.
//! The player's fleet is one marker that flies at a compressed scale; combat
//! happens in the separate arena (DECISIONS 0034).

use crate::dock::{DOCK_RADIUS, Dock, DockError, Player};
use crate::economy::EconomyError;
use crate::fleets;
use crate::galaxy::{Galaxy, generate_galaxy};
use crate::state::SystemState;
use crate::system::{Location, StationId, System, SystemId};
use alpha_content::prelude::{ContentDb, EncounterRulesDef, GalaxyDef, ShipSpawn};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// Fixed steps per real second at any speed (matches the game's fixed clock).
pub const TICKS_PER_SECOND: f64 = 60.0;
/// Game days per real second at [`TimeSpeed::X1`]: one game hour per second.
pub const DAYS_PER_SECOND: f64 = 1.0 / 24.0;

/// Cruise speed of the player's fleet, in system units per game day.
/// Placeholder: tuned so crossing a system takes a few real minutes at x1.
pub const CRUISE_SPEED: f64 = 1600.0;
/// Time to reach cruise speed from rest, in game days.
const SPIN_UP_DAYS: f64 = 0.25;
/// A move order is complete inside this distance.
const ARRIVE_RADIUS: f64 = 12.0;
/// How far from a shipyard the fleet starts, in system units.
const START_OFFSET: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TimeSpeed {
    Paused,
    #[default]
    X1,
    X10,
    X100,
}

impl TimeSpeed {
    #[must_use]
    pub fn multiplier(self) -> f64 {
        match self {
            TimeSpeed::Paused => 0.0,
            TimeSpeed::X1 => 1.0,
            TimeSpeed::X10 => 10.0,
            TimeSpeed::X100 => 100.0,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            TimeSpeed::Paused => "PAUSED",
            TimeSpeed::X1 => "x1",
            TimeSpeed::X10 => "x10",
            TimeSpeed::X100 => "x100",
        }
    }

    #[must_use]
    pub fn faster(self) -> Self {
        match self {
            TimeSpeed::Paused => TimeSpeed::X1,
            TimeSpeed::X1 => TimeSpeed::X10,
            TimeSpeed::X10 | TimeSpeed::X100 => TimeSpeed::X100,
        }
    }

    #[must_use]
    pub fn slower(self) -> Self {
        match self {
            TimeSpeed::X100 => TimeSpeed::X10,
            TimeSpeed::X10 | TimeSpeed::X1 | TimeSpeed::Paused => TimeSpeed::X1,
        }
    }

    /// Game days one fixed step advances.
    #[must_use]
    pub fn step_days(self) -> f64 {
        self.multiplier() * DAYS_PER_SECOND / TICKS_PER_SECOND
    }
}

/// The player's fleet as one marker on the system map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fleet {
    pub position: DVec2,
    /// Units per game day.
    pub velocity: DVec2,
    /// Radians; follows the velocity.
    pub heading: f64,
    /// Where the fleet is flying to, if it has been ordered somewhere.
    pub order: Option<DVec2>,
    /// The fleet cannot move before this day: an enemy got away from it.
    #[serde(default)]
    pub stunned_until: f64,
}

/// The galaxy rules of the loaded content, or the defaults.
pub(crate) fn galaxy_rules(db: &ContentDb) -> GalaxyDef {
    db.system_gen()
        .map(|params| params.galaxy)
        .unwrap_or_default()
}

/// The encounter rules of the loaded content, or the defaults.
pub(crate) fn encounter_rules(db: &ContentDb) -> EncounterRulesDef {
    db.combat()
        .map(|combat| combat.encounter)
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Campaign {
    /// Every star system and interstellar space are generated from this
    /// (DECISIONS 0037).
    pub galaxy_seed: u64,
    /// The place the player's fleet is in.
    pub here: SystemState,
    /// Every other place of the galaxy; all of them are simulated.
    pub away: Vec<SystemState>,
    /// The id the next NPC fleet gets; ids are unique in the galaxy.
    pub(crate) next_fleet: u16,
    /// Game days since the campaign started.
    pub day: f64,
    pub speed: TimeSpeed,
    pub fleet: Fleet,
    pub player: Player,
    /// The player's ships, with their fitted modules.
    pub ships: Vec<ShipSpawn>,
    /// The fight under way, if any; the clock stands still meanwhile.
    pub(crate) encounter: Option<crate::encounter::EncounterState>,
    /// Fleeing and fatigue rules, from the content.
    pub(crate) rules: EncounterRulesDef,
    /// Interstellar travel rules, from the content.
    pub(crate) galaxy: GalaxyDef,
    /// The id the next contract gets.
    pub(crate) next_contract: u32,
    /// The game day the boards were last refreshed.
    pub(crate) contracts_day: u64,
    /// Messages for the player about contracts (completed, failed), taken by
    /// the game with [`Campaign::take_news`].
    pub(crate) news: Vec<String>,
    /// Where the fleet is docked, if it is.
    pub(crate) docked: Option<StationId>,
    /// The speed to go back to when undocking.
    pub(crate) resume: TimeSpeed,
}

impl Campaign {
    /// A new campaign in a galaxy of only `system`: day 0, the fleet parked
    /// beside `shipyard` (or the system's first station). Speed starts paused
    /// so the player can look first.
    ///
    /// # Errors
    /// When the content has no economy tuning or system parameters.
    pub fn new(
        db: &ContentDb,
        system: System,
        shipyard: Option<StationId>,
    ) -> Result<Self, EconomyError> {
        let seed = system.seed;
        let interstellar = crate::galaxy::interstellar(db, seed, std::slice::from_ref(&system))?;
        Self::from_galaxy(
            db,
            Galaxy {
                seed,
                systems: vec![system],
                interstellar,
            },
            shipyard,
        )
    }

    /// A new campaign in the galaxy `seed`, starting beside the first shipyard
    /// of its first system.
    ///
    /// # Errors
    /// When the content cannot make a galaxy or has no economy tuning.
    pub fn new_galaxy(db: &ContentDb, seed: u64) -> Result<Self, EconomyError> {
        let galaxy = generate_galaxy(db, seed)?;
        let shipyard = galaxy.systems[0]
            .stations
            .iter()
            .find(|station| {
                db.station_archetype(&station.archetype)
                    .is_some_and(|archetype| archetype.shipyard)
            })
            .map(|station| station.id);
        Self::from_galaxy(db, galaxy, shipyard)
    }

    fn from_galaxy(
        db: &ContentDb,
        galaxy: Galaxy,
        shipyard: Option<StationId>,
    ) -> Result<Self, EconomyError> {
        let mut next_fleet = 0;
        let mut systems = galaxy.systems.into_iter().enumerate();
        let (_, home) = systems.next().ok_or(EconomyError::NoEconomy)?;
        let anchor = shipyard
            .or_else(|| home.stations.first().map(|s| s.id))
            .map_or(DVec2::new(CRUISE_SPEED, 0.0), |id| {
                home.station_position(id, 0.0)
            });
        let here = SystemState::new(db, Location::System(SystemId(0)), home, &mut next_fleet)?;
        let mut away = Vec::new();
        for (index, system) in systems {
            let id = SystemId(u16::try_from(index).unwrap_or(u16::MAX));
            away.push(SystemState::new(
                db,
                Location::System(id),
                system,
                &mut next_fleet,
            )?);
        }
        away.push(SystemState::new(
            db,
            Location::Interstellar,
            galaxy.interstellar,
            &mut next_fleet,
        )?);
        let start = db.campaign_start().ok_or(EconomyError::NoStart)?;
        let mut player = Player::new(start.credits, 0.0);
        for stack in &start.modules {
            *player.modules.entry(stack.module.clone()).or_insert(0) += stack.count;
        }
        let mut campaign = Self {
            galaxy_seed: galaxy.seed,
            here,
            away,
            next_fleet,
            fleet: Fleet {
                position: anchor + DVec2::new(START_OFFSET, 0.0),
                velocity: DVec2::ZERO,
                heading: TAU / 4.0,
                order: None,
                stunned_until: 0.0,
            },
            day: 0.0,
            speed: TimeSpeed::Paused,
            player,
            ships: start.ships.clone(),
            encounter: None,
            rules: encounter_rules(db),
            galaxy: galaxy_rules(db),
            next_contract: 0,
            contracts_day: 0,
            news: Vec::new(),
            docked: None,
            resume: TimeSpeed::Paused,
        };
        campaign.seed_standing(db);
        campaign.refresh_contracts();
        campaign.refresh_capacity(db)?;
        Ok(campaign)
    }

    /// Where the player's fleet is.
    #[must_use]
    pub fn location(&self) -> Location {
        self.here.location
    }

    /// The state of `location`, wherever the fleet is.
    #[must_use]
    pub fn place(&self, location: Location) -> Option<&SystemState> {
        std::iter::once(&self.here)
            .chain(&self.away)
            .find(|state| state.location == location)
    }

    pub(crate) fn place_mut(&mut self, location: Location) -> Option<&mut SystemState> {
        std::iter::once(&mut self.here)
            .chain(&mut self.away)
            .find(|state| state.location == location)
    }

    /// Recompute the hold's capacity from the fleet's hulls and fitted holds.
    /// Call it after any refit.
    ///
    /// # Errors
    /// When a ship no longer builds.
    pub fn refresh_capacity(&mut self, db: &ContentDb) -> Result<(), EconomyError> {
        let mut capacity = 0.0;
        for ship in &self.ships {
            let build = db
                .build_ship(ship)
                .map_err(|error| EconomyError::BadStart(error.to_string()))?;
            capacity += f64::from(build.cargo);
        }
        self.player.capacity = capacity;
        Ok(())
    }

    pub fn order_move(&mut self, target: DVec2) {
        self.fleet.order = Some(target);
    }

    /// Advance one fixed step. `steer` is a direct-flight direction (any
    /// length; zero for none): it cancels a move order. Nothing changes while
    /// paused or during an encounter.
    pub fn step(&mut self, steer: DVec2) {
        let dt = self.speed.step_days();
        if dt == 0.0 || self.encounter.is_some() {
            return;
        }
        self.day += dt;
        let presence = fleets::Presence {
            position: self.fleet.position,
            targetable: self.docked.is_none(),
        };
        let pace = f64::from(self.galaxy.interstellar_speed);
        self.here.advance(self.day, dt, presence, pace);
        self.here.process_rebuilds(self.day);
        for state in &mut self.away {
            state.advance(self.day, dt, fleets::Presence::absent(), pace);
            state.process_rebuilds(self.day);
        }
        self.plan_traders();
        self.transfer_fleets();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let today = self.day.max(0.0) as u64;
        if today != self.contracts_day {
            self.contracts_day = today;
            self.refresh_contracts();
        }
        self.detect_contact();
        let decay = f64::from(self.rules.fatigue_decay_per_day) * dt;
        self.player.fatigue = (self.player.fatigue - decay).max(0.0);
        for state in std::iter::once(&mut self.here).chain(&mut self.away) {
            for fleet in &mut state.fleets {
                fleet.fatigue = (fleet.fatigue - decay).max(0.0);
            }
        }
        let cruise = self.cruise_speed();
        let fleet = &mut self.fleet;
        if self.day < fleet.stunned_until {
            fleet.velocity = DVec2::ZERO;
            return;
        }

        let desired = if steer.length_squared() > 1e-9 {
            fleet.order = None;
            steer.normalize() * cruise
        } else if let Some(target) = fleet.order {
            let to_target = target - fleet.position;
            let distance = to_target.length();
            if distance < ARRIVE_RADIUS {
                fleet.order = None;
                DVec2::ZERO
            } else {
                // Slow down on the approach so the fleet stops at the target.
                to_target / distance * cruise.min(distance / SPIN_UP_DAYS * 0.5)
            }
        } else {
            DVec2::ZERO
        };

        let max_change = cruise / SPIN_UP_DAYS * dt;
        fleet.velocity += (desired - fleet.velocity).clamp_length_max(max_change);
        fleet.position += fleet.velocity * dt;
        if fleet.velocity.length() > 1.0 {
            fleet.heading = fleet.velocity.to_angle();
        }
    }

    /// The nearest station within docking range, open or not.
    #[must_use]
    pub fn station_in_range(&self) -> Option<StationId> {
        self.here
            .system
            .stations
            .iter()
            .map(|station| {
                let distance = self
                    .here
                    .system
                    .station_position(station.id, self.day)
                    .distance(self.fleet.position);
                (station.id, distance)
            })
            .filter(|(_, distance)| *distance <= DOCK_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    /// Dock at `station`. The fleet stops and the clock pauses while docked.
    ///
    /// # Errors
    /// When already docked, out of range, or the station is closed to the
    /// player (hostile owner or abandoned).
    pub fn dock(&mut self, station: StationId) -> Result<Dock<'_>, DockError> {
        if self.docked.is_some() {
            return Err(DockError::AlreadyDocked);
        }
        let position = self.here.system.station_position(station, self.day);
        if position.distance(self.fleet.position) > DOCK_RADIUS {
            return Err(DockError::TooFar);
        }
        if !self.here.economy.is_open(station) {
            return Err(DockError::Closed);
        }
        self.docked = Some(station);
        self.resume = self.speed;
        self.speed = TimeSpeed::Paused;
        self.fleet.velocity = DVec2::ZERO;
        self.fleet.order = None;
        Ok(Dock::new(self, station))
    }

    /// The dock handle, if the fleet is docked.
    pub fn docked(&mut self) -> Option<Dock<'_>> {
        let station = self.docked?;
        Some(Dock::new(self, station))
    }

    #[must_use]
    pub fn is_docked(&self) -> bool {
        self.docked.is_some()
    }

    pub(crate) fn undock(&mut self) {
        if self.docked.take().is_some() {
            self.speed = self.resume;
        }
    }

    /// Cargo volume the fleet carries.
    #[must_use]
    pub fn cargo_volume(&self) -> f64 {
        self.player
            .cargo
            .iter()
            .map(|(good, units)| self.here.economy.goods[good].volume * f64::from(*units))
            // Not `sum`: an empty float sum is -0.0, which prints as "-0".
            .fold(0.0, |total, volume| total + volume)
    }

    /// Distance of the fleet from the star.
    #[must_use]
    pub fn distance_from_star(&self) -> f64 {
        self.fleet.position.length()
    }

    /// 0 inside the system's outer shell, rising to 1 once the fleet is a full
    /// darkening span beyond it. The renderer fades the sky with this.
    #[must_use]
    pub fn darkness(&self, position: DVec2) -> f64 {
        let beyond = position.length() - self.here.system.edge_radius;
        (beyond / self.here.system.darkening_span).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate;
    use alpha_content::load_mods;
    use std::path::Path;

    fn campaign() -> Campaign {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let db = load_mods(&root).db;
        let system = generate(&db, 5).unwrap();
        Campaign::new(&db, system, None).unwrap()
    }

    #[test]
    fn nothing_moves_while_paused() {
        let mut campaign = campaign();
        campaign.order_move(DVec2::new(5000.0, 0.0));
        let before = campaign.clone();
        for _ in 0..100 {
            campaign.step(DVec2::X);
        }
        assert_eq!(campaign, before);
    }

    #[test]
    fn the_clock_runs_in_game_hours_per_second() {
        let mut campaign = campaign();
        campaign.speed = TimeSpeed::X1;
        for _ in 0..60 {
            campaign.step(DVec2::ZERO);
        }
        assert!((campaign.day - 1.0 / 24.0).abs() < 1e-12);
        campaign.speed = TimeSpeed::X10;
        let before = campaign.day;
        for _ in 0..60 {
            campaign.step(DVec2::ZERO);
        }
        assert!((campaign.day - before - 10.0 / 24.0).abs() < 1e-12);
    }

    #[test]
    fn a_move_order_arrives_and_stops() {
        let mut campaign = campaign();
        campaign.speed = TimeSpeed::X10;
        let target = campaign.fleet.position + DVec2::new(3000.0, 1000.0);
        campaign.order_move(target);
        for _ in 0..20_000 {
            campaign.step(DVec2::ZERO);
            if campaign.fleet.order.is_none() && campaign.fleet.velocity.length() < 1.0 {
                break;
            }
        }
        assert!(campaign.fleet.order.is_none());
        assert!(campaign.fleet.position.distance(target) < 30.0);
        assert!(campaign.fleet.velocity.length() < 1.0);
    }

    #[test]
    fn steering_is_speed_limited_and_cancels_the_order() {
        let mut campaign = campaign();
        campaign.speed = TimeSpeed::X1;
        campaign.order_move(DVec2::new(1e6, 0.0));
        for _ in 0..600 {
            campaign.step(DVec2::new(0.0, 5.0));
        }
        assert!(campaign.fleet.order.is_none());
        let speed = campaign.fleet.velocity.length();
        assert!((speed - CRUISE_SPEED).abs() < 1.0, "speed {speed}");
        assert!((campaign.fleet.heading - TAU / 4.0).abs() < 1e-6);
    }

    #[test]
    fn darkness_starts_at_the_edge_and_saturates_beyond_the_span() {
        let campaign = campaign();
        let edge = campaign.here.system.edge_radius;
        let span = campaign.here.system.darkening_span;
        assert_eq!(campaign.darkness(DVec2::new(edge * 0.5, 0.0)), 0.0);
        assert_eq!(campaign.darkness(DVec2::new(edge, 0.0)), 0.0);
        let half = campaign.darkness(DVec2::new(edge + span * 0.5, 0.0));
        assert!((half - 0.5).abs() < 1e-9);
        assert_eq!(campaign.darkness(DVec2::new(edge + span * 5.0, 0.0)), 1.0);
    }
}
