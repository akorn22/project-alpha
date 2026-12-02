//! The screen that opens a mining run: the belt, what the fleet would get out
//! of it, and the ships that take part, chosen as in the pre-battle screen.

use alpha_campaign::{MiningRun, MiningState, Ready, Status};
use alpha_content::defs::{ModuleKind, UtilityEffect};
use alpha_content::prelude::ShipSpawn;
use bevy::prelude::*;

use super::ActiveCampaign;
use super::mining::launch;
use super::prebattle::{
    Action, Requested, ShipRow, action_button, screen_panel, screen_root, ship_row,
};
use crate::content::GameContent;
use crate::render::style;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, GOOD, VALUE, label};

/// What the screen showed last, so it is only built again when that changes.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    status: Vec<Status>,
    selected: usize,
    message: String,
}

#[derive(Resource, Default)]
struct Screen {
    selected: usize,
    message: String,
    shown: Option<Shown>,
}

#[derive(Component)]
struct Root;

pub(super) struct MiningScreenPlugin;

impl Plugin for MiningScreenPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Screen>()
            .add_observer(on_ship_click)
            .add_systems(
                Update,
                (input, sync)
                    .chain()
                    .after(super::input)
                    .run_if(in_state(AppState::Campaign))
                    .run_if(resource_exists::<ActiveCampaign>),
            );
    }
}

fn on_ship_click(
    click: On<PointerClick>,
    rows: Query<&ShipRow>,
    mut screen: ResMut<Screen>,
    campaign: Option<ResMut<ActiveCampaign>>,
) {
    let (Ok(row), Some(mut campaign)) = (rows.get(click.event_target()), campaign) else {
        return;
    };
    if let Some(run) = campaign.0.mining_ready() {
        screen.selected = row.0;
        toggle(run, row.0);
    }
}

fn toggle(run: &mut MiningRun<Ready>, index: usize) {
    let deployed = run.status().get(index) == Some(&Status::Deployed);
    run.set_deployed(index, !deployed);
}

#[allow(clippy::too_many_arguments)]
fn input(
    keys: Res<ButtonInput<KeyCode>>,
    mut requested: ResMut<Requested>,
    mut commands: Commands,
    mut campaign: ResMut<ActiveCampaign>,
    content: Res<GameContent>,
    mut screen: ResMut<Screen>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(run) = campaign.0.mining_ready() else {
        return;
    };
    let action = match requested.0 {
        Some(action @ (Action::StartRun | Action::CancelRun)) => requested.0.take().map(|_| action),
        _ => None,
    };
    let len = run.status().len();
    if keys.just_pressed(KeyCode::ArrowUp) {
        screen.selected = (screen.selected + len - 1) % len;
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        screen.selected = (screen.selected + 1) % len;
    }
    screen.selected = screen.selected.min(len - 1);
    if keys.just_pressed(KeyCode::Space) {
        toggle(run, screen.selected);
    }
    if keys.just_pressed(KeyCode::Escape) || action == Some(Action::CancelRun) {
        campaign.0.cancel_mining();
        return;
    }
    let start = keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter])
        || action == Some(Action::StartRun);
    if start && !launch(&mut campaign.0, content.db(), &mut commands, &mut next) {
        "Send at least one ship.".clone_into(&mut screen.message);
    }
}

/// The best mining efficiency among the deployed ships' weapons, and the
/// farthest any of them pulls ore in from.
fn fleet_mining(content: &GameContent, ships: &[ShipSpawn], status: &[Status]) -> (f32, f32) {
    let db = content.db();
    let (mut efficiency, mut pull) = (0.0_f32, 0.0_f32);
    for (ship, status) in ships.iter().zip(status) {
        if *status != Status::Deployed {
            continue;
        }
        let mut ship_pull = 0.0;
        for fitting in &ship.loadout {
            match db.module(&fitting.module).map(|module| &module.effect) {
                Some(ModuleKind::Weapon { weapon }) => {
                    if let Some(weapon) = db.weapon(weapon) {
                        efficiency = efficiency.max(weapon.mining_efficiency);
                    }
                }
                Some(ModuleKind::Utility {
                    effect: UtilityEffect::Salvage { pull_range, .. },
                }) => ship_pull += *pull_range,
                _ => {}
            }
        }
        pull = pull.max(ship_pull);
    }
    (efficiency, pull)
}

