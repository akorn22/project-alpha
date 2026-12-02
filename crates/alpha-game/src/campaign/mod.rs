//! The campaign state: flying one fleet around a generated star system.
//!
//! All the simulation lives in `alpha-campaign`; this module feeds it input,
//! steps it at a fixed rate and draws it (see [`map`] and [`hud`]).

mod battle;
mod cards;
mod hail;
mod hud;
mod intel;
mod inventory;
mod links;
mod logview;
mod map;
mod mining;
mod mining_screen;
#[cfg(test)]
use mining::test_support as mining_test_support;
mod overworld;
mod pick;
mod prebattle;
mod report;
mod reserves;
mod retreat;
mod salvage;
mod sidebar;
mod station;
mod tracked;
mod transit;

use alpha_campaign::{Campaign, LogKind, Target, TimeSpeed};
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::math::DVec2;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::content::GameContent;
use crate::render::backdrop::SkyBrightness;
use crate::ship::flight::cursor_world;
use crate::state::AppState;
use crate::ui::menu::PauseMenu;

pub(crate) use battle::CampaignBattle;
pub(crate) use mining::CampaignMining;

/// The map's keyboard and mouse handling, for systems that must run after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct CampaignInput;

/// The running campaign, present while in [`AppState::Campaign`].
#[derive(Resource)]
pub struct ActiveCampaign(pub Campaign);

/// Seconds of real time not yet turned into fixed campaign steps.
#[derive(Resource, Default)]
struct StepClock(f64);

/// The direction the player steers the fleet this frame.
#[derive(Resource, Default)]
struct Steering(DVec2);

/// A left button press on the map, remembered until it is released: a short
/// press selects what it started on (an interactible, or a waypoint in empty
/// space); holding one that started in empty space steers towards the cursor.
#[derive(Resource, Default)]
struct Pointer {
    press: Option<Press>,
}

struct Press {
    /// The interactible the press started on, if any. Such a press never steers.
    on: Option<Target>,
    /// Real time when it started, in seconds.
    since: f32,
}

/// A press held at least this long in empty space is steering, not a click.
const HOLD_SECS: f32 = 0.18;

/// The speed to return to when unpausing.
#[derive(Resource)]
pub(super) struct ResumeSpeed(TimeSpeed);

/// The player's standing with `faction` and its band, e.g. `standing 12 (neutral)`.
pub(super) fn standing_text(
    campaign: &Campaign,
    faction: &alpha_content::prelude::FactionId,
) -> String {
    let band = match campaign.band(faction) {
        alpha_campaign::Band::Hostile => "hostile",
        alpha_campaign::Band::Neutral => "neutral",
        alpha_campaign::Band::Friendly => "friendly",
    };
    format!("standing {:.0} ({band})", campaign.standing(faction))
}

/// The folder of save slots: `$ALPHA_SAVES`, or `saves` in the working directory.
pub(crate) fn save_dir() -> std::path::PathBuf {
    std::env::var_os("ALPHA_SAVES").map_or_else(
        || std::path::PathBuf::from("saves"),
        std::path::PathBuf::from,
    )
}

/// How often the campaign saves itself, in real seconds.
const AUTOSAVE_SECS: f32 = 300.0;

pub struct CampaignPlugin;

impl Plugin for CampaignPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StepClock>()
            .init_resource::<Steering>()
            .init_resource::<Pointer>()
            .insert_resource(ResumeSpeed(TimeSpeed::X1))
            .add_plugins((
                map::MapPlugin,
                hail::HailPlugin,
                hud::CampaignHudPlugin,
                battle::BattlePlugin,
                cards::CardsPlugin,
                logview::LogViewPlugin,
                prebattle::PreBattlePlugin,
                report::ReportPlugin,
                reserves::ReservesPlugin,
                retreat::RetreatPlugin,
                salvage::SalvagePlugin,
                sidebar::SidebarPlugin,
                station::StationPlugin,
                transit::TransitPlugin,
            ))
            // The key-opened window and its tabs, the links inside jobs, the
            // tracked list.
            .add_plugins((
                overworld::OverworldPlugin,
                intel::IntelPlugin,
                inventory::InventoryPlugin,
                links::LinksPlugin,
                mining::MiningPlugin,
                mining_screen::MiningScreenPlugin,
                tracked::TrackedPlugin,
            ))
            .add_systems(OnEnter(AppState::Campaign), start)
            .add_systems(OnExit(AppState::Campaign), leave)
            .add_systems(OnEnter(AppState::MainMenu), end_campaign)
            .add_systems(
                Update,
                (
                    quicksave,
                    autosave,
                    input.in_set(CampaignInput),
                    step,
                    show_news,
                )
                    .chain()
                    .run_if(in_state(AppState::Campaign)),
            );
    }
}

