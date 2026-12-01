use super::values::{effective_priority, finite_or_zero, weapon_energy_per_shot};
use super::widgets::{
    ACCENT, BAD, DIM, GOOD, VALUE, bar, capitalise, card, change, counted_list, divider, label,
    panel, stat_row,
};
use super::{
    ChildSpawnerCommands, Color, Commands, ContentDb, Display, Entity, FleetRefit, FlexDirection,
    GameContent, HangarUi, MountFitting, Node, Overflow, PanelText, Pickable, Query, RefitShip,
    Res, ResMut, ScrollArea, ScrollPosition, ShipStats, SidePanel, StatsRoot, String, Text,
    ToOwned, UiRect, Vec, WeaponDef, With, default, format, loadout_module, percent,
    priority_label, px, vec,
};

/// The selected ship's header and statistics cards. Hidden while the
/// component drawer is open, which takes its place.
pub(super) fn spawn_side_panel(parent: &mut ChildSpawnerCommands) {
    parent
        .spawn((
            Node {
                width: px(SIDE_PANEL_WIDTH),
                max_height: percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: px(6.0),
                ..panel().0
            },
            panel().1,
            panel().2,
            SidePanel,
        ))
        .with_children(|panel| {
            panel.spawn((
                label("", 20.0, Color::srgb(0.9, 0.95, 1.0)),
                PanelText::InfoTitle,
            ));
            panel.spawn((
                label("", 11.0, Color::srgb(0.55, 0.7, 0.84)),
                PanelText::InfoSub,
            ));
            panel.spawn((
                label("", 10.5, Color::srgb(0.5, 0.62, 0.72)),
                PanelText::InfoBody,
            ));
            panel.spawn((
                label("", 10.5, Color::srgb(0.62, 0.74, 0.86)),
                PanelText::Mounts,
            ));
            panel.spawn(divider());
            panel.spawn((
                Node {
                    width: percent(100.0),
                    flex_grow: 1.0,
                    min_height: px(0.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(8.0),
                    overflow: Overflow::scroll_y(),
                    // Room for the cards' outlines, which the scroll clip would cut.
                    padding: UiRect::all(px(1.0)),
                    ..default()
                },
                ScrollArea,
                ScrollPosition::default(),
                StatsRoot,
            ));
        });
}

pub(super) const SIDE_PANEL_WIDTH: f32 = 360.0;

pub(super) type StatsKey = (
    usize,
    Vec<MountFitting>,
    Vec<alpha_content::defs::GroupSettingDef>,
);

pub(super) fn sync_stats(
    mut commands: Commands,
    content: Res<GameContent>,
    refit: Res<FleetRefit>,
    mut ui: ResMut<HangarUi>,
    roots: Query<Entity, With<StatsRoot>>,
) {
    let Some(ship) = refit.selected_ship() else {
        return;
    };
    let key = (
        refit.selected,
        ship.spawn.loadout.clone(),
        ship.spawn.group_settings.clone(),
    );
    let Ok(root) = roots.single() else {
        return;
    };
    if ui.stats_key.as_ref() == Some(&key) {
        return;
    }
    ui.stats_key = Some(key);
    commands.entity(root).despawn_children();
    let db = content.db();
    commands
        .entity(root)
        .with_children(|cards| spawn_stat_cards(cards, db, &refit, ship));
}

#[allow(clippy::too_many_lines)]
pub(super) fn spawn_stat_cards(
    parent: &mut ChildSpawnerCommands,
    db: &ContentDb,
    refit: &FleetRefit,
    ship: &RefitShip,
) {
    let Ok(build) = db.build_ship(&ship.spawn) else {
        parent.spawn(label("This loadout does not build.", 11.5, BAD));
        return;
    };
    let current = ShipStats::from_build(&build);
    let mut default_spawn = ship.spawn.clone();
    default_spawn.loadout.clone_from(&ship.default_loadout);
    let default_build = db.build_ship(&default_spawn).ok();
    let base = default_build.as_ref().map(ShipStats::from_build);
    let base_of = |value: fn(&ShipStats) -> f32| base.as_ref().map(value);

    card(parent, "HULL & ARMOUR", |card| {
        stat_row(
            card,
            "Structure",
            format!("{:.0}", current.hull),
            change(current.hull, base_of(|stats| stats.hull), 0, true),
        );
        stat_row(
            card,
            "Mass",
            format!("{:.1} t", current.mass),
            change(current.mass, base_of(|stats| stats.mass), 1, false),
        );
        let strongest = build
            .armor_regions
            .iter()
            .map(|region| region.armor)
            .fold(30.0_f32, f32::max);
        for region in &build.armor_regions {
            let before = default_build.as_ref().and_then(|build| {
                build
                    .armor_regions
                    .iter()
                    .find(|other| other.id == region.id)
                    .map(|other| other.armor)
            });
            stat_row(
                card,
                &capitalise(&region.id),
                format!("{:.0} armour  |  {:.0} hp", region.armor, region.health),
                change(region.armor, before, 0, true),
            );
            bar(
                card,
                region.armor / strongest,
                Color::srgba(0.55, 0.72, 0.88, 0.8),
            );
        }
    });

    card(parent, "FLIGHT", |card| {
        stat_row(
            card,
            "Acceleration",
            format!("{:.1} u/s/s", current.accel()),
            change(current.accel(), base_of(ShipStats::accel), 1, true),
        );
        stat_row(
            card,
            "Top speed",
            format!("{:.0} u/s", finite_or_zero(current.top_speed())),
            change(
                finite_or_zero(current.top_speed()),
                base_of(|stats| finite_or_zero(stats.top_speed())),
                0,
                true,
            ),
        );
        stat_row(
            card,
            "Turn rate",
            format!("{:.2} rad/s", current.turn_rate()),
            change(current.turn_rate(), base_of(ShipStats::turn_rate), 2, true),
        );
    });

    card(parent, "WEAPONS", |card| {
        stat_row(
            card,
            "Damage per second",
            format!("{:.1}", current.dps),
            change(current.dps, base_of(|stats| stats.dps), 1, true),
        );
        for group in 1..=5_u8 {
            let weapons: Vec<&WeaponDef> = build
                .fitted
                .iter()
                .filter(|fitted| fitted.group == group)
                .filter_map(|fitted| fitted.weapon.as_ref())
                .collect();
            if weapons.is_empty() {
                continue;
            }
            let list = counted_list(weapons.iter().map(|weapon| weapon.name.clone()));
            let mut details = vec![if refit.group_autofire(db, group) {
                format!(
                    "auto | {}",
                    priority_label(effective_priority(db, ship, group))
                )
            } else {
                "manual".to_owned()
            }];
            let rounds: u32 = weapons
                .iter()
                .filter_map(|weapon| weapon.ammo.as_ref())
                .map(|ammo| ammo.capacity)
                .sum();
            if rounds > 0 {
                details.push(format!("{rounds} rounds"));
            }
            let energy: f32 = weapons
                .iter()
                .map(|weapon| weapon_energy_per_shot(weapon))
                .sum();
            if energy > 0.0 {
                details.push(format!("{energy:.1} energy / volley"));
            }
            card.spawn((
                Node {
                    width: percent(100.0),
                    flex_direction: FlexDirection::Column,
                    margin: UiRect::top(px(3.0)),
                    row_gap: px(1.0),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|entry| {
                entry.spawn(label(format!("Group {group}"), 10.5, ACCENT));
                entry.spawn(label(list, 11.5, VALUE));
                entry.spawn(label(details.join("  |  "), 10.0, DIM));
            });
        }
    });

    card(parent, "POWER", |card| {
        stat_row(
            card,
            "Reactor",
            format!("+{:.1} /s", current.reactor_output),
            change(
                current.reactor_output,
                base_of(|stats| stats.reactor_output),
                1,
                true,
            ),
        );
        stat_row(
            card,
            "Draw at full use",
            format!("{:.1} /s", current.sustained_draw),
            change(
                current.sustained_draw,
                base_of(|stats| stats.sustained_draw),
                1,
                false,
            ),
        );
        let load = if current.reactor_output > 0.0 {
            current.sustained_draw / current.reactor_output
        } else {
            1.0
        };
        bar(
            card,
            load,
            if load <= 1.0 {
                Color::srgba(0.45, 0.8, 0.6, 0.8)
            } else {
                Color::srgba(0.95, 0.6, 0.4, 0.85)
            },
        );
        stat_row(
            card,
            "Battery",
            format!("{:.0}", current.battery_capacity),
            change(
                current.battery_capacity,
                base_of(|stats| stats.battery_capacity),
                0,
                true,
            ),
        );
        let no_power = current.reactor_output <= f32::EPSILON
            && (current.sustained_draw > 0.0 || current.alpha_draw > 0.0);
        let (status, good) = match current.time_to_empty {
            _ if no_power => ("NO POWER: fit a reactor in a system slot".to_owned(), false),
            Some(seconds) => (format!("empties in {seconds:.0} s"), false),
            None => ("stable".to_owned(), true),
        };
        card.spawn(label(status, 10.5, if good { GOOD } else { BAD }));
    });

    if build.shield > 0.0 {
        card(parent, "SHIELD", |card| {
            stat_row(
                card,
                "Capacity",
                format!("{:.0}", current.shield),
                change(current.shield, base_of(|stats| stats.shield), 0, true),
            );
            stat_row(
                card,
                "Regeneration",
                format!("{:.1} /s", current.shield_regen),
                change(
                    current.shield_regen,
                    base_of(|stats| stats.shield_regen),
                    1,
                    true,
                ),
            );
            stat_row(
                card,
                "Energy",
                format!(
                    "{:.1} up  |  {:.1} regen",
                    build.shield_upkeep, build.shield_regen_cost
                ),
                None,
            );
            stat_row(
                card,
                "Recharge delay",
                format!("{:.1} s", build.shield_recharge_delay),
                None,
            );
        });
    }
}

pub(super) fn update_panels(
    content: Res<GameContent>,
    refit: Res<FleetRefit>,
    ui: Res<HangarUi>,
    fits: Res<super::fits::FitsUi>,
    mut side: Query<&mut Node, With<SidePanel>>,
    mut panels: Query<(&PanelText, &mut Text)>,
) {
    let db = content.db();
    let ship = refit.selected_ship();
    let hull = ship.and_then(|ship| db.ship(&ship.spawn.ship));

    if let Ok(mut node) = side.single_mut() {
        let display = if ui.selection.is_some() || ui.groups_open || fits.is_open() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
    }

    for (panel, mut text) in &mut panels {
        let value = match (panel, ship, hull) {
            (PanelText::InfoTitle, Some(ship), _) => ship.name.clone(),
            (PanelText::InfoSub, _, Some(hull)) => {
                format!("{}  |  {}", hull.name, hull.class.label())
            }
            (PanelText::InfoBody, _, Some(hull)) => hull.description.clone(),
            (PanelText::Mounts, Some(ship), Some(hull)) => {
                let total = hull.mounts.len();
                let fitted = hull
                    .mounts
                    .iter()
                    .filter(|mount| loadout_module(&ship.spawn, &mount.id).is_some())
                    .count();
                match total - fitted {
                    0 => format!("All {total} mounts fitted"),
                    empty => format!("{fitted} of {total} mounts fitted  |  {empty} empty"),
                }
            }
            _ => String::new(),
        };
        if text.0 != value {
            text.0 = value;
        }
    }
}
