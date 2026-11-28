//! Fights that start on the campaign map: handing a contact to the combat
//! arena, keeping track of who is still alive, and writing the result back.

use alpha_campaign::{BattleResult, FleetId};
use alpha_content::defs::{ScenarioDef, ShipCondition};
use bevy::prelude::*;
use std::fmt::Write as _;

use super::ActiveCampaign;
use crate::content::GameContent;
use crate::ship::arena::SpawnSlot;
use crate::ship::{Health, ShipSystems, Team, condition_of};
use crate::state::AppState;

/// The fight in progress: set when a hostile fleet catches the player, taken
/// away again once the result has been applied.
#[derive(Resource, Debug, Clone)]
pub(crate) struct CampaignBattle {
    pub fleet: FleetId,
    pub scenario: ScenarioDef,
}

/// Which ships of each side are still alive and what damage they carry,
/// refreshed at the end of every frame so it is exact when combat ends.
#[derive(Resource, Debug, Clone, Default)]
struct BattleTally {
    player_alive: Vec<bool>,
    enemy_alive: Vec<bool>,
    player_condition: Vec<Option<ShipCondition>>,
    enemy_condition: Vec<Option<ShipCondition>>,
}

/// A one-line message about what just happened, shown for a few seconds.
#[derive(Resource, Debug, Clone, Default)]
pub(super) struct CampaignNotice {
    pub text: String,
    /// Real-time seconds at which it fades.
    pub until: f32,
}

pub(super) struct BattlePlugin;

impl Plugin for BattlePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CampaignNotice>()
            .add_systems(
                Update,
                start_battle
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            )
            .add_systems(
                OnEnter(AppState::Combat),
                begin_tally.run_if(resource_exists::<CampaignBattle>),
            )
            .add_systems(
                Last,
                update_tally
                    .run_if(in_state(AppState::Combat))
                    .run_if(resource_exists::<BattleTally>),
            )
            .add_systems(
                OnEnter(AppState::Victory),
                resolve.run_if(resource_exists::<CampaignBattle>),
            )
            .add_systems(
                OnEnter(AppState::Dead),
                resolve.run_if(resource_exists::<CampaignBattle>),
            );
    }
}

/// A hostile fleet has caught the player: build the arena and go to combat.
fn start_battle(
    mut commands: Commands,
    mut campaign: ResMut<ActiveCampaign>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(fleet) = campaign.0.take_contact() else {
        return;
    };
    let Some(scenario) = campaign.0.battle_scenario(fleet) else {
        return;
    };
    info!(fleet = fleet.0, scenario = %scenario.id, "contact");
    commands.insert_resource(CampaignBattle { fleet, scenario });
    next.set(AppState::Combat);
}

fn begin_tally(mut commands: Commands, battle: Res<CampaignBattle>) {
    let scenario = &battle.scenario;
    let players = 1 + scenario.allies.len();
    let enemies = scenario.hostiles.len();
    commands.insert_resource(BattleTally {
        player_alive: vec![true; players],
        enemy_alive: vec![true; enemies],
        player_condition: vec![None; players],
        enemy_condition: vec![None; enemies],
    });
}

fn update_tally(mut tally: ResMut<BattleTally>, ships: Query<(&SpawnSlot, &Health, &ShipSystems)>) {
    let tally = &mut *tally;
    tally.player_alive.fill(false);
    tally.enemy_alive.fill(false);
    for (slot, health, systems) in &ships {
        if health.is_destroyed() {
            continue;
        }
        let (alive, condition) = match slot.team {
            Team::Player => (&mut tally.player_alive, &mut tally.player_condition),
            Team::Hostile => (&mut tally.enemy_alive, &mut tally.enemy_condition),
        };
        if let (Some(alive), Some(condition)) =
            (alive.get_mut(slot.index), condition.get_mut(slot.index))
        {
            *alive = true;
            *condition = condition_of(health, systems);
        }
    }
}

/// The fight is over: apply what happened to the campaign and go back to the map
/// (or to the menu if the whole fleet is lost).
#[allow(clippy::too_many_arguments)]
fn resolve(
    mut commands: Commands,
    state: Res<State<AppState>>,
    battle: Res<CampaignBattle>,
    tally: Option<Res<BattleTally>>,
    campaign: Option<ResMut<ActiveCampaign>>,
    content: Res<GameContent>,
    time: Res<Time<Real>>,
    mut notice: ResMut<CampaignNotice>,
    mut next: ResMut<NextState<AppState>>,
) {
    commands.remove_resource::<CampaignBattle>();
    commands.remove_resource::<BattleTally>();
    let (Some(tally), Some(mut campaign)) = (tally, campaign) else {
        next.set(AppState::MainMenu);
        return;
    };
    let mut result = BattleResult {
        player_alive: tally.player_alive.clone(),
        enemy_alive: tally.enemy_alive.clone(),
        player_condition: tally.player_condition.clone(),
        enemy_condition: tally.enemy_condition.clone(),
    };
    // The outcome check is exact about the two ends of a fight, whatever the
    // last frame's tally saw.
    match state.get() {
        AppState::Dead => {
            if let Some(flagship) = result.player_alive.first_mut() {
                *flagship = false;
            }
        }
        _ => result.enemy_alive.fill(false),
    }
    let after = campaign.0.resolve_battle(battle.fleet, &result);
    if after.fleet_lost {
        info!("the whole fleet was lost; the campaign is over");
        commands.remove_resource::<ActiveCampaign>();
        next.set(AppState::MainMenu);
        return;
    }
    if let Err(error) = campaign.0.refresh_capacity(content.db()) {
        warn!(%error, "could not recompute the hold after the fight");
    }
    let mut text = if after.enemy_destroyed {
        format!("Enemy fleet destroyed. Salvage {} credits.", after.salvage)
    } else if after.enemy_ships_destroyed > 0 {
        format!(
            "{} enemy ship(s) destroyed. Salvage {} credits.",
            after.enemy_ships_destroyed, after.salvage
        )
    } else {
        "You broke away.".to_owned()
    };
    if after.ships_lost > 0 {
        let _ = write!(text, " Lost {} ship(s).", after.ships_lost);
    }
    notice.text = text;
    notice.until = time.elapsed_secs() + 12.0;
    next.set(AppState::Campaign);
}
