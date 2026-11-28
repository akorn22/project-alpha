//! Rounds of a campaign encounter in the combat arena: keeping track of who is
//! still alive and what damage they carry, and writing the result back.

use alpha_campaign::{Aftermath, Fate, RoundResult};
use alpha_content::defs::ScenarioDef;
use bevy::prelude::*;
use std::fmt::Write as _;

use super::ActiveCampaign;
use crate::content::GameContent;
use crate::ship::arena::SpawnSlot;
use crate::ship::{Health, ShipSystems, Team, condition_of};
use crate::state::AppState;

/// The round in progress: set when the player starts one from the pre-battle
/// screen, taken away again once its result has been applied.
#[derive(Resource, Debug, Clone)]
pub(crate) struct CampaignBattle {
    pub scenario: ScenarioDef,
}

/// How every ship of each side stands, by arena slot, refreshed at the end of
/// every frame so it is exact when combat ends.
#[derive(Resource, Debug, Clone, Default)]
pub(super) struct BattleTally(pub RoundResult);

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

fn begin_tally(mut commands: Commands, battle: Res<CampaignBattle>) {
    let scenario = &battle.scenario;
    commands.insert_resource(BattleTally(RoundResult {
        player: vec![Fate::Destroyed; 1 + scenario.allies.len()],
        enemy: vec![Fate::Destroyed; scenario.hostiles.len()],
    }));
}

fn update_tally(mut tally: ResMut<BattleTally>, ships: Query<(&SpawnSlot, &Health, &ShipSystems)>) {
    let tally = &mut tally.0;
    tally.player.fill(Fate::Destroyed);
    tally.enemy.fill(Fate::Destroyed);
    for (slot, health, systems) in &ships {
        if health.is_destroyed() {
            continue;
        }
        let side = match slot.team {
            Team::Player => &mut tally.player,
            Team::Hostile => &mut tally.enemy,
        };
        if let Some(fate) = side.get_mut(slot.index) {
            *fate = Fate::Survived(condition_of(health, systems));
        }
    }
}

/// The fight is over: apply what happened to the campaign and go back to the map
/// (or to the menu if the whole fleet is lost).
#[allow(clippy::too_many_arguments)]
fn resolve(
    mut commands: Commands,
    state: Res<State<AppState>>,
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
    let mut result = tally.0.clone();
    // The outcome check is exact about the two ends of a fight, whatever the
    // last frame's tally saw.
    match state.get() {
        AppState::Dead => {
            if let Some(flagship) = result.player.first_mut() {
                *flagship = Fate::Destroyed;
            }
        }
        _ => result.enemy.fill(Fate::Destroyed),
    }
    let Some(after) = campaign.0.finish_round(&result) else {
        // Both sides have ships left: back to the pre-battle screen.
        next.set(AppState::Campaign);
        return;
    };
    if after.fleet_lost {
        info!("the whole fleet was lost; the campaign is over");
        commands.remove_resource::<ActiveCampaign>();
        next.set(AppState::MainMenu);
        return;
    }
    if let Err(error) = campaign.0.refresh_capacity(content.db()) {
        warn!(%error, "could not recompute the hold after the fight");
    }
    notice.text = aftermath_text(&after);
    notice.until = time.elapsed_secs() + 12.0;
    next.set(AppState::Campaign);
}

/// One line about how an encounter ended.
pub(super) fn aftermath_text(after: &Aftermath) -> String {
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
    text
}
