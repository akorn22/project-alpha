//! A mining run in the combat arena: starting it from the map, keeping track of
//! the ore and the ships, and writing the outcome back when it ends.
//!
//! The run ends when the hold has no room for more ore, when the player leaves
//! (L), or when every ship is gone.

use alpha_campaign::{Aftermath, Campaign, Fate, LogKind, MiningOutcome, MiningState};
use alpha_content::defs::ScenarioDef;
use bevy::prelude::*;

use super::{ActiveCampaign, Modals};
use crate::combat::mining::OreHaul;
use crate::content::GameContent;
use crate::render::style;
use crate::ship::arena::SpawnSlot;
use crate::ship::{Health, ShipSystems, Team, condition_of};
use crate::state::AppState;
use crate::ui::kit::{self, BAD, DIM, GOOD, VALUE, label};

/// The run in progress: set when it starts on the map, taken away again once
/// its outcome has been applied.
#[derive(Resource, Debug, Clone)]
pub(crate) struct CampaignMining {
    pub scenario: ScenarioDef,
    /// Units of ore the hold has room for.
    pub room: u32,
}

/// How long the run has lasted and how every ship stands, by arena slot.
#[derive(Resource, Debug, Clone, Default)]
struct MiningTally {
    seconds: f32,
    fates: Vec<Fate>,
}

#[derive(Component)]
struct MiningStatus;

pub(super) struct MiningPlugin;

impl Plugin for MiningPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            open_hotkey
                .after(super::CampaignInput)
                .run_if(in_state(AppState::Campaign))
                .run_if(resource_exists::<ActiveCampaign>),
        )
        .add_systems(
            OnEnter(AppState::Combat),
            begin.run_if(resource_exists::<CampaignMining>),
        )
        .add_systems(
            Last,
            (update_tally, update_status, end_run)
                .chain()
                .run_if(in_state(AppState::Combat))
                .run_if(resource_exists::<MiningTally>),
        );
    }
}

/// Open a run in the belt the fleet is in, or say why it cannot: the screen
/// that picks the ships takes over once it is open.
pub(super) fn open(campaign: &mut Campaign) {
    if let Err(error) = campaign.begin_mining() {
        campaign.log(LogKind::World, format!("Cannot mine: {error}."), None);
    }
}

/// M opens a mining run in the belt the fleet is in.
fn open_hotkey(
    keys: Res<ButtonInput<KeyCode>>,
    mut campaign: ResMut<ActiveCampaign>,
    modal: Modals,
) {
    let campaign = &mut campaign.0;
    if keys.just_pressed(KeyCode::KeyM)
        && !modal.any_open()
        && campaign.wreckage().is_none()
        && campaign.encounter().is_none()
        && campaign.mining().is_none()
        && !campaign.is_docked()
    {
        open(campaign);
    }
}

/// Start the run that is ready with the ships that take part and go to the
/// arena. False when no ship takes part.
pub(super) fn launch(
    campaign: &mut Campaign,
    db: &alpha_content::ContentDb,
    commands: &mut Commands,
    next: &mut NextState<AppState>,
) -> bool {
    let Some(scenario) = campaign.start_mining(db) else {
        return false;
    };
    let Some(MiningState::Running(run)) = campaign.mining() else {
        return false;
    };
    info!(scenario = %scenario.id, room = run.room(), "mining run starts");
    commands.insert_resource(CampaignMining {
        scenario,
        room: run.room(),
    });
    next.set(AppState::Combat);
    true
}

