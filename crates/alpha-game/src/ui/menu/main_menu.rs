//! The title screen.

use bevy::app::AppExit;
use bevy::prelude::*;

use super::{
    MenuClick, MenuCursor, confirmed, navigate, spawn_heading, spawn_hint, spawn_root, spawn_row,
};
use crate::campaign::{ActiveCampaign, save_dir};
use crate::content::GameContent;
use crate::state::AppState;
use crate::ui::kit::{self, DIM, label};

pub(super) struct MainMenuPlugin;

impl Plugin for MainMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ContinueMessage>()
            .add_systems(OnEnter(AppState::MainMenu), setup)
            .add_systems(
                Update,
                (update, show_message)
                    .chain()
                    .run_if(in_state(AppState::MainMenu)),
            );
    }
}

const ITEMS: [&str; 7] = [
    "Scenarios",
    "Campaign (prototype)",
    "Continue campaign",
    "Load game",
    "Mods",
    "Settings",
    "Quit",
];

/// What the last attempt to continue a saved campaign said, shown under the
/// menu.
#[derive(Resource, Default)]
struct ContinueMessage(String);

#[derive(Component)]
struct ContinueText;

fn setup(
    mut commands: Commands,
    mut cursor: ResMut<MenuCursor>,
    content: Option<Res<GameContent>>,
) {
    cursor.0 = 0;
    let summary = content.as_ref().map_or_else(
        || "No content loaded. F5 to retry.".to_owned(),
        |content| {
            let stats = content.db().stats();
            format!(
                "{} mod(s)  |  {} ship(s)  |  {} scenario(s)",
                stats.mods, stats.ships, stats.scenarios
            )
        },
    );
    let saves = alpha_save::slots(&save_dir());
    let no_save = saves.is_empty();
    let no_continue = alpha_save::newest_loadable(&saves).is_none();
    let root = spawn_root(&mut commands, AppState::MainMenu);
    commands.entity(root).with_children(|root| {
        spawn_heading(root, "PROJECT ALPHA", kit::size::WORDMARK);
        root.spawn(label("ship-to-ship combat in the dark", 13.0, DIM));
        let (mut node, background, outline) = kit::panel();
        node.width = px(340.0);
        node.max_width = percent(100.0);
        node.row_gap = px(6.0);
        node.margin = UiRect::top(px(12.0));
        root.spawn((node, background, outline))
            .with_children(|panel| {
                for (index, item) in ITEMS.iter().enumerate() {
                    let missing = if index == CONTINUE {
                        no_continue
                    } else {
                        index == 3 && no_save
                    };
                    let text = if missing {
                        format!("{item} (no save)")
                    } else {
                        (*item).to_owned()
                    };
                    spawn_row(panel, index, &text);
                }
            });
        root.spawn((
            label("", kit::size::SMALL, crate::render::style::WARNING),
            ContinueText,
        ));
        root.spawn(label(summary, kit::size::SMALL, DIM));
        spawn_hint(
            root,
            "Up/Down or mouse to choose  |  Enter or click to confirm  |  F5 reload",
        );
    });
}

/// The row that loads the saved campaign.
const CONTINUE: usize = 2;

fn show_message(message: Res<ContinueMessage>, mut text: Query<&mut Text, With<ContinueText>>) {
    if let Ok(mut text) = text.single_mut()
        && text.0 != message.0
    {
        text.0.clone_from(&message.0);
    }
}

/// Load the saved campaign and go to the map, or say why not.
fn continue_campaign(
    commands: &mut Commands,
    content: Option<&GameContent>,
    message: &mut ContinueMessage,
    next: &mut NextState<AppState>,
) {
    let Some(content) = content else {
        "No content is loaded.".clone_into(&mut message.0);
        return;
    };
    // The newest save this build can read, the autosave included.
    let slots = alpha_save::slots(&save_dir());
    let Some(slot) = alpha_save::newest_loadable(&slots) else {
        "There is no save to continue.".clone_into(&mut message.0);
        return;
    };
    match alpha_save::load_slot(content.db(), &save_dir(), &slot.name) {
        Ok(mut campaign) => {
            message.0.clear();
            // Come back paused, so there is time to look around first.
            campaign.speed = alpha_campaign::TimeSpeed::Paused;
            commands.insert_resource(ActiveCampaign(campaign));
            next.set(AppState::Campaign);
        }
        Err(error) => {
            warn!(%error, "could not load the saved campaign");
            message.0 = format!("Could not continue: {error}");
        }
    }
}

fn update(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut click: ResMut<MenuClick>,
    mut next: ResMut<NextState<AppState>>,
    mut commands: Commands,
    content: Option<Res<GameContent>>,
    mut message: ResMut<ContinueMessage>,
) {
    navigate(&keys, &mut cursor, ITEMS.len());
    if !confirmed(&keys, &mut cursor, &mut click) {
        return;
    }
    match cursor.0 {
        0 => next.set(AppState::ScenarioSelect),
        1 => {
            message.0.clear();
            next.set(AppState::Campaign);
        }
        CONTINUE => continue_campaign(&mut commands, content.as_deref(), &mut message, &mut next),
        3 => next.set(AppState::LoadGame),
        4 => next.set(AppState::ModsInfo),
        5 => next.set(AppState::Settings),
        6 => {
            commands.write_message(AppExit::Success);
        }
        _ => {}
    }
}
