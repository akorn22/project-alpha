//! The station screen: a market table to buy and sell goods at, and at a
//! shipyard a list to buy modules and hulls from and one to repair the fleet,
//! while docked.

use alpha_campaign::{Item, ItemRefusal};
use bevy::prelude::*;

use super::ActiveCampaign;
use crate::content::GameContent;
use crate::hangar::RefitMode;
use crate::render::style;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, VALUE, label};

/// Quantities the left and right arrows cycle through.
const STEPS: [u32; 3] = [1, 10, 100];
/// Lines the list shows at once; longer lists scroll with the selection.
const VISIBLE_ROWS: usize = 14;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Goods,
    Yard,
    Repair,
}

#[derive(Resource, Default)]
struct StationScreen {
    tab: Tab,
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

#[derive(Component)]
struct HintText;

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
    let docked = campaign.0.docked().is_some();
    match (docked, existing.single()) {
        (true, Err(_)) => {
            *screen = StationScreen::default();
            spawn(&mut commands);
        }
        (false, Ok(root)) => commands.entity(root).despawn(),
        _ => {}
    }
}

fn spawn(commands: &mut Commands) {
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
            node.min_width = px(780.0);
            node.max_width = percent(96.0);
            node.padding = UiRect::all(px(18.0));
            root.spawn((node, background, outline))
                .with_children(|panel| {
                    panel.spawn((label("", kit::size::TITLE, VALUE), HeaderText));
                    panel.spawn((label("", kit::size::BODY, DIM), PurseText));
                    panel.spawn(kit::divider());
                    for index in 0..VISIBLE_ROWS {
                        panel.spawn((label("", kit::size::BODY, VALUE), RowText(index)));
                    }
                    panel.spawn(kit::divider());
                    panel.spawn((label("", kit::size::BODY, style::WARNING), MessageText));
                    panel.spawn((label("", kit::size::SMALL, DIM), HintText));
                });
        });
}

/// The display name of an item.
fn item_name(content: &GameContent, item: &Item) -> String {
    match item {
        Item::Module(id) => content
            .db()
            .module(id)
            .map_or_else(|| id.to_string(), |def| def.name.clone()),
        Item::Hull(id) => content
            .db()
            .ship(id)
            .map_or_else(|| id.to_string(), |def| format!("{} hull", def.name)),
    }
}

fn screen_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut campaign: ResMut<ActiveCampaign>,
    mut screen: ResMut<StationScreen>,
    content: Res<GameContent>,
    mut mode: ResMut<RefitMode>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(mut dock) = campaign.0.docked() else {
        return;
    };
    let has_yard = !dock.items().is_empty();
    // A shipyard refits the fleet with the spare modules in the hold.
    if keys.just_pressed(KeyCode::KeyR) && has_yard {
        *mode = RefitMode::Campaign;
        next.set(AppState::Hangar);
        return;
    }
    if keys.just_pressed(KeyCode::Tab) && has_yard {
        screen.tab = match screen.tab {
            Tab::Goods => Tab::Yard,
            Tab::Yard => Tab::Repair,
            Tab::Repair => Tab::Goods,
        };
        screen.selected = 0;
        screen.message.clear();
    }
    if screen.tab != Tab::Goods && !has_yard {
        screen.tab = Tab::Goods;
    }
    let len = match screen.tab {
        Tab::Goods => dock.rows().len(),
        Tab::Yard => dock.items().len(),
        Tab::Repair => dock.campaign().ships.len(),
    };
    if len == 0 {
        return;
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        screen.selected = (screen.selected + len - 1) % len;
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        screen.selected = (screen.selected + 1) % len;
    }
    screen.selected = screen.selected.min(len - 1);

    match screen.tab {
        Tab::Goods => goods_input(&keys, &mut dock, &mut screen, &content),
        Tab::Yard => {
            if keys.just_pressed(KeyCode::KeyB) {
                let item = dock.items()[screen.selected].item.clone();
                let name = item_name(&content, &item);
                screen.message = match dock.buy_item(&item) {
                    Ok(cost) => format!("Bought {name} for {cost}"),
                    Err(error) => error.to_string(),
                };
            }
        }
        Tab::Repair => {
            if keys.just_pressed(KeyCode::KeyB) {
                let name = ship_name(&content, &dock.campaign().ships[screen.selected]);
                screen.message = match dock.repair(screen.selected) {
                    Ok(0) => format!("{name} needs no repairs"),
                    Ok(cost) => format!("Repaired {name} for {cost}"),
                    Err(error) => error.to_string(),
                };
            }
        }
    }
}

/// The display name of one of the player's ships.
fn ship_name(content: &GameContent, ship: &alpha_content::defs::ShipSpawn) -> String {
    ship.name.clone().unwrap_or_else(|| {
        content
            .db()
            .ship(&ship.ship)
            .map_or_else(|| ship.ship.to_string(), |def| def.name.clone())
    })
}

fn goods_input(
    keys: &ButtonInput<KeyCode>,
    dock: &mut alpha_campaign::Dock<'_>,
    screen: &mut StationScreen,
    content: &GameContent,
) {
    if keys.just_pressed(KeyCode::ArrowRight) {
        screen.step = (screen.step + 1) % STEPS.len();
    }
    if keys.just_pressed(KeyCode::ArrowLeft) {
        screen.step = (screen.step + STEPS.len() - 1) % STEPS.len();
    }
    let rows = dock.rows();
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
        screen.message = result.unwrap_or_else(|error| error.to_string());
    }
}

