use super::values::{
    armor_health, armor_of, armor_structure, autofire_label, battery_of, control_label,
    damage_type_label, effective_group, effective_priority, engine_energy, engine_of,
    finite_or_zero, max_reloads, projectile_kind_label, reactor_of, reload_amount, shield_of,
    shield_recharge_delay, shield_regen_cost, shield_upkeep, tags_of, total_rounds,
    weapon_anti_projectile, weapon_blind_fire, weapon_dps, weapon_energy_per_second,
    weapon_energy_per_shot, weapon_has_guidance, weapon_impulse, weapon_of, weapon_profile,
    weapon_projectile_drag, weapon_projectile_falloff, weapon_projectile_fuel,
    weapon_projectile_kind, weapon_projectile_lifetime, weapon_projectile_mass,
    weapon_projectile_radius, weapon_range, weapon_seek_cone, weapon_seek_range,
    weapon_seek_turn_rate,
};
use super::{
    ContentDb, ModuleDef, ModuleKind, MountDef, MountFitting, RefitShip, ShipBuild, ShipStats,
    String, ToOwned, ToString, Vec, WeaponDef, format, priority_label,
};

pub(super) struct CompareRow {
    pub(super) label: &'static str,
    pub(super) candidate: String,
    pub(super) equipped: String,
    pub(super) delta: Option<Delta>,
    pub(super) section: bool,
}

pub(super) struct Delta {
    pub(super) text: String,
    pub(super) good: bool,
}