/// The campaign seed: `ALPHA_CAMPAIGN_SEED` if set, otherwise the clock, so a
/// new game gets a new system.
#[allow(clippy::cast_possible_truncation)] // the low bits of the clock are the seed
fn choose_seed() -> u64 {
    std::env::var("ALPHA_CAMPAIGN_SEED")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |elapsed| elapsed.as_nanos() as u64)
        })
}

fn start(
    mut commands: Commands,
    existing: Option<Res<ActiveCampaign>>,
    content: Option<Res<GameContent>>,
    mut next: ResMut<NextState<AppState>>,
    mut clock: ResMut<StepClock>,
) {
    // Coming back from the refit screen: carry on with the same campaign.
    if existing.is_some() {
        return;
    }
    let Some(content) = content else {
        next.set(AppState::MainMenu);
        return;
    };
    let db = content.db();
    let seed = choose_seed();
    clock.0 = 0.0;
    match Campaign::new_galaxy(db, seed) {
        Ok(mut campaign) => {
            info!(seed, system = %campaign.here.system.name, systems = campaign.away.len(), "campaign started");
            // A new game begins docked at the shipyard, safe from anyone, with the
            // clock set to run at x1 once the player undocks.
            campaign.speed = TimeSpeed::X1;
            let stations: Vec<_> = campaign
                .here
                .system
                .stations
                .iter()
                .map(|station| station.id)
                .collect();
            for station in stations {
                if campaign.dock(station).is_ok() {
                    break;
                }
            }
            commands.insert_resource(ActiveCampaign(campaign));
        }
        Err(error) => {
            error!(%error, "cannot start the campaign; is a mod with systems and stations loaded?");
            next.set(AppState::MainMenu);
        }
    }
}

/// Leaving the map (for the refit screen or the menu): the sky goes back to
/// normal. The campaign itself stays until the player returns to the menu.
fn leave(mut brightness: ResMut<SkyBrightness>) {
    brightness.0 = 1.0;
}

fn end_campaign(mut commands: Commands) {
    commands.remove_resource::<ActiveCampaign>();
}

/// What was written in the campaign log since the last frame appears as the
/// notice, in place of the one before (the log keeps them all).
fn show_news(
    campaign: Option<ResMut<ActiveCampaign>>,
    time: Res<Time<Real>>,
    mut notice: ResMut<battle::CampaignNotice>,
) {
    let Some(mut campaign) = campaign else {
        return;
    };
    let news = campaign.0.take_unseen();
    if news.is_empty() {
        return;
    }
    notice.text = news
        .iter()
        .map(|entry| entry.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    notice.until = time.elapsed_secs() + 10.0;
}

/// F6 saves the campaign.
fn quicksave(
    keys: Res<ButtonInput<KeyCode>>,
    campaign: Option<ResMut<ActiveCampaign>>,
    content: Option<Res<GameContent>>,
) {
    if !keys.just_pressed(KeyCode::F6) {
        return;
    }
    let (Some(mut campaign), Some(content)) = (campaign, content) else {
        return;
    };
    let text = match alpha_save::save_slot(content.db(), &campaign.0, &save_dir(), "quicksave") {
        Ok(()) => "Game saved (quicksave).".to_owned(),
        Err(error) => {
            error!(%error, "could not save");
            format!("Could not save: {error}")
        }
    };
    campaign.0.log(LogKind::World, text, None);
}

/// Save to the autosave slot every few minutes of real time, unless a fight (which
/// a save cannot hold) is under way.
fn autosave(
    time: Res<Time<Real>>,
    campaign: Option<Res<ActiveCampaign>>,
    content: Option<Res<GameContent>>,
    mut since: Local<f32>,
) {
    *since += time.delta_secs();
    let (Some(campaign), Some(content)) = (campaign, content) else {
        return;
    };
    if *since < AUTOSAVE_SECS || campaign.0.encounter().is_some() || campaign.0.mining().is_some() {
        return;
    }
    *since = 0.0;
    if let Err(error) =
        alpha_save::save_slot(content.db(), &campaign.0, &save_dir(), alpha_save::AUTOSAVE)
    {
        warn!(%error, "could not autosave");
    }
}

/// The overlays that take the keyboard and the mouse from the map while they
/// are up.
#[derive(bevy::ecs::system::SystemParam)]
struct Modals<'w> {
    pause: ResMut<'w, PauseMenu>,
    report: Res<'w, report::Report>,
    overworld: Res<'w, overworld::Overworld>,
}

