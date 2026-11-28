//! The pre-battle screen of an encounter: both fleets with the damage each
//! ship carries, the player choosing which ships take part, then the fight (or,
//! for an attack the player started, calling it off).

use alpha_campaign::{EncounterState, FightStart, Side, Status};
use alpha_content::defs::{ShipCondition, ShipSpawn};
use bevy::prelude::*;
use std::fmt::Write as _;

use super::ActiveCampaign;
use super::battle::{CampaignBattle, CampaignNotice, aftermath_text};
use crate::content::GameContent;
use crate::render::style;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, VALUE, label};

/// Lines the screen shows; both fleets have to fit.
const ROWS: usize = 18;

#[derive(Resource, Default)]
struct Screen {
    selected: usize,
    message: String,
}

#[derive(Component)]
struct Root;

#[derive(Component)]
struct HeaderText;

#[derive(Component)]
struct RowText(usize);

#[derive(Component)]
struct MessageText;

#[derive(Component)]
struct HintText;

pub(super) struct PreBattlePlugin;

impl Plugin for PreBattlePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Screen>().add_systems(
            Update,
            (sync_screen, screen_input, update_screen)
                .chain()
                .after(super::input)
                .run_if(in_state(AppState::Campaign))
                .run_if(resource_exists::<ActiveCampaign>),
        );
    }
}

fn in_pre_battle(campaign: &ActiveCampaign) -> bool {
    matches!(campaign.0.encounter(), Some(EncounterState::PreBattle(_)))
}

fn sync_screen(
    mut commands: Commands,
    campaign: Res<ActiveCampaign>,
    mut screen: ResMut<Screen>,
    existing: Query<Entity, With<Root>>,
) {
    match (in_pre_battle(&campaign), existing.single()) {
        (true, Err(_)) => {
            *screen = Screen::default();
            spawn(&mut commands);
        }
        (false, Ok(root)) => commands.entity(root).despawn(),
        _ => {}
    }
}

