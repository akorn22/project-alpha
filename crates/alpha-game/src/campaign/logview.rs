//! The log panel: everything that has happened, newest at the bottom, with a
//! filter per kind. Bottom right; the header collapses it. An entry that is
//! about a station, fleet or star system here takes the player to it when
//! clicked.

use alpha_campaign::{Campaign, Location, LogEntry, LogKind, Subject, Target};
use bevy::input::mouse::MouseScrollUnit;
use bevy::prelude::*;

use super::ActiveCampaign;
use super::hud::{BlocksMap, SMALL};
use crate::render::style::DANGER;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, GOOD, label};

const WIDTH: f32 = 340.0;
const BODY_HEIGHT: f32 = 190.0;
/// Entries shown at most, newest.
const SHOWN: usize = 80;
const LINE_PX: f32 = 28.0;

#[derive(Resource)]
pub(super) struct LogView {
    open: bool,
    /// Kinds the player has switched off, by their place in [`LogKind::ALL`].
    hidden: [bool; 4],
    /// What the panel shows now; it is rebuilt when this changes.
    shown: Vec<LogEntry>,
    /// Stay at the newest entry, until the player scrolls up.
    follow: bool,
}

impl Default for LogView {
    fn default() -> Self {
        Self {
            open: true,
            hidden: [false; 4],
            shown: Vec::new(),
            follow: true,
        }
    }
}

#[derive(Component)]
struct LogPanel;

#[derive(Component)]
struct LogBody;

#[derive(Component)]
struct LogRows;

/// A row, by its index in [`LogView::shown`].
#[derive(Component)]
struct LogRow(usize);

/// The text of a button, coloured by whether it is on.
#[derive(Component)]
struct ButtonText(LogButton);

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum LogButton {
    Collapse,
    Filter(usize),
}

pub(super) struct LogViewPlugin;

impl Plugin for LogViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LogView>()
            .add_observer(on_click)
            .add_systems(OnEnter(AppState::Campaign), spawn.after(super::start))
            .add_systems(
                Update,
                (sync, follow)
                    .chain()
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            );
    }
}

fn kind_color(kind: LogKind) -> Color {
    match kind {
        LogKind::Contract => Color::srgb(0.6, 0.85, 1.0),
        LogKind::Combat => DANGER,
        LogKind::Trade => GOOD,
        LogKind::World => DIM,
    }
}

fn spawn(mut commands: Commands) {
    let (mut node, background, outline) = super::hud::panel();
    node.position_type = PositionType::Absolute;
    node.right = px(14.0);
    node.bottom = px(14.0);
    node.width = px(WIDTH);
    node.row_gap = px(4.0);
    commands
        .spawn((
            Name::new("log"),
            node,
            background,
            outline,
            LogPanel,
            BlocksMap,
            DespawnOnExit(AppState::Campaign),
        ))
        .with_children(|panel| {
            panel
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        max_height: px(BODY_HEIGHT),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    ScrollPosition::default(),
                    LogBody,
                    BlocksMap,
                ))
                .observe(on_scroll)
                .with_children(|body| {
                    body.spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: px(2.0),
                            width: percent(100.0),
                            // Keeps its height, so the body scrolls.
                            flex_shrink: 0.0,
                            ..default()
                        },
                        LogRows,
                        Pickable::IGNORE,
                    ));
                });
            panel
                .spawn((
                    Node {
                        column_gap: px(4.0),
                        justify_content: JustifyContent::FlexEnd,
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|header| {
                    button(header, LogButton::Collapse);
                    for index in 0..LogKind::ALL.len() {
                        button(header, LogButton::Filter(index));
                    }
                });
        });
}

