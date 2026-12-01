//! Saved fits: a panel to keep the selected ship's loadout under a name, and to
//! put a saved one back. The library is the player's own (`alpha_save::fits`),
//! shared by every campaign and scenario; a fit is for one hull, and applying
//! it fits what the player owns and says what it had to leave out.

use alpha_save::fits::{Fit, MAX_FIT_NAME, delete_fit, fits, save_fit};
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui_widgets::ScrollArea;

use super::drawer::DRAWER_WIDTH;
use super::widgets::{BAD, DIM, GOOD, VALUE, divider, label, spawn_action};
use super::{ACTION_BAR_HEIGHT, HangarUi};
use crate::campaign::save_dir;
use crate::content::GameContent;
use crate::hangar::refit::FleetRefit;
use crate::state::AppState;
use alpha_content::ContentDb;
use alpha_content::id::ShipId;

/// The panel's state: whether it is open, the name being typed, the fits of
/// the selected hull and what the last action said.
#[derive(Resource, Default)]
pub(super) struct FitsUi {
    open: bool,
    name: String,
    fits: Vec<Fit>,
    message: Option<(String, Color)>,
    dirty: bool,
    /// The ship (index in the refit) the list was read for.
    ship: usize,
}

impl FitsUi {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    fn close(&mut self) {
        self.open = false;
    }

    /// Read the fits of the selected hull again.
    fn reload(&mut self, refit: &FleetRefit) {
        self.dirty = true;
        self.ship = refit.selected;
        let Some(hull) = refit.selected_ship().map(|ship| ship.spawn.ship.clone()) else {
            self.fits.clear();
            return;
        };
        match fits(&save_dir()) {
            Ok(all) => {
                self.fits = all.into_iter().filter(|fit| fit.ship == hull).collect();
            }
            Err(error) => {
                self.fits.clear();
                self.message = Some((error.to_string(), BAD));
            }
        }
    }
}

#[derive(Component)]
pub(super) struct FitsOverlay;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum FitsAction {
    Toggle,
    Save,
    Apply(usize),
    /// A mod's premade fit, by index in [`premade`].
    ApplyPremade(usize),
    Delete(usize),
}

/// The premade fits mods ship for `hull`, by ID.
fn premade(db: &ContentDb, hull: &ShipId) -> Vec<Fit> {
    db.prefits()
        .filter(|prefit| prefit.ship == *hull)
        .map(|prefit| Fit {
            name: prefit.name.clone(),
            ship: prefit.ship.clone(),
            loadout: prefit.loadout.clone(),
            group_settings: prefit.group_settings.clone(),
        })
        .collect()
}

/// Fit the selected ship as `fit` says and word the outcome.
fn apply(db: &ContentDb, refit: &mut FleetRefit, fit: &Fit) -> (String, Color) {
    match refit.apply_fit(db, fit) {
        Ok(report) if report.skipped.is_empty() => (format!("Fitted {}.", fit.name), GOOD),
        Ok(report) => {
            let names: Vec<String> = report
                .skipped
                .iter()
                .map(|(mount, module, why)| format!("{mount}: {module} ({why})"))
                .collect();
            (
                format!(
                    "Fitted {} without {} module(s): {}",
                    fit.name,
                    report.skipped.len(),
                    names.join("; ")
                ),
                crate::render::style::WARNING,
            )
        }
        Err(error) => (error.to_string(), BAD),
    }
}

pub(super) fn spawn_fits_button(bar: &mut ChildSpawnerCommands) {
    spawn_action(bar, "FITS", FitsAction::Toggle, false);
}

/// Letters, digits, space, '-' and '_' go into the name.
fn type_into(name: &mut String, keys: &[Key]) {
    for key in keys {
        match key {
            Key::Character(text) => {
                for c in text.chars() {
                    if (c.is_alphanumeric() || matches!(c, '-' | '_'))
                        && name.chars().count() < MAX_FIT_NAME
                    {
                        name.push(c);
                    }
                }
            }
            Key::Space if name.chars().count() < MAX_FIT_NAME => name.push(' '),
            Key::Backspace => {
                name.pop();
            }
            _ => {}
        }
    }
}

