//! HUD, boot screen, pause overlay and outcome screens.
//!
//! The HUD is rebuilt on entering combat and despawned on leaving it. Text is
//! the default Bevy font (the `default_font` feature is on), so no font asset
//! has to be shipped for the prototype.

use bevy::prelude::*;
use bevy::text::FontSize;
use std::fmt::Write as _;

use crate::content::GameContent;
use crate::fleet::{FleetCommand, Tactical};
use crate::flight::AutoStabilize;
use alpha_sim::shield::ShieldStatus;

use crate::ship::{AiPilot, Health, PlayerShip, ShipBody, ShipEnergy, ShipInfo, ShipSystems, Team};
use crate::state::{AppState, Paused};

/// Kept in one place so the HUD and `docs/DESIGN.md` cannot drift apart too far.
pub const HINTS: &str = "Mouse aim | W/S throttle | A/D strafe | Shift boost | LMB/Space fire\n\
1-5 groups | F alpha | X shields | Z stabilize | Tab tactical | Esc pause | R restart | F5 reload";

const TACTICAL_HELP: &str = "LMB attack target | RMB rally point\n\
H hold | G engage nearest | Y retreat\n\
Tab / Esc close";

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::Combat), setup_hud)
            .add_systems(
                Update,
                (
                    update_hud,
                    update_group_hud,
                    toggle_pause_overlay,
                    update_tactical,
                )
                    .run_if(in_state(AppState::Combat)),
            )
            .add_systems(OnEnter(AppState::Boot), setup_boot_screen)
            .add_systems(Update, update_boot_status.run_if(in_state(AppState::Boot)));
    }
}

#[derive(Component)]
struct HudTitle;
#[derive(Component)]
struct SpeedText;
#[derive(Component)]
struct HullText;
#[derive(Component)]
struct ShieldText;
#[derive(Component)]
struct EnergyText;
#[derive(Component)]
struct SystemsText;
#[derive(Component)]
struct GroupsText;
#[derive(Component)]
struct HullFill;
#[derive(Component)]
struct ShieldFill;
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

#[allow(clippy::too_many_lines)]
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
                top.spawn((
                    Node {
                        width: px(240.0),
                        height: px(8.0),
                        margin: UiRect::vertical(px(2.0)),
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
                        BackgroundColor(Color::srgb(0.4, 0.62, 1.0)),
                        ShieldFill,
                    ));
                });
                top.spawn((label("", 13.0, Color::srgb(0.6, 0.78, 1.0)), ShieldText));
                top.spawn((label("", 12.0, Color::srgb(0.7, 0.85, 0.45)), EnergyText));
                top.spawn((label("", 13.0, Color::srgb(0.55, 0.65, 0.75)), SystemsText));
                top.spawn((label("", 12.0, Color::srgb(0.55, 0.7, 0.8)), GroupsText));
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

