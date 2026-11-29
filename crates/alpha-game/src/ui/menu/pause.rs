//! The escape menu of the campaign map: resume, save, load, options, quit.
//!
//! It opens over the map with Esc (in open space), stops the clock while it is
//! up, and keeps its pages in [`PauseMenu`] so the map can ask whether it is open.

use alpha_campaign::{Campaign, LogKind, TimeSpeed};
use alpha_content::ContentDb;
use alpha_save::{AUTOSAVE, MAX_NAME, Slot};
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;

use super::{
    MenuClick, MenuCursor, confirmed, navigate, spawn_heading, spawn_hint, spawn_root,
    spawn_row_with,
};
use crate::campaign::{ActiveCampaign, save_dir};
use crate::content::GameContent;
use crate::state::AppState;
use crate::ui::kit::{self, BAD, DIM, label};

pub(super) struct PausePlugin;

impl Plugin for PausePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PauseMenu>()
            .add_observer(on_delete_click)
            .add_observer(on_delete_hover)
            .add_observer(on_delete_leave)
            .add_systems(
                Update,
                // After the map's input, which opens the menu on Esc: the same press must
                // not also close it.
                (show, update.after(crate::campaign::CampaignInput))
                    .chain()
                    .run_if(in_state(AppState::Campaign)),
            );
    }
}

/// The small Delete button of a slot row.
#[derive(Component)]
struct DeleteButton(String);

fn on_delete_click(
    mut click: On<PointerClick>,
    buttons: Query<&DeleteButton>,
    mut menu: ResMut<PauseMenu>,
) {
    if let Ok(button) = buttons.get(click.event_target()) {
        // The row under the button must not also count as clicked.
        click.propagate(false);
        if let Some(origin) = menu.page.filter(|p| matches!(p, Page::Save | Page::Load)) {
            menu.ask(Pending::Delete(button.0.clone()), origin);
        }
    }
}

fn on_delete_hover(
    over: On<PointerOver>,
    mut buttons: Query<&mut BackgroundColor, With<DeleteButton>>,
) {
    if let Ok(mut background) = buttons.get_mut(over.event_target()) {
        background.0 = kit::button_background(false, true);
    }
}

fn on_delete_leave(
    out: On<PointerOut>,
    mut buttons: Query<&mut BackgroundColor, With<DeleteButton>>,
) {
    if let Ok(mut background) = buttons.get_mut(out.event_target()) {
        background.0 = kit::button_background(false, false);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Save,
    Load,
    /// Typing the name of a new save.
    Name,
    /// Asking before overwriting or deleting a slot.
    Confirm,
}

/// What a confirmation is about.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    Overwrite(String),
    Delete(String),
}

/// Whether the escape menu is up, and what it says.
#[derive(Resource, Default)]
pub struct PauseMenu {
    page: Option<Page>,
    /// The clock speed to give back on resuming, if opening the menu stopped it.
    resume: Option<TimeSpeed>,
    /// The last thing that went wrong or was done, shown under the list.
    message: String,
    /// The name being typed on [`Page::Name`].
    name: String,
    /// What [`Page::Confirm`] asks about, and the page to return to.
    pending: Option<Pending>,
    origin: Option<Page>,
    /// The menu was opened this frame; its own keys wait for the next one.
    fresh: bool,
    /// Bumped to make the page build again (a slot was saved or deleted).
    revision: u32,
}

impl PauseMenu {
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.page.is_some()
    }

    /// Open the menu and stop the clock.
    pub fn open(&mut self, campaign: &mut Campaign) {
        self.page = Some(Page::Main);
        self.fresh = true;
        self.message.clear();
        self.resume = (campaign.speed != TimeSpeed::Paused).then_some(campaign.speed);
        campaign.speed = TimeSpeed::Paused;
    }

    /// Close the menu and give the clock back.
    pub fn close(&mut self, campaign: &mut Campaign) {
        self.page = None;
        if let Some(speed) = self.resume.take() {
            campaign.speed = speed;
        }
    }

    fn ask(&mut self, pending: Pending, origin: Page) {
        self.pending = Some(pending);
        self.origin = Some(origin);
        self.go(Page::Confirm);
    }

    fn go(&mut self, page: Page) {
        self.page = Some(page);
        self.message.clear();
    }
}

