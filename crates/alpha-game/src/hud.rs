//! HUD, boot screen, pause overlay and outcome screens.
//!
//! The HUD is rebuilt on entering combat and despawned on leaving it. Text is
//! the default Bevy font (the `default_font` feature is on), so no font asset
//! has to be shipped for the prototype.

use bevy::prelude::*;
use bevy::text::FontSize;

use crate::content::GameContent;
use crate::fleet::{FleetCommand, Tactical};
use crate::flight::AutoStabilize;
use crate::ship::{AiPilot, Health, PlayerShip, ShipBody, ShipInfo, ShipSystems, Team};
use crate::state::{AppState, Paused};

/// Kept in one place so the HUD and `docs/DESIGN.md` cannot drift apart too far.
pub const HINTS: &str = "Mouse aim | W/S throttle | A/D strafe | Shift boost | LMB/Space fire\n\
Z stabilize | Tab tactical | Esc pause | R restart | F5 reload mods";

const TACTICAL_HELP: &str = "LMB attack target | RMB rally point\n\
H hold | G engage nearest | Y retreat\n\
Tab / Esc close";

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::Combat), setup_hud)
            .add_systems(
                Update,
                (update_hud, toggle_pause_overlay, update_tactical)
                    .run_if(in_state(AppState::Combat)),
            )
            .add_systems(OnEnter(AppState::Boot), setup_boot_screen)
            .add_systems(Update, update_boot_status.run_if(in_state(AppState::Boot)))
            .add_systems(OnEnter(AppState::Dead), setup_dead_screen)
            .add_systems(OnEnter(AppState::Victory), setup_victory_screen);
    }
}

#[derive(Component)]
struct HudTitle;
#[derive(Component)]
struct SpeedText;
#[derive(Component)]
struct HullText;
#[derive(Component)]
struct SystemsText;
#[derive(Component)]
struct HullFill;
#[derive(Component)]
struct ContentText;
#[derive(Component)]
struct PauseOverlay;
#[derive(Component)]
struct HudBottom;
#[derive(Component)]
struct TacticalOverlay;
#[derive(Component)]
struct TacticalText;
#[derive(Component)]
struct BootStatus;

fn font(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..default()
    }
}

fn label(text: impl Into<String>, size: f32, color: Color) -> (Text, TextFont, TextColor) {
    (Text::new(text), font(size), TextColor(color))
}

fn setup_hud(mut commands: Commands) {
    commands
        .spawn((
            Name::new("hud"),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.0),
                height: percent(100.0),
                padding: UiRect::all(px(16.0)),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            },
            DespawnOnExit(AppState::Combat),
        ))
        .with_children(|root| {
            root.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(4.0),
                ..default()
            })
            .with_children(|top| {
                top.spawn((label("", 22.0, Color::srgb(0.8, 0.95, 1.0)), HudTitle));
                top.spawn((label("", 15.0, Color::srgb(0.6, 0.75, 0.85)), SpeedText));
                top.spawn((
                    Node {
                        width: px(240.0),
                        height: px(12.0),
                        margin: UiRect::vertical(px(4.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.05, 0.09, 0.14, 0.9)),
                ))
                .with_children(|bar| {
                    bar.spawn((
                        Node {
                            width: percent(100.0),
                            height: percent(100.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.35, 0.9, 0.6)),
                        HullFill,
                    ));
                });
                top.spawn((label("", 15.0, Color::srgb(0.85, 0.9, 0.95)), HullText));
                top.spawn((label("", 13.0, Color::srgb(0.55, 0.65, 0.75)), SystemsText));
            });

            root.spawn((
                Node {
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::FlexEnd,
                    column_gap: px(16.0),
                    ..default()
                },
                HudBottom,
            ))
            .with_children(|bottom| {
                bottom.spawn((label(HINTS, 14.0, Color::srgb(0.45, 0.55, 0.65)),));
                bottom.spawn((label("", 13.0, Color::srgb(0.35, 0.45, 0.55)), ContentText));
            });

            root.spawn((
                Name::new("pause overlay"),
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.0),
                    height: percent(100.0),
                    left: px(0.0),
                    top: px(0.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    display: Display::None,
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
                PauseOverlay,
            ))
            .with_children(|overlay| {
                overlay.spawn((
                    label("PAUSED", 48.0, Color::srgb(0.9, 0.95, 1.0)),
                    TextLayout::justify(Justify::Center),
                ));
            });

            root.spawn((
                Name::new("tactical overlay"),
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.0),
                    height: percent(100.0),
                    left: px(0.0),
                    top: px(0.0),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    padding: UiRect::all(px(28.0)),
                    display: Display::None,
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.02, 0.05, 0.55)),
                TacticalOverlay,
            ))
            .with_children(|overlay| {
                overlay
                    .spawn(Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(6.0),
                        ..default()
                    })
                    .with_children(|top| {
                        top.spawn((
                            label("TACTICAL VIEW", 38.0, Color::srgb(0.6, 0.9, 1.0)),
                            TextLayout::justify(Justify::Center),
                        ));
                        top.spawn((
                            label("", 18.0, Color::srgb(0.8, 0.9, 1.0)),
                            TextLayout::justify(Justify::Center),
                            TacticalText,
                        ));
                    });
                overlay.spawn((
                    label(TACTICAL_HELP, 15.0, Color::srgb(0.55, 0.7, 0.8)),
                    TextLayout::justify(Justify::Center),
                ));
            });
        });
}

