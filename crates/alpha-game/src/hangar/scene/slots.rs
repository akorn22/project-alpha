//! Hover feedback and picking for mount sockets and armour regions.

use alpha_content::defs::MountKind;
use bevy::prelude::*;

use super::{
    HangarView, MIN_SOCKET_PIXELS, RegionSlot, Slot, SlotBody, SlotBorder, scale_color,
    socket_group,
};
use crate::content::GameContent;
use crate::hangar::refit::{FleetRefit, loadout_module};
use crate::hangar::ui::{HangarUi, RefitLayer};
use crate::ship::group_color;
use crate::state::AppState;

// --------------------------------------------------------------------------
// Hover and drawing
// --------------------------------------------------------------------------

pub(super) fn on_slot_over(
    over: On<PointerOver>,
    state: Res<State<AppState>>,
    refit: Res<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    slots: Query<&Slot>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    if let Ok(slot) = slots.get(over.event_target())
        && slot.ship == refit.selected
    {
        ui.hovered_slot = Some(slot.mount);
    }
}

pub(super) fn on_slot_out(
    out: On<PointerOut>,
    state: Res<State<AppState>>,
    mut ui: ResMut<HangarUi>,
    slots: Query<&Slot>,
) {
    if *state.get() != AppState::Hangar {
        return;
    }
    if let Ok(slot) = slots.get(out.event_target())
        && ui.hovered_slot == Some(slot.mount)
    {
        ui.hovered_slot = None;
    }
}

pub(super) fn update_slot_visuals(
    content: Option<Res<GameContent>>,
    refit: Res<FleetRefit>,
    view: Res<HangarView>,
    ui_scale: Res<UiScale>,
    mut ui: ResMut<HangarUi>,
    mut bodies: Query<
        (
            &SlotBody,
            &mut Sprite,
            &mut Visibility,
            &mut Pickable,
            &mut Transform,
        ),
        Without<SlotBorder>,
    >,
    mut borders: Query<(&SlotBorder, &mut Sprite), Without<SlotBody>>,
) {
    // Fire group of each mount of the selected ship, shown while groups are open.
    let groups: Vec<Option<u8>> = content
        .as_deref()
        .filter(|_| ui.groups_open)
        .and_then(|content| {
            let db = content.db();
            let ship = refit.selected_ship()?;
            let hull = db.ship(&ship.spawn.ship)?;
            Some(
                hull.mounts
                    .iter()
                    .map(|mount| {
                        let module = loadout_module(&ship.spawn, &mount.id)
                            .and_then(|id| db.module(id))
                            .map(|module| &module.def);
                        socket_group(db, ship, mount, module)
                    })
                    .collect(),
            )
        })
        .unwrap_or_default();
    let group_of = |ship: usize, mount: usize| {
        (ship == refit.selected)
            .then(|| groups.get(mount).copied().flatten())
            .flatten()
    };

    for (body, mut sprite, mut visibility, mut pickable, mut transform) in &mut bodies {
        let grow = (MIN_SOCKET_PIXELS * ui_scale.0 * view.scale
            / body.extents.min_element().max(0.01))
        .max(1.0);
        if (transform.scale.x - grow).abs() > 1e-3 {
            transform.scale = Vec3::new(grow, grow, 1.0);
        }
        let selected = refit.selected == body.ship && ui.editing_mount() == Some(body.mount);
        let hovered = refit.selected == body.ship && ui.hovered_slot == Some(body.mount);
        // Armour is fitted by clicking its region, so armour mounts have no
        // socket.
        let on_layer = body.kind != MountKind::Armor && ui.shown_layer().matches(body.kind);
        *visibility = if on_layer {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        *pickable = if on_layer {
            Pickable::default()
        } else {
            Pickable::IGNORE
        };
        // Armour mounts are hovered through their region in the armour layer.
        let hoverable = if body.kind == MountKind::Armor {
            ui.shown_layer() == RefitLayer::Armour
        } else {
            on_layer
        };
        if !hoverable && hovered {
            ui.hovered_slot = None;
        }
        sprite.color = if let Some(group) = group_of(body.ship, body.mount) {
            scale_color(group_color(group), if hovered { 0.55 } else { 0.35 })
        } else if body.filled {
            scale_color(
                body.base,
                if selected {
                    0.55
                } else if hovered {
                    0.4
                } else {
                    0.28
                },
            )
        } else if selected {
            Color::srgba(0.12, 0.24, 0.36, 0.65)
        } else if hovered {
            Color::srgba(0.07, 0.14, 0.22, 0.55)
        } else {
            Color::srgba(0.02, 0.04, 0.07, 0.35)
        };
    }

    for (border, mut sprite) in &mut borders {
        let selected = refit.selected == border.ship && ui.editing_mount() == Some(border.mount);
        let hovered = refit.selected == border.ship && ui.hovered_slot == Some(border.mount);
        sprite.color = if let Some(group) = group_of(border.ship, border.mount) {
            scale_color(group_color(group), if hovered { 1.2 } else { 1.0 })
        } else if selected {
            Color::srgb(0.95, 0.98, 1.0)
        } else if hovered {
            scale_color(border.base, 1.0)
        } else if border.filled {
            scale_color(border.base, 0.78)
        } else {
            Color::srgba(0.48, 0.62, 0.78, 0.55)
        };
    }
}

#[allow(clippy::too_many_lines)]
/// Region click targets exist only in the armour layer.
pub(super) fn update_region_slots(
    refit: Res<FleetRefit>,
    ui: Res<HangarUi>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut regions: Query<(
        &RegionSlot,
        &MeshMaterial2d<ColorMaterial>,
        &mut Visibility,
        &mut Pickable,
    )>,
) {
    let active = ui.shown_layer() == RefitLayer::Armour;
    for (region, material, mut visibility, mut pickable) in &mut regions {
        let current = refit.selected == region.ship;
        let fill = if current && ui.editing_mount() == Some(region.mount) {
            Color::srgba(1.0, 0.82, 0.42, 0.16)
        } else if current && ui.hovered_slot == Some(region.mount) {
            Color::srgba(0.85, 0.92, 1.0, 0.12)
        } else {
            Color::NONE
        };
        if let Some(mut material) = materials.get_mut(&material.0)
            && material.color != fill
        {
            material.color = fill;
        }
        let (shown, pick) = if active {
            (Visibility::Inherited, Pickable::default())
        } else {
            (Visibility::Hidden, Pickable::IGNORE)
        };
        if *visibility != shown {
            *visibility = shown;
        }
        if *pickable != pick {
            *pickable = pick;
        }
    }
}
