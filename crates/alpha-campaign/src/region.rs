//! Where the player's fleet is, in words: "In orbit of Marrow II", "In the
//! Marrow I Belt", "Deep space between Marrow III and Marrow IV".

use crate::campaign::Campaign;
use crate::system::{BodyKind, Location};
use std::fmt;

/// A body is "orbited" within this many of its radii, plus a margin.
const ORBIT_RADII: f64 = 8.0;
const ORBIT_MARGIN: f64 = 40.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Region {
    /// Docked at a station.
    Docked(String),
    /// Close to a planet or moon.
    OrbitOf(String),
    /// Inside the ring of a belt.
    InBelt(String),
    /// Closer to the star than any planet.
    NearStar(String),
    /// Between the orbits of two planets (the inner, the outer).
    Between(String, String),
    /// Out past the last planet but inside the shell (that planet).
    BeyondPlanet(String),
    /// Past the shell of the system (its name).
    BeyondEdge(String),
    /// In interstellar space, near a star system.
    NearSystem(String),
    /// In interstellar space, far from any star system.
    Interstellar,
}

impl fmt::Display for Region {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Region::Docked(station) => write!(f, "Docked at {station}"),
            Region::OrbitOf(body) => write!(f, "In orbit of {body}"),
            Region::InBelt(belt) => write!(f, "In the {belt}"),
            Region::NearStar(star) => write!(f, "Close to {star}, where the light burns"),
            Region::Between(inner, outer) => {
                write!(f, "Deep space between {inner} and {outer}")
            }
            Region::BeyondPlanet(body) => write!(f, "The dark beyond {body}"),
            Region::BeyondEdge(system) => write!(f, "Beyond the edge of {system}"),
            Region::NearSystem(system) => write!(f, "Interstellar space, near {system}"),
            Region::Interstellar => write!(f, "Interstellar space"),
        }
    }
}

impl Campaign {
    /// Where the fleet is.
    #[must_use]
    pub fn region(&self) -> Region {
        let system = &self.here.system;
        if let Some(station) = self.docked {
            return Region::Docked(system.station(station).name.clone());
        }
        let at = self.fleet.position;
        if self.here.location == Location::Interstellar {
            let entry = f64::from(self.galaxy.entry_radius);
            return system
                .bodies
                .iter()
                .find(|body| system.body_position(body.id, self.day).distance(at) <= entry)
                .map_or(Region::Interstellar, |body| {
                    Region::NearSystem(body.name.clone())
                });
        }
        let distance = at.length();
        if distance > system.edge_radius {
            return Region::BeyondEdge(system.name.clone());
        }
        let near = system
            .bodies
            .iter()
            .filter(|body| !matches!(body.kind, BodyKind::Belt { .. }))
            .map(|body| (body, system.body_position(body.id, self.day).distance(at)))
            .filter(|(body, away)| *away <= body.radius * ORBIT_RADII + ORBIT_MARGIN)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((body, _)) = near {
            return Region::OrbitOf(body.name.clone());
        }
        if let Some(belt) = system.bodies.iter().find(|body| {
            matches!(body.kind, BodyKind::Belt { inner, outer } if (inner..=outer).contains(&distance))
        }) {
            return Region::InBelt(belt.name.clone());
        }
        let mut planets: Vec<_> = system
            .bodies
            .iter()
            .filter(|body| body.parent.is_none() && !matches!(body.kind, BodyKind::Belt { .. }))
            .collect();
        planets.sort_by(|a, b| a.orbit.semi_major.total_cmp(&b.orbit.semi_major));
        let inner = planets
            .iter()
            .rev()
            .find(|body| body.orbit.semi_major <= distance);
        let outer = planets.iter().find(|body| body.orbit.semi_major > distance);
        match (inner, outer) {
            (Some(inner), Some(outer)) => Region::Between(inner.name.clone(), outer.name.clone()),
            (Some(inner), None) => Region::BeyondPlanet(inner.name.clone()),
            _ => Region::NearStar(system.well.name.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::BodyId;
    use alpha_content::load_mods;
    use glam::DVec2;
    use std::path::Path;

    fn campaign() -> Campaign {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods");
        let db = load_mods(&root).db;
        Campaign::new_galaxy(&db, 11).unwrap()
    }

    #[test]
    fn the_fleet_is_told_where_it_is() {
        let mut campaign = campaign();
        // Beside a planet.
        let planet = campaign
            .here
            .system
            .bodies
            .iter()
            .find(|body| body.parent.is_none() && !matches!(body.kind, BodyKind::Belt { .. }))
            .unwrap()
            .clone();
        campaign.fleet.position =
            campaign.here.system.body_position(planet.id, campaign.day) + DVec2::new(30.0, 0.0);
        assert_eq!(campaign.region(), Region::OrbitOf(planet.name.clone()));
        assert!(campaign.region().to_string().starts_with("In orbit of"));

        // Past the shell.
        campaign.fleet.position = DVec2::new(campaign.here.system.edge_radius * 1.2, 0.0);
        assert!(matches!(campaign.region(), Region::BeyondEdge(_)));

        // Docked.
        let station = campaign.here.system.stations[0].id;
        campaign.fleet.position = campaign.here.system.station_position(station, campaign.day);
        campaign.dock(station).unwrap();
        assert!(matches!(campaign.region(), Region::Docked(_)));
    }

    #[test]
    fn between_planets_and_near_the_star_have_their_own_words() {
        let mut campaign = campaign();
        campaign.fleet.position = DVec2::new(1.0, 0.0);
        assert!(matches!(campaign.region(), Region::NearStar(_)));
        // Somewhere on the x axis that is not near any body: scan outwards.
        let mut seen_between = false;
        for step in 1..200 {
            campaign.fleet.position = DVec2::new(f64::from(step) * 40.0, 0.0);
            if campaign.fleet.position.length() > campaign.here.system.edge_radius {
                break;
            }
            if matches!(campaign.region(), Region::Between(_, _)) {
                seen_between = true;
            }
        }
        assert!(seen_between, "open space between the planets exists");
        let _ = BodyId(0);
    }

    #[test]
    fn interstellar_space_names_the_system_nearby() {
        let mut campaign = campaign();
        campaign.fleet.position = DVec2::new(campaign.here.system.edge_radius * 1.05, 0.0);
        campaign.jump().unwrap();
        // Just outside the system's own marker.
        assert!(matches!(
            campaign.region(),
            Region::NearSystem(_) | Region::Interstellar
        ));
        campaign.fleet.position = DVec2::new(1.0e9, 0.0);
        assert_eq!(campaign.region(), Region::Interstellar);
    }
}
