//! Reserves during a campaign round: the player sends a held-back ship in from
//! the tactical view, and the enemy sends one in while it is the weaker side.

use alpha_campaign::{Fate, Side};
use alpha_content::defs::ShipSpawn;
use bevy::prelude::*;

use super::ActiveCampaign;
use super::battle::{BattleTally, CampaignBattle};
use crate::content::GameContent;
use crate::ship::arena::SpawnSlot;
use crate::ship::fleet::Tactical;
use crate::ship::{Health, Team, spawn_ship};
use crate::state::AppState;
use crate::ui::kit::{self, DIM, VALUE, label};

/// Seconds between the enemy's looks at whether to send a reserve in.
const ENEMY_CHECK_SECS: f32 = 1.0;

/// The panel listing the player's reserves; shown with the tactical view.
#[derive(Component)]
struct ReservePanel;

/// A button that sends the player's ship at this index into the round.
#[derive(Component)]
struct ReserveButton(usize);

pub(super) struct ReservesPlugin;

impl Plugin for ReservesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(AppState::Combat),
            spawn_panel.run_if(resource_exists::<CampaignBattle>),
        )
        .add_systems(
            Update,
            (update_panel, enemy_reinforcements)
                .run_if(in_state(AppState::Combat))
                .run_if(resource_exists::<CampaignBattle>),
        )
        .add_observer(on_reserve_click);
    }
}

fn spawn_panel(mut commands: Commands) {
    let (mut node, background, outline) = kit::panel();
    node.position_type = PositionType::Absolute;
    node.left = px(28.0);
    node.top = percent(30.0);
    node.flex_direction = FlexDirection::Column;
    node.row_gap = px(6.0);
    node.padding = UiRect::all(px(12.0));
    node.display = Display::None;
    commands.spawn((
        Name::new("reserves"),
        node,
        background,
        outline,
        ReservePanel,
        GlobalZIndex(10),
        DespawnOnExit(AppState::Combat),
    ));
}

fn ship_name(content: &GameContent, ship: &ShipSpawn) -> String {
    let hull = content
        .db()
        .ship(&ship.ship)
        .map_or_else(|| ship.ship.to_string(), |def| def.name.clone());
    ship.name
        .as_ref()
        .map_or_else(|| hull.clone(), |name| format!("{name} ({hull})"))
}

/// Show the panel with the tactical view, listing the reserves left.
fn update_panel(
    mut commands: Commands,
    tactical: Res<Tactical>,
    campaign: Res<ActiveCampaign>,
    content: Res<GameContent>,
    mut panel: Query<(Entity, &mut Node), With<ReservePanel>>,
    mut shown: Local<Option<Vec<usize>>>,
) {
    let Ok((entity, mut node)) = panel.single_mut() else {
        return;
    };
    let reserves: Vec<usize> = campaign
        .0
        .round()
        .map(|round| round.reserves(Side::Player).collect())
        .unwrap_or_default();
    let visible = tactical.active && !reserves.is_empty();
    node.display = if visible {
        Display::Flex
    } else {
        Display::None
    };
    if shown.as_ref() == Some(&reserves) {
        return;
    }
    commands.entity(entity).despawn_children();
    commands.entity(entity).with_children(|panel| {
        panel.spawn(label("RESERVES", kit::size::BODY, DIM));
        for index in &reserves {
            let Some(ship) = campaign.0.ships.get(*index) else {
                continue;
            };
            panel
                .spawn((
                    Node {
                        padding: UiRect::axes(px(9.0), px(6.0)),
                        ..default()
                    },
                    BackgroundColor(kit::button_background(true, false)),
                    Outline::new(px(1.0), px(0.0), kit::button_outline(true, false)),
                    ReserveButton(*index),
                ))
                .with_children(|button| {
                    button.spawn(label(
                        format!("Send in {}", ship_name(&content, ship)),
                        kit::size::BODY,
                        VALUE,
                    ));
                });
        }
    });
    *shown = Some(reserves);
}

#[allow(clippy::too_many_arguments)]
fn on_reserve_click(
    click: On<PointerClick>,
    buttons: Query<&ReserveButton>,
    mut commands: Commands,
    mut campaign: Option<ResMut<ActiveCampaign>>,
    tally: Option<ResMut<BattleTally>>,
    battle: Option<Res<CampaignBattle>>,
    content: Res<GameContent>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let Ok(ReserveButton(index)) = buttons.get(click.event_target()) else {
        return;
    };
    let (Some(campaign), Some(mut tally), Some(battle)) = (campaign.as_mut(), tally, battle) else {
        return;
    };
    send_in(
        &mut commands,
        &content,
        &mut meshes,
        &mut materials,
        &mut campaign.0,
        &mut tally,
        &battle,
        Side::Player,
        *index,
    );
}

/// While the enemy has reserves and less hull left in the round than the
/// player, it sends one in.
#[allow(clippy::too_many_arguments)]
fn enemy_reinforcements(
    mut commands: Commands,
    mut campaign: ResMut<ActiveCampaign>,
    tally: Option<ResMut<BattleTally>>,
    battle: Res<CampaignBattle>,
    content: Res<GameContent>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    ships: Query<(&Team, &Health)>,
    time: Res<Time>,
    mut since: Local<f32>,
) {
    *since += time.delta_secs();
    if *since < ENEMY_CHECK_SECS {
        return;
    }
    *since = 0.0;
    let Some(mut tally) = tally else {
        return;
    };
    let Some(reserve) = campaign
        .0
        .round()
        .and_then(|round| round.reserves(Side::Enemy).next())
    else {
        return;
    };
    let hull = |side: Team| -> f32 {
        ships
            .iter()
            .filter(|(team, health)| **team == side && !health.is_destroyed())
            .map(|(_, health)| health.structure.current)
            .sum()
    };
    if hull(Team::Hostile) < hull(Team::Player) {
        send_in(
            &mut commands,
            &content,
            &mut meshes,
            &mut materials,
            &mut campaign.0,
            &mut tally,
            &battle,
            Side::Enemy,
            reserve,
        );
    }
}

/// Bring a reserve ship into the arena and into the tally.
#[allow(clippy::too_many_arguments)]
fn send_in(
    commands: &mut Commands,
    content: &GameContent,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    campaign: &mut alpha_campaign::Campaign,
    tally: &mut BattleTally,
    battle: &CampaignBattle,
    side: Side,
    index: usize,
) {
    let Some((slot, ship)) = campaign.reinforce(side, index) else {
        return;
    };
    let (team, fates) = match side {
        Side::Player => (Team::Player, &mut tally.0.player),
        Side::Enemy => (Team::Hostile, &mut tally.0.enemy),
    };
    debug_assert_eq!(slot, fates.len(), "slots follow the tally");
    fates.push(Fate::Survived(ship.condition.clone()));
    info!(?side, index, slot, "reserve sent in");
    if let Some(entity) = spawn_ship(
        commands,
        content.db(),
        meshes,
        materials,
        &ship,
        team,
        false,
        battle.scenario.id.as_str(),
    ) {
        commands
            .entity(entity)
            .insert(SpawnSlot { team, index: slot });
    }
}
