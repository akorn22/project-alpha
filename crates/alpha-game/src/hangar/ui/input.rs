use super::drawer::DOUBLE_CLICK_SECONDS;
use super::values::slot_summary;
use super::values::{effective_group, module_summary};
use super::widgets::{button_background, button_outline, capitalise};
use super::{
    AppState, AutofirePriority, BackgroundColor, ButtonVisual, CLICK_SLOP, Color, ConfirmAction,
    DetailsToggle, Display, Entity, EntityEvent, FleetRefit, FleetRow, GameContent, GroupAutofire,
    GroupCard, GroupPriority, HangarAction, HangarExit, HangarUi, HangarView, LayerButton,
    ModuleKind, ModuleOption, Node, On, Outline, PointerButton, PointerClick, PointerOut,
    PointerOver, Query, Real, Res, ResMut, ResetScope, SelectionAction, Slot, SlotSelection,
    SocketTooltip, SocketTooltipText, State, Text, Time, UiScale, Window, With, format,
    loadout_module, px, visible_modules, warn,
};

#[allow(clippy::type_complexity)]
pub(super) fn update_socket_tooltip(
    content: Res<GameContent>,
    refit: Res<FleetRefit>,
    ui: Res<HangarUi>,
    ui_scale: Res<UiScale>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut tooltip: Query<&mut Node, With<SocketTooltip>>,
    mut texts: Query<(&SocketTooltipText, &mut Text)>,
) {
    let Ok(mut node) = tooltip.single_mut() else {
        return;
    };
    let db = content.db();
    let hovered =
        ui.hovered_slot.and_then(|index| {
            // The open drawer already describes its own socket.
            if ui.selection.as_ref().is_some_and(|selection| {
                selection.ship == refit.selected && selection.mount == index
            }) {
                return None;
            }
            let ship = refit.selected_ship()?;
            let mount = db.ship(&ship.spawn.ship)?.mounts.get(index)?;
            let cursor = window.single().ok()?.cursor_position()?;
            Some((ship, mount, cursor))
        });
    let Some((ship, mount, cursor)) = hovered else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    let ui_units = cursor / ui_scale.0.max(f32::EPSILON);
    node.display = Display::Flex;
    node.left = px(ui_units.x + 16.0);
    node.top = px(ui_units.y + 16.0);

    let title = match (mount.kind, mount.armor_region.as_deref()) {
        (alpha_content::defs::MountKind::Armor, Some(region)) => {
            format!("{} armour", capitalise(region))
        }
        _ => capitalise(&mount.id),
    };
    let detail = loadout_module(&ship.spawn, &mount.id)
        .and_then(|id| db.module(id))
        .map_or_else(
            || format!("Empty  |  {} {}", mount.size.label(), mount.kind.label()),
            |module| format!("{}  |  {}", module.name, module_summary(db, module)),
        );
    let detail = format!("{detail}\n{}", slot_summary(mount));
    for (kind, mut text) in &mut texts {
        let value = match kind {
            SocketTooltipText::Title => &title,
            SocketTooltipText::Detail => &detail,
        };
        if text.0 != *value {
            text.0.clone_from(value);
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(super) fn on_hangar_click(
    click: On<PointerClick>,
    state: Res<State<AppState>>,
    content: Option<Res<GameContent>>,
    mut refit: ResMut<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    mut exit: HangarExit,
    actions: Query<&HangarAction>,
    selection_actions: Query<&SelectionAction>,
    confirm_actions: Query<&ConfirmAction>,
    (group_autofire, group_priorities, group_cards): (
        Query<&GroupAutofire>,
        Query<&GroupPriority>,
        Query<&GroupCard>,
    ),
    layer_buttons: Query<&LayerButton>,
    fleet_rows: Query<&FleetRow>,
    module_options: Query<&ModuleOption>,
    details_toggles: Query<(), With<DetailsToggle>>,
    slots: Query<&Slot>,
    view: Res<HangarView>,
    time: Res<Time<Real>>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    let target = click.event_target();
    // Right-click only steps a weapon back a group.
    let back = click.button == PointerButton::Secondary;
    if back && !(ui.groups_open && slots.contains(target))
        || !back && click.button != PointerButton::Primary
    {
        return;
    }

    if let Ok(action) = confirm_actions.get(target) {
        if *action == ConfirmAction::Confirm {
            match ui.confirmation {
                Some(ResetScope::Ship) => refit.reset_selected(),
                Some(ResetScope::Fleet) => refit.reset_all(),
                None => {}
            }
            ui.groups_dirty = true;
            ui.selection = None;
        }
        ui.confirmation = None;
        return;
    }

    if let Ok(button) = layer_buttons.get(target) {
        ui.layer = button.0;
        ui.groups_open = false;
        return;
    }

    if let Ok(button) = group_autofire.get(target) {
        let Some(content) = content.as_deref() else {
            return;
        };
        let next = !refit.group_autofire(content.db(), button.group);
        refit.set_group_autofire(button.group, next);
        ui.groups_dirty = true;
        return;
    }

    if let Ok(button) = group_priorities.get(target) {
        let next = match refit.group_priority(button.group) {
            AutofirePriority::Target => AutofirePriority::Nearest,
            AutofirePriority::Nearest => AutofirePriority::PointDefence,
            AutofirePriority::PointDefence => AutofirePriority::PointDefenceThenTarget,
            AutofirePriority::PointDefenceThenTarget => AutofirePriority::Target,
        };
        refit.set_group_priority(button.group, next);
        ui.groups_dirty = true;
        return;
    }

    if let Ok(card) = group_cards.get(target) {
        ui.active_group = (ui.active_group != Some(card.group)).then_some(card.group);
        ui.groups_dirty = true;
        return;
    }

    if let Ok(action) = actions.get(target) {
        match action {
            HangarAction::Finish => exit.finish(&refit, content.as_deref().map(GameContent::db)),
            HangarAction::Back => exit.back(),
            HangarAction::ResetShip => ui.confirmation = Some(ResetScope::Ship),
            HangarAction::ResetAll => ui.confirmation = Some(ResetScope::Fleet),
            HangarAction::OpenGroups => {
                ui.selection = None;
                ui.groups_open = true;
                ui.active_group = None;
                ui.groups_dirty = true;
            }
            HangarAction::CloseGroups => ui.groups_open = false,
            HangarAction::Legend => ui.legend_open = !ui.legend_open,
            HangarAction::AutoGroups => {
                if let Some(content) = content.as_deref() {
                    refit.auto_groups(content.db());
                    ui.active_group = None;
                    ui.groups_dirty = true;
                }
            }
        }
        return;
    }

    if let Ok(action) = selection_actions.get(target) {
        apply_selection_action(action, content.as_deref(), &mut refit, &mut ui);
        return;
    }

    if let Ok(row) = fleet_rows.get(target) {
        refit.selected = row.index;
        refit.selected_mount = 0;
        ui.selection = None;
        ui.groups_dirty = true;
        return;
    }

    if details_toggles.get(target).is_ok() {
        ui.details_open = !ui.details_open;
        return;
    }

    if let Ok(option) = module_options.get(target)
        && let Some(selection) = ui.selection.as_mut()
    {
        selection.candidate = Some(option.id.clone());
        let now = time.elapsed_secs_f64();
        let double = ui
            .last_option_click
            .as_ref()
            .is_some_and(|(id, at)| *id == option.id && now - at < DOUBLE_CLICK_SECONDS);
        ui.last_option_click = Some((option.id.clone(), now));
        if double {
            apply_selection_action(
                &SelectionAction::Equip,
                content.as_deref(),
                &mut refit,
                &mut ui,
            );
        }
        return;
    }

    if let Ok(slot) = slots.get(target)
        && view.drag_travel <= CLICK_SLOP
        && let Some(content) = content
    {
        if ui.groups_open {
            let db = content.db();
            let active = ui.active_group;
            let next_group = refit.ships.get(slot.ship).and_then(|ship| {
                let mount = db.ship(&ship.spawn.ship)?.mounts.get(slot.mount)?;
                let module = loadout_module(&ship.spawn, &mount.id).and_then(|id| db.module(id))?;
                matches!(module.effect, ModuleKind::Weapon { .. }).then(|| {
                    let current = effective_group(db, ship, mount);
                    let group = match active {
                        Some(group) if !back => group,
                        _ if back => (current + 3) % 5 + 1,
                        _ => current % 5 + 1,
                    };
                    (mount.id.clone(), group)
                })
            });
            if let Some((mount, group)) = next_group {
                refit.set_group(&mount, group);
                ui.groups_dirty = true;
            }
            return;
        }
        let selection = {
            let Some(ship) = refit.ships.get(slot.ship) else {
                return;
            };
            let Some(hull) = content.db().ship(&ship.spawn.ship) else {
                return;
            };
            let Some(mount) = hull.mounts.get(slot.mount) else {
                return;
            };
            let equipped = loadout_module(&ship.spawn, &mount.id).cloned();
            let available =
                |module: &alpha_content::id::ModuleId| refit.available(module, equipped.as_ref());
            let candidate = equipped.clone().or_else(|| {
                visible_modules(content.db(), &ship.spawn.ship, mount, false, &available)
                    .first()
                    .cloned()
            });
            SlotSelection {
                ship: slot.ship,
                mount: slot.mount,
                candidate,
                equipped,
            }
        };
        refit.selected = slot.ship;
        refit.selected_mount = slot.mount;
        ui.groups_open = false;
        ui.selection = Some(selection);
    }
}

pub(super) fn apply_selection_action(
    action: &SelectionAction,
    content: Option<&GameContent>,
    refit: &mut FleetRefit,
    ui: &mut HangarUi,
) {
    let Some(selection) = ui.selection.clone() else {
        return;
    };
    match action {
        SelectionAction::Equip => {
            let (Some(content), Some(candidate)) = (content, selection.candidate) else {
                return;
            };
            let db = content.db();
            let Some(ship) = refit.ships.get(selection.ship) else {
                return;
            };
            let Some(hull) = db.ship(&ship.spawn.ship) else {
                return;
            };
            let Some(mount) = hull.mounts.get(selection.mount) else {
                return;
            };
            if let Err(error) = refit.fit(db, &mount.id, &candidate) {
                warn!("component did not fit after all: {error}");
                return;
            }
            ui.selection = None;
        }
        SelectionAction::Remove => {
            let Some(content) = content else {
                return;
            };
            let db = content.db();
            let Some(ship) = refit.ships.get(selection.ship) else {
                return;
            };
            let Some(hull) = db.ship(&ship.spawn.ship) else {
                return;
            };
            let Some(mount) = hull.mounts.get(selection.mount) else {
                return;
            };
            if let Err(error) = refit.clear(db, &mount.id) {
                warn!("could not empty the mount: {error}");
                return;
            }
            ui.selection = None;
        }
        SelectionAction::Close => ui.selection = None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn on_hangar_over(
    over: On<PointerOver>,
    state: Res<State<AppState>>,
    refit: Res<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    fleet_rows: Query<&FleetRow>,
    module_options: Query<&ModuleOption>,
    buttons: Query<&ButtonVisual>,
    slots: Query<&Slot>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    let target = over.event_target();
    if buttons.get(target).is_ok() {
        ui.hovered_button = Some(target);
    }
    if let Ok(row) = fleet_rows.get(target) {
        ui.hovered_fleet = Some(row.index);
    }
    if let Ok(option) = module_options.get(target) {
        ui.hovered_module = Some(option.id.clone());
    }
    if let Ok(slot) = slots.get(target)
        && slot.ship == refit.selected
    {
        ui.hovered_slot = Some(slot.mount);
    }
}

pub(super) fn on_hangar_out(
    out: On<PointerOut>,
    state: Res<State<AppState>>,
    mut ui: ResMut<HangarUi>,
    fleet_rows: Query<&FleetRow>,
    module_options: Query<&ModuleOption>,
    buttons: Query<&ButtonVisual>,
    slots: Query<&Slot>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    let target = out.event_target();
    if buttons.get(target).is_ok() && ui.hovered_button == Some(target) {
        ui.hovered_button = None;
    }
    if let Ok(row) = fleet_rows.get(target)
        && ui.hovered_fleet == Some(row.index)
    {
        ui.hovered_fleet = None;
    }
    if let Ok(option) = module_options.get(target)
        && ui.hovered_module.as_ref() == Some(&option.id)
    {
        ui.hovered_module = None;
    }
    if let Ok(slot) = slots.get(target)
        && ui.hovered_slot == Some(slot.mount)
    {
        ui.hovered_slot = None;
    }
}

pub(super) fn update_buttons(
    ui: Res<HangarUi>,
    mut buttons: Query<(
        Entity,
        &ButtonVisual,
        &mut BackgroundColor,
        &mut Outline,
        Option<&LayerButton>,
    )>,
) {
    for (entity, visual, mut background, mut outline, layer) in &mut buttons {
        let hovered = ui.hovered_button == Some(entity);
        let active = layer.is_some_and(|button| button.0 == ui.layer);
        background.0 = if active {
            Color::srgba(0.16, 0.34, 0.5, 0.96)
        } else {
            button_background(visual.primary, hovered)
        };
        outline.color = if active {
            Color::srgba(0.55, 0.85, 1.0, 0.9)
        } else {
            button_outline(visual.primary, hovered)
        };
    }
}
