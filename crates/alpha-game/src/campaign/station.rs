//! The station screen: a market table to buy and sell at while docked.

use alpha_campaign::TradeError;
use bevy::prelude::*;
use std::fmt::Write as _;

use super::ActiveCampaign;
use crate::content::GameContent;
use crate::render::style;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, VALUE, label};

/// Quantities the left and right arrows cycle through.
const STEPS: [u32; 3] = [1, 10, 100];

#[derive(Resource, Default)]
struct StationScreen {
    selected: usize,
    step: usize,
    message: String,
}

#[derive(Component)]
struct StationRoot;

#[derive(Component)]
struct HeaderText;

#[derive(Component)]
struct PurseText;

#[derive(Component)]
struct RowText(usize);

#[derive(Component)]
struct MessageText;

pub(super) struct StationPlugin;

impl Plugin for StationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StationScreen>().add_systems(
            Update,
            (sync_screen, screen_input, update_screen)
                .chain()
                .after(super::input)
                .run_if(in_state(AppState::Campaign))
                .run_if(resource_exists::<ActiveCampaign>),
        );
    }
}

/// Open the screen when the fleet docks and close it when it leaves.
fn sync_screen(
    mut commands: Commands,
    mut campaign: ResMut<ActiveCampaign>,
    mut screen: ResMut<StationScreen>,
    existing: Query<Entity, With<StationRoot>>,
) {
    let rows = campaign.0.docked().map(|dock| dock.rows().len());
    match (rows, existing.single()) {
        (Some(rows), Err(_)) => {
            *screen = StationScreen::default();
            spawn(&mut commands, rows);
        }
        (None, Ok(root)) => commands.entity(root).despawn(),
        _ => {}
    }
}

fn spawn(commands: &mut Commands, rows: usize) {
    commands
        .spawn((
            Name::new("station screen"),
            StationRoot,
            Node {
                width: percent(100.0),
                height: percent(100.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
            DespawnOnExit(AppState::Campaign),
        ))
        .with_children(|root| {
            let (mut node, background, outline) = kit::panel();
            node.flex_direction = FlexDirection::Column;
            node.row_gap = px(4.0);
            node.min_width = px(760.0);
            node.max_width = percent(96.0);
            node.padding = UiRect::all(px(18.0));
            root.spawn((node, background, outline)).with_children(|panel| {
                panel.spawn((label("", kit::size::TITLE, VALUE), HeaderText));
                panel.spawn((label("", kit::size::BODY, DIM), PurseText));
                panel.spawn(kit::divider());
                for index in 0..rows {
                    panel.spawn((label("", kit::size::BODY, VALUE), RowText(index)));
                }
                panel.spawn(kit::divider());
                panel.spawn((label("", kit::size::BODY, style::WARNING), MessageText));
                panel.spawn(label(
                    "Up/Down good | Left/Right quantity | B buy | S sell | M buy max | A sell all | E or Esc undock",
                    kit::size::SMALL,
                    DIM,
                ));
            });
        });
}

fn screen_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut campaign: ResMut<ActiveCampaign>,
    mut screen: ResMut<StationScreen>,
    content: Res<GameContent>,
) {
    let Some(mut dock) = campaign.0.docked() else {
        return;
    };
    let rows = dock.rows();
    if rows.is_empty() {
        return;
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        screen.selected = (screen.selected + rows.len() - 1) % rows.len();
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        screen.selected = (screen.selected + 1) % rows.len();
    }
    screen.selected = screen.selected.min(rows.len() - 1);
    if keys.just_pressed(KeyCode::ArrowRight) {
        screen.step = (screen.step + 1) % STEPS.len();
    }
    if keys.just_pressed(KeyCode::ArrowLeft) {
        screen.step = (screen.step + STEPS.len() - 1) % STEPS.len();
    }

    let row = &rows[screen.selected];
    let good = row.good.clone();
    let name = content
        .db()
        .good(&good)
        .map_or_else(|| good.to_string(), |def| def.name.clone());
    let units = STEPS[screen.step];
    let result = if keys.just_pressed(KeyCode::KeyB) {
        Some(
            dock.buy(&good, units)
                .map(|cost| format!("Bought {units} {name} for {cost}")),
        )
    } else if keys.just_pressed(KeyCode::KeyM) {
        let most = dock.max_buy(&good);
        Some(
            dock.buy(&good, most)
                .map(|cost| format!("Bought {most} {name} for {cost}")),
        )
    } else if keys.just_pressed(KeyCode::KeyS) {
        Some(
            dock.sell(&good, units)
                .map(|pay| format!("Sold {units} {name} for {pay}")),
        )
    } else if keys.just_pressed(KeyCode::KeyA) {
        let all = row.carrying;
        Some(
            dock.sell(&good, all)
                .map(|pay| format!("Sold {all} {name} for {pay}")),
        )
    } else {
        None
    };
    if let Some(result) = result {
        screen.message = result.unwrap_or_else(|error: TradeError| error.to_string());
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_screen(
    mut campaign: ResMut<ActiveCampaign>,
    screen: Res<StationScreen>,
    content: Res<GameContent>,
    mut header: Query<
        &mut Text,
        (
            With<HeaderText>,
            Without<PurseText>,
            Without<RowText>,
            Without<MessageText>,
        ),
    >,
    mut purse: Query<
        &mut Text,
        (
            With<PurseText>,
            Without<HeaderText>,
            Without<RowText>,
            Without<MessageText>,
        ),
    >,
    mut rows_ui: Query<
        (&RowText, &mut Text, &mut TextColor),
        (
            Without<HeaderText>,
            Without<PurseText>,
            Without<MessageText>,
        ),
    >,
    mut message: Query<
        &mut Text,
        (
            With<MessageText>,
            Without<HeaderText>,
            Without<PurseText>,
            Without<RowText>,
        ),
    >,
) {
    let Some(dock) = campaign.0.docked() else {
        return;
    };
    let db = content.db();
    let id = dock.station();
    let campaign = dock.campaign();
    let station = campaign.system.station(id);
    let state = campaign.economy.station(id);
    let owner = db
        .faction(&state.owner)
        .map_or("unknown", |faction| faction.name.as_str());

    if let Ok(mut text) = header.single_mut() {
        text.0 = format!(
            "{}   ({owner}, size {:.1}, population {:.0}%)",
            station.name,
            state.size,
            state.population * 100.0
        );
    }
    if let Ok(mut text) = purse.single_mut() {
        text.0 = format!(
            "Credits {}   Hold {:.0}/{:.0}   Quantity {}",
            campaign.player.credits,
            dock.cargo_volume(),
            campaign.player.capacity,
            STEPS[screen.step]
        );
    }
    let rows = dock.rows();
    for (RowText(index), mut text, mut color) in &mut rows_ui {
        let Some(row) = rows.get(*index) else {
            continue;
        };
        let name = db
            .good(&row.good)
            .map_or_else(|| row.good.to_string(), |def| def.name.clone());
        let mut line = String::new();
        let _ = write!(
            line,
            "{} {name:<22} stock {:>8.0} / {:<8.0}  buy {:>6.0}  sell {:>6.0}  hold {:>4}",
            if *index == screen.selected { ">" } else { " " },
            row.stock,
            row.target,
            row.buy,
            row.sell,
            row.carrying
        );
        text.0 = line;
        color.0 = if *index == screen.selected {
            style::ACCENT
        } else {
            VALUE
        };
    }
    if let Ok(mut text) = message.single_mut() {
        text.0.clone_from(&screen.message);
    }
}
