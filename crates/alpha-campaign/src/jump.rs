//! Travel between the star systems (DECISIONS 0037). Beyond a system's shell
//! the fleet can jump out to interstellar space, where it appears beside the
//! system's marker on the side it left; near a system's marker it can jump in,
//! arriving just inside that system's shell on the side it came from. Systems
//! move on galactic orbits, so the trip between two of them grows and shrinks:
//! [`Campaign::window`] tells how long it takes now and when it is shortest.

use crate::campaign::{CRUISE_SPEED, Campaign};
use crate::system::{BodyId, Location, System, SystemId};
use glam::DVec2;

/// Where a jump from here would take the fleet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpTarget {
    /// Out of the current system into interstellar space.
    Out,
    /// Into this system.
    In(SystemId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum JumpError {
    #[error("jump out beyond the system's shell, or in near a system")]
    NowhereToGo,
    #[error("you are docked")]
    Docked,
    #[error("a fight is under way")]
    Busy,
    #[error("your fleet is still recovering")]
    Stunned,
}

/// How long the trip to a system takes, now and at its best.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    /// Game days the trip takes if the fleet leaves now.
    pub now: f64,
    /// The shortest trip within the coming days, and how long to wait for it.
    pub best: f64,
    pub wait: f64,
}

/// A fleet jumping out appears this multiple of the entry radius from the
/// system's marker; one jumping in appears at this fraction of the shell's
/// radius.
pub(crate) const EXIT_OFFSET: f64 = 1.1;
pub(crate) const ENTER_INSET: f64 = 0.98;

/// Days to fly from `from` to the marker of `target`, leaving on `depart` at
/// `speed`. The marker keeps moving during the trip, so the arrival point is
/// found by a few rounds of "where will it be when we get there".
pub(crate) fn transit_days(
    space: &System,
    from: DVec2,
    target: SystemId,
    depart: f64,
    speed: f64,
) -> f64 {
    let mut days = 0.0;
    for _ in 0..4 {
        let to = space.body_position(BodyId(target.0), depart + days);
        days = from.distance(to) / speed;
    }
    days
}

/// Days for a fleet of `speed` to go from `from`, a position in the system
/// `home`, to just inside the shell of `to`: out to the shell, across the
/// interstellar map to where `to` will be, and in. `pace` is the speed factor
/// between the systems. `depart` is the day it sets out.
pub(crate) fn crossing_days(
    space: &System,
    (home_id, home): (SystemId, &System),
    from: DVec2,
    (to_id, to): (SystemId, &System),
    depart: f64,
    (speed, pace): (f64, f64),
) -> f64 {
    let leave = (home.edge_radius - from.length()).max(0.0) / speed;
    let marker = space.body_position(BodyId(home_id.0), depart + leave);
    let crossing = transit_days(space, marker, to_id, depart + leave, speed * pace);
    leave + crossing + to.edge_radius * ENTER_INSET / speed
}

/// Days ahead [`Campaign::window`] looks for the best departure.
const WINDOW_HORIZON_DAYS: u32 = 180;

impl Campaign {
    /// Cruise speed where the fleet is.
    #[must_use]
    pub fn cruise_speed(&self) -> f64 {
        match self.here.location {
            Location::Interstellar => CRUISE_SPEED * f64::from(self.galaxy.interstellar_speed),
            Location::System(_) => CRUISE_SPEED,
        }
    }

