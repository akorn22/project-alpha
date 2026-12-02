//! Leaving a campaign round: a ship that reaches its side's own edge of the
//! arena while its main engines still push it forward can leave the fight
//! (DECISIONS 0036). The player confirms for the flown ship; wingmen under the
//! fleet's retreat order, and hostiles ordered to retreat, leave on their own. When the flown ship is gone,
//! another ship of the fleet takes over.

use alpha_campaign::Fate;
use alpha_content::defs::AiOrder;
use bevy::prelude::*;

use super::battle::{BattleTally, CampaignBattle};
use super::transit::exit;
use crate::ship::arena::{Arena, SpawnSlot};
use crate::ship::fleet::{FleetCommand, FleetOrder};
use crate::ship::{
    AiAvoid, AiPilot, AiTarget, Health, PlayerShip, ShipBody, ShipSystems, Shrouded, Team,
    condition_of,
};
use crate::state::AppState;
use crate::ui::kit::{self, label};

/// The share of a main engine's force that must point forward for it to count.
const FORWARD: f32 = 0.7;

#[derive(Component)]
struct RetreatPrompt;

pub(super) struct RetreatPlugin;

impl Plugin for RetreatPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(AppState::Combat),
            spawn_prompt.run_if(resource_exists::<CampaignBattle>),
        )
        .add_systems(
            Update,
            (take_over, player_retreat, ordered_retreat, update_prompt)
                .chain()
                .run_if(in_state(AppState::Combat))
                .run_if(resource_exists::<CampaignBattle>),
        )
        // A mining run needs a flown ship too.
        .add_systems(
            Update,
            take_over
                .run_if(in_state(AppState::Combat))
                .run_if(resource_exists::<super::CampaignMining>),
        );
    }
}

/// Whether a working, undisrupted engine pushes the ship forward: without one
/// it cannot leave the fight.
pub(crate) fn can_retreat(body: &ShipBody, systems: &ShipSystems) -> bool {
    systems.modules.iter().any(|module| {
        module.operational
            && module.disrupted <= 0.0
            && module
                .thruster
                .and_then(|index| body.params.thrusters.get(index))
                .is_some_and(|thruster| thruster.thrust > 0.0 && thruster.direction.x >= FORWARD)
    })
}

