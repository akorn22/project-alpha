//! The outcome checks: the player dying and the last hostile dying.

use bevy::prelude::*;

use crate::ship::arena::Encounter;
use crate::ship::{Health, PlayerShip, Team};
use crate::state::AppState;

pub(super) fn check_outcome(
    encounter: Option<Res<Encounter>>,
    player: Query<&Health, With<PlayerShip>>,
    ships: Query<(&Health, &Team), Without<PlayerShip>>,
    mut next: ResMut<NextState<AppState>>,
    campaign_battle: Option<Res<crate::campaign::CampaignBattle>>,
) {
    // A campaign round ends on its own terms (see `campaign::battle`).
    if campaign_battle.is_some() {
        return;
    }
    // A missing/despawned player must never turn a mutual kill into a win.
    let Ok(player) = player.single() else {
        return;
    };
    if player.is_destroyed() {
        return;
    }
    // Scenarios with no hostiles are free-flight/test setups, not victories.
    if encounter.is_none_or(|encounter| encounter.hostiles == 0) {
        return;
    }
    // Only hostile ships count; allies also have AiPilot.
    let hostiles_alive = ships
        .iter()
        .any(|(health, team)| *team == Team::Hostile && !health.is_destroyed());
    if !hostiles_alive {
        next.set(AppState::Victory);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use alpha_sim::damage::{ShipHealth, Structure};

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<NextState<AppState>>()
            .add_systems(Update, check_outcome);
        app
    }

    fn spawn_player(app: &mut App, hull: f32) {
        app.world_mut().spawn((
            PlayerShip,
            Health(ShipHealth::new(Structure::new(hull), Vec::new())),
        ));
    }

    #[test]
    fn no_player_means_no_victory() {
        let mut app = app();
        app.insert_resource(Encounter { hostiles: 1 });
        app.update();
        assert!(matches!(
            app.world().resource::<NextState<AppState>>(),
            NextState::Unchanged
        ));
    }

    #[test]
    fn a_dead_player_does_not_win() {
        let mut app = app();
        app.insert_resource(Encounter { hostiles: 1 });
        spawn_player(&mut app, 0.0);
        app.update();
        assert!(matches!(
            app.world().resource::<NextState<AppState>>(),
            NextState::Unchanged
        ));
    }

    #[test]
    fn a_scenario_without_hostiles_is_not_a_victory() {
        let mut app = app();
        app.insert_resource(Encounter { hostiles: 0 });
        spawn_player(&mut app, 100.0);
        app.update();
        assert!(matches!(
            app.world().resource::<NextState<AppState>>(),
            NextState::Unchanged
        ));
    }

    #[test]
    fn clearing_the_hostiles_wins() {
        let mut app = app();
        app.insert_resource(Encounter { hostiles: 1 });
        spawn_player(&mut app, 100.0);
        app.update();
        assert!(matches!(
            app.world().resource::<NextState<AppState>>(),
            NextState::Pending(AppState::Victory)
        ));
    }
}
