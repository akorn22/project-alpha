//! Combat HUD, boot screen, pause, help and tactical overlays.
//!
//! The HUD is rebuilt on entering combat and despawned on leaving it. Layout:
//! own-ship stats top left, minimap top right, the own ship's schematic and
//! weapon groups bottom left, the event feed bottom right, and a target panel
//! that floats next to the targeted ship.
//! Text is the default Bevy font (the `default_font` feature is on), so no
//! font asset has to be shipped for the prototype.

mod feed;
mod minimap;
mod panels;

use bevy::prelude::*;
use bevy::text::FontSize;
use std::fmt::Write as _;

use crate::content::GameContent;
use crate::fleet::{FleetCommand, Tactical};
use crate::flight::AutoStabilize;
use alpha_sim::shield::{ShieldState, ShieldStatus};

use crate::ship::{AiPilot, Health, PlayerShip, ShipBody, ShipEnergy, ShipInfo, ShipSystems, Team};
use crate::state::{AppState, Paused};

/// The combat HUD palette: one grey in two strengths and one muted accent for
/// losses, so the HUD does not pull the eye away from the fight.
const MUTED: Color = Color::srgba(0.74, 0.79, 0.84, 0.85);
const MUTED_DIM: Color = Color::srgba(0.55, 0.6, 0.66, 0.65);
const ACCENT: Color = Color::srgba(0.86, 0.64, 0.42, 0.85);
const BAR_BACK: Color = Color::srgba(0.4, 0.44, 0.5, 0.2);

/// The controls, shown by the F1 help overlay.
pub const HINTS: &str = "Mouse aim | W/S throttle | A/D strafe | Shift boost | LMB/Space fire\n\
1-5 groups | F alpha | X shields | Z stabilize | T target under cursor | wheel zoom\n\
Tab tactical | Esc pause | R restart | F5 reload | F1 close";

