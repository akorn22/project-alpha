//! The campaign state: flying one fleet around a generated star system.
//!
//! All the simulation lives in `alpha-campaign`; this module feeds it input,
//! steps it at a fixed rate and draws it (see [`map`] and [`hud`]).

mod battle;
mod hud;
mod map;
mod prebattle;
mod reserves;
mod retreat;
mod station;
mod transit;

use alpha_campaign::{Campaign, TimeSpeed, generate};
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::math::DVec2;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::content::GameContent;
use crate::render::backdrop::SkyBrightness;
use crate::ship::flight::cursor_world;
use crate::state::AppState;

pub(crate) use battle::CampaignBattle;

/// The running campaign, present while in [`AppState::Campaign`].
#[derive(Resource)]
pub struct ActiveCampaign(pub Campaign);

/// Seconds of real time not yet turned into fixed campaign steps.
#[derive(Resource, Default)]
struct StepClock(f64);

/// The direction the player steers the fleet this frame.
#[derive(Resource, Default)]
struct Steering(DVec2);

/// The speed to return to when unpausing.
#[derive(Resource)]
struct ResumeSpeed(TimeSpeed);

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

/// Where the quicksave lives: `$ALPHA_SAVES/campaign.ron`, or `saves/campaign.ron`
/// in the working directory.
pub(crate) fn save_path() -> std::path::PathBuf {
    std::env::var_os("ALPHA_SAVES")
        .map_or_else(
            || std::path::PathBuf::from("saves"),
            std::path::PathBuf::from,
        )
        .join("campaign.ron")
}

pub struct CampaignPlugin;

impl Plugin for CampaignPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StepClock>()
            .init_resource::<Steering>()
            .insert_resource(ResumeSpeed(TimeSpeed::X1))
            .add_plugins((
                map::MapPlugin,
                hud::CampaignHudPlugin,
                battle::BattlePlugin,
                prebattle::PreBattlePlugin,
                reserves::ReservesPlugin,
                retreat::RetreatPlugin,
                station::StationPlugin,
                transit::TransitPlugin,
            ))
            .add_systems(OnEnter(AppState::Campaign), start)
            .add_systems(OnExit(AppState::Campaign), leave)
            .add_systems(OnEnter(AppState::MainMenu), end_campaign)
            .add_systems(
                Update,
                (quicksave, input, step, show_news)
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
    let system = match generate(db, seed) {
        Ok(system) => system,
        Err(error) => {
            error!(%error, "cannot generate a system; is a mod with systems and stations loaded?");
            next.set(AppState::MainMenu);
            return;
        }
    };
    info!(seed, system = %system.name, "campaign started");
    let shipyard = system
        .stations
        .iter()
        .find(|station| {
            db.station_archetype(&station.archetype)
                .is_some_and(|archetype| archetype.shipyard)
        })
        .map(|station| station.id);
    clock.0 = 0.0;
    match Campaign::new(db, system, shipyard) {
        Ok(mut campaign) => {
            // A new game begins docked at the shipyard, safe from anyone, with the
            // clock set to run at x1 once the player undocks.
            campaign.speed = TimeSpeed::X1;
            if let Some(station) = campaign.station_in_range() {
                let _ = campaign.dock(station);
            }
            commands.insert_resource(ActiveCampaign(campaign));
        }
        Err(error) => {
            error!(%error, "cannot start the campaign economy");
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

/// Contract news (completed, failed) appears as a notice, after any notice
/// still showing.
fn show_news(
    campaign: Option<ResMut<ActiveCampaign>>,
    time: Res<Time<Real>>,
    mut notice: ResMut<battle::CampaignNotice>,
) {
    let Some(mut campaign) = campaign else {
        return;
    };
    let news = campaign.0.take_news();
    if news.is_empty() {
        return;
    }
    let now = time.elapsed_secs();
    let text = news.join(" ");
    notice.text = if now < notice.until {
        format!("{} {text}", notice.text)
    } else {
        text
    };
    notice.until = now + 10.0;
}

/// F6 saves the campaign.
fn quicksave(
    keys: Res<ButtonInput<KeyCode>>,
    campaign: Option<Res<ActiveCampaign>>,
    content: Option<Res<GameContent>>,
    time: Res<Time<Real>>,
    mut notice: ResMut<battle::CampaignNotice>,
) {
    if !keys.just_pressed(KeyCode::F6) {
        return;
    }
    let (Some(campaign), Some(content)) = (campaign, content) else {
        return;
    };
    notice.text = match alpha_save::save(content.db(), &campaign.0, &save_path()) {
        Ok(()) => format!("Saved to {}.", save_path().display()),
        Err(error) => {
            error!(%error, "could not save");
            format!("Could not save: {error}")
        }
    };
    notice.until = time.elapsed_secs() + 6.0;
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn input(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera2d>>,
    campaign: Option<ResMut<ActiveCampaign>>,
    mut resume: ResMut<ResumeSpeed>,
    mut steering: ResMut<Steering>,
    mut view: ResMut<map::MapView>,
    mut next: ResMut<NextState<AppState>>,
) {
    let Some(mut campaign) = campaign else {
        return;
    };
    let campaign = &mut campaign.0;
    // During an encounter the pre-battle screen owns the keys.
    if campaign.encounter().is_some() {
        steering.0 = DVec2::ZERO;
        return;
    }
    // E docks and undocks. It is handled here and only here, so one key press
    // cannot do both. While docked the station screen owns the other keys.
    if campaign.is_docked() {
        steering.0 = DVec2::ZERO;
        if (keys.just_pressed(KeyCode::KeyE) || keys.just_pressed(KeyCode::Escape))
            && let Some(dock) = campaign.docked()
        {
            dock.undock();
        }
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
        return;
    }
    if keys.just_pressed(KeyCode::KeyE)
        && let Some(station) = campaign.station_in_range()
        && let Err(error) = campaign.dock(station)
    {
        info!(%error, "cannot dock");
    }
    if keys.just_pressed(KeyCode::KeyG)
        && let Some(fleet) = campaign.engage_target()
        && let Err(error) = campaign.engage(fleet)
    {
        info!(%error, "cannot engage");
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
        view.overview = !view.overview;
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

    if mouse.just_pressed(MouseButton::Right)
        && let (Ok(window), Ok((camera, transform))) = (window.single(), camera.single())
        && let Some(point) = cursor_world(window, camera, transform)
    {
        campaign.order_move(point.as_dvec2());
    }

    if scroll.delta.y != 0.0 {
        let lines = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
        };
        view.zoom_lines(lines);
    }
}

/// Turn real time into whole fixed campaign steps.
fn step(
    time: Res<Time<Real>>,
    campaign: Option<ResMut<ActiveCampaign>>,
    steering: Res<Steering>,
    mut clock: ResMut<StepClock>,
) {
    let Some(mut campaign) = campaign else {
        return;
    };
    let tick = 1.0 / alpha_campaign::campaign::TICKS_PER_SECOND;
    // A long frame must not spiral: drop the backlog beyond a few steps.
    clock.0 = (clock.0 + f64::from(time.delta_secs())).min(tick * 8.0);
    while clock.0 >= tick {
        clock.0 -= tick;
        campaign.0.step(steering.0);
    }
}
