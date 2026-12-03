//! The hover cards of the map: what the pointer is on, in a few lines.

use alpha_campaign::{BodyId, BodyKind, Campaign, Location, Subject, Target};
use alpha_content::prelude::{ContentDb, FleetRole, HazardEffect};
use bevy::math::DVec2;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::ActiveCampaign;
use super::hud::BlocksMap;
use super::logview::subject_target;
use super::map::MapView;
use super::pick::{pick, pick_body};
use super::sidebar::standing_color;
use crate::content::GameContent;
use crate::render::style::{DANGER, WARNING};
use crate::ship::flight::cursor_world;
use crate::state::AppState;
use crate::ui::hover::{Card, HoverCard};
use crate::ui::kit::{DIM, VALUE};

pub(super) struct CardsPlugin;

impl Plugin for CardsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            hover_cards
                .run_if(in_state(AppState::Campaign))
                .run_if(resource_exists::<ActiveCampaign>),
        );
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn hover_cards(
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform, &Projection), With<Camera2d>>,
    hovered: Res<HoverMap>,
    blockers: Query<(), With<BlocksMap>>,
    campaign: Res<ActiveCampaign>,
    content: Option<Res<GameContent>>,
    view: Res<MapView>,
    mut card: ResMut<HoverCard>,
) {
    let campaign = &campaign.0;
    if campaign.is_docked()
        || campaign.encounter().is_some()
        || view.built_for != Some(campaign.location())
    {
        return;
    }
    let over_ui = hovered
        .values()
        .any(|entities| entities.keys().any(|entity| blockers.contains(*entity)));
    let (Some(content), false) = (content, over_ui) else {
        return;
    };
    let (Ok(window), Ok((camera, transform, projection))) = (window.single(), camera.single())
    else {
        return;
    };
    let Some(point) = cursor_world(window, camera, transform).map(Vec2::as_dvec2) else {
        return;
    };
    let world_per_px = f64::from(match projection {
        Projection::Orthographic(ortho) => ortho.scale,
        _ => 1.0,
    });
    let found = pick(campaign, point, world_per_px)
        .and_then(|target| target_card(campaign, content.db(), target))
        .or_else(|| {
            pick_body(campaign, point, world_per_px)
                .map(|body| body_card(campaign, content.db(), body))
        })
        .or_else(|| zone_card(campaign, content.db(), point));
    if let Some(found) = found {
        card.show(found);
    }
}

/// The card for the hazard zone under `point`, if any.
fn zone_card(campaign: &Campaign, db: &ContentDb, point: DVec2) -> Option<Card> {
    let system = &campaign.here.system;
    let zone = system
        .zones
        .iter()
        .find(|zone| system.zone_position(zone, campaign.day).distance(point) <= zone.radius)?;
    let hazard = db.hazard(&zone.hazard)?;
    let effect = match hazard.effect {
        HazardEffect::Damage {
            structure_fraction_per_day,
        } => format!(
            "Wears every hull by {:.0}% of its structure per day",
            structure_fraction_per_day * 100.0
        ),
        HazardEffect::Slow { factor } => format!("Slows the fleet to {:.0}% speed", factor * 100.0),
    };
    let mut card =
        Card::new(format!("{}: {}", zone.name, hazard.name), DANGER).note(effect, WARNING);
    if !hazard.description.is_empty() {
        card = card.dim(hazard.description.clone());
    }
    if hazard.avoid {
        card = card.dim("Auto-flight steers around it");
    }
    Some(card)
}

/// The card for a station or fleet a job names, wherever it is: the map's card
/// when it is in this place, otherwise where it is.
pub(super) fn subject_card(campaign: &Campaign, db: &ContentDb, subject: Subject) -> Card {
    if let Some(card) =
        subject_target(campaign, subject).and_then(|target| target_card(campaign, db, target))
    {
        return card;
    }
    let Some(name) = campaign.subject_name(subject) else {
        return Card::new("Lost contact", DANGER).dim("It is no longer here");
    };
    let place = campaign
        .subject_place(subject)
        .and_then(|place| campaign.place(place))
        .map(|state| state.system.name.clone());
    let card = Card::new(name, VALUE);
    match place {
        Some(system) => card.line(format!("In {system}")).dim("Not in this system"),
        None => card.dim("Not in this system"),
    }
}

/// How far `at` is from the fleet and how long the flight takes.
fn away(campaign: &Campaign, at: DVec2) -> String {
    let distance = at.distance(campaign.fleet.position);
    format!(
        "{distance:.0} units away, {:.1} d",
        distance / campaign.cruise_speed()
    )
}

