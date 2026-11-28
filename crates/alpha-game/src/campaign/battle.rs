//! Rounds of a campaign encounter in the combat arena: keeping track of who is
//! still alive and what damage they carry, and writing the result back.

use alpha_campaign::{Aftermath, Fate, RoundResult, Side};
use alpha_content::defs::ScenarioDef;
use bevy::prelude::*;
use std::fmt::Write as _;

use super::ActiveCampaign;
use super::transit::Transit;
use crate::content::GameContent;
use crate::ship::arena::SpawnSlot;
use crate::ship::fleet::{FleetCommand, FleetOrder};
use crate::ship::{Health, ShipBody, ShipSystems, Team, condition_of};
use crate::state::AppState;

/// The round in progress: set when the player starts one from the pre-battle
/// screen, taken away again once its result has been applied.
#[derive(Resource, Debug, Clone)]
pub(crate) struct CampaignBattle {
    pub scenario: ScenarioDef,
    /// The side running for its edge, in a breakaway round.
    pub breakaway: Option<alpha_campaign::Side>,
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
                (
                    begin_tally,
                    breakaway_orders.after(crate::ship::fleet::reset_orders),
                )
                    .run_if(resource_exists::<CampaignBattle>),
            )
            .add_systems(
                Update,
                apply_fatigue
                    .run_if(in_state(AppState::Combat))
                    .run_if(resource_exists::<CampaignBattle>),
            )
            .add_systems(
                Last,
                (update_tally, end_round)
                    .chain()
                    .run_if(in_state(AppState::Combat))
                    .run_if(resource_exists::<BattleTally>),
            );
    }
}

/// In a breakaway round where the player flees, the wingmen start out under
/// the retreat order.
fn breakaway_orders(battle: Res<CampaignBattle>, mut command: ResMut<FleetCommand>) {
    if battle.breakaway == Some(Side::Player) {
        command.order = FleetOrder::Retreat;
    }
}

/// Every ship entering a round fights at its side's fatigue: less thrust,
/// slower weapon recharge and shield regeneration.
fn apply_fatigue(
    campaign: Res<ActiveCampaign>,
    mut ships: Query<(&SpawnSlot, &mut ShipBody, &mut ShipSystems, &mut Health), Added<SpawnSlot>>,
) {
    for (slot, mut body, mut systems, mut health) in &mut ships {
        let factor = campaign.0.fatigue_factor(match slot.team {
            Team::Player => Side::Player,
            Team::Hostile => Side::Enemy,
        });
        tire(factor, &mut body, &mut systems, &mut health);
    }
}

/// Scale a ship's thrust, weapon recharge and shield regeneration by `factor`.
fn tire(factor: f32, body: &mut ShipBody, systems: &mut ShipSystems, health: &mut Health) {
    if factor >= 1.0 || factor <= 0.0 {
        return;
    }
    for thruster in &mut body.params.thrusters {
        thruster.thrust *= factor;
    }
    body.params.allocate();
    for weapon in systems
        .modules
        .iter_mut()
        .filter_map(|module| module.weapon.as_mut())
    {
        weapon.spec.firing.cooldown /= factor;
        weapon.spec.firing.interval /= factor;
        if let Some(ammo) = &mut weapon.spec.ammo {
            ammo.reload_time /= factor;
        }
    }
    if let Some(shield) = &mut health.shield {
        shield.regen *= factor;
    }
}

fn begin_tally(mut commands: Commands, battle: Res<CampaignBattle>) {
    let scenario = &battle.scenario;
    commands.insert_resource(BattleTally(RoundResult {
        player: vec![Fate::Destroyed; 1 + scenario.allies.len()],
        enemy: vec![Fate::Destroyed; scenario.hostiles.len()],
    }));
}

