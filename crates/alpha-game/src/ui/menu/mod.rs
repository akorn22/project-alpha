//! Title screen, scenario picker, settings, mods list and result screens.
//!
//! Every screen is a glass panel over the starfield. Rows are real picking
//! targets: hovering moves the cursor and a click confirms, and the keyboard
//! path (up/down/W/S to choose, Enter to confirm, Esc to go back) works the
//! same way, so the loop stays usable with either.

use alpha_content::id::ScenarioId;
use bevy::prelude::*;

use crate::state::AppState;
use crate::ui::kit::{self, ACCENT, DIM, VALUE, label};

mod load;
mod main_menu;
mod mods;
mod pause;
mod result;
mod scenario;
mod settings;

pub use pause::PauseMenu;
pub use settings::GameSettings;

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SelectedScenario>()
            .init_resource::<GameSettings>()
            .init_resource::<MenuCursor>()
            .init_resource::<MenuClick>()
            .add_observer(on_row_over)
            .add_observer(on_row_click)
            .add_observer(on_delete_hover)
            .add_observer(on_delete_leave)
            .add_systems(Update, update_rows)
            .add_plugins((
                main_menu::MainMenuPlugin,
                scenario::ScenarioPlugin,
                settings::SettingsPlugin,
                load::LoadPlugin,
                mods::ModsPlugin,
                pause::PausePlugin,
                result::ResultPlugin,
            ));
    }
}

/// The scenario launched by the next `Combat` state.
#[derive(Resource, Debug, Clone, Default)]
pub struct SelectedScenario(pub Option<ScenarioId>);

/// The highlighted row of the current screen.
#[derive(Resource, Debug, Default)]
pub(super) struct MenuCursor(pub usize);

/// The row a click landed on this frame, for the screen's system to act on.
#[derive(Resource, Debug, Default)]
pub(super) struct MenuClick(Option<usize>);

impl MenuClick {
    pub(super) fn take(&mut self) -> Option<usize> {
        self.0.take()
    }
}

/// A selectable row of a menu screen.
#[derive(Component, Debug)]
pub(super) struct MenuRow {
    pub index: usize,
}

fn on_row_over(over: On<PointerOver>, rows: Query<&MenuRow>, mut cursor: ResMut<MenuCursor>) {
    if let Ok(row) = rows.get(over.event_target()) {
        cursor.0 = row.index;
    }
}

fn on_row_click(click: On<PointerClick>, rows: Query<&MenuRow>, mut clicked: ResMut<MenuClick>) {
    if let Ok(row) = rows.get(click.event_target()) {
        clicked.0 = Some(row.index);
    }
}

/// The small Delete button of a save slot's row; each screen listing slots
/// observes its clicks.
#[derive(Component)]
pub(super) struct DeleteButton(pub String);