fn save(fits_ui: &mut FitsUi, refit: &FleetRefit) {
    let name = fits_ui.name.trim().to_owned();
    let Some(fit) = refit.to_fit(&name) else {
        return;
    };
    fits_ui.message = Some(match save_fit(&save_dir(), fit) {
        Ok(()) => (format!("Saved {name}."), GOOD),
        Err(error) => (error.to_string(), BAD),
    });
    fits_ui.reload(refit);
}

/// Typing a name, Enter to save, Esc to close. It runs after the hangar's own
/// keys, which leave the keyboard alone while the panel is open.
pub(super) fn update(
    keys: Res<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut fits_ui: ResMut<FitsUi>,
    refit: Res<FleetRefit>,
) {
    // Always drained, so keys typed elsewhere never turn up in the name later.
    let typed: Vec<Key> = typed
        .read()
        .filter(|event| event.state.is_pressed())
        .map(|event| event.logical_key.clone())
        .collect();
    if !fits_ui.open {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        fits_ui.close();
        return;
    }
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
        save(&mut fits_ui, &refit);
        return;
    }
    let before = fits_ui.name.clone();
    type_into(&mut fits_ui.name, &typed);
    if fits_ui.name != before {
        fits_ui.dirty = true;
    }
}

pub(super) fn on_click(
    click: On<PointerClick>,
    actions: Query<&FitsAction>,
    content: Option<Res<GameContent>>,
    mut fits_ui: ResMut<FitsUi>,
    mut refit: ResMut<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    state: Res<State<AppState>>,
) {
    if *state.get() != AppState::Hangar || click.button != PointerButton::Primary {
        return;
    }
    let Ok(action) = actions.get(click.event_target()) else {
        return;
    };
    match *action {
        FitsAction::Toggle => {
            if fits_ui.open {
                fits_ui.close();
            } else {
                ui.selection = None;
                ui.groups_open = false;
                fits_ui.open = true;
                fits_ui.message = None;
                if fits_ui.name.is_empty() {
                    fits_ui.name = refit
                        .selected_ship()
                        .map(|ship| ship.name.clone())
                        .unwrap_or_default()
                        .chars()
                        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
                        .take(MAX_FIT_NAME)
                        .collect();
                }
                fits_ui.reload(&refit);
            }
        }
        FitsAction::Save => save(&mut fits_ui, &refit),
        FitsAction::Apply(index) | FitsAction::ApplyPremade(index) => {
            let Some(content) = content else {
                return;
            };
            let fit = if let FitsAction::Apply(_) = *action {
                fits_ui.fits.get(index).cloned()
            } else {
                refit.selected_ship().and_then(|ship| {
                    premade(content.db(), &ship.spawn.ship)
                        .into_iter()
                        .nth(index)
                })
            };
            let Some(fit) = fit else {
                return;
            };
            fits_ui.message = Some(apply(content.db(), &mut refit, &fit));
            ui.groups_dirty = true;
            fits_ui.dirty = true;
        }
        FitsAction::Delete(index) => {
            let Some(fit) = fits_ui.fits.get(index).cloned() else {
                return;
            };
            fits_ui.message = Some(match delete_fit(&save_dir(), &fit.ship, &fit.name) {
                Ok(()) => (format!("Deleted {}.", fit.name), DIM),
                Err(error) => (error.to_string(), BAD),
            });
            fits_ui.reload(&refit);
        }
    }
}

pub(super) fn sync_overlay(
    mut commands: Commands,
    content: Option<Res<GameContent>>,
    refit: Res<FleetRefit>,
    mut fits_ui: ResMut<FitsUi>,
    ui: Res<HangarUi>,
    overlays: Query<Entity, With<FitsOverlay>>,
) {
    // The picker and the fire groups sit in the same place.
    if fits_ui.open && (ui.selection.is_some() || ui.groups_open) {
        fits_ui.close();
    }
    if !fits_ui.open {
        for entity in &overlays {
            commands.entity(entity).despawn();
        }
        return;
    }
    if fits_ui.ship != refit.selected {
        fits_ui.reload(&refit);
    }
    if !fits_ui.dirty && !overlays.is_empty() {
        return;
    }
    for entity in &overlays {
        commands.entity(entity).despawn();
    }
    fits_ui.dirty = false;
    let (Some(content), Some(ship)) = (content, refit.selected_ship()) else {
        return;
    };
    let hull = content
        .db()
        .ship(&ship.spawn.ship)
        .map_or_else(String::new, |hull| hull.name.clone());
    let premade = premade(content.db(), &ship.spawn.ship);
    spawn_overlay(&mut commands, &fits_ui, &premade, &ship.name, &hull);
}

