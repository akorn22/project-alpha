//! The running campaign: the system, the clock and the player's fleet.
//!
//! Everything advances in fixed steps through [`Campaign::step`], so the same
//! seed and the same inputs always give the same state, and pausing is exact.
//! The player's fleet is one marker that flies at a compressed scale; combat
//! happens in the separate arena (DECISIONS 0034).

use crate::dock::{Dock, DockError, Player};
use crate::economy::EconomyError;
use crate::fleets::{self, FleetId};
use crate::galaxy::{Galaxy, generate_galaxy};
use crate::state::SystemState;
use crate::system::{Location, StationId, System, SystemId};
use alpha_content::prelude::{
    ContentDb, EncounterRulesDef, GalaxyDef, ModuleKind, ShipSpawn, UtilityEffect,
};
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
/// A waypoint is reached inside this distance.
const ARRIVE_RADIUS: f64 = 12.0;
/// Size of a station, in system units. Fleets and stations interact only by
/// touching: when the distance between them is below the sum of their radii.
pub const STATION_RADIUS: f64 = 6.0;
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

/// The radius of a fleet of `ships` ships, in system units.
#[must_use]
pub fn fleet_radius(ships: usize) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let count = ships as f64;
    5.0 + 2.0 * count.sqrt()
}

/// What the player's fleet has been told to go to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Target {
    /// A point in space; reaching it only ends the auto-flight.
    Point(DVec2),
    /// A station of the current system: touching it docks.
    Station(StationId),
    /// A fleet of the current place: touching it opens an encounter.
    Fleet(FleetId),
    /// A star system on the interstellar map: touching its marker enters it.
    System(SystemId),
}