#[derive(Component)]
struct PauseRoot;

const MAIN_ITEMS: [&str; 5] = ["Resume", "Save", "Load", "Options", "Quit to main menu"];

/// The slots a page lists: saving does not offer the autosave.
fn listed(page: Page) -> Vec<Slot> {
    let mut slots = alpha_save::slots(&save_dir());
    if page == Page::Save {
        slots.retain(|slot| slot.name != AUTOSAVE);
    }
    slots
}

/// "Marrow  |  Day 12  |  1,250 cr" for a slot, or why it cannot be loaded.
pub(super) fn describe(slot: &Slot) -> String {
    match &slot.info {
        Ok(info) => format!(
            "{}  |  Day {}  |  {} cr",
            info.system,
            info.day.floor(),
            info.credits
        ),
        Err(reason) => format!("cannot load: {reason}"),
    }
}

#[allow(clippy::too_many_lines)]
/// Build the page when it changes (or when the screen was despawned by leaving
/// the map and coming back).
fn show(
    mut commands: Commands,
    menu: Res<PauseMenu>,
    mut cursor: ResMut<MenuCursor>,
    root: Query<Entity, With<PauseRoot>>,
    mut shown: Local<Option<(Page, u32)>>,
) {
    if root.is_empty() {
        *shown = None;
    }
    let wanted = menu.page.map(|page| (page, menu.revision));
    if wanted == *shown {
        return;
    }
    // Keep the cursor when only the same page was rebuilt.
    if wanted.map(|w| w.0) != shown.map(|s| s.0) {
        cursor.0 = 0;
    }
    for entity in &root {
        commands.entity(entity).despawn();
    }
    *shown = wanted;
    let Some(page) = menu.page else {
        return;
    };
    let entity = spawn_root(&mut commands, AppState::Campaign);
    // Above the station screen, which the menu can open over.
    commands
        .entity(entity)
        .insert((PauseRoot, GlobalZIndex(100), BackgroundColor(kit::VEIL)));
    commands.entity(entity).with_children(|root| {
        let question = match &menu.pending {
            Some(Pending::Overwrite(name)) => format!("Overwrite \"{name}\"?"),
            Some(Pending::Delete(name)) => format!("Delete \"{name}\"?"),
            None => String::new(),
        };
        let (title, hint) = match page {
            Page::Main => ("PAUSED", "Esc to resume"),
            Page::Save => (
                "SAVE",
                "Enter to save  |  Delete removes a slot  |  Esc back",
            ),
            Page::Load => (
                "LOAD",
                "Enter to load  |  Delete removes a slot  |  Esc back",
            ),
            Page::Name => (
                "NAME THE SAVE",
                "Type a name  |  Enter to save  |  Esc back",
            ),
            Page::Confirm => ("ARE YOU SURE?", "Enter to choose  |  Esc cancels"),
        };
        spawn_heading(root, title, kit::size::TITLE);
        let (mut node, background, outline) = kit::panel();
        node.width = px(460.0);
        node.max_width = percent(100.0);
        node.row_gap = px(6.0);
        root.spawn((node, background, outline))
            .with_children(|panel| match page {
                Page::Main => {
                    for (index, item) in MAIN_ITEMS.iter().enumerate() {
                        spawn_row_with(panel, index, item, |_| {});
                    }
                }
                Page::Name => {
                    panel.spawn(label(
                        format!("{}_", menu.name),
                        kit::size::BODY + 2.0,
                        kit::VALUE,
                    ));
                }
                Page::Confirm => {
                    panel.spawn(label(question, kit::size::BODY + 2.0, kit::VALUE));
                    spawn_row_with(panel, 0, "Yes", |_| {});
                    spawn_row_with(panel, 1, "No", |_| {});
                }
                Page::Save | Page::Load => {
                    let mut index = 0;
                    if page == Page::Save {
                        spawn_row_with(panel, index, "New save", |_| {});
                        index += 1;
                    }
                    for slot in listed(page) {
                        let color = if slot.info.is_ok() { DIM } else { BAD };
                        let text = describe(&slot);
                        let name = slot.name.clone();
                        spawn_row_with(panel, index, &slot.name, |row| {
                            row.spawn(label(text, kit::size::SMALL, color));
                            row.spawn((
                                Pickable::default(),
                                DeleteButton(name),
                                Node {
                                    padding: UiRect::axes(px(6.0), px(2.0)),
                                    ..default()
                                },
                                BackgroundColor(kit::button_background(false, false)),
                                Outline::new(px(1.0), px(0.0), kit::button_outline(false, false)),
                            ))
                            .with_child(label(
                                "Delete",
                                kit::size::SMALL,
                                BAD,
                            ));
                        });
                        index += 1;
                    }
                    spawn_row_with(panel, index, "Back", |_| {});
                }
            });
        root.spawn(label(menu.message.clone(), kit::size::SMALL, BAD));
        spawn_hint(root, hint);
    });
}

