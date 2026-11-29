//! The saved campaigns, to load one from the title screen.

use alpha_campaign::TimeSpeed;
use alpha_save::Slot;
use bevy::prelude::*;

use super::pause::describe;
use super::{
    MenuClick, MenuCursor, confirmed, navigate, spawn_heading, spawn_hint, spawn_root,
    spawn_row_with,
};
use crate::campaign::{ActiveCampaign, save_dir};
use crate::content::GameContent;
use crate::state::AppState;
use crate::ui::kit::{self, BAD, DIM, label};

pub(super) struct LoadPlugin;

impl Plugin for LoadPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LoadMessage>()
            .add_systems(OnEnter(AppState::LoadGame), setup)
            .add_systems(
                Update,
                (update, show_message)
                    .chain()
                    .run_if(in_state(AppState::LoadGame)),
            );
    }
}

/// Why the last load failed, shown under the list.
#[derive(Resource, Default)]
struct LoadMessage(String);

#[derive(Component)]
struct MessageText;

fn setup(mut commands: Commands, mut cursor: ResMut<MenuCursor>, mut message: ResMut<LoadMessage>) {
    cursor.0 = 0;
    message.0.clear();
    let slots = alpha_save::slots(&save_dir());
    let root = spawn_root(&mut commands, AppState::LoadGame);
    commands.entity(root).with_children(|root| {
        spawn_heading(root, "LOAD GAME", kit::size::TITLE);
        let (mut node, background, outline) = kit::panel();
        node.width = px(460.0);
        node.max_width = percent(100.0);
        node.row_gap = px(6.0);
        root.spawn((node, background, outline))
            .with_children(|panel| {
                for (index, slot) in slots.iter().enumerate() {
                    let color = if slot.info.is_ok() { DIM } else { BAD };
                    let text = describe(slot);
                    spawn_row_with(panel, index, &slot.name, |row| {
                        row.spawn(label(text, kit::size::SMALL, color));
                    });
                }
                spawn_row_with(panel, slots.len(), "Back", |_| {});
            });
        root.spawn((label("", kit::size::SMALL, BAD), MessageText));
        spawn_hint(root, "Enter or click to load  |  Esc back");
    });
}

fn show_message(message: Res<LoadMessage>, mut text: Query<&mut Text, With<MessageText>>) {
    if let Ok(mut text) = text.single_mut()
        && text.0 != message.0
    {
        text.0.clone_from(&message.0);
    }
}

fn update(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut click: ResMut<MenuClick>,
    mut commands: Commands,
    mut next: ResMut<NextState<AppState>>,
    mut message: ResMut<LoadMessage>,
    content: Option<Res<GameContent>>,
) {
    let slots: Vec<Slot> = alpha_save::slots(&save_dir());
    navigate(&keys, &mut cursor, slots.len() + 1);
    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
        return;
    }
    if !confirmed(&keys, &mut cursor, &mut click) {
        return;
    }
    let (Some(slot), Some(content)) = (slots.get(cursor.0), content) else {
        next.set(AppState::MainMenu);
        return;
    };
    match alpha_save::load_slot(content.db(), &save_dir(), &slot.name) {
        Ok(mut campaign) => {
            // Come back paused, so there is time to look around first.
            campaign.speed = TimeSpeed::Paused;
            commands.insert_resource(ActiveCampaign(campaign));
            next.set(AppState::Campaign);
        }
        Err(error) => {
            warn!(%error, "could not load");
            message.0 = format!("Could not load: {error}");
        }
    }
}
