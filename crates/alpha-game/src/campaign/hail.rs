//! The hail: the first screen of an encounter. The other fleet says its piece
//! and the player answers with one of the options the model offers (attack or
//! leave a fleet the player closed in on; fight or flee one that came for the
//! player). Nothing is decided, and no standing is lost, until an answer.

use alpha_campaign::{Band, HailOption, Side};
use bevy::prelude::*;

use super::ActiveCampaign;
use super::prebattle::{
    Action, HailWords, Requested, action_button, begin, faction_line, screen_panel, screen_root,
    ship_row,
};
use crate::content::GameContent;
use crate::render::style;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, VALUE, label};

#[derive(Resource, Default)]
struct Screen {
    cursor: usize,
    shown: Option<(usize, Vec<HailOption>, Option<u32>)>,
}

#[derive(Component)]
struct Root;

pub(super) struct HailPlugin;

impl Plugin for HailPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Screen>().add_systems(
            Update,
            (input, sync)
                .chain()
                .after(super::input)
                .run_if(in_state(AppState::Campaign))
                .run_if(resource_exists::<ActiveCampaign>),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn input(
    keys: Res<ButtonInput<KeyCode>>,
    mut requested: ResMut<Requested>,
    mut commands: Commands,
    mut campaign: ResMut<ActiveCampaign>,
    content: Res<GameContent>,
    mut screen: ResMut<Screen>,
    mut words: ResMut<HailWords>,
    mut report: ResMut<super::report::Report>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(hail) = campaign.0.hail() else {
        return;
    };
    let options = hail.options();
    let len = options.len();
    if keys.just_pressed(KeyCode::ArrowUp) {
        screen.cursor = (screen.cursor + len - 1) % len;
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        screen.cursor = (screen.cursor + 1) % len;
    }
    screen.cursor = screen.cursor.min(len - 1);
    let clicked = match requested.0 {
        Some(Action::Hail(option)) => requested.0.take().map(|_| option),
        _ => None,
    };
    let chosen = clicked
        .or_else(|| {
            (keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter))
                .then(|| options[screen.cursor])
        })
        .or_else(|| {
            (keys.just_pressed(KeyCode::Escape) && options.contains(&HailOption::Leave))
                .then_some(HailOption::Leave)
        });
    let Some(option) = chosen else {
        return;
    };
    words.0 = campaign.0.hail_text(content.db());
    let start = campaign.0.answer_hail(content.db(), option);
    begin(start, &mut commands, &mut campaign, &mut report, &mut next);
}

fn sync(
    mut commands: Commands,
    campaign: Res<ActiveCampaign>,
    content: Res<GameContent>,
    mut images: ResMut<Assets<Image>>,
    mut screen: ResMut<Screen>,
    existing: Query<Entity, With<Root>>,
) {
    let campaign = &campaign.0;
    let Some(hail) = campaign.hail() else {
        for root in &existing {
            commands.entity(root).despawn();
        }
        *screen = Screen::default();
        return;
    };
    let Some(fleet) = campaign.here.fleets.iter().find(|f| f.id == hail.fleet()) else {
        return;
    };
    let options = hail.options();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let flee = campaign
        .flee_chance(content.db(), Side::Player)
        .map(|chance| (chance * 100.0).round() as u32);
    let wanted = (screen.cursor, options.clone(), flee);
    if screen.shown.as_ref() == Some(&wanted) && !existing.is_empty() {
        return;
    }
    for root in &existing {
        commands.entity(root).despawn();
    }
    let root = screen_root(&mut commands, "hail screen");
    commands.entity(root).insert(Root);
    commands.entity(root).with_children(|root| {
        let (mut node, background, outline) = screen_panel();
        node.min_width = px(520.0);
        root.spawn((node, background, outline))
            .with_children(|panel| {
                let title = match hail.initiator() {
                    Side::Enemy => format!("{} closes in", fleet.name),
                    Side::Player => format!("You close in on {}", fleet.name),
                };
                panel.spawn(label(title, kit::size::TITLE, VALUE));
                panel.spawn(label(
                    faction_line(campaign, &content, fleet),
                    kit::size::SMALL,
                    DIM,
                ));
                panel.spawn(label(
                    format!("\"{}\"", campaign.hail_text(content.db())),
                    kit::size::BODY + 1.0,
                    style::TEXT,
                ));
                panel.spawn(kit::divider());
                for (ship, status) in fleet.ships.iter().zip(hail.enemy()) {
                    ship_row(panel, &mut images, &content, ship, *status, true, None);
                }
                panel.spawn(kit::divider());
                for (index, option) in options.iter().enumerate() {
                    let text = option_text(campaign, &content, fleet, *option, flee);
                    panel
                        .spawn(Node {
                            width: percent(100.0),
                            ..default()
                        })
                        .with_children(|row| {
                            action_button(row, &text, index == wanted.0, Action::Hail(*option));
                        });
                }
                panel.spawn(label("Up/Down and Enter, or click", kit::size::SMALL, DIM));
            });
    });
    screen.shown = Some(wanted);
}

fn option_text(
    campaign: &alpha_campaign::Campaign,
    content: &GameContent,
    fleet: &alpha_campaign::NpcFleet,
    option: HailOption,
    flee: Option<u32>,
) -> String {
    match option {
        HailOption::Attack if campaign.band(&fleet.faction) == Band::Hostile => "Attack".to_owned(),
        HailOption::Attack => {
            let faction = content
                .db()
                .faction(&fleet.faction)
                .map_or("them", |faction| faction.name.as_str());
            format!("Attack  (costs standing with {faction})")
        }
        HailOption::Fight => "Fight".to_owned(),
        HailOption::Flee => flee.map_or_else(
            || "Try to flee".to_owned(),
            |chance| format!("Try to flee  ({chance}% to get away)"),
        ),
        HailOption::Leave => "Leave  (Esc)".to_owned(),
    }
}