/// Save as `name`, or say why not.
fn write_slot(menu: &mut PauseMenu, campaign: &mut Campaign, db: &ContentDb, name: &str) {
    match alpha_save::save_slot(db, campaign, &save_dir(), name) {
        Ok(()) => {
            campaign.log(LogKind::World, format!("Saved \"{}\".", name.trim()), None);
            menu.message.clear();
        }
        Err(error) => {
            error!(%error, "could not save");
            menu.message = format!("Could not save: {error}");
        }
    }
    menu.revision += 1;
}

/// Add what was typed to the name: letters, digits, spaces, `-` and `_` only.
fn type_into(name: &mut String, keys: &[Key]) {
    for key in keys {
        match key {
            Key::Character(text) => {
                for c in text.chars() {
                    if (c.is_alphanumeric() || matches!(c, '-' | '_'))
                        && name.chars().count() < MAX_NAME
                    {
                        name.push(c);
                    }
                }
            }
            Key::Space if name.chars().count() < MAX_NAME => name.push(' '),
            Key::Backspace => {
                name.pop();
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn update(
    keys: Res<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut menu: ResMut<PauseMenu>,
    mut cursor: ResMut<MenuCursor>,
    mut click: ResMut<MenuClick>,
    mut commands: Commands,
    mut next: ResMut<NextState<AppState>>,
    mut settings_return: ResMut<super::settings::SettingsReturn>,
    campaign: Option<ResMut<ActiveCampaign>>,
    content: Option<Res<GameContent>>,
) {
    // Always drained, so keys typed elsewhere never turn up in a name later.
    let typed: Vec<Key> = typed
        .read()
        .filter(|event| event.state.is_pressed())
        .map(|event| event.logical_key.clone())
        .collect();
    let (Some(page), Some(mut campaign), Some(content)) = (menu.page, campaign, content) else {
        return;
    };
    if std::mem::take(&mut menu.fresh) {
        return;
    }
    let slots = if matches!(page, Page::Save | Page::Load) {
        listed(page)
    } else {
        Vec::new()
    };
    // Rows: Main has its items; the slot pages have [New save,] slots, Back.
    let first_slot = usize::from(page == Page::Save);
    let rows = match page {
        Page::Main => MAIN_ITEMS.len(),
        Page::Name => 0,
        Page::Confirm => 2,
        Page::Save | Page::Load => first_slot + slots.len() + 1,
    };
    let slot_at = |row: usize| row.checked_sub(first_slot).and_then(|i| slots.get(i));
    if page == Page::Name {
        let before = menu.name.clone();
        type_into(&mut menu.name, &typed);
        if menu.name != before {
            menu.revision += 1;
        }
    } else {
        navigate(&keys, &mut cursor, rows);
    }

    if keys.just_pressed(KeyCode::Escape) {
        match page {
            Page::Main => menu.close(&mut campaign.0),
            Page::Name => menu.go(Page::Save),
            Page::Confirm => {
                let origin = menu.origin.unwrap_or(Page::Main);
                menu.pending = None;
                menu.go(origin);
            }
            Page::Save | Page::Load => menu.go(Page::Main),
        }
        return;
    }
    if matches!(page, Page::Save | Page::Load)
        && keys.just_pressed(KeyCode::Delete)
        && let Some(slot) = slot_at(cursor.0)
    {
        menu.ask(Pending::Delete(slot.name.clone()), page);
        return;
    }
    if !confirmed(&keys, &mut cursor, &mut click) {
        return;
    }
    let db = content.db();
    match page {
        Page::Main => match cursor.0 {
            0 => menu.close(&mut campaign.0),
            1 => menu.go(Page::Save),
            2 => menu.go(Page::Load),
            3 => {
                settings_return.0 = AppState::Campaign;
                next.set(AppState::Settings);
            }
            _ => {
                if let Err(error) = alpha_save::save_slot(db, &campaign.0, &save_dir(), AUTOSAVE) {
                    warn!(%error, "could not autosave on quitting");
                }
                menu.page = None;
                next.set(AppState::MainMenu);
            }
        },
        Page::Name => {
            let name = menu.name.trim().to_owned();
            if name.is_empty() || name == AUTOSAVE {
                "Pick another name.".clone_into(&mut menu.message);
                menu.revision += 1;
            } else if listed(Page::Save).iter().any(|slot| slot.name == name) {
                menu.ask(Pending::Overwrite(name), Page::Save);
            } else {
                write_slot(&mut menu, &mut campaign.0, db, &name);
                menu.go(Page::Save);
            }
        }
        Page::Confirm => {
            let origin = menu.origin.unwrap_or(Page::Main);
            let pending = menu.pending.take();
            if cursor.0 == 0 {
                match pending {
                    Some(Pending::Overwrite(name)) => {
                        write_slot(&mut menu, &mut campaign.0, db, &name);
                    }
                    Some(Pending::Delete(name)) => {
                        menu.message = match alpha_save::delete_slot(&save_dir(), &name) {
                            Ok(()) => String::new(),
                            Err(error) => format!("Could not delete: {error}"),
                        };
                    }
                    None => {}
                }
            }
            let message = std::mem::take(&mut menu.message);
            menu.go(origin);
            menu.message = message;
        }
        Page::Save => {
            if cursor.0 == rows - 1 {
                menu.go(Page::Main);
            } else if let Some(slot) = slot_at(cursor.0) {
                menu.ask(Pending::Overwrite(slot.name.clone()), Page::Save);
            } else {
                menu.name = new_name(&campaign.0, &slots);
                menu.go(Page::Name);
            }
        }
        Page::Load => {
            let Some(slot) = slots.get(cursor.0) else {
                menu.go(Page::Main);
                return;
            };
            match alpha_save::load_slot(db, &save_dir(), &slot.name) {
                Ok(mut loaded) => {
                    // Come back paused, so there is time to look around first.
                    loaded.speed = TimeSpeed::Paused;
                    commands.insert_resource(ActiveCampaign(loaded));
                    menu.page = None;
                    menu.resume = None;
                    // Entering the state again rebuilds the map for the loaded place.
                    next.set(AppState::Campaign);
                }
                Err(error) => {
                    warn!(%error, "could not load");
                    menu.message = format!("Could not load: {error}");
                    menu.revision += 1;
                }
            }
        }
    }
}

/// A slot name for a new save: the system and day, made unique.
fn new_name(campaign: &Campaign, taken: &[Slot]) -> String {
    let base: String = format!("{} day {}", campaign.here.system.name, campaign.day.floor())
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .take(alpha_save::MAX_NAME - 4)
        .collect();
    let mut name = base.clone();
    let mut n = 2;
    while taken.iter().any(|slot| slot.name == name) || name == AUTOSAVE {
        name = format!("{base} {n}");
        n += 1;
    }
    name
}