#[allow(clippy::too_many_lines)]
fn sync(
    mut commands: Commands,
    campaign: Res<ActiveCampaign>,
    content: Res<GameContent>,
    mut images: ResMut<Assets<Image>>,
    mut screen: ResMut<Screen>,
    existing: Query<Entity, With<Root>>,
) {
    let campaign = &campaign.0;
    let Some(MiningState::Ready(run)) = campaign.mining() else {
        for root in &existing {
            commands.entity(root).despawn();
        }
        *screen = Screen::default();
        return;
    };
    let wanted = Shown {
        status: run.status().to_vec(),
        selected: screen.selected,
        message: screen.message.clone(),
    };
    if screen.shown.as_ref() == Some(&wanted) && !existing.is_empty() {
        return;
    }
    for root in &existing {
        commands.entity(root).despawn();
    }
    let ore = content
        .db()
        .good(run.ore())
        .map_or_else(|| run.ore().to_string(), |good| good.name.clone());
    let (efficiency, pull) = fleet_mining(&content, &campaign.ships, run.status());
    let root = screen_root(&mut commands, "mining screen");
    commands.entity(root).insert(Root);
    commands.entity(root).with_children(|root| {
        let (node, background, outline) = screen_panel();
        root.spawn((node, background, outline))
            .with_children(|panel| {
                panel.spawn(label(
                    format!("Mine the {}", run.belt_name()),
                    kit::size::TITLE,
                    VALUE,
                ));
                panel.spawn(label(
                    format!(
                        "{ore}, rock density {:.1}   |   room in the hold for {} units",
                        run.richness(),
                        run.room()
                    ),
                    kit::size::SMALL,
                    DIM,
                ));
                panel.spawn(kit::divider());
                panel.spawn(label("Your fleet", kit::size::HEADING, style::ACCENT));
                for (index, (ship, status)) in
                    campaign.ships.iter().zip(run.status()).enumerate()
                {
                    ship_row(
                        panel,
                        &mut images,
                        &content,
                        ship,
                        *status,
                        false,
                        Some((index, index == wanted.selected)),
                    );
                }
                panel.spawn(kit::divider());
                let kept = if efficiency > 0.0 {
                    (
                        format!("Ore kept from a rock: up to {:.0}%", efficiency * 100.0),
                        GOOD,
                    )
                } else {
                    (
                        "No weapon of these ships spares the ore: rocks will be pulverised."
                            .to_owned(),
                        style::WARNING,
                    )
                };
                panel.spawn(label(kept.0, kit::size::BODY, kept.1));
                if pull > 0.0 {
                    panel.spawn(label(
                        format!("Salvage rigs pull ore in from {pull:.0} units"),
                        kit::size::BODY,
                        VALUE,
                    ));
                }
                if !wanted.message.is_empty() {
                    panel.spawn(label(
                        wanted.message.clone(),
                        kit::size::BODY,
                        style::WARNING,
                    ));
                }
                panel
                    .spawn(Node {
                        column_gap: px(8.0),
                        ..default()
                    })
                    .with_children(|buttons| {
                        action_button(buttons, "Start  (Enter)", true, Action::StartRun);
                        action_button(buttons, "Cancel  (Esc)", false, Action::CancelRun);
                    });
                panel.spawn(label(
                    "Up/Down or click a ship, Space to take part or sit out. In the belt: L leaves.",
                    kit::size::SMALL,
                    DIM,
                ));
            });
    });
    screen.shown = Some(wanted);
}