fn spawn(commands: &mut Commands) {
    commands
        .spawn((
            Name::new("pre-battle screen"),
            Root,
            Node {
                width: percent(100.0),
                height: percent(100.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
            DespawnOnExit(AppState::Campaign),
        ))
        .with_children(|root| {
            let (mut node, background, outline) = kit::panel();
            node.flex_direction = FlexDirection::Column;
            node.row_gap = px(4.0);
            node.min_width = px(720.0);
            node.max_width = percent(96.0);
            node.padding = UiRect::all(px(18.0));
            root.spawn((node, background, outline))
                .with_children(|panel| {
                    panel.spawn((label("", kit::size::TITLE, VALUE), HeaderText));
                    panel.spawn(kit::divider());
                    for index in 0..ROWS {
                        panel.spawn((label("", kit::size::BODY, VALUE), RowText(index)));
                    }
                    panel.spawn(kit::divider());
                    panel.spawn((label("", kit::size::BODY, style::WARNING), MessageText));
                    panel.spawn((label("", kit::size::SMALL, DIM), HintText));
                });
        });
}

#[allow(clippy::too_many_arguments)]
fn screen_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    mut campaign: ResMut<ActiveCampaign>,
    content: Res<GameContent>,
    mut screen: ResMut<Screen>,
    time: Res<Time<Real>>,
    mut notice: ResMut<CampaignNotice>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(encounter) = campaign.0.pre_battle() else {
        return;
    };
    let len = encounter.player().len();
    if keys.just_pressed(KeyCode::ArrowUp) {
        screen.selected = (screen.selected + len - 1) % len;
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        screen.selected = (screen.selected + 1) % len;
    }
    screen.selected = screen.selected.min(len - 1);
    if keys.just_pressed(KeyCode::Space) {
        let deployed = encounter.player()[screen.selected] == Status::Deployed;
        if !encounter.set_deployed(screen.selected, !deployed) {
            "That ship is lost.".clone_into(&mut screen.message);
        }
    }
    if keys.just_pressed(KeyCode::Escape) && encounter.can_withdraw() {
        if let Some(after) = campaign.0.withdraw() {
            notice.text = aftermath_text("You called off the attack.", &after);
            notice.until = time.elapsed_secs() + 8.0;
        }
        return;
    }
    let start = if keys.just_pressed(KeyCode::Enter) {
        let start = campaign.0.fight(content.db());
        if start.is_none() {
            "Send at least one ship.".clone_into(&mut screen.message);
        }
        start
    } else if keys.just_pressed(KeyCode::KeyF) {
        campaign.0.flee(content.db())
    } else {
        None
    };
    match start {
        Some(FightStart::Round(scenario)) => {
            let breakaway = campaign
                .0
                .round()
                .and_then(alpha_campaign::Encounter::breakaway);
            info!(scenario = %scenario.id, ?breakaway, "round starts");
            commands.insert_resource(CampaignBattle {
                scenario: *scenario,
                breakaway,
            });
            next.set(AppState::Combat);
        }
        Some(FightStart::Escaped { by, after }) => {
            let lead = match by {
                Side::Player => "You got away.",
                Side::Enemy => "They got away.",
            };
            notice.text = aftermath_text(lead, &after);
            notice.until = time.elapsed_secs() + 8.0;
        }
        None => {}
    }
}

/// A short account of a ship's damage.
pub(super) fn damage_summary(condition: Option<&ShipCondition>) -> String {
    let Some(condition) = condition else {
        return "undamaged".to_owned();
    };
    let down = condition
        .modules
        .iter()
        .filter(|module| module.offline)
        .count();
    let mut text = format!(
        "hull {:.0}% damaged, {} module(s) damaged",
        condition.hull_damage() * 100.0,
        condition.modules.len()
    );
    if down > 0 {
        let _ = write!(text, ", {down} down");
    }
    text
}

fn ship_line(content: &GameContent, ship: &ShipSpawn, status: Status, selected: bool) -> String {
    let hull = content
        .db()
        .ship(&ship.ship)
        .map_or_else(|| ship.ship.to_string(), |def| def.name.clone());
    let name = ship.name.clone().unwrap_or_else(|| hull.clone());
    let mark = match status {
        Status::Deployed => "[x]",
        Status::Reserve => "[ ]",
        Status::Destroyed => " - ",
    };
    let state = if status == Status::Destroyed {
        "lost".to_owned()
    } else {
        damage_summary(ship.condition.as_ref())
    };
    format!(
        "{} {mark} {name:<20} {hull:<12} {state}",
        if selected { ">" } else { " " }
    )
}

#[allow(clippy::type_complexity)]
fn update_screen(
    campaign: Res<ActiveCampaign>,
    screen: Res<Screen>,
    content: Res<GameContent>,
    mut texts: ParamSet<(
        Query<&mut Text, With<HeaderText>>,
        Query<&mut Text, With<MessageText>>,
        Query<&mut Text, With<HintText>>,
        Query<(&RowText, &mut Text, &mut TextColor)>,
    )>,
) {
    let campaign = &campaign.0;
    let Some(EncounterState::PreBattle(encounter)) = campaign.encounter() else {
        return;
    };
    let Some(enemy) = campaign
        .here
        .fleets
        .iter()
        .find(|f| f.id == encounter.fleet())
    else {
        return;
    };
    let faction = content
        .db()
        .faction(&enemy.faction)
        .map_or("unknown", |faction| faction.name.as_str());

    if let Ok(mut text) = texts.p0().single_mut() {
        let who = if encounter.player_attacked() {
            format!("You engage {} ({faction})", enemy.name)
        } else {
            format!("{} ({faction}) attacks you", enemy.name)
        };
        text.0 = if encounter.rounds() == 0 {
            who
        } else {
            format!("{who}   after round {}", encounter.rounds())
        };
    }
    if let Ok(mut text) = texts.p1().single_mut() {
        text.0.clone_from(&screen.message);
    }
    if let Ok(mut text) = texts.p2().single_mut() {
        let flee = campaign
            .flee_chance(content.db(), Side::Player)
            .map_or_else(String::new, |chance| {
                format!(" | F flee ({:.0}%)", chance * 100.0)
            });
        text.0 = format!(
            "Up/Down ship | Space take part or sit out | Enter fight{flee}{}",
            if encounter.can_withdraw() {
                " | Esc call off"
            } else {
                ""
            }
        );
    }

    // Your ships (selectable), then theirs.
    let fatigue = |side: Side| {
        let level = campaign.fatigue(side);
        if level >= 0.05 {
            format!("   fatigue {level:.1}")
        } else {
            String::new()
        }
    };
    let mut lines: Vec<(String, Color)> =
        vec![(format!("Your fleet{}", fatigue(Side::Player)), DIM)];
    for (index, (ship, status)) in campaign.ships.iter().zip(encounter.player()).enumerate() {
        let selected = index == screen.selected;
        let color = if selected {
            style::ACCENT
        } else if *status == Status::Deployed {
            VALUE
        } else {
            DIM
        };
        lines.push((ship_line(&content, ship, *status, selected), color));
    }
    lines.push((String::new(), DIM));
    lines.push((
        format!(
            "{} ({faction}, {}){}",
            enemy.name,
            super::standing_text(campaign, &enemy.faction),
            fatigue(Side::Enemy)
        ),
        DIM,
    ));
    for (ship, status) in enemy.ships.iter().zip(encounter.enemy()) {
        let color = if *status == Status::Deployed {
            style::WARNING
        } else {
            DIM
        };
        lines.push((ship_line(&content, ship, *status, false), color));
    }
    for (RowText(index), mut text, mut color) in &mut texts.p3() {
        let Some((line, line_color)) = lines.get(*index) else {
            text.0.clear();
            continue;
        };
        text.0.clone_from(line);
        color.0 = *line_color;
    }
}