fn spawn_prompt(mut commands: Commands) {
    commands.spawn((
        Name::new("retreat prompt"),
        label("", kit::size::TITLE, kit::ACCENT),
        Node {
            position_type: PositionType::Absolute,
            bottom: percent(24.0),
            width: percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::justify(Justify::Center),
        RetreatPrompt,
        DespawnOnExit(AppState::Combat),
    ));
}

/// Take a ship out of the round: it keeps its damage and can fight again. It
/// flies out past its edge under the shroud and is gone once there.
#[allow(clippy::too_many_arguments)]
fn leave(
    commands: &mut Commands,
    tally: &mut BattleTally,
    arena: &Arena,
    entity: Entity,
    slot: SpawnSlot,
    body: &ShipBody,
    health: &Health,
    systems: &ShipSystems,
) {
    let side = match slot.team {
        Team::Player => &mut tally.0.player,
        Team::Hostile => &mut tally.0.enemy,
    };
    if let Some(fate) = side.get_mut(slot.index) {
        *fate = Fate::Retreated(condition_of(health, systems));
    }
    info!(team = ?slot.team, slot = slot.index, "ship retreated");
    commands
        .entity(entity)
        .remove::<(PlayerShip, AiPilot, AiTarget, AiAvoid)>()
        .insert((exit(arena, slot.team, body.state.pos), Shrouded));
}

#[allow(clippy::type_complexity)]
fn player_retreat(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    arena: Option<Res<Arena>>,
    mut tally: ResMut<BattleTally>,
    player: Query<
        (Entity, &SpawnSlot, &ShipBody, &Health, &ShipSystems),
        (With<PlayerShip>, Without<Shrouded>),
    >,
) {
    if !keys.just_pressed(KeyCode::KeyY) {
        return;
    }
    let (Some(arena), Ok((entity, slot, body, health, systems))) = (arena, player.single()) else {
        return;
    };
    if arena.at_retreat_edge(slot.team, body.state.pos) && can_retreat(body, systems) {
        leave(
            &mut commands,
            &mut tally,
            &arena,
            entity,
            *slot,
            body,
            health,
            systems,
        );
    }
}

#[allow(clippy::type_complexity)]
fn ordered_retreat(
    mut commands: Commands,
    command: Res<FleetCommand>,
    arena: Option<Res<Arena>>,
    mut tally: ResMut<BattleTally>,
    pilots: Query<
        (
            Entity,
            &SpawnSlot,
            &AiPilot,
            &ShipBody,
            &Health,
            &ShipSystems,
        ),
        Without<Shrouded>,
    >,
) {
    let Some(arena) = arena else {
        return;
    };
    for (entity, slot, pilot, body, health, systems) in &pilots {
        // Wingmen follow the fleet order; hostiles their own.
        let ordered = match slot.team {
            Team::Player => command.order == FleetOrder::Retreat,
            Team::Hostile => pilot.order == AiOrder::Retreat,
        };
        if ordered && arena.at_retreat_edge(slot.team, body.state.pos) && can_retreat(body, systems)
        {
            leave(
                &mut commands,
                &mut tally,
                &arena,
                entity,
                *slot,
                body,
                health,
                systems,
            );
        }
    }
}

/// When the flown ship is gone (destroyed or retreated), the first ship of
/// the fleet still in the arena is flown instead.
#[allow(clippy::type_complexity)]
fn take_over(
    mut commands: Commands,
    player: Query<(), With<PlayerShip>>,
    mut wingmen: Query<(Entity, &SpawnSlot, &Health, &mut ShipSystems), With<AiPilot>>,
) {
    if !player.is_empty() {
        return;
    }
    let Some((entity, _, _, mut systems)) = wingmen
        .iter_mut()
        .filter(|(_, slot, health, _)| slot.team == Team::Player && !health.is_destroyed())
        .min_by_key(|(_, slot, _, _)| slot.index)
    else {
        return;
    };
    if systems.selected_groups == 0 {
        systems.selected_groups = 1;
    }
    commands
        .entity(entity)
        .remove::<(AiPilot, AiTarget, AiAvoid)>()
        .insert(PlayerShip);
    info!(?entity, "control passes to another ship");
}

#[allow(clippy::type_complexity)]
fn update_prompt(
    arena: Option<Res<Arena>>,
    player: Query<(&SpawnSlot, &ShipBody, &ShipSystems), (With<PlayerShip>, Without<Shrouded>)>,
    mut prompt: Query<&mut Text, With<RetreatPrompt>>,
) {
    let Ok(mut text) = prompt.single_mut() else {
        return;
    };
    let line = match (arena, player.single()) {
        (Some(arena), Ok((slot, body, systems)))
            if arena.at_retreat_edge(slot.team, body.state.pos) =>
        {
            if can_retreat(body, systems) {
                "Y: retreat from the fight"
            } else {
                "Your main engines are down: you cannot leave"
            }
        }
        _ => "",
    };
    if text.0 != line {
        line.clone_into(&mut text.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::tests::{module, square_hull};
    use alpha_sim::flight::{ControlInput, FlightParams, ShipState, Thruster};

    #[test]
    fn only_a_working_forward_engine_lets_a_ship_leave() {
        let body = ShipBody {
            state: ShipState::default(),
            prev: ShipState::default(),
            params: FlightParams {
                thrusters: vec![
                    Thruster::new(Vec2::new(-10.0, 0.0), Vec2::X, 100.0),
                    Thruster::new(Vec2::new(0.0, 5.0), Vec2::NEG_Y, 100.0),
                ],
                ..Default::default()
            },
            hull: square_hull(10.0),
            control: ControlInput::default(),
        };
        let engine = |index: usize| {
            let mut engine = module("engine", Vec2::ZERO, 10.0);
            engine.thruster = Some(index);
            engine
        };
        let mut systems = ShipSystems {
            modules: vec![engine(0), engine(1)],
            ..Default::default()
        };
        assert!(can_retreat(&body, &systems));

        systems.modules[0].operational = false;
        assert!(
            !can_retreat(&body, &systems),
            "a side thruster is not enough"
        );
        systems.modules[0].operational = true;
        systems.modules[0].disrupted = 2.0;
        assert!(!can_retreat(&body, &systems), "nor a disrupted main engine");
    }
}
