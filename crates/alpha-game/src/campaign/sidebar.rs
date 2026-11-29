//! The system list: a sidebar with every station, fleet and body of the
//! current system (or every star system on the interstellar map), to find
//! them and fly to them without hunting for them on the map.
//!
//! Stations are grouped by owner, with the player's standing in the colour.
//! A click selects a station, fleet or system as the target, like clicking it
//! on the map; a click on a body puts the free camera on it, since bodies are
//! not targets. L opens and closes it.

use alpha_campaign::{BodyId, BodyKind, Campaign, Location, Target};
use alpha_content::prelude::{ContentDb, FleetRole};
use bevy::input::mouse::MouseScrollUnit;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

use super::ActiveCampaign;
use super::hud::{BlocksMap, HudButton, SMALL, TEXT};
use super::map::MapView;
use crate::content::GameContent;
use crate::render::style::DANGER;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, VALUE, label};

/// Scroll per wheel line, in logical pixels.
const LINE_PX: f32 = 28.0;

#[derive(Resource)]
pub(super) struct Sidebar {
    pub open: bool,
    /// What the list shows now; it is rebuilt when this changes.
    shown: Vec<Entry>,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            open: true,
            shown: Vec::new(),
        }
    }
}

/// Where a click on a row goes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Go {
    /// Select it as the target.
    Select(Target),
    /// Put the free camera on a body.
    Look(BodyId),
}

#[derive(Debug, Clone, PartialEq)]
enum Entry {
    Header(String),
    Item {
        label: String,
        /// A short note after the name: what kind of thing it is.
        tag: String,
        color: Color,
        go: Go,
    },
}

#[derive(Component)]
struct SidebarPanel;

/// The box around the list, its scroll bar and its tab.
#[derive(Component)]
struct SidebarFrame;

/// Anything of the list that takes the pointer; the tab shows while the
/// pointer is over one.
#[derive(Component)]
struct Part;

#[derive(Component)]
struct Track;

#[derive(Component)]
struct Thumb;

#[derive(Component)]
struct SidebarContent;

/// A row, by its index in [`Sidebar::shown`].
#[derive(Component)]
struct Row(usize);

#[derive(Component)]
struct Distance(usize);

pub(super) struct SidebarPlugin;

impl Plugin for SidebarPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Sidebar>()
            .add_observer(on_row_click)
            // The map is built again on entering, so the rows have to be too.
            .add_systems(
                OnEnter(AppState::Campaign),
                |mut sidebar: ResMut<Sidebar>| {
                    sidebar.shown.clear();
                },
            )
            .add_systems(
                Update,
                (toggle, sync, update_rows, chrome)
                    .chain()
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            );
    }
}

/// The list, as the last child of the HUD column: a panel as wide as the
/// column, a thin scroll bar down its right edge when there is more to see,
/// and a small tab in its corner that opens and closes it. The tab shows only
/// while the pointer is over the list (or when the list is closed, so that it
/// can be opened again).
pub(super) fn spawn(column: &mut ChildSpawnerCommands) {
    column
        .spawn((
            Name::new("sidebar"),
            Node {
                width: percent(100.0),
                min_width: px(26.0),
                min_height: px(20.0),
                ..default()
            },
            BackgroundColor(kit::PANEL_FILL),
            Outline::new(px(1.0), px(0.0), kit::PANEL_EDGE),
            SidebarFrame,
            Part,
            BlocksMap,
        ))
        .with_children(|frame| {
            frame
                .spawn((
                    Node {
                        width: percent(100.0),
                        // The HUD column has no height of its own to shrink
                        // the list to, so it is capped by the window instead.
                        max_height: vh(60.0),
                        flex_direction: FlexDirection::Column,
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    ScrollPosition::default(),
                    SidebarPanel,
                    Part,
                    BlocksMap,
                ))
                .observe(on_scroll)
                .with_children(|panel| {
                    panel.spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            // The content keeps its height, so the panel
                            // scrolls instead of squeezing it.
                            flex_shrink: 0.0,
                            padding: UiRect::all(px(6.0)),
                            row_gap: px(1.0),
                            ..default()
                        },
                        SidebarContent,
                        Pickable::IGNORE,
                    ));
                });
            frame
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        right: px(2.0),
                        top: px(3.0),
                        bottom: px(3.0),
                        width: px(3.0),
                        display: Display::None,
                        ..default()
                    },
                    BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.05)),
                    Track,
                    Pickable::IGNORE,
                ))
                .with_children(|track| {
                    track.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(0.0),
                            width: percent(100.0),
                            top: px(0.0),
                            height: px(20.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.4, 0.8, 1.0, 0.45)),
                        Thumb,
                        Pickable::IGNORE,
                    ));
                });
            super::hud::spawn_button_with(
                frame,
                HudButton::List,
                Node {
                    position_type: PositionType::Absolute,
                    top: px(2.0),
                    right: px(9.0),
                    padding: UiRect::axes(px(5.0), px(0.0)),
                    ..default()
                },
            );
        });
}

