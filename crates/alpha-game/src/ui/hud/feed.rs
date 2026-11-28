//! The combat event feed, bottom right.
//!
//! Events are found by comparing each ship's state with the last frame
//! (modules offline or back online, shield collapse and recovery, ships gone)
//! plus fleet order changes, so the simulation systems need no hooks. Module and
//! shield events are reported for the player's side and the selected target;
//! every destroyed ship is reported.

use std::collections::{BTreeMap, VecDeque};

use alpha_sim::shield::ShieldStatus;
use bevy::prelude::*;

use super::label;
use crate::ship::fleet::FleetCommand;
use crate::ship::{Health, PlayerShip, SelectedTarget, ShipInfo, ShipSystems, Team};

const ROWS: usize = 7;
/// Seconds an entry stays fully visible, then how long it takes to fade.
const HOLD: f32 = 8.0;
const FADE: f32 = 2.0;

const BAD: Color = super::ACCENT;
const GOOD: Color = super::MUTED;
const NEUTRAL: Color = super::MUTED_DIM;

#[derive(Resource, Default)]
pub(super) struct CombatFeed {
    entries: VecDeque<Entry>,
    seen: BTreeMap<Entity, Seen>,
    order: Option<&'static str>,
}

struct Entry {
    text: String,
    color: Color,
    age: f32,
}

/// What the feed last saw of one ship.
struct Seen {
    name: String,
    team: Team,
    offline: Vec<bool>,
    shield: Option<ShieldStatus>,
}

impl CombatFeed {
    fn push(&mut self, text: String, color: Color) {
        self.entries.push_back(Entry {
            text,
            color,
            age: 0.0,
        });
        while self.entries.len() > ROWS {
            self.entries.pop_front();
        }
    }
}

#[derive(Component)]
pub(super) struct FeedRow(usize);

pub(super) fn reset_feed(mut feed: ResMut<CombatFeed>) {
    *feed = CombatFeed::default();
}

pub(super) fn spawn_feed(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::FlexEnd,
            row_gap: px(2.0),
            ..default()
        })
        .with_children(|column| {
            for index in 0..ROWS {
                column.spawn((label("", 10.5, NEUTRAL), FeedRow(index)));
            }
        });
}

/// Colour for something that happened to a ship of `team`: losses are bad on
/// the player's side and good on the hostile side, recoveries the reverse.
fn tone(team: Team, loss: bool) -> Color {
    match (team, loss) {
        (Team::Player, true) | (Team::Hostile, false) => BAD,
        (Team::Player, false) | (Team::Hostile, true) => GOOD,
    }
}

#[allow(clippy::type_complexity)]
pub(super) fn track_events(
    time: Res<Time<Real>>,
    command: Res<FleetCommand>,
    mut feed: ResMut<CombatFeed>,
    mut left: MessageReader<crate::ship::ShipLeft>,
    player: Query<&SelectedTarget, With<PlayerShip>>,
    ships: Query<(Entity, &ShipInfo, &Team, &ShipSystems, &Health)>,
) {
    let dt = time.delta_secs();
    for entry in &mut feed.entries {
        entry.age += dt;
    }
    while feed
        .entries
        .front()
        .is_some_and(|entry| entry.age > HOLD + FADE)
    {
        feed.entries.pop_front();
    }

    let order = command.order.label();
    if feed.order.is_some_and(|previous| previous != order) {
        feed.push(format!("Fleet order: {order}"), NEUTRAL);
    }
    feed.order = Some(order);

    let target = player.single().ok().and_then(|selected| selected.entity);
    let mut alive = Vec::new();
    for (entity, info, team, systems, health) in &ships {
        alive.push(entity);
        let offline: Vec<bool> = systems
            .modules
            .iter()
            .map(|module| !module.operational)
            .collect();
        let shield = health
            .shield
            .as_ref()
            .filter(|shield| shield.present())
            .map(|shield| shield.status);
        let Some(seen) = feed.seen.get_mut(&entity) else {
            feed.seen.insert(
                entity,
                Seen {
                    name: info.name.clone(),
                    team: *team,
                    offline,
                    shield,
                },
            );
            continue;
        };

        let relevant = *team == Team::Player || target == Some(entity);
        let mut events = Vec::new();
        if relevant {
            for ((module, was), now) in systems.modules.iter().zip(&seen.offline).zip(&offline) {
                if was != now {
                    let state = if *now { "offline" } else { "back online" };
                    events.push((
                        format!("{}: {} {state}", info.name, module.module.name),
                        tone(*team, *now),
                    ));
                }
            }
            match (seen.shield, shield) {
                (Some(previous), Some(ShieldStatus::Overloaded)) if !previous.is_breached() => {
                    events.push((
                        format!("{}: shield collapsed", info.name),
                        tone(*team, true),
                    ));
                }
                (Some(previous), Some(ShieldStatus::Up)) if previous.is_breached() => {
                    events.push((
                        format!("{}: shield restored", info.name),
                        tone(*team, false),
                    ));
                }
                _ => {}
            }
        }
        seen.offline = offline;
        seen.shield = shield;
        for (text, color) in events {
            feed.push(text, color);
        }
    }

    for crate::ship::ShipLeft(entity) in left.read() {
        if let Some(seen) = feed.seen.remove(entity) {
            feed.push(format!("{} left the fight", seen.name), NEUTRAL);
        }
    }
    let gone: Vec<Entity> = feed
        .seen
        .keys()
        .copied()
        .filter(|entity| !alive.contains(entity))
        .collect();
    for entity in gone {
        if let Some(seen) = feed.seen.remove(&entity) {
            feed.push(format!("{} destroyed", seen.name), tone(seen.team, true));
        }
    }
}