#[allow(clippy::type_complexity)]
fn update_hud(
    content: Option<Res<GameContent>>,
    assist: Res<AutoStabilize>,
    player: Query<(&ShipBody, &Health, &ShipInfo, &ShipSystems), With<PlayerShip>>,
    mut texts: Query<(
        &mut Text,
        Option<&HudTitle>,
        Option<&SpeedText>,
        Option<&HullText>,
        Option<&SystemsText>,
        Option<&ContentText>,
    )>,
    mut hull_fill: Query<(&mut Node, &mut BackgroundColor), With<HullFill>>,
) {
    let Ok((body, health, info, systems)) = player.single() else {
        return;
    };

    let scenario = content
        .as_ref()
        .and_then(|content| content.db().default_scenario())
        .map(|scenario| scenario.name.as_str())
        .unwrap_or("Combat");

    for (mut text, title, speed, hull_text, systems_text, content_text) in &mut texts {
        if title.is_some() {
            text.0 = format!("{} - {}", scenario.to_uppercase(), info.name);
        } else if speed.is_some() {
            text.0 = format!(
                "{} | {:.0} u/s | STAB {}",
                info.class,
                body.state.speed(),
                if assist.0 { "ON" } else { "OFF" }
            );
        } else if hull_text.is_some() {
            text.0 = format!("HULL {:.0} / {:.0}", health.hull.current, health.hull.max);
        } else if systems_text.is_some() {
            let current: f32 = systems.modules.iter().map(|module| module.health).sum();
            let max: f32 = systems.modules.iter().map(|module| module.max_health).sum();
            let destroyed = systems.destroyed_names();
            let mut message = format!(
                "SYS {}/{} ({:.0}%)",
                systems.operational(),
                systems.total(),
                if max > 0.0 {
                    100.0 * current / max
                } else {
                    0.0
                }
            );
            if !destroyed.is_empty() {
                message.push_str(" | LOST: ");
                message.push_str(&destroyed.join(", "));
            }
            text.0 = message;
        } else if content_text.is_some()
            && let Some(content) = content.as_ref()
        {
            let stats = content.db().stats();
            text.0 = format!(
                "{} mod(s) | {} ships | {} scenarios",
                stats.mods, stats.ships, stats.scenarios
            );
        }
    }

    let fraction = health.hull.fraction();
    if let Ok((mut node, mut color)) = hull_fill.single_mut() {
        node.width = percent(fraction * 100.0);
        let tint = if fraction > 0.6 {
            Color::srgb(0.35, 0.9, 0.6)
        } else if fraction > 0.25 {
            Color::srgb(0.95, 0.75, 0.3)
        } else {
            Color::srgb(0.95, 0.3, 0.3)
        };
        if color.0 != tint {
            color.0 = tint;
        }
    }
}