/// The card for a station, a fleet or a star system.
fn target_card(campaign: &Campaign, db: &ContentDb, target: Target) -> Option<Card> {
    let (at, _) = campaign.position_of(target)?;
    match target {
        Target::Station(id) => {
            let station = campaign.here.system.station(id);
            let state = campaign.here.economy.station(id);
            let kind = db
                .station_archetype(&station.archetype)
                .map_or_else(|| "Station".to_owned(), |archetype| archetype.name.clone());
            let owner = db
                .faction(&state.owner)
                .map_or_else(|| state.owner.to_string(), |faction| faction.name.clone());
            let mut card = Card::new(&station.name, standing_color(campaign, &state.owner))
                .line(format!("{kind}, {owner}"))
                .dim(super::standing_text(campaign, &state.owner))
                .line(format!(
                    "Size {:.1}, population {:.0}%",
                    state.size,
                    state.population * 100.0
                ));
            if state.abandoned {
                card = card.note("Abandoned", DIM);
            } else if !campaign.here.economy.is_open(id) {
                card = card.note("Closed to you: it is hostile", DANGER);
            } else if state.shipyard {
                card = card.line("Shipyard");
            }
            let short: Vec<String> = state
                .consumed()
                .filter(|good| state.ratio(good).is_some_and(|ratio| ratio < 0.5))
                .map(|good| {
                    db.good(good)
                        .map_or_else(|| good.to_string(), |def| def.name.clone())
                })
                .collect();
            if !short.is_empty() && !state.abandoned {
                card = card.note(format!("Short of {}", short.join(", ")), WARNING);
            }
            Some(card.dim(away(campaign, at)))
        }
        Target::Fleet(id) => {
            let fleet = campaign.here.fleets.iter().find(|fleet| fleet.id == id)?;
            let role = match fleet.role {
                FleetRole::Trader => "Trader",
                FleetRole::Patrol => "Patrol",
                FleetRole::Pirate => "Pirate",
            };
            let owner = db
                .faction(&fleet.faction)
                .map_or_else(|| fleet.faction.to_string(), |faction| faction.name.clone());
            let ships: Vec<String> = fleet
                .ships
                .iter()
                .take(4)
                .map(|ship| {
                    db.ship(&ship.ship)
                        .map_or_else(|| ship.ship.to_string(), |def| def.name.clone())
                })
                .collect();
            let more = fleet.ships.len().saturating_sub(4);
            let list = if more > 0 {
                format!("{} and {more} more", ships.join(", "))
            } else {
                ships.join(", ")
            };
            let mut card = Card::new(&fleet.name, standing_color(campaign, &fleet.faction))
                .line(format!("{role} of {owner}"))
                .line(format!("{} ship(s): {list}", fleet.ships.len()));
            card = if campaign.here.economy.is_hostile(&fleet.faction) {
                card.note("Hostile: it will attack you", DANGER)
            } else {
                card.dim(super::standing_text(campaign, &fleet.faction))
            };
            Some(card.dim(away(campaign, at)))
        }
        Target::System(id) => {
            let state = campaign.place(Location::System(id))?;
            let mut card = Card::new(&state.system.name, VALUE).line(format!(
                "{} stations, {} star",
                state.system.stations.len(),
                state.system.well.class.to_uppercase()
            ));
            if let Some(days) = campaign.trip_days(id) {
                card = card.line(format!("A trip of {days:.1} days from here"));
            }
            Some(card.dim("Fly into its marker to enter"))
        }
        Target::Point(_) => None,
    }
}

/// The card for a planet or moon.
fn body_card(campaign: &Campaign, db: &ContentDb, id: BodyId) -> Card {
    let system = &campaign.here.system;
    let body = system.body(id);
    let kind = match body.kind {
        BodyKind::Rocky => "Rocky world",
        BodyKind::Giant => "Gas giant",
        BodyKind::Belt { .. } => "Asteroid belt",
        BodyKind::Anomaly => "Derelict field",
        BodyKind::StarSystem(_) => "Star system",
    };
    let mut card = Card::new(&body.name, DIM);
    card = match body.parent {
        Some(parent) => card.line(format!("{kind}, moon of {}", system.body(parent).name)),
        None => card.line(kind),
    };
    if let Some(ore) = &body.ore {
        let name = db
            .good(&ore.good)
            .map_or_else(|| ore.good.to_string(), |good| good.name.clone());
        card = card.line(format!("{name}, richness {:.1}", ore.richness));
    }
    let stations = system
        .stations
        .iter()
        .filter(|station| station.host == id)
        .count();
    if stations > 0 {
        card = card.line(format!("{stations} station(s) in orbit"));
    }
    let at = system.body_position(id, campaign.day);
    card.dim(away(campaign, at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_campaign::StationId;

    #[test]
    fn a_station_card_names_the_station_its_owner_and_how_far_it_is() {
        let db = alpha_content::fixtures::load().db;
        let campaign = Campaign::new_galaxy(&db, 11).unwrap();
        let card = target_card(&campaign, &db, Target::Station(StationId(0))).unwrap();
        assert_eq!(card.title, campaign.here.system.stations[0].name);
        assert!(
            card.lines
                .iter()
                .any(|(text, _)| text.contains("units away"))
        );
        let fleet = campaign.here.fleets[0].id;
        let card = target_card(&campaign, &db, Target::Fleet(fleet)).unwrap();
        assert!(card.lines.iter().any(|(text, _)| text.contains("ship(s)")));
        let planet = campaign
            .here
            .system
            .bodies
            .iter()
            .find(|body| !matches!(body.kind, BodyKind::Belt { .. }))
            .unwrap();
        assert_eq!(body_card(&campaign, &db, planet.id).title, planet.name);
        assert!(target_card(&campaign, &db, Target::Point(DVec2::ZERO)).is_none());
    }
}