impl Modals<'_> {
    fn any_open(&self) -> bool {
        self.pause.is_open() || self.report.is_open() || self.overworld.is_open()
    }
}

#[allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::too_many_lines
)]
fn input(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform, &Projection), With<Camera2d>>,
    hovered: Res<HoverMap>,
    blockers: Query<(), With<hud::BlocksMap>>,
    time: Res<Time<Real>>,
    mut pointer: ResMut<Pointer>,
    campaign: Option<ResMut<ActiveCampaign>>,
    mut resume: ResMut<ResumeSpeed>,
    mut steering: ResMut<Steering>,
    mut view: ResMut<map::MapView>,
    mut modal: Modals,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(mut campaign) = campaign else {
        return;
    };
    let campaign = &mut campaign.0;
    // The escape menu owns the keys and the mouse while it is up.
    // Wreckage waiting has its own screen.
    if modal.any_open() || campaign.wreckage().is_some() {
        steering.0 = DVec2::ZERO;
        pointer.press = None;
        return;
    }
    // During an encounter the pre-battle screen owns the keys.
    if campaign.encounter().is_some() || campaign.mining().is_some() {
        steering.0 = DVec2::ZERO;
        pointer.press = None;
        return;
    }
    // E docks and undocks. It is handled here and only here, so one key press
    // cannot do both. While docked the station screen owns the other keys.
    if campaign.is_docked() {
        steering.0 = DVec2::ZERO;
        pointer.press = None;
        if keys.just_pressed(KeyCode::Escape) {
            modal.pause.open(campaign);
        } else if keys.just_pressed(KeyCode::KeyE)
            && let Some(dock) = campaign.docked()
        {
            dock.undock();
        }
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        modal.pause.open(campaign);
        return;
    }
    if keys.just_pressed(KeyCode::KeyJ) && campaign.can_jump_out() {
        match campaign.jump() {
            Ok(location) => {
                info!(?location, "jumped");
                // Entering the state again rebuilds the map for the new place.
                next.set(AppState::Campaign);
                return;
            }
            Err(error) => info!(%error, "cannot jump"),
        }
    }

    if keys.just_pressed(KeyCode::Space) {
        if campaign.speed == TimeSpeed::Paused {
            campaign.speed = resume.0;
        } else {
            resume.0 = campaign.speed;
            campaign.speed = TimeSpeed::Paused;
        }
    }
    for (key, speed) in [
        (KeyCode::Digit1, TimeSpeed::X1),
        (KeyCode::Digit2, TimeSpeed::X10),
        (KeyCode::Digit3, TimeSpeed::X100),
    ] {
        if keys.just_pressed(key) {
            campaign.speed = speed;
        }
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        campaign.speed = campaign.speed.faster();
    }
    if keys.just_pressed(KeyCode::BracketLeft) {
        campaign.speed = campaign.speed.slower();
    }
    if keys.just_pressed(KeyCode::Tab) {
        view.toggle_overview();
    }

    let axis = |plus: &[KeyCode], minus: &[KeyCode]| {
        f64::from(i8::from(keys.any_pressed(plus.iter().copied())))
            - f64::from(i8::from(keys.any_pressed(minus.iter().copied())))
    };
    steering.0 = DVec2::new(
        axis(
            &[KeyCode::KeyD, KeyCode::ArrowRight],
            &[KeyCode::KeyA, KeyCode::ArrowLeft],
        ),
        axis(
            &[KeyCode::KeyW, KeyCode::ArrowUp],
            &[KeyCode::KeyS, KeyCode::ArrowDown],
        ),
    );

    let over_button = hovered
        .values()
        .any(|entities| entities.keys().any(|entity| blockers.contains(*entity)));
    if let (Ok(window), Ok((camera, transform, projection))) = (window.single(), camera.single()) {
        let cursor = cursor_world(window, camera, transform).map(Vec2::as_dvec2);
        let world_per_px = f64::from(match projection {
            Projection::Orthographic(ortho) => ortho.scale,
            _ => 1.0,
        });
        let now = time.elapsed_secs();
        if mouse.just_pressed(MouseButton::Left)
            && !over_button
            && let Some(point) = cursor
        {
            pointer.press = Some(Press {
                on: pick::pick(campaign, point, world_per_px),
                since: now,
            });
        }
        if let Some(press) = &pointer.press {
            let held = now - press.since;
            if mouse.pressed(MouseButton::Left)
                && press.on.is_none()
                && held >= HOLD_SECS
                && let Some(point) = cursor
            {
                let to = point - campaign.fleet.position;
                if to.length() > 1e-6 {
                    steering.0 = (steering.0 + to.normalize()).clamp_length_max(1.0);
                }
            }
            if mouse.just_released(MouseButton::Left) {
                if let Some(target) = press.on {
                    campaign.select(target);
                } else if held < HOLD_SECS
                    && let Some(point) = cursor
                {
                    campaign.select(Target::Point(point));
                }
                pointer.press = None;
            }
        }
        if mouse.just_pressed(MouseButton::Right) && !over_button {
            campaign.clear_target();
        }
    }

    if scroll.delta.y != 0.0 && !over_button {
        let lines = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
        };
        view.zoom_lines(lines);
    }
}