/// The text of every line of the current tab, and whether it can be bought.
fn list_lines(
    tab: Tab,
    dock: &alpha_campaign::Dock<'_>,
    content: &GameContent,
) -> Vec<(String, bool)> {
    let db = content.db();
    match tab {
        Tab::Goods => dock
            .rows()
            .iter()
            .map(|row| {
                let name = db
                    .good(&row.good)
                    .map_or_else(|| row.good.to_string(), |def| def.name.clone());
                (
                    format!(
                        "{name:<24} stock {:>8.0} / {:<8.0}  buy {:>6.0}  sell {:>6.0}  hold {:>4}",
                        row.stock, row.target, row.buy, row.sell, row.carrying
                    ),
                    true,
                )
            })
            .collect(),
        Tab::Yard => dock
            .items()
            .iter()
            .map(|row| {
                let name = item_name(content, &row.item);
                let spares = match &row.item {
                    Item::Module(module) => dock.campaign().player.modules.get(module).copied(),
                    Item::Hull(_) => None,
                }
                .map_or(String::new(), |count| format!("  (own {count})"));
                match &row.quote {
                    Ok(quote) => (format!("{name:<28} {:>8.0}{spares}", quote.price), true),
                    Err(error) => (format!("{name:<28} {}", reason(error)), false),
                }
            })
            .collect(),
        Tab::Repair => dock
            .campaign()
            .ships
            .iter()
            .enumerate()
            .map(|(index, ship)| {
                let name = ship_name(content, ship);
                let Some(condition) = &ship.condition else {
                    return (format!("{name:<28} undamaged"), false);
                };
                let down = condition
                    .modules
                    .iter()
                    .filter(|module| module.offline)
                    .count();
                let damage = format!(
                    "hull {:>3.0}% damaged, {} module(s) damaged, {down} down",
                    condition.hull_damage() * 100.0,
                    condition.modules.len()
                );
                match dock.repair_quote(index) {
                    Ok(Some(quote)) => (
                        format!("{name:<28} {damage}  repair {:>8.0}", quote.price),
                        true,
                    ),
                    Ok(None) => (format!("{name:<28} undamaged"), false),
                    Err(error) => (format!("{name:<28} {damage}  {}", reason(&error)), false),
                }
            })
            .collect(),
    }
}

/// First row of the window that keeps `selected` visible in a list of `len`.
fn window_start(selected: usize, len: usize) -> usize {
    selected
        .saturating_sub(VISIBLE_ROWS / 2)
        .min(len.saturating_sub(VISIBLE_ROWS))
}

#[allow(clippy::type_complexity)]
fn update_screen(
    mut campaign: ResMut<ActiveCampaign>,
    screen: Res<StationScreen>,
    content: Res<GameContent>,
    mut texts: ParamSet<(
        Query<&mut Text, With<HeaderText>>,
        Query<&mut Text, With<PurseText>>,
        Query<&mut Text, With<MessageText>>,
        Query<&mut Text, With<HintText>>,
        Query<(&RowText, &mut Text, &mut TextColor)>,
    )>,
) {
    let Some(dock) = campaign.0.docked() else {
        return;
    };
    let db = content.db();
    let id = dock.station();
    let campaign = dock.campaign();
    let station = campaign.system.station(id);
    let state = campaign.economy.station(id);
    let owner_name = db
        .faction(&state.owner)
        .map_or("unknown", |faction| faction.name.as_str());
    let has_yard = state.shipyard;

    if let Ok(mut text) = texts.p0().single_mut() {
        text.0 = format!(
            "{}   ({owner_name}, size {:.1}, population {:.0}%)",
            station.name,
            state.size,
            state.population * 100.0
        );
    }
    if let Ok(mut text) = texts.p1().single_mut() {
        let tabs = if has_yard {
            match screen.tab {
                Tab::Goods => "[Goods] Shipyard Repair",
                Tab::Yard => "Goods [Shipyard] Repair",
                Tab::Repair => "Goods Shipyard [Repair]",
            }
        } else {
            "[Goods]"
        };
        text.0 = format!(
            "Credits {}   Hold {:.0}/{:.0}   {tabs}",
            campaign.player.credits,
            dock.cargo_volume(),
            campaign.player.capacity,
        );
    }
    if let Ok(mut text) = texts.p2().single_mut() {
        text.0.clone_from(&screen.message);
    }
    if let Ok(mut text) = texts.p3().single_mut() {
        text.0 = match screen.tab {
            Tab::Goods => format!(
                "Up/Down good | Left/Right quantity ({}) | B buy | S sell | M buy max | A sell all{} | E or Esc undock",
                STEPS[screen.step],
                if has_yard { " | Tab shipyard | R refit" } else { "" }
            ),
            Tab::Yard => {
                "Up/Down item | B buy (modules go to the hold's spares, hulls join the fleet) | Tab goods | R refit | E or Esc undock"
                    .to_owned()
            }
            Tab::Repair => "Up/Down ship | B repair fully | Tab goods | R refit (damaged modules stay fitted) | E or Esc undock"
                .to_owned(),
        };
    }

    let lines = list_lines(screen.tab, &dock, &content);
    let start = window_start(screen.selected, lines.len());
    for (RowText(index), mut text, mut color) in &mut texts.p4() {
        let Some((line, available)) = lines.get(start + index) else {
            text.0.clear();
            continue;
        };
        let selected = start + index == screen.selected;
        text.0 = format!("{} {line}", if selected { ">" } else { " " });
        color.0 = if selected {
            style::ACCENT
        } else if *available {
            VALUE
        } else {
            DIM
        };
    }
}

/// A short reason an item cannot be bought here.
fn reason(refusal: &ItemRefusal) -> String {
    match refusal {
        ItemRefusal::TierTooHigh => "needs better standing".to_owned(),
        ItemRefusal::Missing(what) => format!("yard lacks {what}"),
        other => other.to_string(),
    }
}