fn button(row: &mut ChildSpawnerCommands, which: LogButton) {
    let text = match which {
        LogButton::Collapse => "Log".to_owned(),
        LogButton::Filter(index) => LogKind::ALL[index].label().to_owned(),
    };
    row.spawn((
        Node {
            padding: UiRect::axes(px(6.0), px(2.0)),
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(kit::toggle_background(false)),
        Outline::new(px(1.0), px(0.0), kit::toggle_outline(false)),
        which,
        BlocksMap,
    ))
    .with_children(|node| {
        node.spawn((
            label(text, SMALL, kit::toggle_text(false)),
            ButtonText(which),
        ));
    });
}

/// The row text: when it happened and what.
fn entry_text(entry: &LogEntry) -> String {
    let day = entry.day.floor();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (day_number, hour) = (day as u64, ((entry.day - day) * 24.0).floor() as u32);
    let times = if entry.count > 1 {
        format!("  x{}", entry.count)
    } else {
        String::new()
    };
    let more = if entry.subject.is_some() { "  >" } else { "" };
    format!("D{day_number} {hour:02}:00  {}{times}{more}", entry.text)
}

/// Rebuild the rows when the log or the filters changed, and open or close the
/// body.
#[allow(clippy::too_many_arguments)]
fn sync(
    mut commands: Commands,
    campaign: Res<ActiveCampaign>,
    mut view: ResMut<LogView>,
    mut body: Query<&mut Node, (With<LogBody>, Without<LogPanel>)>,
    mut panel: Query<&mut Node, (With<LogPanel>, Without<LogBody>)>,
    rows: Query<Entity, With<LogRows>>,
    mut buttons: Query<(&LogButton, &mut BackgroundColor, &mut Outline)>,
    mut texts: Query<(&ButtonText, &mut TextColor)>,
) {
    if let Ok(mut node) = body.single_mut() {
        let display = if view.open {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    // Closed, the panel is just its header.
    if let Ok(mut node) = panel.single_mut() {
        let width = if view.open { px(WIDTH) } else { Val::Auto };
        if node.width != width {
            node.width = width;
        }
    }
    for (button, mut background, mut outline) in &mut buttons {
        let lit = match *button {
            LogButton::Collapse => view.open,
            LogButton::Filter(index) => !view.hidden[index],
        };
        background.0 = kit::toggle_background(lit);
        outline.color = kit::toggle_outline(lit);
    }
    for (text, mut color) in &mut texts {
        let lit = match text.0 {
            LogButton::Collapse => view.open,
            LogButton::Filter(index) => !view.hidden[index],
        };
        color.0 = kit::toggle_text(lit);
    }
    let visible = |entry: &&LogEntry| {
        let index = LogKind::ALL.iter().position(|kind| *kind == entry.kind);
        index.is_none_or(|index| !view.hidden[index])
    };
    let mut wanted: Vec<LogEntry> = campaign
        .0
        .log_entries()
        .iter()
        .filter(visible)
        .cloned()
        .collect();
    let skip = wanted.len().saturating_sub(SHOWN);
    wanted.drain(..skip);
    if wanted == view.shown {
        return;
    }
    let Ok(container) = rows.single() else {
        return;
    };
    commands.entity(container).despawn_children();
    commands.entity(container).with_children(|parent| {
        for (index, entry) in wanted.iter().enumerate() {
            parent
                .spawn((
                    Node {
                        width: percent(100.0),
                        padding: UiRect::axes(px(3.0), px(1.0)),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                    LogRow(index),
                    BlocksMap,
                ))
                .with_children(|row| {
                    row.spawn(label(
                        entry_text(entry),
                        SMALL + 0.5,
                        kind_color(entry.kind),
                    ));
                });
        }
    });
    view.shown = wanted;
}

/// Keep the newest entry in view while the player has not scrolled away.
fn follow(
    view: Res<LogView>,
    mut body: Query<(&mut ScrollPosition, &ComputedNode, &Children), With<LogBody>>,
    sizes: Query<&ComputedNode>,
) {
    if !view.follow {
        return;
    }
    let Ok((mut position, node, children)) = body.single_mut() else {
        return;
    };
    let most = max_scroll(node, children, &sizes);
    if (position.y - most).abs() > 0.5 {
        position.y = most;
    }
}

fn max_scroll(node: &ComputedNode, children: &Children, sizes: &Query<&ComputedNode>) -> f32 {
    let content = children
        .first()
        .and_then(|child| sizes.get(*child).ok())
        .map_or(0.0, |content| {
            content.size().y * content.inverse_scale_factor()
        });
    let visible = node.size().y * node.inverse_scale_factor();
    (content - visible).max(0.0)
}

fn on_scroll(
    scroll: On<PointerScroll>,
    mut view: ResMut<LogView>,
    mut body: Query<(&mut ScrollPosition, &ComputedNode, &Children), With<LogBody>>,
    sizes: Query<&ComputedNode>,
) {
    let Ok((mut position, node, children)) = body.single_mut() else {
        return;
    };
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.y,
        MouseScrollUnit::Pixel => scroll.y / 40.0,
    };
    let most = max_scroll(node, children, &sizes);
    position.y = (position.y - lines * LINE_PX).clamp(0.0, most);
    // Scrolling to the bottom picks up new entries again.
    view.follow = position.y >= most - 1.0;
}

/// What a click on an entry selects, if what it is about is here.
fn subject_target(campaign: &Campaign, subject: Subject) -> Option<Target> {
    match subject {
        Subject::Station { system, id } if system == campaign.location() => {
            Some(Target::Station(id))
        }
        Subject::Fleet(id) if campaign.here.fleets.iter().any(|fleet| fleet.id == id) => {
            Some(Target::Fleet(id))
        }
        Subject::System(id) if campaign.location() == Location::Interstellar => {
            Some(Target::System(id))
        }
        _ => None,
    }
}

fn on_click(
    click: On<PointerClick>,
    buttons: Query<&LogButton>,
    rows: Query<&LogRow>,
    mut view: ResMut<LogView>,
    mut campaign: Option<ResMut<ActiveCampaign>>,
) {
    let entity = click.event_target();
    if let Ok(button) = buttons.get(entity) {
        match *button {
            LogButton::Collapse => view.open = !view.open,
            LogButton::Filter(index) => view.hidden[index] = !view.hidden[index],
        }
        view.follow = true;
        return;
    }
    let (Ok(row), Some(campaign)) = (rows.get(entity), campaign.as_mut()) else {
        return;
    };
    let Some(subject) = view.shown.get(row.0).and_then(|entry| entry.subject) else {
        return;
    };
    if let Some(target) = subject_target(&campaign.0, subject) {
        campaign.0.select(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_campaign::StationId;
    use alpha_content::load_mods;
    use std::path::Path;

    #[test]
    fn an_entry_shows_its_date_and_clicks_through_only_to_what_is_here() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        let db = load_mods(&root).db;
        let campaign = Campaign::new_galaxy(&db, 11).unwrap();
        let entry = LogEntry {
            day: 12.5,
            kind: LogKind::World,
            text: "Something.".to_owned(),
            subject: Some(Subject::System(alpha_campaign::SystemId(1))),
            count: 1,
        };
        assert_eq!(entry_text(&entry), "D12 12:00  Something.  >");
        let twice = LogEntry {
            count: 3,
            ..entry.clone()
        };
        assert_eq!(entry_text(&twice), "D12 12:00  Something.  x3  >");
        let here = campaign.location();
        assert_eq!(
            subject_target(
                &campaign,
                Subject::Station {
                    system: here,
                    id: StationId(0)
                }
            ),
            Some(Target::Station(StationId(0)))
        );
        // A station of another system, and a star system from inside a system.
        assert_eq!(
            subject_target(
                &campaign,
                Subject::Station {
                    system: Location::Interstellar,
                    id: StationId(0)
                }
            ),
            None
        );
        assert_eq!(
            subject_target(&campaign, Subject::System(alpha_campaign::SystemId(1))),
            None
        );
    }
}