/// A Delete button for the slot `name`, at the right of its row.
pub(super) fn spawn_delete_button(row: &mut ChildSpawnerCommands, name: String) {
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
    .with_child(label("Delete", kit::size::SMALL, kit::BAD));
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

/// Highlight the row under the cursor.
fn update_rows(
    cursor: Res<MenuCursor>,
    mut rows: Query<(&MenuRow, &mut BackgroundColor, &mut Outline)>,
) {
    for (row, mut background, mut outline) in &mut rows {
        let selected = row.index == cursor.0;
        background.0 = kit::button_background(selected, selected);
        outline.color = kit::button_outline(selected, selected);
    }
}

/// The full-screen root of a screen: a dim veil over the sky, content centred.
pub(super) fn spawn_root(commands: &mut Commands, state: AppState) -> Entity {
    commands
        .spawn((
            Name::new("menu screen"),
            Node {
                width: percent(100.0),
                height: percent(100.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                flex_direction: FlexDirection::Column,
                row_gap: px(18.0),
                padding: UiRect::all(px(24.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.01, 0.015, 0.03, 0.35)),
            DespawnOnExit(state),
        ))
        .id()
}

/// A selectable row with `text` on the left.
pub(super) fn spawn_row(parent: &mut ChildSpawnerCommands, index: usize, text: &str) {
    spawn_row_with(parent, index, text, |_| {});
}

/// A selectable row with `text` on the left and whatever `extra` adds on the
/// right (a badge, a value).
pub(super) fn spawn_row_with(
    parent: &mut ChildSpawnerCommands,
    index: usize,
    text: &str,
    extra: impl FnOnce(&mut ChildSpawnerCommands),
) {
    parent
        .spawn((
            Node {
                width: percent(100.0),
                flex_shrink: 0.0,
                padding: UiRect::axes(px(14.0), px(9.0)),
                align_items: AlignItems::Center,
                column_gap: px(12.0),
                ..default()
            },
            BackgroundColor(kit::button_background(false, false)),
            Outline::new(px(1.0), px(0.0), kit::button_outline(false, false)),
            MenuRow { index },
            Pickable::default(),
        ))
        .with_children(|row| {
            row.spawn((
                label(text, kit::size::BODY + 2.0, VALUE),
                Node {
                    flex_grow: 1.0,
                    ..default()
                },
            ));
            extra(row);
        });
}

/// The big title at the top of a screen.
pub(super) fn spawn_heading(parent: &mut ChildSpawnerCommands, text: &str, size: f32) {
    parent.spawn(label(text, size, ACCENT));
}

pub(super) fn spawn_hint(parent: &mut ChildSpawnerCommands, text: &str) {
    parent.spawn((
        label(text, kit::size::SMALL, DIM),
        TextLayout::justify(Justify::Center),
    ));
}

pub(super) fn navigate(keys: &ButtonInput<KeyCode>, cursor: &mut MenuCursor, len: usize) {
    if len == 0 {
        cursor.0 = 0;
        return;
    }
    if keys.just_pressed(KeyCode::ArrowUp) || keys.just_pressed(KeyCode::KeyW) {
        cursor.0 = (cursor.0 + len - 1) % len;
    }
    if keys.just_pressed(KeyCode::ArrowDown) || keys.just_pressed(KeyCode::KeyS) {
        cursor.0 = (cursor.0 + 1) % len;
    }
    cursor.0 = cursor.0.min(len - 1);
}

/// Enter was pressed, or a row was clicked (which also moves the cursor to it).
pub(super) fn confirmed(
    keys: &ButtonInput<KeyCode>,
    cursor: &mut MenuCursor,
    click: &mut MenuClick,
) -> bool {
    if let Some(index) = click.take() {
        cursor.0 = index;
        return true;
    }
    keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(key: KeyCode) -> ButtonInput<KeyCode> {
        let mut keys = ButtonInput::default();
        keys.press(key);
        keys
    }

    #[test]
    fn the_cursor_wraps_in_both_directions() {
        let mut cursor = MenuCursor(0);
        navigate(&pressed(KeyCode::ArrowUp), &mut cursor, 4);
        assert_eq!(cursor.0, 3);
        navigate(&pressed(KeyCode::ArrowDown), &mut cursor, 4);
        assert_eq!(cursor.0, 0);
        navigate(&pressed(KeyCode::KeyS), &mut cursor, 4);
        assert_eq!(cursor.0, 1);
    }

    #[test]
    fn the_cursor_stays_inside_a_shrinking_list() {
        let mut cursor = MenuCursor(7);
        navigate(&ButtonInput::default(), &mut cursor, 3);
        assert_eq!(cursor.0, 2);
        navigate(&ButtonInput::default(), &mut cursor, 0);
        assert_eq!(cursor.0, 0);
    }

    #[test]
    fn a_click_confirms_and_moves_the_cursor() {
        let mut cursor = MenuCursor(0);
        let mut click = MenuClick(Some(2));
        assert!(confirmed(&ButtonInput::default(), &mut cursor, &mut click));
        assert_eq!(cursor.0, 2);
        assert!(!confirmed(&ButtonInput::default(), &mut cursor, &mut click));
        assert!(confirmed(&pressed(KeyCode::Enter), &mut cursor, &mut click));
    }
}