/// Turn real time into whole fixed campaign steps. When a step moves the fleet
/// to another place (flying into a star system's marker), the state is entered
/// again so the map is rebuilt for it.
fn step(
    time: Res<Time<Real>>,
    campaign: Option<ResMut<ActiveCampaign>>,
    steering: Res<Steering>,
    mut clock: ResMut<StepClock>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(mut campaign) = campaign else {
        return;
    };
    let before = campaign.0.location();
    let tick = 1.0 / alpha_campaign::campaign::TICKS_PER_SECOND;
    // A long frame must not spiral: drop the backlog beyond a few steps.
    clock.0 = (clock.0 + f64::from(time.delta_secs())).min(tick * 8.0);
    while clock.0 >= tick {
        clock.0 -= tick;
        campaign.0.step(steering.0);
    }
    if campaign.0.location() != before {
        next.set(AppState::Campaign);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_campaign::{Location, SystemId};
    use bevy::ecs::system::RunSystemOnce;

    /// A world with `campaign` and one campaign step's worth of time banked.
    fn stepping(campaign: Campaign) -> World {
        let mut world = World::new();
        world.insert_resource(Time::<Real>::default());
        world.insert_resource(ActiveCampaign(campaign));
        world.insert_resource(Steering::default());
        world.insert_resource(StepClock(1.0 / alpha_campaign::campaign::TICKS_PER_SECOND));
        world.init_resource::<NextState<AppState>>();
        world
    }

    fn rebuild_asked(world: &World) -> bool {
        matches!(
            world.resource::<NextState<AppState>>(),
            NextState::Pending(AppState::Campaign)
        )
    }

    #[test]
    fn flying_into_a_system_marker_rebuilds_the_map_and_a_plain_step_does_not() {
        let db = alpha_content::fixtures::load().db;
        let mut campaign = Campaign::new_galaxy(&db, 11).unwrap();
        campaign.speed = TimeSpeed::X1;

        let mut world = stepping(campaign.clone());
        world.run_system_once(step).unwrap();
        assert!(!rebuild_asked(&world), "nothing changed place");

        campaign.fleet.position = DVec2::X * (campaign.here.system.edge_radius + 1.0);
        campaign.jump().unwrap();
        let system = SystemId(0);
        let (marker, _) = campaign.system_marker(system).unwrap();
        campaign.select(Target::System(system));
        campaign.fleet.position = marker;

        let mut world = stepping(campaign);
        world.run_system_once(step).unwrap();
        assert_eq!(
            world.resource::<ActiveCampaign>().0.location(),
            Location::System(system)
        );
        assert!(rebuild_asked(&world));
    }
}