#[allow(clippy::type_complexity, clippy::too_many_lines)]
fn update_hud(
    content: Option<Res<GameContent>>,
    assist: Res<AutoStabilize>,
    player: Query<
        (
            &ShipBody,
            &Health,
            &ShipInfo,
            &ShipSystems,
            Option<&ShipEnergy>,
        ),
        With<PlayerShip>,
    >,
    mut texts: Query<(
        &mut Text,
        Option<&HudTitle>,
        Option<&SpeedText>,
        Option<&HullText>,
        Option<&ShieldText>,
        Option<&EnergyText>,
        Option<&SystemsText>,
        Option<&ContentText>,
    )>,
    mut fills: ParamSet<(
        Query<(&mut Node, &mut BackgroundColor), With<HullFill>>,
        Query<(&mut Node, &mut BackgroundColor), With<ShieldFill>>,
    )>,
) {
    let Ok((body, health, info, systems, energy)) = player.single() else {
        return;
    };

    let scenario = content
        .as_ref()
        .and_then(|content| content.db().default_scenario())
        .map_or("Combat", |scenario| scenario.name.as_str());

    for (mut text, title, speed, hull_text, shield_text, energy_text, systems_text, content_text) in
        &mut texts
    {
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
            text.0 = format!(
                "STRUCTURE {:.0} / {:.0}",
                health.structure.current, health.structure.max
            );
        } else if shield_text.is_some() {
            text.0 = match &health.shield {
                Some(shield) if shield.present() => match shield.status {
                    ShieldStatus::Up => format!(
                        "SHIELD {:.0} / {:.0} (+{:.1}/s)",
                        shield.current, shield.max, shield.regen
                    ),
                    ShieldStatus::Overloaded => format!(
                        "SHIELD DOWN - RECHARGING {:.0} / {:.0}",
                        shield.current, shield.max
                    ),
                    ShieldStatus::ChargingUp => {
                        format!("SHIELD CHARGING {:.1}s", shield.chargeup_remaining)
                    }
                    ShieldStatus::ManuallyDisabled => format!(
                        "SHIELD OFF - {:.0} / {:.0} (+{:.1}/s)",
                        shield.current,
                        shield.max,
                        shield.regen * 2.0
                    ),
                },
                _ => "SHIELD --".to_owned(),
            };
        } else if energy_text.is_some() {
            text.0 = match energy {
                Some(energy) if energy.metered => format!(
                    "ENERGY {:.0} / {:.0} (+{:.1}/s){}",
                    energy.stored,
                    energy.capacity,
                    energy.output,
                    if energy.brownout { "  BROWNOUT" } else { "" }
                ),
                Some(_) => "ENERGY FREE".to_owned(),
                None => String::new(),
            };
        } else if systems_text.is_some() {
            let current: f32 = systems.modules.iter().map(|module| module.health).sum();
            let max: f32 = systems.modules.iter().map(|module| module.max_health).sum();
            let offline = systems.offline_names();
            let disrupted = systems.disrupted_names();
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
            if !offline.is_empty() {
                message.push_str(" | OFFLINE: ");
                message.push_str(&offline.join(", "));
            }
            if let Some(module) = systems
                .repair_target
                .and_then(|index| systems.modules.get(index))
            {
                message.push_str(" | REPAIRING: ");
                message.push_str(&module.module.name);
            }
            if !disrupted.is_empty() {
                message.push_str(" | DISRUPTED: ");
                message.push_str(&disrupted.join(", "));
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

    let fraction = health.structure.fraction();
    if let Ok((mut node, mut color)) = fills.p0().single_mut() {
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

    let shield_fraction = health.shield.as_ref().map_or(0.0, |shield| {
        if shield.present() {
            shield.fraction()
        } else {
            0.0
        }
    });
    if let Ok((mut node, mut color)) = fills.p1().single_mut() {
        node.width = percent(shield_fraction * 100.0);
        let tint = match health.shield.as_ref().map(|shield| shield.status) {
            Some(ShieldStatus::ManuallyDisabled) => Color::srgb(0.45, 0.45, 0.55),
            Some(ShieldStatus::Overloaded) => Color::srgb(0.9, 0.35, 0.35),
            Some(ShieldStatus::ChargingUp) => Color::srgb(0.65, 0.8, 1.0),
            _ => Color::srgb(0.4, 0.62, 1.0),
        };
        if color.0 != tint {
            color.0 = tint;
        }
    }
}

fn group_mask_label(mask: u8) -> String {
    let groups: Vec<String> = (0..5)
        .filter(|index| mask & (1_u8 << index) != 0)
        .map(|index| (index + 1).to_string())
        .collect();
    if groups.is_empty() {
        "-".to_owned()
    } else {
        groups.join(",")
    }
}

fn update_group_hud(
    player: Query<&ShipSystems, With<PlayerShip>>,
    mut text: Query<&mut Text, With<GroupsText>>,
) {
    let Ok(systems) = player.single() else {
        return;
    };
    let Ok(mut text) = text.single_mut() else {
        return;
    };
    text.0 = format!(
        "GROUPS {}   |   AUTO {}",
        group_mask_label(systems.selected_groups),
        group_mask_label(systems.autofire_groups)
    );
}

fn update_tactical(
    tactical: Res<Tactical>,
    command: Res<FleetCommand>,
    allies: Query<&Team, With<AiPilot>>,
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
        let allies = allies.iter().filter(|team| **team == Team::Player).count();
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
    let _ = writeln!(message, "mods: {}", content.root.display());
    let _ = writeln!(message, "{}\n", content.report.summary());
    if content.report.has_errors() {
        message.push_str("Content errors:\n");
        for error in content.report.errors.iter().take(8) {
            let _ = writeln!(message, "- {error}");
        }
        if content.report.errors.len() > 8 {
            let _ = writeln!(
                message,
                "... and {} more (see the log)",
                content.report.errors.len() - 8
            );
        }
        message.push_str("\nFix the data, then press F5 to retry.");
    } else {
        message.push_str("Nothing playable loaded. Check the log, then press F5.");
    }
    text.0 = message;
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_sim::damage::{ShipHealth, Structure};

    #[test]
    fn update_hud_has_no_conflicting_query_params() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<AutoStabilize>()
            .add_systems(Update, update_hud);
        app.world_mut().spawn((
            PlayerShip,
            ShipBody {
                state: alpha_sim::flight::ShipState::default(),
                prev: alpha_sim::flight::ShipState::default(),
                params: alpha_sim::flight::FlightParams::default(),
                radius: 10.0,
                control: alpha_sim::flight::ControlInput::default(),
            },
            Health(ShipHealth::new(Structure::new(100.0), Vec::new())),
            ShipInfo {
                name: "Test".into(),
                class: "Interceptor",
            },
            ShipSystems::default(),
        ));
        app.update();
    }
}
