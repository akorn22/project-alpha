//! The saved campaigns, to load or delete one from the title screen.

use alpha_campaign::TimeSpeed;
use alpha_save::Slot;
use bevy::prelude::*;

use super::pause::describe;
use super::{
    DeleteButton, MenuClick, MenuCursor, confirmed, navigate, spawn_delete_button, spawn_heading,
    spawn_hint, spawn_root, spawn_row_with,
};
use crate::campaign::{ActiveCampaign, save_dir};
use crate::content::GameContent;
use crate::state::AppState;
use crate::ui::kit::{self, BAD, DIM, label};

pub(super) struct LoadPlugin;

impl Plugin for LoadPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LoadMenu>()
            .add_observer(on_delete_click)
            .add_systems(OnEnter(AppState::LoadGame), enter)
            .add_systems(
                Update,
                (update, show).chain().run_if(in_state(AppState::LoadGame)),
            );
    }
}

/// What the screen shows.
#[derive(Resource, Default)]
struct LoadMenu {
    /// The slots listed, read on entering and after a delete: listing parses
    /// every save file, far too slow to do each frame.
    slots: Vec<Slot>,
    /// The slot the screen asks about deleting, instead of listing.
    deleting: Option<String>,
    /// Why the last load or delete failed, shown under the list.
    message: String,
    /// Bumped to make the screen build again.
    revision: u32,
}

impl LoadMenu {
    /// Ask before deleting `name`; the cursor starts on Yes.
    fn ask(&mut self, cursor: &mut MenuCursor, name: String) {
        self.deleting = Some(name);
        self.message.clear();
        self.revision += 1;
        cursor.0 = 0;
    }
}

#[derive(Component)]
struct LoadRoot;

fn enter(mut menu: ResMut<LoadMenu>, mut cursor: ResMut<MenuCursor>) {
    cursor.0 = 0;
    *menu = LoadMenu {
        slots: alpha_save::slots(&save_dir()),
        revision: menu.revision + 1,
        ..default()
    };
}

fn on_delete_click(
    mut click: On<PointerClick>,
    buttons: Query<&DeleteButton>,
    state: Res<State<AppState>>,
    mut menu: ResMut<LoadMenu>,
    mut cursor: ResMut<MenuCursor>,
) {
    if *state.get() != AppState::LoadGame || menu.deleting.is_some() {
        return;
    }
    if let Ok(button) = buttons.get(click.event_target()) {
        // The row under the button must not also count as clicked.
        click.propagate(false);
        menu.ask(&mut cursor, button.0.clone());
    }
}

/// Build the screen when it changes.
fn show(
    mut commands: Commands,
    menu: Res<LoadMenu>,
    root: Query<Entity, With<LoadRoot>>,
    mut shown: Local<Option<u32>>,
) {
    if *shown == Some(menu.revision) {
        return;
    }
    *shown = Some(menu.revision);
    for entity in &root {
        commands.entity(entity).despawn();
    }
    let entity = spawn_root(&mut commands, AppState::LoadGame);
    commands.entity(entity).insert(LoadRoot);
    commands.entity(entity).with_children(|root| {
        let (mut node, background, outline) = kit::panel();
        node.width = px(460.0);
        node.max_width = percent(100.0);
        node.row_gap = px(6.0);
        if let Some(name) = &menu.deleting {
            spawn_heading(root, "ARE YOU SURE?", kit::size::TITLE);
            root.spawn((node, background, outline))
                .with_children(|panel| {
                    panel.spawn(label(
                        format!("Delete \"{name}\"?"),
                        kit::size::BODY + 2.0,
                        kit::VALUE,
                    ));
                    spawn_row_with(panel, 0, "Yes", |_| {});
                    spawn_row_with(panel, 1, "No", |_| {});
                });
            spawn_hint(root, "Enter to choose  |  Esc cancels");
            return;
        }
        spawn_heading(root, "LOAD GAME", kit::size::TITLE);
        root.spawn((node, background, outline))
            .with_children(|panel| {
                for (index, slot) in menu.slots.iter().enumerate() {
                    let color = if slot.info.is_ok() { DIM } else { BAD };
                    let text = describe(slot);
                    let name = slot.name.clone();
                    spawn_row_with(panel, index, &slot.name, |row| {
                        row.spawn(label(text, kit::size::SMALL, color));
                        spawn_delete_button(row, name);
                    });
                }
                spawn_row_with(panel, menu.slots.len(), "Back", |_| {});
            });
        root.spawn(label(menu.message.clone(), kit::size::SMALL, BAD));
        spawn_hint(
            root,
            "Enter or click to load  |  Delete removes a slot  |  Esc back",
        );
    });
}

fn update(
    keys: Res<ButtonInput<KeyCode>>,
    mut cursor: ResMut<MenuCursor>,
    mut click: ResMut<MenuClick>,
    mut commands: Commands,
    mut next: ResMut<NextState<AppState>>,
    mut menu: ResMut<LoadMenu>,
    content: Option<Res<GameContent>>,
) {
    if let Some(name) = menu.deleting.clone() {
        navigate(&keys, &mut cursor, 2);
        let delete = if keys.just_pressed(KeyCode::Escape) {
            false
        } else if confirmed(&keys, &mut cursor, &mut click) {
            cursor.0 == 0
        } else {
            return;
        };
        if delete {
            if let Err(error) = alpha_save::delete_slot(&save_dir(), &name) {
                menu.message = format!("Could not delete: {error}");
            }
            menu.slots = alpha_save::slots(&save_dir());
        }
        menu.deleting = None;
        menu.revision += 1;
        cursor.0 = 0;
        return;
    }

    navigate(&keys, &mut cursor, menu.slots.len() + 1);
    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppState::MainMenu);
        return;
    }
    if keys.just_pressed(KeyCode::Delete)
        && let Some(name) = menu.slots.get(cursor.0).map(|slot| slot.name.clone())
    {
        menu.ask(&mut cursor, name);
        return;
    }
    if !confirmed(&keys, &mut cursor, &mut click) {
        return;
    }
    let (Some(name), Some(content)) = (
        menu.slots.get(cursor.0).map(|slot| slot.name.clone()),
        content,
    ) else {
        next.set(AppState::MainMenu);
        return;
    };
    match alpha_save::load_slot(content.db(), &save_dir(), &name) {
        Ok(mut campaign) => {
            // Come back paused, so there is time to look around first.
            campaign.speed = TimeSpeed::Paused;
            commands.insert_resource(ActiveCampaign(campaign));
            next.set(AppState::Campaign);
        }
        Err(error) => {
            warn!(%error, "could not load");
            menu.message = format!("Could not load: {error}");
            menu.revision += 1;
        }
    }
}
