//! Finding what the cursor is on in the campaign map.
//!
//! Everything the player can select is an interactible: a station, a fleet,
//! and on the interstellar map a star system's marker. A click lands on the
//! nearest one, with a tolerance in screen pixels so small things stay easy to
//! hit. The tolerance only helps the click find its target; the fleet still has
//! to touch the target to interact with it.

use alpha_campaign::{BodyId, BodyKind, Campaign, Location, STATION_RADIUS, Target};
use bevy::math::DVec2;

/// How far from an interactible, in screen pixels, a click still selects it.
pub const PICK_PX: f64 = 14.0;

/// The interactible under `point` (world units), given the zoom in world
/// units per pixel. The nearest wins, measured against its own reach.
#[must_use]
pub fn pick(campaign: &Campaign, point: DVec2, world_per_px: f64) -> Option<Target> {
    let tolerance = PICK_PX * world_per_px;
    let mut best: Option<(f64, Target)> = None;
    let mut consider = |position: DVec2, radius: f64, target: Target| {
        let reach = radius.max(tolerance);
        let closeness = position.distance(point) / reach;
        if closeness <= 1.0 && best.is_none_or(|(score, _)| closeness < score) {
            best = Some((closeness, target));
        }
    };
    for fleet in &campaign.here.fleets {
        consider(fleet.position, fleet.radius(), Target::Fleet(fleet.id));
    }
    match campaign.here.location {
        Location::System(_) => {
            for station in &campaign.here.system.stations {
                let at = campaign
                    .here
                    .system
                    .station_position(station.id, campaign.day);
                consider(at, STATION_RADIUS, Target::Station(station.id));
            }
        }
        Location::Interstellar => {
            for body in &campaign.here.system.bodies {
                if let BodyKind::StarSystem(id) = body.kind {
                    let at = campaign.here.system.body_position(body.id, campaign.day);
                    consider(at, body.radius, Target::System(id));
                }
            }
        }
    }
    best.map(|(_, target)| target)
}

/// The planet or moon under `point`, if any, or else the belt whose ring the
/// point is inside. Bodies are not targets, so this is only for telling the
/// player about them.
#[must_use]
pub fn pick_body(campaign: &Campaign, point: DVec2, world_per_px: f64) -> Option<BodyId> {
    if !matches!(campaign.here.location, Location::System(_)) {
        return None;
    }
    let tolerance = PICK_PX * world_per_px;
    let system = &campaign.here.system;
    let planet = system
        .bodies
        .iter()
        .filter(|body| !matches!(body.kind, BodyKind::Belt { .. }))
        .filter_map(|body| {
            let reach = body.radius.max(tolerance);
            let closeness = system.body_position(body.id, campaign.day).distance(point) / reach;
            (closeness <= 1.0).then_some((closeness, body.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id);
    planet.or_else(|| {
        let distance = point.length();
        system
            .bodies
            .iter()
            .find(|body| {
                matches!(body.kind, BodyKind::Belt { inner, outer } if (inner..=outer).contains(&distance))
            })
            .map(|body| body.id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_campaign::StationId;

    fn campaign() -> Campaign {
        let db = alpha_content::fixtures::load().db;
        Campaign::new_galaxy(&db, 14).unwrap()
    }

    #[test]
    fn a_click_near_a_station_picks_it_and_far_from_everything_picks_nothing() {
        let campaign = campaign();
        let station = StationId(0);
        let at = campaign.here.system.station_position(station, campaign.day);
        // Zoomed far out the tolerance is wide; zoomed in it is tight.
        assert_eq!(
            pick(&campaign, at + DVec2::new(20.0, 0.0), 2.0),
            Some(Target::Station(station))
        );
        assert_eq!(pick(&campaign, at + DVec2::new(200.0, 0.0), 1.0), None);
        let far = DVec2::new(campaign.here.system.edge_radius * 5.0, 0.0);
        assert_eq!(pick(&campaign, far, 1.0), None);
    }

    #[test]
    fn a_fleet_wins_over_the_station_it_sits_beside() {
        let mut campaign = campaign();
        let station = StationId(0);
        let at = campaign.here.system.station_position(station, campaign.day);
        let fleet = campaign.here.fleets.first_mut().expect("some fleet");
        let id = fleet.id;
        fleet.position = at + DVec2::new(4.0, 0.0);
        // Closer to the fleet than to the station's centre.
        let click = at + DVec2::new(8.0, 0.0);
        assert_eq!(pick(&campaign, click, 1.0), Some(Target::Fleet(id)));
    }
}