#[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
pub(super) fn comparison_rows(
    db: &ContentDb,
    ship: &RefitShip,
    mount: &MountDef,
    candidate: Option<&ModuleDef>,
    equipped: Option<&ModuleDef>,
) -> Vec<CompareRow> {
    let mut rows = Vec::new();

    push_text_rows(
        &mut rows,
        candidate,
        equipped,
        &[
            ("Size", |module| Some(module.size.label().to_owned())),
            ("Type", |module| {
                Some(module.effect.mount_kind().label().to_owned())
            }),
        ],
    );
    push_numeric_rows(
        &mut rows,
        candidate,
        equipped,
        &[
            ("Mass", |module| Some(module.mass), 1, "t", false),
            ("Health", |module| Some(module.health), 0, "", true),
        ],
    );

    push_text_rows(
        &mut rows,
        Some(mount),
        Some(mount),
        &[
            ("Mount kind", |mount| Some(mount.kind.label().to_owned())),
            ("Mount type", |mount| {
                Some(mount.mount_type.label().to_owned())
            }),
        ],
    );
    push_numeric_rows(
        &mut rows,
        Some(mount),
        Some(mount),
        &[(
            "Arc",
            |mount| Some(mount.arc().to_degrees()),
            0,
            "deg",
            true,
        )],
    );
    push_text_rows(
        &mut rows,
        Some(mount),
        Some(mount),
        &[("Accepts", |mount| {
            Some(if mount.accepts.is_empty() {
                "any".to_owned()
            } else {
                mount.accepts.join(", ")
            })
        })],
    );

    let candidate_weapon = weapon_of(db, candidate);
    let equipped_weapon = weapon_of(db, equipped);
    if candidate_weapon.is_some() || equipped_weapon.is_some() {
        push_text_rows(
            &mut rows,
            candidate_weapon,
            equipped_weapon,
            &[("Damage type", |weapon| {
                Some(damage_type_label(weapon.damage_type).to_owned())
            })],
        );
        let group = effective_group(db, ship, mount);
        let group_text = group.to_string();
        push_text(
            &mut rows,
            "Group",
            Some(group_text.clone()),
            Some(group_text),
        );
        let autofire = autofire_label(ship, group);
        push_text(
            &mut rows,
            "Autofire",
            Some(autofire.clone()),
            Some(autofire),
        );
        let priority = priority_label(effective_priority(db, ship, group)).to_owned();
        push_text(
            &mut rows,
            "Priority",
            Some(priority.clone()),
            Some(priority),
        );
        push_weapon_numeric_rows(
            &mut rows,
            db,
            candidate_weapon,
            equipped_weapon,
            &[
                ("Damage", |weapon, _| Some(weapon.damage), 0, "", true),
                ("Cooldown", |weapon, _| Some(weapon.cooldown), 2, "s", false),
                ("DPS", |weapon, _| Some(weapon_dps(weapon)), 1, "", true),
                (
                    "Muzzle speed",
                    |weapon, _| Some(weapon.projectile_speed),
                    0,
                    "u/s",
                    true,
                ),
                ("Spread", |weapon, _| Some(weapon.spread), 3, "rad", false),
                (
                    "Tracking",
                    |weapon, _| Some(weapon.turn_rate),
                    2,
                    "rad/s",
                    true,
                ),
            ],
        );
        push_weapon_numeric_rows(
            &mut rows,
            db,
            candidate_weapon,
            equipped_weapon,
            &[
                (
                    "Impulse",
                    |weapon, db| Some(weapon_impulse(db, weapon)),
                    2,
                    "x",
                    true,
                ),
                (
                    "Armour resistance",
                    |weapon, db| weapon_profile(db, weapon).map(|profile| profile.armor_resistance),
                    2,
                    "x",
                    false,
                ),
                (
                    "Armour damage",
                    |weapon, db| weapon_profile(db, weapon).map(|profile| profile.armor_damage),
                    2,
                    "x",
                    true,
                ),
                (
                    "Structure damage",
                    |weapon, db| weapon_profile(db, weapon).map(|profile| profile.structure_damage),
                    2,
                    "x",
                    true,
                ),
                (
                    "Shield damage",
                    |weapon, db| weapon_profile(db, weapon).map(|profile| profile.shield_damage),
                    2,
                    "x",
                    true,
                ),
                (
                    "Module damage",
                    |weapon, db| weapon_profile(db, weapon).map(|profile| profile.module_damage),
                    2,
                    "x",
                    true,
                ),
                (
                    "Projectile damage",
                    |weapon, db| {
                        weapon_profile(db, weapon).map(|profile| profile.projectile_damage)
                    },
                    2,
                    "x",
                    true,
                ),
                (
                    "Range",
                    |weapon, _| Some(weapon_range(weapon)),
                    0,
                    "u",
                    true,
                ),
            ],
        );
        push_text_rows(
            &mut rows,
            candidate_weapon,
            equipped_weapon,
            &[("Projectile", |weapon| {
                Some(projectile_kind_label(weapon_projectile_kind(weapon)).to_owned())
            })],
        );
        push_weapon_numeric_rows(
            &mut rows,
            db,
            candidate_weapon,
            equipped_weapon,
            &[
                (
                    "Projectile mass",
                    |weapon, _| Some(weapon_projectile_mass(weapon)),
                    3,
                    "t",
                    true,
                ),
                (
                    "Projectile radius",
                    |weapon, _| Some(weapon_projectile_radius(weapon)),
                    1,
                    "u",
                    true,
                ),
                (
                    "Lifetime",
                    |weapon, _| Some(weapon_projectile_lifetime(weapon)),
                    2,
                    "s",
                    true,
                ),
                (
                    "Drag",
                    |weapon, _| Some(weapon_projectile_drag(weapon)),
                    2,
                    "/s",
                    false,
                ),
                (
                    "Thrust",
                    |weapon, _| weapon_projectile_fuel(weapon).map(|fuel| fuel.accel),
                    1,
                    "u/s/s",
                    true,
                ),
                (
                    "Fuel time",
                    |weapon, _| weapon_projectile_fuel(weapon).map(|fuel| fuel.fuel_time),
                    2,
                    "s",
                    true,
                ),
                (
                    "Full-damage range",
                    |weapon, _| {
                        weapon
                            .projectile
                            .as_ref()
                            .and_then(|projectile| projectile.damage_distance)
                    },
                    0,
                    "u",
                    true,
                ),
                (
                    "Falloff",
                    |weapon, _| Some(weapon_projectile_falloff(weapon)),
                    2,
                    "x",
                    false,
                ),
                (
                    "Blast radius",
                    |weapon, _| {
                        weapon
                            .projectile
                            .as_ref()
                            .and_then(|projectile| projectile.blast_radius)
                    },
                    0,
                    "u",
                    true,
                ),
                (
                    "Projectile health",
                    |weapon, _| {
                        weapon
                            .projectile
                            .as_ref()
                            .and_then(|projectile| projectile.health)
                    },
                    1,
                    "",
                    true,
                ),
            ],
        );
        push_text_rows(
            &mut rows,
            candidate_weapon,
            equipped_weapon,
            &[("Anti-projectile", |weapon| {
                Some(bool_label(weapon_anti_projectile(weapon)))
            })],
        );
        push_weapon_numeric_rows(
            &mut rows,
            db,
            candidate_weapon,
            equipped_weapon,
            &[
                (
                    "Burst",
                    |weapon, _| weapon.firing.as_ref().map(|firing| firing.burst as f32),
                    0,
                    "",
                    true,
                ),
                (
                    "Burst interval",
                    |weapon, _| weapon.firing.as_ref().map(|firing| firing.interval),
                    2,
                    "s",
                    false,
                ),
                (
                    "Magazine",
                    |weapon, _| weapon.ammo.as_ref().map(|ammo| ammo.capacity as f32),
                    0,
                    "",
                    true,
                ),
                (
                    "Reload",
                    |weapon, _| weapon.ammo.as_ref().map(|ammo| ammo.reload_time),
                    2,
                    "s",
                    false,
                ),
                (
                    "Reload amount",
                    |weapon, _| reload_amount(weapon),
                    0,
                    "",
                    true,
                ),
                ("Reloads", |weapon, _| max_reloads(weapon), 0, "", true),
                (
                    "Total rounds",
                    |weapon, _| total_rounds(weapon),
                    0,
                    "",
                    true,
                ),
                (
                    "Energy / shot",
                    |weapon, _| Some(weapon_energy_per_shot(weapon)),
                    2,
                    "",
                    false,
                ),
                (
                    "Energy / s",
                    |weapon, _| Some(weapon_energy_per_second(weapon)),
                    2,
                    "/s",
                    false,
                ),
            ],
        );
        if candidate_weapon.is_some_and(weapon_has_guidance)
            || equipped_weapon.is_some_and(weapon_has_guidance)
        {
            push_weapon_numeric_rows(
                &mut rows,
                db,
                candidate_weapon,
                equipped_weapon,
                &[
                    (
                        "Blind fire",
                        |weapon, _| weapon_blind_fire(weapon),
                        2,
                        "s",
                        true,
                    ),
                    (
                        "Seek turn rate",
                        |weapon, _| weapon_seek_turn_rate(weapon),
                        2,
                        "rad/s",
                        true,
                    ),
                    (
                        "Seek range",
                        |weapon, _| weapon_seek_range(weapon),
                        0,
                        "u",
                        true,
                    ),
                    (
                        "Seek cone",
                        |weapon, _| weapon_seek_cone(weapon),
                        2,
                        "rad",
                        true,
                    ),
                ],
            );
        }
    }

    let candidate_engine = engine_of(candidate);
    let equipped_engine = engine_of(equipped);
    if candidate_engine.is_some() || equipped_engine.is_some() {
        push_numeric_rows(
            &mut rows,
            candidate_engine,
            equipped_engine,
            &[("Thrust", |(thrust, _)| Some(thrust), 0, "", true)],
        );
        push_text_rows(
            &mut rows,
            candidate_engine,
            equipped_engine,
            &[("Control", |(_, control)| {
                Some(control_label(control).to_owned())
            })],
        );
        push_numeric_rows(
            &mut rows,
            candidate.and_then(engine_energy),
            equipped.and_then(engine_energy),
            &[("Energy / thrust", |energy| Some(energy), 3, "", false)],
        );
    }

    let candidate_armor = armor_of(candidate);
    let equipped_armor = armor_of(equipped);
    if candidate_armor.is_some() || equipped_armor.is_some() {
        let region = |module: Option<&ModuleDef>| {
            module.and_then(|module| match module.effect {
                ModuleKind::Armor { .. } => {
                    Some(module.armor_region(mount).unwrap_or("structure").to_owned())
                }
                _ => None,
            })
        };
        push_text(&mut rows, "Region", region(candidate), region(equipped));
        push_numeric_rows(
            &mut rows,
            candidate_armor,
            equipped_armor,
            &[("Armour", |armor| Some(armor), 0, "", true)],
        );
        push_numeric_rows(
            &mut rows,
            candidate,
            equipped,
            &[
                ("Armour hp", armor_health, 0, "", true),
                ("Structure", armor_structure, 0, "", true),
            ],
        );
    }

    let candidate_shield = shield_of(candidate);
    let equipped_shield = shield_of(equipped);
    if candidate_shield.is_some() || equipped_shield.is_some() {
        push_numeric_rows(
            &mut rows,
            candidate_shield,
            equipped_shield,
            &[
                ("Shield", |(capacity, _)| Some(capacity), 0, "", true),
                ("Regen", |(_, regen)| Some(regen), 1, "/s", true),
            ],
        );
        push_numeric_rows(
            &mut rows,
            candidate,
            equipped,
            &[
                ("Upkeep", shield_upkeep, 1, "/s", false),
                ("Regen cost", shield_regen_cost, 1, "/s", false),
                ("Recharge delay", shield_recharge_delay, 1, "s", true),
            ],
        );
    }

    let candidate_reactor = reactor_of(candidate);
    let equipped_reactor = reactor_of(equipped);
    if candidate_reactor.is_some() || equipped_reactor.is_some() {
        push_numeric_rows(
            &mut rows,
            candidate_reactor,
            equipped_reactor,
            &[("Power", |power| Some(power), 0, "/s", true)],
        );
    }

    let candidate_battery = battery_of(candidate);
    let equipped_battery = battery_of(equipped);
    if candidate_battery.is_some() || equipped_battery.is_some() {
        push_numeric_rows(
            &mut rows,
            candidate_battery,
            equipped_battery,
            &[("Battery", |capacity| Some(capacity), 0, "", true)],
        );
    }

    push_text_rows(
        &mut rows,
        candidate,
        equipped,
        &[("Tags", |module| tags_of(Some(module)))],
    );

    let current_build = db.build_ship(&ship.spawn).ok();
    let candidate_build = candidate.and_then(|module| {
        let mut spawn = ship.spawn.clone();
        spawn.loadout.retain(|fitting| fitting.mount != mount.id);
        spawn.loadout.push(MountFitting {
            mount: mount.id.clone(),
            module: module.id.clone(),
            group: None,
            autofire: None,
        });
        db.build_ship(&spawn).ok()
    });
    let current_stats = current_build.as_ref().map(ShipStats::from_build);
    let candidate_stats = candidate_build.as_ref().map(ShipStats::from_build);

    push_section(&mut rows, "PROJECTED SHIP");
    push_numeric_rows(
        &mut rows,
        candidate_stats,
        current_stats,
        &[
            ("Hull", |stats| Some(stats.hull), 0, "", true),
            ("Mass", |stats| Some(stats.mass), 1, "t", false),
            ("Shield", |stats| Some(stats.shield), 0, "", true),
            (
                "Acceleration",
                |stats| Some(stats.accel()),
                1,
                "u/s/s",
                true,
            ),
            (
                "Top speed",
                |stats| Some(finite_or_zero(stats.top_speed())),
                0,
                "u/s",
                true,
            ),
            (
                "Turn rate",
                |stats| Some(stats.turn_rate()),
                2,
                "rad/s",
                true,
            ),
            ("DPS", |stats| Some(stats.dps), 1, "", true),
            ("Reactor", |stats| Some(stats.reactor_output), 1, "/s", true),
            ("Battery", |stats| Some(stats.battery_capacity), 0, "", true),
            (
                "Sustained draw",
                |stats| Some(stats.sustained_draw),
                1,
                "/s",
                false,
            ),
            ("Alpha draw", |stats| Some(stats.alpha_draw), 1, "", false),
        ],
    );
    let candidate_empty = candidate_stats.and_then(|stats| stats.time_to_empty);
    let current_empty = current_stats.and_then(|stats| stats.time_to_empty);
    if candidate_empty.is_some() || current_empty.is_some() {
        push_numeric_rows(
            &mut rows,
            candidate_empty,
            current_empty,
            &[("Time to empty", |seconds| Some(seconds), 1, "s", true)],
        );
    }
    push_numeric_rows(
        &mut rows,
        candidate_stats,
        current_stats,
        &[("Systems", |stats| Some(stats.modules as f32), 0, "", true)],
    );
    // The region this mount plates, as it would be with each module fitted.
    if let Some(region_id) = mount.armor_region.as_deref() {
        let region = |build: Option<&ShipBuild>| {
            build.and_then(|build| {
                build
                    .armor_regions
                    .iter()
                    .find(|region| region.id == region_id)
                    .map(|region| (region.armor, region.health))
            })
        };
        push_numeric_rows(
            &mut rows,
            region(candidate_build.as_ref()),
            region(current_build.as_ref()),
            &[
                ("Region armour", |(armor, _)| Some(armor), 0, "", true),
                ("Region hp", |(_, health)| Some(health), 0, "", true),
            ],
        );
    }

    rows
}