fn update_tally(
    mut tally: ResMut<BattleTally>,
    ships: Query<(&SpawnSlot, &Health, &ShipSystems, Option<&Transit>)>,
) {
    let tally = &mut tally.0;
    // A ship that left at its edge keeps that fate; everything else is
    // destroyed unless it is still in the arena.
    for fate in tally.player.iter_mut().chain(&mut tally.enemy) {
        if !matches!(fate, Fate::Retreated(_)) {
            *fate = Fate::Destroyed;
        }
    }
    for (slot, health, systems, transit) in &ships {
        // A ship flying out has already left the round.
        if health.is_destroyed() || transit.is_some_and(|transit| transit.leaving) {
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

/// The round is over once a side has no ship left in the arena (destroyed or
/// retreated): apply what happened to the campaign and go back to the map (or
/// to the menu if the whole fleet is lost).
#[allow(clippy::too_many_arguments)]
fn end_round(
    mut commands: Commands,
    tally: Res<BattleTally>,
    transits: Query<&Transit>,
    campaign: Option<ResMut<ActiveCampaign>>,
    content: Res<GameContent>,
    time: Res<Time<Real>>,
    mut notice: ResMut<CampaignNotice>,
    mut next: ResMut<NextState<AppState>>,
) {
    let in_arena = |fates: &[Fate]| fates.iter().any(|fate| matches!(fate, Fate::Survived(_)));
    // Let the last ships fly out before leaving the arena.
    if in_arena(&tally.0.player) && in_arena(&tally.0.enemy)
        || transits.iter().any(|transit| transit.leaving)
    {
        return;
    }
    commands.remove_resource::<CampaignBattle>();
    commands.remove_resource::<BattleTally>();
    let Some(mut campaign) = campaign else {
        next.set(AppState::MainMenu);
        return;
    };
    let Some(after) = campaign.0.finish_round(&tally.0) else {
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
    notice.text = aftermath_text("You broke away.", &after);
    notice.until = time.elapsed_secs() + 12.0;
    next.set(AppState::Campaign);
}

/// One line about how an encounter ended; `lead` opens it when no enemy ship
/// was destroyed.
pub(super) fn aftermath_text(lead: &str, after: &Aftermath) -> String {
    let mut text = if after.enemy_destroyed {
        format!("Enemy fleet destroyed. Salvage {} credits.", after.salvage)
    } else if after.enemy_ships_destroyed > 0 {
        format!(
            "{lead} {} enemy ship(s) destroyed. Salvage {} credits.",
            after.enemy_ships_destroyed, after.salvage
        )
    } else {
        lead.to_owned()
    };
    if after.ships_lost > 0 {
        let _ = write!(text, " Lost {} ship(s).", after.ships_lost);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::tests::{module, square_hull};
    use alpha_sim::damage::{ShipHealth, Structure};
    use alpha_sim::flight::{ControlInput, FlightParams, ShipState, Thruster};

    #[test]
    fn tired_ships_push_less_and_reload_slower() {
        let mut body = ShipBody {
            state: ShipState::default(),
            prev: ShipState::default(),
            params: FlightParams {
                thrusters: vec![Thruster::new(Vec2::new(-10.0, 0.0), Vec2::X, 100.0)],
                ..Default::default()
            },
            hull: square_hull(10.0),
            control: ControlInput::default(),
        };
        let spec = alpha_sim::combat::WeaponSpec {
            firing: alpha_sim::combat::FiringSpec {
                burst: 1,
                interval: 0.0,
                cooldown: 0.4,
            },
            ..Default::default()
        };
        let mut gun = module("gun", Vec2::ZERO, 10.0);
        gun.weapon = Some(crate::ship::WeaponRuntime {
            state: alpha_sim::combat::WeaponState::from_spec(&spec),
            spec,
            current_angle: 0.0,
            beam_timer: 0.0,
            beam_active: false,
            group: 1,
        });
        let mut systems = ShipSystems {
            modules: vec![module("engine", Vec2::ZERO, 10.0), gun],
            ..Default::default()
        };
        let cooldown = systems.modules[1]
            .weapon
            .as_ref()
            .unwrap()
            .spec
            .firing
            .cooldown;
        let mut health = Health(ShipHealth::new(Structure::new(100.0), Vec::new()));
        tire(0.5, &mut body, &mut systems, &mut health);
        assert!((body.params.thrusters[0].thrust - 50.0).abs() < 1e-4);
        let after = systems.modules[1]
            .weapon
            .as_ref()
            .unwrap()
            .spec
            .firing
            .cooldown;
        assert!((after - cooldown * 2.0).abs() < 1e-4);

        // Fresh ships are left alone.
        tire(1.0, &mut body, &mut systems, &mut health);
        assert!((body.params.thrusters[0].thrust - 50.0).abs() < 1e-4);
    }
}