fn begin(mut commands: Commands, mining: Res<CampaignMining>) {
    commands.insert_resource(MiningTally {
        seconds: 0.0,
        fates: vec![Fate::Destroyed; 1 + mining.scenario.allies.len()],
    });
    commands.spawn((
        Name::new("mining status"),
        label("", kit::size::TITLE, kit::ACCENT),
        Node {
            position_type: PositionType::Absolute,
            top: px(16.0),
            width: percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::justify(Justify::Center),
        MiningStatus,
        DespawnOnExit(AppState::Combat),
    ));
}

fn update_tally(
    time: Res<Time>,
    mut tally: ResMut<MiningTally>,
    ships: Query<(&SpawnSlot, &Health, &ShipSystems)>,
) {
    tally.seconds += time.delta_secs();
    tally.fates.fill(Fate::Destroyed);
    for (slot, health, systems) in &ships {
        if slot.team != Team::Player || health.is_destroyed() {
            continue;
        }
        if let Some(fate) = tally.fates.get_mut(slot.index) {
            *fate = Fate::Survived(condition_of(health, systems));
        }
    }
}

fn update_status(
    tally: Res<MiningTally>,
    mining: Res<CampaignMining>,
    haul: Res<OreHaul>,
    mut text: Query<&mut Text, With<MiningStatus>>,
) {
    let Ok(mut text) = text.single_mut() else {
        return;
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (ore, seconds) = (haul.ore.max(0.0) as u32, tally.seconds as u32);
    text.0 = format!(
        "Ore {ore} / {}   {}:{:02}   [L] leave the belt",
        mining.room,
        seconds / 60,
        seconds % 60
    );
}

/// Settle the run once the hold is full, the player leaves or no ship is left,
/// and go back to the map.
#[allow(clippy::too_many_arguments)]
fn end_run(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    tally: Res<MiningTally>,
    mining: Res<CampaignMining>,
    haul: Res<OreHaul>,
    campaign: Option<ResMut<ActiveCampaign>>,
    content: Res<GameContent>,
    mut report: ResMut<super::report::Report>,
    mut next: ResMut<NextState<AppState>>,
) {
    #[allow(clippy::cast_precision_loss)]
    let full = haul.ore >= mining.room as f32;
    let all_gone = tally.fates.iter().all(|fate| *fate == Fate::Destroyed);
    if !(full || all_gone || keys.just_pressed(KeyCode::KeyL)) {
        return;
    }
    commands.remove_resource::<CampaignMining>();
    commands.remove_resource::<MiningTally>();
    let Some(mut campaign) = campaign else {
        next.set(AppState::MainMenu);
        return;
    };
    let (belt, ore) = match campaign.0.mining() {
        Some(MiningState::Running(run)) => (run.belt_name().to_owned(), run.ore().clone()),
        _ => (
            String::new(),
            alpha_content::id::GoodId::new("none").expect("valid"),
        ),
    };
    let outcome = MiningOutcome {
        ore: haul.ore,
        seconds: tally.seconds,
        fates: tally.fates.clone(),
    };
    let Some(after) = campaign.0.finish_mining(content.db(), &outcome) else {
        next.set(AppState::Campaign);
        return;
    };
    let name = content
        .db()
        .good(&ore)
        .map_or_else(|| ore.to_string(), |good| good.name.clone());
    let mut lines = vec![(
        format!("Ore        +{} {name}", after.ore),
        if after.ore > 0 { GOOD } else { DIM },
    )];
    if after.ore_lost > 0 {
        lines.push((
            format!("           {} more did not fit in the hold", after.ore_lost),
            style::WARNING,
        ));
    }
    lines.push((format!("Time       {:.1} days", after.days), VALUE));
    if after.ships_lost > 0 {
        lines.push((format!("Lost       {} ship(s)", after.ships_lost), BAD));
    }
    if after.contact {
        lines.push(("A hostile fleet has caught up with you.".to_owned(), BAD));
    }
    let title = if after.fleet_lost {
        "Your fleet was lost".to_owned()
    } else {
        format!("Mined the {belt}")
    };
    let survivors = campaign.0.ships.clone();
    report.open_mining(
        &title,
        Aftermath {
            fleet_lost: after.fleet_lost,
            ships_lost: after.ships_lost,
            enemy_ships_destroyed: 0,
            enemy_destroyed: false,
            wreckage: false,
            lost: after.lost,
            destroyed: Vec::new(),
            survivors,
            bounties: Vec::new(),
            standing: Vec::new(),
        },
        lines,
    );
    next.set(AppState::Campaign);
}

#[cfg(test)]
mod tests {
    use super::super::mining_test_support::campaign_in_belt;
    use super::*;

    /// A campaign with a run started in a belt that has ore, and the app that
    /// ends it.
    fn running() -> (App, GoodIdForTest) {
        let report = alpha_content::fixtures::load();
        let mut campaign = campaign_in_belt(&report.db);
        campaign.begin_mining().unwrap();
        let db = &report.db;
        let scenario = campaign.start_mining(db).unwrap();
        let Some(MiningState::Running(run)) = campaign.mining() else {
            panic!("running");
        };
        let (room, ore) = (run.room(), run.ore().clone());
        let slots = 1 + scenario.allies.len();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<NextState<AppState>>()
            .init_resource::<super::super::report::Report>()
            .init_resource::<OreHaul>()
            .insert_resource(GameContent {
                report,
                root: std::path::PathBuf::new(),
            })
            .insert_resource(ActiveCampaign(campaign))
            .insert_resource(CampaignMining { scenario, room })
            .insert_resource(MiningTally {
                seconds: 60.0,
                fates: vec![Fate::Survived(None); slots],
            })
            .add_systems(Update, end_run);
        (app, ore)
    }

    type GoodIdForTest = alpha_content::id::GoodId;

    fn next_state(app: &App) -> Option<AppState> {
        match app.world().resource::<NextState<AppState>>() {
            NextState::Pending(state) | NextState::PendingIfDifferent(state) => Some(*state),
            NextState::Unchanged => None,
        }
    }

    #[test]
    fn the_run_goes_on_until_the_hold_is_full_the_player_leaves_or_no_ship_is_left() {
        let (mut app, _) = running();
        app.world_mut().resource_mut::<OreHaul>().ore = 1.0;
        app.update();
        assert!(app.world().get_resource::<CampaignMining>().is_some());
        assert_eq!(next_state(&app), None);

        // L leaves, with what has been collected.
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyL);
        app.update();
        assert!(app.world().get_resource::<CampaignMining>().is_none());
        assert_eq!(next_state(&app), Some(AppState::Campaign));
        assert!(
            app.world()
                .resource::<ActiveCampaign>()
                .0
                .mining()
                .is_none()
        );
    }

    #[test]
    fn a_full_hold_ends_the_run_and_the_ore_and_time_land_in_the_campaign() {
        let (mut app, ore) = running();
        let room = app.world().resource::<CampaignMining>().room;
        #[allow(clippy::cast_precision_loss)]
        {
            app.world_mut().resource_mut::<OreHaul>().ore = room as f32 + 3.0;
        }
        let day = app.world().resource::<ActiveCampaign>().0.day;
        app.update();
        assert_eq!(next_state(&app), Some(AppState::Campaign));
        assert!(
            app.world()
                .resource::<super::super::report::Report>()
                .is_open()
        );
        let campaign = &app.world().resource::<ActiveCampaign>().0;
        assert_eq!(campaign.player.cargo.get(&ore).copied(), Some(room));
        let days = 60.0 * f64::from(alpha_content::defs::MiningRulesDef::default().days_per_second);
        assert!((campaign.day - day - days).abs() < 1e-6);
    }

    #[test]
    fn losing_every_ship_ends_the_run_and_the_fleet() {
        let (mut app, _) = running();
        app.world_mut()
            .resource_mut::<MiningTally>()
            .fates
            .fill(Fate::Destroyed);
        app.update();
        assert!(
            app.world()
                .resource::<super::super::report::Report>()
                .is_open()
        );
        assert_eq!(app.world().resource::<ActiveCampaign>().0.ships.len(), 0);
    }
}

/// A campaign for tests of the mining screens too.
#[cfg(test)]
pub(super) mod test_support {
    use alpha_campaign::{BodyKind, Campaign, generate};
    use alpha_content::ContentDb;
    use bevy::math::DVec2;

    /// A campaign with the fleet in the middle of a belt that has ore.
    pub fn campaign_in_belt(db: &ContentDb) -> Campaign {
        (0..200)
            .find_map(|seed| {
                let mut campaign = Campaign::new(db, generate(db, seed).unwrap(), None).ok()?;
                let middle = campaign.here.system.bodies.iter().find_map(|body| {
                    match (body.kind, &body.ore) {
                        (BodyKind::Belt { inner, outer }, Some(_)) => Some(inner.midpoint(outer)),
                        _ => None,
                    }
                })?;
                campaign.fleet.position = DVec2::new(middle, 0.0);
                Some(campaign)
            })
            .expect("a seed with a belt")
    }
}