pub(super) fn push_section(rows: &mut Vec<CompareRow>, label: &'static str) {
    rows.push(CompareRow {
        label,
        candidate: String::new(),
        equipped: String::new(),
        delta: None,
        section: true,
    });
}

pub(super) fn push_text(
    rows: &mut Vec<CompareRow>,
    label: &'static str,
    candidate: Option<String>,
    equipped: Option<String>,
) {
    if candidate.is_none() && equipped.is_none() {
        return;
    }
    rows.push(CompareRow {
        label,
        candidate: candidate.unwrap_or_else(|| "-".to_owned()),
        equipped: equipped.unwrap_or_else(|| "-".to_owned()),
        delta: None,
        section: false,
    });
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn push_numeric(
    rows: &mut Vec<CompareRow>,
    label: &'static str,
    candidate: Option<f32>,
    equipped: Option<f32>,
    precision: usize,
    unit: &str,
    higher_is_better: bool,
) {
    if candidate.is_none() && equipped.is_none() {
        return;
    }
    let delta = match (candidate, equipped) {
        (Some(candidate), Some(equipped)) => {
            let difference = candidate - equipped;
            let threshold = if precision >= 2 { 0.0005 } else { 0.05 };
            if difference.abs() < threshold {
                None
            } else {
                Some(Delta {
                    text: format!("{difference:+.precision$}{}", unit_suffix(unit)),
                    good: (difference > 0.0) == higher_is_better,
                })
            }
        }
        _ => None,
    };
    rows.push(CompareRow {
        label,
        candidate: format_value(candidate, precision, unit),
        equipped: format_value(equipped, precision, unit),
        delta,
        section: false,
    });
}

pub(super) type NumericRow<T> = (
    &'static str,
    fn(T) -> Option<f32>,
    usize,
    &'static str,
    bool,
);

pub(super) type TextRow<T> = (&'static str, fn(T) -> Option<String>);

pub(super) type WeaponNumericRow = (
    &'static str,
    fn(&WeaponDef, &ContentDb) -> Option<f32>,
    usize,
    &'static str,
    bool,
);

pub(super) fn push_numeric_rows<T: Copy>(
    rows: &mut Vec<CompareRow>,
    candidate: Option<T>,
    equipped: Option<T>,
    table: &[NumericRow<T>],
) {
    for &(label, getter, precision, unit, higher_is_better) in table {
        push_numeric(
            rows,
            label,
            candidate.and_then(getter),
            equipped.and_then(getter),
            precision,
            unit,
            higher_is_better,
        );
    }
}

pub(super) fn push_text_rows<T: Copy>(
    rows: &mut Vec<CompareRow>,
    candidate: Option<T>,
    equipped: Option<T>,
    table: &[TextRow<T>],
) {
    for &(label, getter) in table {
        push_text(
            rows,
            label,
            candidate.and_then(getter),
            equipped.and_then(getter),
        );
    }
}

pub(super) fn push_weapon_numeric_rows(
    rows: &mut Vec<CompareRow>,
    db: &ContentDb,
    candidate: Option<&WeaponDef>,
    equipped: Option<&WeaponDef>,
    table: &[WeaponNumericRow],
) {
    for &(label, getter, precision, unit, higher_is_better) in table {
        push_numeric(
            rows,
            label,
            candidate.and_then(|weapon| getter(weapon, db)),
            equipped.and_then(|weapon| getter(weapon, db)),
            precision,
            unit,
            higher_is_better,
        );
    }
}

pub(super) fn format_value(value: Option<f32>, precision: usize, unit: &str) -> String {
    value.map_or_else(
        || "-".to_owned(),
        |value| format!("{value:.precision$}{}", unit_suffix(unit)),
    )
}

pub(super) fn unit_suffix(unit: &str) -> String {
    if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    }
}

pub(super) fn bool_label(value: bool) -> String {
    if value {
        "yes".to_owned()
    } else {
        "no".to_owned()
    }
}