fn toggle(keys: Res<ButtonInput<KeyCode>>, mut sidebar: ResMut<Sidebar>) {
    if keys.just_pressed(KeyCode::KeyL) {
        sidebar.open = !sidebar.open;
    }
}

/// The colour of a faction's things: red when it is hostile to the player,
/// blue when friendly.
pub(super) fn standing_color(
    campaign: &Campaign,
    faction: &alpha_content::prelude::FactionId,
) -> Color {
    match campaign.band(faction) {
        alpha_campaign::Band::Hostile => DANGER,
        alpha_campaign::Band::Friendly => Color::srgb(0.5, 0.8, 0.95),
        alpha_campaign::Band::Neutral => VALUE,
    }
}

/// Everything the list shows, in order.
fn entries(campaign: &Campaign, db: &ContentDb) -> Vec<Entry> {
    let mut list = Vec::new();
    let here = &campaign.here;
    match here.location {
        Location::Interstellar => {
            list.push(Entry::Header("Star systems".to_owned()));
            for body in &here.system.bodies {
                if let BodyKind::StarSystem(id) = body.kind {
                    list.push(Entry::Item {
                        label: body.name.clone(),
                        tag: String::new(),
                        color: VALUE,
                        go: Go::Select(Target::System(id)),
                    });
                }
            }
            if !campaign.here.fleets.is_empty() {
                fleets(campaign, &mut list);
            }
        }
        Location::System(_) => {
            // Stations, grouped by owner.
            let mut owners: Vec<(String, alpha_content::prelude::FactionId)> = here
                .economy
                .stations
                .iter()
                .map(|station| {
                    let name = db
                        .faction(&station.owner)
                        .map_or_else(|| station.owner.to_string(), |faction| faction.name.clone());
                    (name, station.owner.clone())
                })
                .collect();
            owners.sort();
            owners.dedup();
            for (name, owner) in owners {
                list.push(Entry::Header(format!(
                    "{name}  ({})",
                    super::standing_text(campaign, &owner)
                )));
                let mut stations: Vec<_> = here
                    .system
                    .stations
                    .iter()
                    .filter(|station| here.economy.station(station.id).owner == owner)
                    .collect();
                stations.sort_by(|a, b| a.name.cmp(&b.name));
                for station in stations {
                    let state = here.economy.station(station.id);
                    let tag = if state.abandoned {
                        "abandoned"
                    } else if state.shipyard {
                        "yard"
                    } else {
                        ""
                    };
                    list.push(Entry::Item {
                        label: station.name.clone(),
                        tag: tag.to_owned(),
                        color: if state.abandoned {
                            DIM
                        } else {
                            standing_color(campaign, &owner)
                        },
                        go: Go::Select(Target::Station(station.id)),
                    });
                }
            }
            fleets(campaign, &mut list);
            list.push(Entry::Header("Bodies".to_owned()));
            for body in &here.system.bodies {
                let moon = body.parent.is_some();
                list.push(Entry::Item {
                    label: format!("{}{}", if moon { "  " } else { "" }, body.name),
                    tag: String::new(),
                    color: DIM,
                    go: Go::Look(body.id),
                });
            }
        }
    }
    list
}