    /// Where J would take the fleet now, if anywhere.
    #[must_use]
    pub fn jump_target(&self) -> Option<JumpTarget> {
        match self.here.location {
            Location::System(_) => (self.fleet.position.length() > self.here.system.edge_radius)
                .then_some(JumpTarget::Out),
            Location::Interstellar => self
                .here
                .system
                .bodies
                .iter()
                .map(|body| {
                    let at = self.here.system.body_position(body.id, self.day);
                    (body, at.distance(self.fleet.position))
                })
                .filter(|(_, distance)| *distance <= f64::from(self.galaxy.entry_radius))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(body, _)| JumpTarget::In(SystemId(body.id.0))),
        }
    }

    /// The galactic position of `system` on `day`.
    fn galactic(&self, system: SystemId, day: f64) -> Option<DVec2> {
        let space = &self.place(Location::Interstellar)?.system;
        (usize::from(system.0) < space.bodies.len())
            .then(|| space.body_position(BodyId(system.0), day))
    }

    /// Jump out of the current system or into the one nearby. The fleet stops
    /// and keeps its speed setting.
    ///
    /// # Errors
    /// When there is nowhere to jump to, or the fleet is docked, fighting or
    /// stunned.
    pub fn jump(&mut self) -> Result<Location, JumpError> {
        if self.is_docked() {
            return Err(JumpError::Docked);
        }
        if self.encounter.is_some() {
            return Err(JumpError::Busy);
        }
        if self.day < self.fleet.stunned_until {
            return Err(JumpError::Stunned);
        }
        let target = self.jump_target().ok_or(JumpError::NowhereToGo)?;
        let entry = f64::from(self.galaxy.entry_radius);
        let (location, position) = match (target, self.here.location) {
            (JumpTarget::Out, Location::System(id)) => {
                let marker = self.galactic(id, self.day).ok_or(JumpError::NowhereToGo)?;
                let side = self.fleet.position.normalize_or(DVec2::X);
                (Location::Interstellar, marker + side * entry * EXIT_OFFSET)
            }
            (JumpTarget::In(id), _) => {
                let marker = self.galactic(id, self.day).ok_or(JumpError::NowhereToGo)?;
                let side = (self.fleet.position - marker).normalize_or(DVec2::X);
                let edge = self
                    .place(Location::System(id))
                    .map_or(0.0, |state| state.system.edge_radius);
                (Location::System(id), side * edge * ENTER_INSET)
            }
            (JumpTarget::Out, Location::Interstellar) => return Err(JumpError::NowhereToGo),
        };
        let index = self
            .away
            .iter()
            .position(|state| state.location == location)
            .ok_or(JumpError::NowhereToGo)?;
        std::mem::swap(&mut self.here, &mut self.away[index]);
        self.fleet.position = position;
        self.fleet.velocity = DVec2::ZERO;
        self.fleet.order = None;
        // The boards here have not been looked at since the fleet left.
        self.refresh_contracts();
        Ok(location)
    }

    /// The trip to `system` from where the fleet is: from its system's marker
    /// when in a system, from its position in interstellar space.
    #[must_use]
    pub fn window(&self, system: SystemId) -> Option<Window> {
        let from_at = |day: f64| -> Option<DVec2> {
            match self.here.location {
                Location::System(id) => self.galactic(id, day),
                Location::Interstellar => Some(self.fleet.position),
            }
        };
        let speed = CRUISE_SPEED * f64::from(self.galaxy.interstellar_speed);
        let space = &self.place(Location::Interstellar)?.system;
        let trip = |depart: f64| -> Option<f64> {
            let from = from_at(depart)?;
            self.galactic(system, depart)?;
            Some(transit_days(space, from, system, depart, speed))
        };
        let now = trip(self.day)?;
        let (wait, best) = (0..=WINDOW_HORIZON_DAYS)
            .filter_map(|wait| Some((f64::from(wait), trip(self.day + f64::from(wait))?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        Some(Window { now, best, wait })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_content::load_mods;
    use alpha_content::prelude::ContentDb;
    use std::path::Path;

    fn db() -> ContentDb {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        report.db
    }

    #[test]
    fn a_fleet_jumps_out_flies_over_and_jumps_into_another_system() {
        let db = db();
        let mut campaign = Campaign::new_galaxy(&db, 11).unwrap();
        assert_eq!(campaign.jump_target(), None, "inside the shell");
        assert_eq!(campaign.jump(), Err(JumpError::NowhereToGo));
        let edge = campaign.here.system.edge_radius;
        campaign.fleet.position = DVec2::new(edge * 1.05, 0.0);
        assert_eq!(campaign.jump_target(), Some(JumpTarget::Out));
        assert_eq!(campaign.jump(), Ok(Location::Interstellar));
        assert_eq!(campaign.location(), Location::Interstellar);
        let home = campaign.galactic(SystemId(0), campaign.day).unwrap();
        assert!(
            campaign.fleet.position.x > home.x,
            "it leaves on the side it left"
        );
        assert_eq!(
            campaign.jump_target(),
            None,
            "just outside the entry radius"
        );

        // Fly to another system's marker and enter it.
        let target = SystemId(1);
        let window = campaign.window(target).unwrap();
        assert!(window.best <= window.now && window.now > 0.0);
        let marker = campaign.galactic(target, campaign.day).unwrap();
        campaign.fleet.position = marker + DVec2::new(0.0, 100.0);
        assert_eq!(campaign.jump_target(), Some(JumpTarget::In(target)));
        assert_eq!(campaign.jump(), Ok(Location::System(target)));
        let position = campaign.fleet.position;
        let edge = campaign.here.system.edge_radius;
        assert!(position.length() < edge && position.length() > edge * 0.9);
        assert!(position.y > 0.0, "it arrives on the side it came from");
        // Every place is still there, once.
        let mut places: Vec<_> = std::iter::once(&campaign.here)
            .chain(&campaign.away)
            .map(|state| state.location)
            .collect();
        places.sort_unstable();
        places.dedup();
        assert_eq!(places.len(), 1 + campaign.away.len());
    }

    #[test]
    fn interstellar_cruise_follows_its_speed_factor_and_jumps_need_a_free_fleet() {
        let db = db();
        let mut campaign = Campaign::new_galaxy(&db, 11).unwrap();
        campaign.galaxy.interstellar_speed = 2.0;
        assert!((campaign.cruise_speed() - CRUISE_SPEED).abs() < 1e-9);
        campaign.fleet.position = DVec2::new(campaign.here.system.edge_radius * 1.05, 0.0);
        campaign.fleet.stunned_until = 5.0;
        assert_eq!(campaign.jump(), Err(JumpError::Stunned));
        campaign.fleet.stunned_until = 0.0;
        campaign.jump().unwrap();
        assert!((campaign.cruise_speed() - 2.0 * CRUISE_SPEED).abs() < 1e-9);
    }
}