const TACTICAL_HELP: &str = "LMB attack target | RMB rally point\n\
H hold | G engage nearest | Y retreat\n\
Tab / Esc close";

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<feed::CombatFeed>()
            .init_resource::<panels::TargetAnchor>()
            .add_systems(OnEnter(AppState::Combat), (setup_hud, feed::reset_feed))
            .add_systems(
                Update,
                (
                    update_hud,
                    toggle_pause_overlay,
                    toggle_help,
                    update_tactical,
                    feed::track_events,
                    feed::update_feed_rows,
                    minimap::update_minimap,
                    panels::update_weapon_rows,
                    (panels::update_target_panel, panels::draw_schematics)
                        .chain()
                        .after(crate::camera::follow_camera),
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
struct HullFill;
#[derive(Component)]
struct ShieldFill;
#[derive(Component)]
struct PauseOverlay;
#[derive(Component)]
struct HelpOverlay;
#[derive(Component)]
struct HudBottom;
#[derive(Component)]
struct HudRight;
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
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::FlexStart,
                ..default()
            })
            .with_children(|top_row| {
                top_row
                    .spawn(Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: px(4.0),
                        ..default()
                    })
                    .with_children(|top| {
                        top.spawn((label("", 20.0, MUTED), HudTitle));
                        top.spawn((label("", 14.0, MUTED_DIM), SpeedText));
                        top.spawn((
                            Node {
                                width: px(240.0),
                                height: px(12.0),
                                margin: UiRect::vertical(px(4.0)),
                                ..default()
                            },
                            BackgroundColor(BAR_BACK),
                        ))
                        .with_children(|bar| {
                            bar.spawn((
                                Node {
                                    width: percent(100.0),
                                    height: percent(100.0),
                                    ..default()
                                },
                                BackgroundColor(MUTED),
                                HullFill,
                            ));
                        });
                        top.spawn((label("", 14.0, MUTED), HullText));
                        top.spawn((
                            Node {
                                width: px(240.0),
                                height: px(8.0),
                                margin: UiRect::vertical(px(2.0)),
                                ..default()
                            },
                            BackgroundColor(BAR_BACK),
                        ))
                        .with_children(|bar| {
                            bar.spawn((
                                Node {
                                    width: percent(100.0),
                                    height: percent(100.0),
                                    ..default()
                                },
                                BackgroundColor(MUTED_DIM),
                                ShieldFill,
                            ));
                        });
                        top.spawn((label("", 13.0, MUTED_DIM), ShieldText));
                        top.spawn((label("", 12.0, MUTED_DIM), EnergyText));
                        top.spawn((label("", 13.0, MUTED_DIM), SystemsText));
                    });
                top_row
                    .spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::FlexEnd,
                            row_gap: px(10.0),
                            ..default()
                        },
                        HudRight,
                    ))
                    .with_children(|right| {
                        minimap::spawn_minimap(right);
                    });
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
                panels::spawn_own_panel(bottom);
                bottom.spawn(label("F1 controls", 12.0, MUTED_DIM.with_alpha(0.4)));
                feed::spawn_feed(bottom);
            });

            panels::spawn_target_panel(root);

            root.spawn((
                Name::new("help overlay"),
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
                HelpOverlay,
            ))
            .with_children(|overlay| {
                overlay
                    .spawn((
                        Node {
                            padding: UiRect::all(px(18.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.02, 0.04, 0.08, 0.88)),
                    ))
                    .with_children(|panel| {
                        panel.spawn((
                            label(HINTS, 15.0, Color::srgb(0.7, 0.82, 0.92)),
                            TextLayout::justify(Justify::Center),
                        ));
                    });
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
    selected: Option<Res<crate::menu::SelectedScenario>>,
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
        &mut TextColor,
        Option<&HudTitle>,
        Option<&SpeedText>,
        Option<&HullText>,
        Option<&ShieldText>,
        Option<&EnergyText>,
        Option<&SystemsText>,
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
        .and_then(|content| {
            let db = content.db();
            selected
                .as_ref()
                .and_then(|selected| selected.0.as_ref())
                .and_then(|id| db.scenario(id))
                .or_else(|| db.default_scenario())
        })
        .map_or("Combat", |scenario| scenario.name.as_str());

    let shield_down = health
        .shield
        .as_ref()
        .is_some_and(|shield| shield.present() && shield.status == ShieldStatus::Overloaded);
    for (mut text, mut color, title, speed, hull_text, shield_text, energy_text, systems_text) in
        &mut texts
    {
        let (line, tint) = if title.is_some() {
            (
                format!("{} - {}", scenario.to_uppercase(), info.name),
                MUTED,
            )
        } else if speed.is_some() {
            (
                format!(
                    "{} | {:.0} u/s | STAB {}",
                    info.class,
                    body.state.speed(),
                    if assist.0 { "ON" } else { "OFF" }
                ),
                MUTED_DIM,
            )
        } else if hull_text.is_some() {
            (
                format!(
                    "STRUCTURE {:.0} / {:.0}",
                    health.structure.current, health.structure.max
                ),
                MUTED,
            )
        } else if shield_text.is_some() {
            (
                shield_label(health.shield.as_ref()),
                if shield_down { ACCENT } else { MUTED_DIM },
            )
        } else if energy_text.is_some() {
            match energy {
                Some(energy) if energy.metered => (
                    format!(
                        "ENERGY {:.0} / {:.0} (+{:.1}/s){}",
                        energy.stored,
                        energy.capacity,
                        energy.output,
                        if energy.brownout { "  BROWNOUT" } else { "" }
                    ),
                    if energy.brownout { ACCENT } else { MUTED_DIM },
                ),
                Some(_) => ("ENERGY FREE".to_owned(), MUTED_DIM),
                None => (String::new(), MUTED_DIM),
            }
        } else if systems_text.is_some() {
            let current: f32 = systems.modules.iter().map(|module| module.health).sum();
            let max: f32 = systems.modules.iter().map(|module| module.max_health).sum();
            (
                format!(
                    "SYS {}/{} ({:.0}%){}",
                    systems.operational(),
                    systems.total(),
                    if max > 0.0 {
                        100.0 * current / max
                    } else {
                        0.0
                    },
                    systems_status(systems)
                ),
                if systems.operational() < systems.total() {
                    ACCENT
                } else {
                    MUTED_DIM
                },
            )
        } else {
            continue;
        };
        if text.0 != line {
            text.0 = line;
        }
        color.0 = tint;
    }

    let fraction = health.structure.fraction();
    if let Ok((mut node, mut color)) = fills.p0().single_mut() {
        node.width = percent(fraction * 100.0);
        let tint = if fraction > 0.25 { MUTED } else { ACCENT };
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
            Some(ShieldStatus::Overloaded) => ACCENT.with_alpha(0.6),
            Some(ShieldStatus::ManuallyDisabled | ShieldStatus::ChargingUp) => {
                MUTED_DIM.with_alpha(0.35)
            }
            _ => MUTED_DIM,
        };
        if color.0 != tint {
            color.0 = tint;
        }
    }
}

/// One-line shield state, shared by the own-ship stats and the target panel.
fn shield_label(shield: Option<&ShieldState>) -> String {
    match shield {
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
    }
}

/// Offline and disrupted system counts and the module under repair, each as
/// ` | ...`. Names of offline modules are left to the weapon panel, the
/// schematic and the feed, so the line stays short on large ships.
fn systems_status(systems: &ShipSystems) -> String {
    let mut message = String::new();
    let offline = systems.total() - systems.operational();
    if offline > 0 {
        let _ = write!(message, " | {offline} OFFLINE");
    }
    if let Some(module) = systems
        .repair_target
        .and_then(|index| systems.modules.get(index))
    {
        let _ = write!(message, " | REPAIRING: {}", module.module.name);
    }
    let disrupted = systems.disrupted_names().len();
    if disrupted > 0 {
        let _ = write!(message, " | {disrupted} DISRUPTED");
    }
    message
}

#[allow(clippy::type_complexity)]
fn update_tactical(
    tactical: Res<Tactical>,
    command: Res<FleetCommand>,
    allies: Query<&Team, With<AiPilot>>,
    mut overlay: Query<&mut Node, (With<TacticalOverlay>, Without<HudBottom>, Without<HudRight>)>,
    mut panels: Query<
        &mut Node,
        (
            Or<(With<HudBottom>, With<HudRight>)>,
            Without<TacticalOverlay>,
        ),
    >,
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
    // The combat panels sit under the tactical overlay; hide them.
    let panel_display = if tactical.active {
        Display::None
    } else {
        Display::Flex
    };
    for mut node in &mut panels {
        if node.display != panel_display {
            node.display = panel_display;
        }
    }
    if let Ok(mut text) = text.single_mut() {
        let order = command.order.label().to_uppercase();
        let allies = allies.iter().filter(|team| **team == Team::Player).count();
        text.0 = format!("ORDER: {order}   |   ALLIES: {allies}");
    }
}

fn toggle_help(keys: Res<ButtonInput<KeyCode>>, mut overlay: Query<&mut Node, With<HelpOverlay>>) {
    if !keys.just_pressed(KeyCode::F1) {
        return;
    }
    if let Ok(mut node) = overlay.single_mut() {
        node.display = if node.display == Display::None {
            Display::Flex
        } else {
            Display::None
        };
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
                hull: crate::ship::tests::square_hull(10.0),
                control: alpha_sim::flight::ControlInput::default(),
            },
            Health(ShipHealth::new(Structure::new(100.0), Vec::new())),
            ShipInfo {
                name: "Test".into(),
                class: "Interceptor",
                length: 20.0,
            },
            ShipSystems::default(),
        ));
        app.update();
    }
}