/// The fleets of the place, hostile ones first.
fn fleets(campaign: &Campaign, list: &mut Vec<Entry>) {
    let mut fleets: Vec<_> = campaign.here.fleets.iter().collect();
    fleets.sort_by_key(|fleet| {
        (
            !campaign.here.economy.is_hostile(&fleet.faction),
            fleet.name.clone(),
            fleet.id,
        )
    });
    if fleets.is_empty() {
        return;
    }
    list.push(Entry::Header("Fleets".to_owned()));
    for fleet in fleets {
        let role = match fleet.role {
            FleetRole::Trader => "trader",
            FleetRole::Patrol => "patrol",
            FleetRole::Pirate => "pirate",
        };
        list.push(Entry::Item {
            label: fleet.name.clone(),
            tag: role.to_owned(),
            color: standing_color(campaign, &fleet.faction),
            go: Go::Select(Target::Fleet(fleet.id)),
        });
    }
}

/// How far a row is: the distance in units, or the trip in days for a star
/// system on the interstellar map.
fn distance_text(campaign: &Campaign, go: Go) -> String {
    match go {
        Go::Select(Target::System(id)) => campaign
            .trip_days(id)
            .map_or_else(String::new, |days| format!("{days:.1} d")),
        Go::Select(target) => campaign
            .position_of(target)
            .map_or_else(String::new, |(at, _)| {
                format!("{:.0}", at.distance(campaign.fleet.position))
            }),
        Go::Look(id) => {
            let at = campaign.here.system.body_position(id, campaign.day);
            format!("{:.0}", at.distance(campaign.fleet.position))
        }
    }
}