#[allow(clippy::too_many_lines)]
fn spawn_overlay(commands: &mut Commands, state: &FitsUi, premade: &[Fit], ship: &str, hull: &str) {
    commands
        .spawn((
            Name::new("fits"),
            Node {
                position_type: PositionType::Absolute,
                right: px(16.0),
                top: px(16.0),
                bottom: px(ACTION_BAR_HEIGHT + 28.0),
                width: px(DRAWER_WIDTH),
                padding: UiRect::all(px(12.0)),
                flex_direction: FlexDirection::Column,
                row_gap: px(8.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.03, 0.05, 0.082, 0.96)),
            Outline::new(px(1.0), px(0.0), Color::srgba(0.28, 0.48, 0.68, 0.7)),
            GlobalZIndex(10),
            FitsOverlay,
            DespawnOnExit(AppState::Hangar),
        ))
        .with_children(|panel| {
            panel
                .spawn(Node {
                    width: percent(100.0),
                    align_items: AlignItems::FlexStart,
                    ..default()
                })
                .with_children(|header| {
                    header
                        .spawn(Node {
                            flex_grow: 1.0,
                            flex_direction: FlexDirection::Column,
                            row_gap: px(2.0),
                            ..default()
                        })
                        .with_children(|titles| {
                            titles.spawn(label("Fits", 18.0, VALUE));
                            titles.spawn(label(format!("{ship}  |  {hull}"), 10.5, DIM));
                        });
                    spawn_action(header, "CLOSE", FitsAction::Toggle, false);
                });
            panel.spawn(label(
                "Keep this ship's modules and fire groups under a name, and fit them again on any ship of the same hull. What you do not own is left out.",
                10.5,
                Color::srgb(0.62, 0.74, 0.86),
            ));
            panel.spawn(divider());
            panel
                .spawn(Node {
                    width: percent(100.0),
                    align_items: AlignItems::Center,
                    column_gap: px(6.0),
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((
                        Node {
                            flex_grow: 1.0,
                            padding: UiRect::axes(px(8.0), px(6.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.02, 0.035, 0.06, 0.95)),
                        Outline::new(px(1.0), px(0.0), Color::srgba(0.3, 0.5, 0.7, 0.7)),
                    ))
                    .with_child(label(format!("{}_", state.name), 12.0, VALUE));
                    spawn_action(row, "SAVE", FitsAction::Save, true);
                });
            if let Some((text, color)) = &state.message {
                panel.spawn(label(text.clone(), 10.5, *color));
            }
            panel.spawn(divider());
            panel
                .spawn((
                    Node {
                        width: percent(100.0),
                        flex_grow: 1.0,
                        min_height: px(0.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(6.0),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    ScrollArea,
                    ScrollPosition::default(),
                ))
                .with_children(|list| {
                    if state.fits.is_empty() && premade.is_empty() {
                        list.spawn(label("No saved fits for this hull.", 11.0, DIM));
                    }
                    let rows = premade
                        .iter()
                        .enumerate()
                        .map(|(index, fit)| (fit, FitsAction::ApplyPremade(index), None))
                        .chain(state.fits.iter().enumerate().map(|(index, fit)| {
                            (fit, FitsAction::Apply(index), Some(FitsAction::Delete(index)))
                        }));
                    for (fit, apply, delete) in rows {
                        list.spawn((
                            Node {
                                width: percent(100.0),
                                flex_shrink: 0.0,
                                align_items: AlignItems::Center,
                                column_gap: px(6.0),
                                padding: UiRect::all(px(8.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgba(0.05, 0.085, 0.13, 0.85)),
                        ))
                        .with_children(|row| {
                            row.spawn((
                                label(
                                    if delete.is_some() {
                                        fit.name.clone()
                                    } else {
                                        format!("{} (premade)", fit.name)
                                    },
                                    12.0,
                                    VALUE,
                                ),
                                Node {
                                    flex_grow: 1.0,
                                    ..default()
                                },
                            ));
                            row.spawn(label(
                                format!("{} modules", fit.loadout.len()),
                                10.0,
                                DIM,
                            ));
                            spawn_action(row, "FIT", apply, true);
                            if let Some(delete) = delete {
                                spawn_action(row, "DELETE", delete, false);
                            }
                        });
                    }
                });
        });
}