#[cfg(test)]
mod tests {
    use super::super::mining::CampaignMining;
    use super::super::mining_test_support::campaign_in_belt;
    use super::*;

    fn app() -> App {
        let report = alpha_content::fixtures::load();
        let mut campaign = campaign_in_belt(&report.db);
        campaign.begin_mining().unwrap();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<NextState<AppState>>()
            .init_resource::<Requested>()
            .init_resource::<Screen>()
            .insert_resource(GameContent {
                report,
                root: std::path::PathBuf::new(),
            })
            .insert_resource(ActiveCampaign(campaign))
            .add_systems(Update, input);
        app
    }

    fn press(app: &mut App, key: KeyCode) {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(key);
        keys.clear();
        keys.press(key);
        app.update();
    }

    fn status(app: &mut App) -> Vec<Status> {
        app.world_mut()
            .resource_mut::<ActiveCampaign>()
            .0
            .mining_ready()
            .expect("ready")
            .status()
            .to_vec()
    }

    #[test]
    fn space_takes_the_selected_ship_out_and_back_in() {
        let mut app = app();
        assert_eq!(status(&mut app)[0], Status::Deployed);
        press(&mut app, KeyCode::Space);
        assert_eq!(status(&mut app)[0], Status::Reserve);
        press(&mut app, KeyCode::Space);
        assert_eq!(status(&mut app)[0], Status::Deployed);
    }

    #[test]
    fn enter_with_no_ship_says_so_and_with_a_ship_launches_the_run() {
        let mut app = app();
        for index in 0..status(&mut app).len() {
            app.world_mut()
                .resource_mut::<ActiveCampaign>()
                .0
                .mining_ready()
                .unwrap()
                .set_deployed(index, false);
        }
        press(&mut app, KeyCode::Enter);
        assert!(
            app.world()
                .resource::<Screen>()
                .message
                .contains("at least one")
        );
        assert!(app.world().get_resource::<CampaignMining>().is_none());

        app.world_mut()
            .resource_mut::<ActiveCampaign>()
            .0
            .mining_ready()
            .unwrap()
            .set_deployed(0, true);
        press(&mut app, KeyCode::Enter);
        assert!(app.world().get_resource::<CampaignMining>().is_some());
        assert!(matches!(
            app.world().resource::<NextState<AppState>>(),
            NextState::Pending(AppState::Combat) | NextState::PendingIfDifferent(AppState::Combat)
        ));
    }

    #[test]
    fn escape_calls_the_run_off() {
        let mut app = app();
        press(&mut app, KeyCode::Escape);
        assert!(
            app.world()
                .resource::<ActiveCampaign>()
                .0
                .mining()
                .is_none()
        );
    }

    #[test]
    fn the_screen_says_how_much_ore_the_weapons_keep() {
        let report = alpha_content::fixtures::load();
        let content = GameContent {
            report,
            root: std::path::PathBuf::new(),
        };
        let campaign = campaign_in_belt(&content.report.db);
        let all = vec![Status::Deployed; campaign.ships.len()];
        // The starting fleet fits no cutter, so nothing it carries spares ore.
        let (efficiency, _) = fleet_mining(&content, &campaign.ships, &all);
        assert!((0.0..=1.0).contains(&efficiency));
        let mut cutter = campaign.ships[0].clone();
        cutter.loadout.push(alpha_content::defs::MountFitting {
            mount: "nose".into(),
            module: "base.module.cutting_beam".parse().unwrap(),
            group: None,
            autofire: None,
        });
        let (efficiency, _) = fleet_mining(&content, &[cutter], &[Status::Deployed]);
        assert!((efficiency - 0.85).abs() < 1e-6);
        // Held back, the ship does not count.
        let (efficiency, pull) =
            fleet_mining(&content, &campaign.ships, &vec![Status::Reserve; all.len()]);
        assert_eq!((efficiency, pull), (0.0, 0.0));
    }
}