/// Rebuild the rows when what the list shows has changed, and open or close
/// the panel.
fn sync(
    mut commands: Commands,
    campaign: Res<ActiveCampaign>,
    content: Option<Res<GameContent>>,
    mut sidebar: ResMut<Sidebar>,
    mut panel: Query<&mut Node, With<SidebarPanel>>,
    content_node: Query<Entity, With<SidebarContent>>,
) {
    let Some(content) = content else {
        return;
    };
    if let Ok(mut node) = panel.single_mut() {
        let display = if sidebar.open {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    let wanted = entries(&campaign.0, content.db());
    if wanted == sidebar.shown {
        return;
    }
    let Ok(container) = content_node.single() else {
        return;
    };
    commands.entity(container).despawn_children();
    commands.entity(container).with_children(|rows| {
        for (index, entry) in wanted.iter().enumerate() {
            match entry {
                Entry::Header(text) => {
                    rows.spawn((
                        label(text, SMALL, DIM),
                        Node {
                            margin: UiRect::top(px(4.0)),
                            ..default()
                        },
                    ));
                }
                Entry::Item {
                    label: name,
                    tag,
                    color,
                    ..
                } => {
                    rows.spawn((
                        Node {
                            justify_content: JustifyContent::SpaceBetween,
                            column_gap: px(8.0),
                            padding: UiRect::axes(px(4.0), px(1.0)),
                            ..default()
                        },
                        BackgroundColor(Color::NONE),
                        Row(index),
                        Part,
                        BlocksMap,
                    ))
                    .with_children(|row| {
                        let text = if tag.is_empty() {
                            name.clone()
                        } else {
                            format!("{name}  [{tag}]")
                        };
                        row.spawn(label(text, TEXT, *color));
                        row.spawn((label("", SMALL, DIM), Distance(index)));
                    });
                }
            }
        }
    });
    sidebar.shown = wanted;
}

/// Distances, the highlight of the row under the pointer and of the target.
fn update_rows(
    campaign: Res<ActiveCampaign>,
    sidebar: Res<Sidebar>,
    hovered: Res<HoverMap>,
    mut rows: Query<(Entity, &Row, &mut BackgroundColor)>,
    mut distances: Query<(&Distance, &mut Text)>,
) {
    let campaign = &campaign.0;
    for (distance, mut text) in &mut distances {
        if let Some(Entry::Item { go, .. }) = sidebar.shown.get(distance.0) {
            let line = distance_text(campaign, *go);
            if text.0 != line {
                text.0 = line;
            }
        }
    }
    for (entity, row, mut background) in &mut rows {
        let Some(Entry::Item { go, .. }) = sidebar.shown.get(row.0) else {
            continue;
        };
        let under_pointer = hovered
            .values()
            .any(|entities| entities.contains_key(&entity));
        let selected = matches!(go, Go::Select(target) if campaign.fleet.target == Some(*target));
        // Quiet highlights: the list is always on screen.
        let color = match (selected, under_pointer) {
            (true, true) => Color::srgba(0.14, 0.26, 0.38, 0.8),
            (true, false) => Color::srgba(0.1, 0.2, 0.3, 0.7),
            (false, true) => Color::srgba(0.1, 0.16, 0.24, 0.6),
            (false, false) => Color::NONE,
        };
        if background.0 != color {
            background.0 = color;
        }
    }
}

/// The tab, the scroll bar and the width of the frame, which depend on whether
/// the list is open, where the pointer is and how far the list is scrolled.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn chrome(
    sidebar: Res<Sidebar>,
    hovered: Res<HoverMap>,
    parts: Query<(), With<Part>>,
    buttons: Query<&HudButton>,
    panel: Query<(&ScrollPosition, &ComputedNode, &Children), With<SidebarPanel>>,
    sizes: Query<&ComputedNode>,
    mut frame: Query<
        &mut Node,
        (
            With<SidebarFrame>,
            Without<Track>,
            Without<Thumb>,
            Without<HudButton>,
        ),
    >,
    mut track: Query<
        &mut Node,
        (
            With<Track>,
            Without<SidebarFrame>,
            Without<Thumb>,
            Without<HudButton>,
        ),
    >,
    mut thumb: Query<
        &mut Node,
        (
            With<Thumb>,
            Without<SidebarFrame>,
            Without<Track>,
            Without<HudButton>,
        ),
    >,
    mut tab: Query<
        (&HudButton, &mut Visibility, &mut Node),
        (Without<SidebarFrame>, Without<Track>, Without<Thumb>),
    >,
) {
    let over_list = hovered.values().any(|entities| {
        entities.keys().any(|entity| {
            parts.contains(*entity)
                || buttons
                    .get(*entity)
                    .is_ok_and(|button| *button == HudButton::List)
        })
    });
    if let Ok(mut node) = frame.single_mut() {
        let width = if sidebar.open {
            percent(100.0)
        } else {
            Val::Auto
        };
        if node.width != width {
            node.width = width;
        }
    }
    for (button, mut visibility, mut node) in &mut tab {
        if *button != HudButton::List {
            continue;
        }
        // Open, the tab sits in the corner and shows when the pointer is over
        // the list; closed, it is all there is, at the left.
        let (left, right, shown) = if sidebar.open {
            (Val::Auto, px(9.0), over_list)
        } else {
            (px(6.0), Val::Auto, true)
        };
        node.left = left;
        node.right = right;
        let wanted = if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != wanted {
            *visibility = wanted;
        }
    }
    let Ok((position, node, children)) = panel.single() else {
        return;
    };
    let content = children
        .first()
        .and_then(|child| sizes.get(*child).ok())
        .map_or(0.0, |content| {
            content.size().y * content.inverse_scale_factor()
        });
    let visible = node.size().y * node.inverse_scale_factor();
    let scrolls = sidebar.open && content > visible + 1.0;
    if let Ok(mut node) = track.single_mut() {
        let display = if scrolls {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if let (true, Ok(mut node)) = (scrolls, thumb.single_mut()) {
        let room = (visible - 6.0).max(1.0);
        let length = (room * visible / content).clamp(14.0, room);
        let along = (position.y / (content - visible)).clamp(0.0, 1.0);
        node.height = px(length);
        node.top = px((room - length) * along);
    }
}

fn on_row_click(
    click: On<PointerClick>,
    rows: Query<&Row>,
    sidebar: Res<Sidebar>,
    mut campaign: Option<ResMut<ActiveCampaign>>,
    mut view: ResMut<MapView>,
) {
    let Ok(row) = rows.get(click.event_target()) else {
        return;
    };
    let (Some(campaign), Some(Entry::Item { go, .. })) =
        (campaign.as_mut(), sidebar.shown.get(row.0))
    else {
        return;
    };
    match *go {
        Go::Select(target) => campaign.0.select(target),
        Go::Look(id) => {
            let at = campaign.0.here.system.body_position(id, campaign.0.day);
            view.focus_on(at.as_vec2());
        }
    }
}

/// The wheel scrolls the list instead of zooming the map.
fn on_scroll(
    scroll: On<PointerScroll>,
    mut panel: Query<(&mut ScrollPosition, &ComputedNode, &Children), With<SidebarPanel>>,
    sizes: Query<&ComputedNode>,
) {
    let Ok((mut position, node, children)) = panel.single_mut() else {
        return;
    };
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.y,
        MouseScrollUnit::Pixel => scroll.y / 40.0,
    };
    let content = children
        .first()
        .and_then(|child| sizes.get(*child).ok())
        .map_or(0.0, |content| {
            content.size().y * content.inverse_scale_factor()
        });
    let visible = node.size().y * node.inverse_scale_factor();
    let most = (content - visible).max(0.0);
    position.y = (position.y - lines * LINE_PX).clamp(0.0, most);
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_content::load_mods;
    use std::path::Path;

    fn setup() -> (Campaign, ContentDb) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let db = load_mods(&root).db;
        (Campaign::new_galaxy(&db, 11).unwrap(), db)
    }

    #[test]
    fn a_system_lists_every_station_once_and_every_fleet_and_body() {
        let (campaign, db) = setup();
        let list = entries(&campaign, &db);
        let count = |wanted: fn(&Go) -> bool| {
            list.iter()
                .filter(|entry| matches!(entry, Entry::Item { go, .. } if wanted(go)))
                .count()
        };
        let stations = count(|go| matches!(go, Go::Select(Target::Station(_))));
        assert_eq!(stations, campaign.here.system.stations.len());
        let fleets = count(|go| matches!(go, Go::Select(Target::Fleet(_))));
        assert_eq!(fleets, campaign.here.fleets.len());
        let bodies = count(|go| matches!(go, Go::Look(_)));
        assert_eq!(bodies, campaign.here.system.bodies.len());
        // Stations come under a header naming their owner.
        assert!(matches!(list.first(), Some(Entry::Header(_))));
        // The list only changes when its content does.
        assert_eq!(list, entries(&campaign, &db));
    }

    #[test]
    fn the_interstellar_map_lists_the_star_systems_with_trip_days() {
        let (mut campaign, db) = setup();
        campaign.fleet.position =
            bevy::math::DVec2::new(campaign.here.system.edge_radius * 1.05, 0.0);
        campaign.jump().unwrap();
        let list = entries(&campaign, &db);
        let systems: Vec<_> = list
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item {
                    go: Go::Select(Target::System(id)),
                    ..
                } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(systems.len(), campaign.here.system.bodies.len());
        let days = distance_text(&campaign, Go::Select(Target::System(systems[1])));
        assert!(days.ends_with(" d"), "{days}");
    }
}