fn update_tactical(
    tactical: Res<Tactical>,
    command: Res<FleetCommand>,
    allies: Query<(&Team, Option<&PlayerShip>), With<AiPilot>>,
    mut overlay: Query<&mut Node, (With<TacticalOverlay>, Without<HudBottom>)>,
    mut bottom: Query<&mut Node, (With<HudBottom>, Without<TacticalOverlay>)>,
    mut text: Query<&mut Text, With<TacticalText>>,
) {
    let overlay_display = if tactical.active {
        Display::Flex
    } else {
        Display::None
    };
    if let Ok(mut node) = overlay.single_mut()
        && node.display != overlay_display
    {
        node.display = overlay_display;
    }
    // The main HUD hints sit under the tactical help text; hide them.
    let bottom_display = if tactical.active {
        Display::None
    } else {
        Display::Flex
    };
    if let Ok(mut node) = bottom.single_mut()
        && node.display != bottom_display
    {
        node.display = bottom_display;
    }
    if let Ok(mut text) = text.single_mut() {
        let order = command.order.label().to_uppercase();
        let allies = allies
            .iter()
            .filter(|(team, player)| **team == Team::Player && player.is_none())
            .count();
        text.0 = format!("ORDER: {order}   |   ALLIES: {allies}");
    }
}

fn toggle_pause_overlay(paused: Res<Paused>, mut overlay: Query<&mut Node, With<PauseOverlay>>) {
    let Ok(mut node) = overlay.single_mut() else {
        return;
    };
    let display = if paused.0 {
        Display::Flex
    } else {
        Display::None
    };
    if node.display != display {
        node.display = display;
    }
}

fn setup_boot_screen(mut commands: Commands) {
    commands
        .spawn((
            Name::new("boot screen"),
            Node {
                width: percent(100.0),
                height: percent(100.0),
                padding: UiRect::all(px(32.0)),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: px(12.0),
                ..default()
            },
            DespawnOnExit(AppState::Boot),
        ))
        .with_children(|root| {
            root.spawn((label("PROJECT ALPHA", 42.0, Color::srgb(0.7, 0.9, 1.0)),));
            root.spawn((
                label("Loading content...", 16.0, Color::srgb(0.6, 0.7, 0.8)),
                TextLayout::justify(Justify::Center),
                BootStatus,
            ));
        });
}

fn update_boot_status(
    content: Option<Res<GameContent>>,
    mut status: Query<&mut Text, With<BootStatus>>,
) {
    let Ok(mut text) = status.single_mut() else {
        return;
    };
    let Some(content) = content else {
        text.0 = "Loading content...".into();
        return;
    };

    let mut message = String::new();
    message.push_str(&format!("mods: {}\n", content.root.display()));
    message.push_str(&format!("{}\n\n", content.report.summary()));
    if content.report.has_errors() {
        message.push_str("Content errors:\n");
        for error in content.report.errors.iter().take(8) {
            message.push_str(&format!("- {error}\n"));
        }
        if content.report.errors.len() > 8 {
            message.push_str(&format!(
                "... and {} more (see the log)\n",
                content.report.errors.len() - 8
            ));
        }
        message.push_str("\nFix the data, then press F5 to retry.");
    } else {
        message.push_str("Nothing playable loaded. Check the log, then press F5.");
    }
    text.0 = message;
}

fn setup_dead_screen(mut commands: Commands) {
    setup_outcome_screen(
        &mut commands,
        AppState::Dead,
        "HULL BREACH",
        Color::srgb(1.0, 0.4, 0.35),
        "R to restart | F5 to reload mods",
    );
}

fn setup_victory_screen(mut commands: Commands) {
    setup_outcome_screen(
        &mut commands,
        AppState::Victory,
        "AREA CLEAR",
        Color::srgb(0.5, 1.0, 0.7),
        "R to restart | F5 to reload mods",
    );
}

fn setup_outcome_screen(
    commands: &mut Commands,
    state: AppState,
    title: &str,
    color: Color,
    subtitle: &str,
) {
    commands
        .spawn((
            Name::new(format!("{state:?} overlay")),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.0),
                height: percent(100.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: px(14.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
            DespawnOnExit(state),
        ))
        .with_children(|root| {
            root.spawn((
                label(title, 52.0, color),
                TextLayout::justify(Justify::Center),
            ));
            root.spawn((
                label(subtitle, 16.0, Color::srgb(0.7, 0.8, 0.9)),
                TextLayout::justify(Justify::Center),
            ));
        });
}