pub(super) fn update_feed_rows(
    feed: Res<CombatFeed>,
    mut rows: Query<(&FeedRow, &mut Text, &mut TextColor)>,
) {
    // Newest entry on the bottom row.
    let offset = ROWS - feed.entries.len();
    for (row, mut text, mut color) in &mut rows {
        let Some(entry) = row
            .0
            .checked_sub(offset)
            .and_then(|index| feed.entries.get(index))
        else {
            if !text.0.is_empty() {
                text.0.clear();
            }
            continue;
        };
        if text.0 != entry.text {
            text.0.clone_from(&entry.text);
        }
        let alpha = 1.0 - ((entry.age - HOLD) / FADE).clamp(0.0, 1.0);
        color.0 = entry.color.with_alpha(alpha);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::ModuleRuntime;
    use alpha_sim::damage::{ShipHealth, Structure};

    #[test]
    fn module_loss_and_destruction_reach_the_feed() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<CombatFeed>()
            .init_resource::<FleetCommand>()
            .add_message::<crate::ship::ShipLeft>()
            .add_systems(Update, track_events);

        let module: ModuleRuntime = crate::ship::tests::module("nose", Vec2::ZERO, 10.0);
        let ally = app
            .world_mut()
            .spawn((
                ShipInfo {
                    name: "Wayfarer".into(),
                    length: 20.0,
                },
                Team::Player,
                ShipSystems {
                    modules: vec![module],
                    ..ShipSystems::default()
                },
                Health(ShipHealth::new(Structure::new(100.0), Vec::new())),
            ))
            .id();
        app.update();

        app.world_mut()
            .get_mut::<ShipSystems>(ally)
            .unwrap()
            .damage_module(0, 10.0);
        app.update();
        app.world_mut().despawn(ally);
        app.update();

        let feed = app.world().resource::<CombatFeed>();
        let texts: Vec<&str> = feed
            .entries
            .iter()
            .map(|entry| entry.text.as_str())
            .collect();
        assert_eq!(texts, vec!["Wayfarer: nose offline", "Wayfarer destroyed"]);

        // A ship that leaves the fight is not reported destroyed.
        let spare = app
            .world_mut()
            .spawn((
                ShipInfo {
                    name: "Spare".into(),
                    length: 20.0,
                },
                Team::Player,
                ShipSystems::default(),
                Health(ShipHealth::new(Structure::new(100.0), Vec::new())),
            ))
            .id();
        app.update();
        app.world_mut().write_message(crate::ship::ShipLeft(spare));
        app.world_mut().despawn(spare);
        app.update();
        let feed = app.world().resource::<CombatFeed>();
        let last = feed.entries.back().map(|entry| entry.text.as_str());
        assert_eq!(last, Some("Spare left the fight"));
    }
}
