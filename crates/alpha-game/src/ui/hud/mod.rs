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

use bevy::color::Mix;
use bevy::prelude::*;
use bevy::text::FontSize;
use std::fmt::Write as _;

use crate::content::GameContent;
use crate::ship::fleet::{FleetCommand, Tactical};
use crate::ship::flight::AutoStabilize;
use alpha_sim::shield::{ShieldState, ShieldStatus};

use crate::render::style;
use crate::ship::{AiPilot, Health, PlayerShip, ShipBody, ShipEnergy, ShipInfo, ShipSystems, Team};
use crate::state::{AppState, Paused};

/// The combat HUD palette: text in two strengths and a warm warning colour for
/// losses (see `style`), so the HUD does not pull the eye away from the fight.
const MUTED: Color = style::TEXT;
const MUTED_DIM: Color = style::TEXT_DIM;
const ACCENT: Color = style::WARNING;
const BAR_BACK: Color = style::BAR_BACK;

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
                    update_bars,
                    toggle_pause_overlay,
                    toggle_help,
                    update_tactical,
                    feed::track_events,
                    feed::update_feed_rows,
                    minimap::update_minimap,
                    panels::update_weapon_rows,
                    (panels::update_target_panel, panels::draw_schematics)
                        .chain()
                        .after(crate::render::camera::follow_camera),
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
/// Which meter a segmented bar shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BarKind {
    Hull,
    Shield,
    Energy,
}
#[derive(Component)]
struct BarSegment {
    kind: BarKind,
    index: usize,
}

/// Segments in the HUD meters.
const BAR_SEGMENTS: usize = 24;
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

/// A meter made of segments that light up from the left.
fn spawn_bar(parent: &mut ChildSpawnerCommands, kind: BarKind, height: f32) {
    parent
        .spawn(Node {
            width: px(240.0),
            height: px(height),
            margin: UiRect::vertical(px(2.0)),
            column_gap: px(2.0),
            ..default()
        })
        .with_children(|bar| {
            for index in 0..BAR_SEGMENTS {
                bar.spawn((
                    Node {
                        flex_grow: 1.0,
                        height: percent(100.0),
                        ..default()
                    },
                    BackgroundColor(BAR_BACK),
                    BarSegment { kind, index },
                ));
            }
        });
}

/// How much of the segment `index` of `segments` a `fraction` of the whole
/// fills: 0 before it, 1 once the fraction is past it, partial in between.
#[allow(clippy::cast_precision_loss)]
fn segment_fill(fraction: f32, index: usize, segments: usize) -> f32 {
    (fraction.clamp(0.0, 1.0) * segments as f32 - index as f32).clamp(0.0, 1.0)
}

/// The meters: hull, shield (a draining countdown while it is breached) and
/// energy, in the colours of their state.
fn update_bars(
    time: Res<Time<Real>>,
    player: Query<(&Health, Option<&ShipEnergy>), With<PlayerShip>>,
    mut segments: Query<(&BarSegment, &mut BackgroundColor)>,
) {
    let Ok((health, energy)) = player.single() else {
        return;
    };
    let blink = (time.elapsed_secs() * 6.0).sin() > 0.0;
    let hull = health.structure.fraction();
    let hull_color = if hull > 0.25 || blink {
        if hull > 0.25 {
            style::HULL_BAR
        } else {
            style::DANGER
        }
    } else {
        style::DANGER.with_alpha(0.4)
    };
    let (shield, shield_color) = match health.shield.as_ref().filter(|shield| shield.present()) {
        Some(shield) => match shield.status {
            ShieldStatus::Overloaded => (
                shield.lockout_remaining / shield.overload_max.max(0.1),
                style::WARNING,
            ),
            ShieldStatus::Recharging => (
                shield.current / (shield.restart_fraction * shield.max).max(f32::EPSILON),
                style::WARNING.with_alpha(0.7),
            ),
            ShieldStatus::ManuallyDisabled | ShieldStatus::ChargingUp => {
                (shield.fraction(), style::SHIELD_BAR.with_alpha(0.4))
            }
            ShieldStatus::Up => (shield.fraction(), style::SHIELD_BAR),
        },
        None => (0.0, style::SHIELD_BAR),
    };
    let (energy_fraction, energy_color) = match energy {
        Some(energy) if energy.metered => (
            energy.fraction(),
            if energy.brownout {
                style::WARNING
            } else {
                style::ENERGY_BAR
            },
        ),
        Some(_) => (1.0, style::ENERGY_BAR.with_alpha(0.4)),
        None => (0.0, style::ENERGY_BAR),
    };
    for (segment, mut color) in &mut segments {
        let (fraction, lit) = match segment.kind {
            BarKind::Hull => (hull, hull_color),
            BarKind::Shield => (shield, shield_color),
            BarKind::Energy => (energy_fraction, energy_color),
        };
        let fill = segment_fill(fraction, segment.index, BAR_SEGMENTS);
        let target = BAR_BACK.mix(&lit, fill);
        if color.0 != target {
            color.0 = target;
        }
    }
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
                    .spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: px(4.0),
                            padding: UiRect::all(px(10.0)),
                            border: UiRect::all(px(1.0)),
                            ..default()
                        },
                        BackgroundColor(style::PANEL_FILL),
                        BorderColor::all(style::PANEL_BORDER),
                    ))
                    .with_children(|top| {
                        top.spawn((label("", 20.0, MUTED), HudTitle));
                        top.spawn((label("", 14.0, MUTED_DIM), SpeedText));
                        spawn_bar(top, BarKind::Hull, 12.0);
                        top.spawn((label("", 14.0, MUTED), HullText));
                        spawn_bar(top, BarKind::Shield, 8.0);
                        top.spawn((label("", 13.0, MUTED_DIM), ShieldText));
                        spawn_bar(top, BarKind::Energy, 6.0);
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
    selected: Option<Res<crate::ui::menu::SelectedScenario>>,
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
        .is_some_and(|shield| shield.present() && shield.status.is_breached());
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
}

/// One-line shield state, shared by the own-ship stats and the target panel.
fn shield_label(shield: Option<&ShieldState>) -> String {
    match shield {
        Some(shield) if shield.present() => match shield.status {
            ShieldStatus::Up => format!(
                "SHIELD {:.0} / {:.0} (+{:.1}/s)",
                shield.current, shield.max, shield.regen
            ),
            ShieldStatus::Overloaded => {
                format!("SHIELD BREACHED - BACK IN {:.1}s", shield.lockout_remaining)
            }
            ShieldStatus::Recharging => {
                format!(
                    "SHIELD RECHARGING {:.0} / {:.0}",
                    shield.current, shield.max
                )
            }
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