/// The player's fleet as one marker on the system map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fleet {
    pub position: DVec2,
    /// Units per game day.
    pub velocity: DVec2,
    /// Radians; follows the velocity.
    pub heading: f64,
    /// What the fleet has been told to go to. Steering by hand does not clear
    /// it; it only switches `auto_flight` off.
    #[serde(default)]
    pub target: Option<Target>,
    /// Whether the fleet flies to its target by itself.
    #[serde(default)]
    pub auto_flight: bool,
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
    /// What the last won fight left, until the player takes or leaves it; the
    /// clock stands still meanwhile.
    pub(crate) wreckage: Option<crate::salvage::Wreckage>,
    /// Fleeing and fatigue rules, from the content.
    pub(crate) rules: EncounterRulesDef,
    /// Interstellar travel rules, from the content.
    pub(crate) galaxy: GalaxyDef,
    /// The id the next contract gets.
    pub(crate) next_contract: u32,
    /// The game day the boards were last refreshed.
    pub(crate) contracts_day: u64,
    /// What has happened, for the player to read back (see [`crate::log`]).
    pub(crate) log: Vec<crate::log::LogEntry>,
    /// How many entries of the log the game has already shown as a notice.
    pub(crate) toasted: usize,
    /// Where the fleet is docked, if it is.
    pub(crate) docked: Option<StationId>,
    /// The speed to go back to when undocking.
    pub(crate) resume: TimeSpeed,
    /// The mining run under way, if any; the clock stands still meanwhile.
    pub(crate) mining: Option<crate::mining::MiningState>,
    /// What each ship's modules protect against, one entry per ship; derived
    /// by `refresh_capacity`.
    pub(crate) protection: Vec<crate::hazard::Protection>,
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
                target: None,
                auto_flight: false,
                stunned_until: 0.0,
            },
            day: 0.0,
            speed: TimeSpeed::Paused,
            player,
            ships: start.ships.clone(),
            encounter: None,
            wreckage: None,
            rules: encounter_rules(db),
            galaxy: galaxy_rules(db),
            next_contract: 0,
            contracts_day: 0,
            log: Vec::new(),
            toasted: 0,
            docked: None,
            resume: TimeSpeed::Paused,
            mining: None,
            protection: Vec::new(),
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

    /// Recompute the hold's capacity and the salvage rigs' combined bonus from
    /// the fleet's hulls and fittings. Call it after any refit.
    ///
    /// # Errors
    /// When a ship no longer builds.
    pub fn refresh_capacity(&mut self, db: &ContentDb) -> Result<(), EconomyError> {
        let mut capacity = 0.0;
        let mut missed = 1.0;
        for ship in &self.ships {
            let build = db
                .build_ship(ship)
                .map_err(|error| EconomyError::BadStart(error.to_string()))?;
            capacity += f64::from(build.cargo);
            for fitting in &ship.loadout {
                if let Some(module) = db.module(&fitting.module)
                    && let ModuleKind::Utility {
                        effect: UtilityEffect::Salvage { bonus, .. },
                    } = module.effect
                {
                    // Each rig only adds to what the others have not covered.
                    missed *= 1.0 - f64::from(bonus);
                }
            }
        }
        self.protection = self
            .ships
            .iter()
            .map(|ship| crate::hazard::protection_of(db, ship))
            .collect();
        self.player.capacity = capacity;
        self.player.salvage = 1.0 - missed;
        Ok(())
    }

    /// The radius of the player's fleet.
    #[must_use]
    pub fn fleet_radius(&self) -> f64 {
        fleet_radius(self.ships.len())
    }

    /// Select `target` and fly to it by itself.
    pub fn select(&mut self, target: Target) {
        self.fleet.target = Some(target);
        self.fleet.auto_flight = true;
    }

    /// Fly to a point; shorthand for [`Campaign::select`].
    pub fn order_move(&mut self, point: DVec2) {
        self.select(Target::Point(point));
    }

    /// Forget the selected target and stop flying to it.
    pub fn clear_target(&mut self) {
        self.fleet.target = None;
        self.fleet.auto_flight = false;
    }

    /// Switch auto-flight on or off. It can only be on while there is a
    /// target.
    pub fn set_auto_flight(&mut self, on: bool) {
        self.fleet.auto_flight = on && self.fleet.target.is_some();
    }

    /// Where the selected target is now and how big it is, or `None` when
    /// nothing is selected or it is no longer there.
    #[must_use]
    pub fn target_position(&self) -> Option<(DVec2, f64)> {
        self.position_of(self.fleet.target?)
    }

    /// Where `target` is now and how big it is, or `None` when it is not
    /// there (a fleet that is gone, a system marker when the fleet is inside
    /// a system).
    #[must_use]
    pub fn position_of(&self, target: Target) -> Option<(DVec2, f64)> {
        match target {
            Target::Point(point) => Some((point, 0.0)),
            Target::Station(id) => {
                let station = self.here.system.stations.get(usize::from(id.0))?;
                Some((
                    self.here.system.station_position(station.id, self.day),
                    STATION_RADIUS,
                ))
            }
            Target::Fleet(id) => self
                .here
                .fleets
                .iter()
                .find(|fleet| fleet.id == id)
                .map(|fleet| (fleet.position, fleet.radius())),
            Target::System(id) => self.system_marker(id),
        }
    }

    /// Advance one fixed step. `steer` is a direct-flight direction (any
    /// length; zero for none): it switches auto-flight off but keeps the
    /// selected target. Nothing changes while paused or during an encounter.
    pub fn step(&mut self, steer: DVec2) {
        let dt = self.speed.step_days();
        if dt == 0.0 || self.encounter.is_some() || self.wreckage.is_some() || self.mining.is_some()
        {
            return;
        }
        self.advance_world(dt);
        if self.encounter.is_some() {
            return;
        }
        self.move_fleet(steer);
        self.apply_hazards(dt);
    }

    /// Let `dt` game days pass in the world: every fleet and economy moves on,
    /// the boards refresh and fatigue wears off. The player's own fleet stays
    /// where it is. A hostile fleet catching it opens an encounter.
    pub(crate) fn advance_world(&mut self, dt: f64) {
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
    }

    /// Fly the player's fleet for one step, by hand or to its target.
    fn move_fleet(&mut self, steer: DVec2) {
        let dt = self.speed.step_days();
        let cruise = self.cruise_speed() * self.hazard_slowdown();
        if self.day < self.fleet.stunned_until {
            self.fleet.velocity = DVec2::ZERO;
            return;
        }

        if steer.length_squared() > 1e-9 {
            self.fleet.auto_flight = false;
        }
        let aim = if self.fleet.auto_flight {
            self.target_position()
        } else {
            None
        };
        let fleet = &mut self.fleet;
        let desired = if steer.length_squared() > 1e-9 {
            steer.normalize() * cruise
        } else if let Some((target, _)) = aim {
            let to_target = target - fleet.position;
            let distance = to_target.length();
            let waypoint = self.here.system.detour(self.day, fleet.position, target);
            if waypoint != target {
                (waypoint - fleet.position).normalize_or_zero() * cruise
            } else if distance < ARRIVE_RADIUS && matches!(fleet.target, Some(Target::Point(_))) {
                fleet.auto_flight = false;
                DVec2::ZERO
            } else if distance < 1e-6 {
                DVec2::ZERO
            } else if matches!(fleet.target, Some(Target::Point(_))) {
                // Brake so the fleet stops on the waypoint: the speed it can
                // still shed over the distance left, with some margin.
                let braking = cruise / SPIN_UP_DAYS * 0.8;
                to_target / distance * cruise.min((2.0 * braking * distance).sqrt())
            } else {
                // Anything else is interacted with on touching it, so fly at
                // it flat out.
                to_target / distance * cruise
            }
        } else {
            if fleet.auto_flight {
                // The target is gone.
                fleet.auto_flight = false;
                fleet.target = None;
            }
            DVec2::ZERO
        };

        let max_change = cruise / SPIN_UP_DAYS * dt;
        fleet.velocity += (desired - fleet.velocity).clamp_length_max(max_change);
        fleet.position += fleet.velocity * dt;
        if fleet.velocity.length() > 1.0 {
            fleet.heading = fleet.velocity.to_angle();
        }
        self.touch_target();
    }

    /// The selected target interacts when the fleet touches it, however it got
    /// there: a station docks, a fleet opens an encounter, a star system's
    /// marker is entered.
    fn touch_target(&mut self) {
        let Some((position, radius)) = self.target_position() else {
            return;
        };
        if position.distance(self.fleet.position) > radius + self.fleet_radius() {
            return;
        }
        match self.fleet.target {
            Some(Target::Station(id)) => {
                if let Err(DockError::Closed) = self.dock(id).map(|_| ()) {
                    let name = self.here.system.station(id).name.clone();
                    self.log(
                        crate::log::LogKind::World,
                        format!("{name} will not let you dock."),
                        Some(crate::log::Subject::Station {
                            system: self.here.location,
                            id,
                        }),
                    );
                    self.clear_target();
                }
            }
            Some(Target::Fleet(id)) => {
                let _ = self.engage(id);
            }
            Some(Target::System(id)) => {
                let _ = self.enter(id);
            }
            Some(Target::Point(_)) | None => {}
        }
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
        if position.distance(self.fleet.position) > STATION_RADIUS + self.fleet_radius() {
            return Err(DockError::TooFar);
        }
        if !self.here.economy.is_open(station) {
            return Err(DockError::Closed);
        }
        self.docked = Some(station);
        self.resume = self.speed;
        self.speed = TimeSpeed::Paused;
        self.fleet.velocity = DVec2::ZERO;
        self.clear_target();
        self.note_offers(station);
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

    fn campaign() -> Campaign {
        let db = alpha_content::fixtures::load().db;
        let system = generate(&db, 6).unwrap();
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
    fn a_waypoint_is_reached_and_the_fleet_stops_but_it_stays_selected() {
        let mut campaign = campaign();
        campaign.speed = TimeSpeed::X10;
        let target = campaign.fleet.position + DVec2::new(3000.0, 1000.0);
        campaign.order_move(target);
        assert!(campaign.fleet.auto_flight);
        for _ in 0..20_000 {
            campaign.step(DVec2::ZERO);
            if !campaign.fleet.auto_flight && campaign.fleet.velocity.length() < 1.0 {
                break;
            }
        }
        assert!(!campaign.fleet.auto_flight);
        assert_eq!(campaign.fleet.target, Some(Target::Point(target)));
        assert!(campaign.fleet.position.distance(target) < 30.0);
        assert!(campaign.fleet.velocity.length() < 1.0);
    }

    #[test]
    fn steering_is_speed_limited_and_only_pauses_auto_flight() {
        let mut campaign = campaign();
        campaign.speed = TimeSpeed::X1;
        let target = DVec2::new(1e6, 0.0);
        campaign.order_move(target);
        for _ in 0..600 {
            campaign.step(DVec2::new(0.0, 5.0));
        }
        assert!(!campaign.fleet.auto_flight);
        assert_eq!(campaign.fleet.target, Some(Target::Point(target)));
        let speed = campaign.fleet.velocity.length();
        assert!((speed - CRUISE_SPEED).abs() < 1.0, "speed {speed}");
        assert!((campaign.fleet.heading - TAU / 4.0).abs() < 1e-6);

        // Switching it back on resumes the flight to the same target.
        campaign.set_auto_flight(true);
        assert!(campaign.fleet.auto_flight);
        for _ in 0..600 {
            campaign.step(DVec2::ZERO);
        }
        assert!(
            campaign.fleet.velocity.x > 100.0,
            "{:?}",
            campaign.fleet.velocity
        );
        campaign.clear_target();
        campaign.set_auto_flight(true);
        assert!(!campaign.fleet.auto_flight, "nothing to fly to");
    }

    #[test]
    fn a_selected_station_is_flown_to_and_docked_at_on_touching_it() {
        let mut campaign = campaign();
        campaign.speed = TimeSpeed::X10;
        let station = StationId(0);
        let start = campaign.here.system.station_position(station, campaign.day);
        campaign.fleet.position = start + DVec2::new(900.0, 0.0);
        campaign.select(Target::Station(station));
        for _ in 0..20_000 {
            campaign.step(DVec2::ZERO);
            if campaign.is_docked() {
                break;
            }
        }
        assert!(campaign.is_docked(), "it docks by touching");
        // 900 units at cruise speed is just over half a day, plus spin-up.
        assert!(
            campaign.day < 1.0,
            "it flew flat out, not crawling: {}",
            campaign.day
        );
        assert_eq!(campaign.fleet.target, None);
        assert!(!campaign.fleet.auto_flight);
    }

    #[test]
    fn touching_a_station_that_is_not_selected_does_nothing() {
        let mut campaign = campaign();
        campaign.speed = TimeSpeed::X1;
        let station = StationId(0);
        campaign.fleet.position = campaign.here.system.station_position(station, campaign.day);
        for _ in 0..120 {
            campaign.step(DVec2::ZERO);
        }
        assert!(!campaign.is_docked());
    }

    #[test]
    fn a_target_that_is_gone_is_dropped() {
        let mut campaign = campaign();
        campaign.speed = TimeSpeed::X1;
        campaign.select(Target::Fleet(FleetId(60_000)));
        campaign.step(DVec2::ZERO);
        assert_eq!(campaign.fleet.target, None);
        assert!(!campaign.fleet.auto_flight);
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
