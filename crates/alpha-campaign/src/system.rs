//! The generated star system: a well at the origin, bodies on orbits and
//! stations orbiting bodies.

use crate::orbit::Orbit;
use alpha_content::prelude::{FactionId, GoodId, HazardEffect, HazardId, StationArchetypeId};
use glam::DVec2;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BodyId(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct StationId(pub u16);

/// A star system of the galaxy, by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SystemId(pub u16);

/// Where something is in the galaxy: in one of its star systems, or in the
/// interstellar space between them (DECISIONS 0037).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Location {
    System(SystemId),
    Interstellar,
}

/// The gravity well everything orbits: a star.
#[derive(Debug, Clone, PartialEq)]
pub struct Well {
    pub name: String,
    /// Star class id from content.
    pub class: String,
    pub color: [u8; 3],
    pub radius: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BodyKind {
    Rocky,
    Giant,
    /// A derelict field or similar oddity: a point on an orbit with tags and
    /// no behaviour yet.
    Anomaly,
    /// A ring of rock around the well; the body marks one point on it.
    Belt {
        inner: f64,
        outer: f64,
    },
    /// On the interstellar map: a whole star system on its galactic orbit.
    StarSystem(SystemId),
}

/// What a belt is made of and how dense its rocks are.
#[derive(Debug, Clone, PartialEq)]
pub struct BeltOre {
    pub good: GoodId,
    /// Rock density of a mining run's field; 1.0 is average.
    pub richness: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub id: BodyId,
    pub name: String,
    pub kind: BodyKind,
    /// `None` orbits the well; otherwise this is a moon of that body.
    pub parent: Option<BodyId>,
    pub orbit: Orbit,
    pub radius: f64,
    /// Drive station placement: `ore_rich`, `habitable`, `gas_giant`, ...
    pub tags: Vec<String>,
    /// The ore of a belt; `None` for everything else.
    pub ore: Option<BeltOre>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Station {
    pub id: StationId,
    pub name: String,
    pub archetype: StationArchetypeId,
    pub host: BodyId,
    pub orbit: Orbit,
    /// Multiplier on all the station's flows and stock; differs widely.
    pub size: f64,
    /// Who owns the station when the campaign starts.
    pub faction: FactionId,
}

/// What a zone is centred on, so it follows a moving body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ZoneAnchor {
    Well,
    Body(BodyId),
    /// A fixed point in space, relative to the well.
    Fixed(DVec2),
}

/// A disc of a hazard: a fleet inside it takes the hazard's effect.
#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub hazard: HazardId,
    /// The hazard's effect and routing flag, copied at generation so the
    /// simulation needs no content lookup.
    pub effect: HazardEffect,
    pub avoid: bool,
    pub name: String,
    pub anchor: ZoneAnchor,
    pub radius: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct System {
    pub seed: u64,
    pub name: String,
    pub well: Well,
    pub bodies: Vec<Body>,
    pub stations: Vec<Station>,
    pub zones: Vec<Zone>,
    /// Radius of the outer shell: nothing exists beyond it.
    pub edge_radius: f64,
    /// Distance beyond the shell over which the background fades to black.
    pub darkening_span: f64,
}

impl System {
    #[must_use]
    pub fn body(&self, id: BodyId) -> &Body {
        &self.bodies[usize::from(id.0)]
    }

    #[must_use]
    pub fn station(&self, id: StationId) -> &Station {
        &self.stations[usize::from(id.0)]
    }

    /// Position relative to the well at `day`.
    #[must_use]
    pub fn body_position(&self, id: BodyId, day: f64) -> DVec2 {
        let body = self.body(id);
        let local = body.orbit.position(day);
        match body.parent {
            Some(parent) => self.body_position(parent, day) + local,
            None => local,
        }
    }

    #[must_use]
    pub fn station_position(&self, id: StationId, day: f64) -> DVec2 {
        let station = self.station(id);
        self.body_position(station.host, day) + station.orbit.position(day)
    }

    /// The farthest distance from the well the body can ever reach, including
    /// its belt width and every parent's orbit.
    #[must_use]
    pub fn reach(&self, id: BodyId) -> f64 {
        let body = self.body(id);
        let own = match body.kind {
            BodyKind::Belt { outer, .. } => outer,
            _ => body.orbit.apoapsis() + body.radius,
        };
        match body.parent {
            Some(parent) => self.reach(parent) + own,
            None => own,
        }
    }

    /// Position relative to the well of the centre of `zone` at `day`.
    #[must_use]
    pub fn zone_position(&self, zone: &Zone, day: f64) -> DVec2 {
        match zone.anchor {
            ZoneAnchor::Well => DVec2::ZERO,
            ZoneAnchor::Body(body) => self.body_position(body, day),
            ZoneAnchor::Fixed(point) => point,
        }
    }

    /// The farthest distance from the well a station can ever reach.
    #[must_use]
    pub fn station_reach(&self, id: StationId) -> f64 {
        let station = self.station(id);
        self.reach(station.host) + station.orbit.apoapsis()
    }
}
