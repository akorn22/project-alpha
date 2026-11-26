use super::{
    AutofirePriority, BuildError, ContentDb, DamageProfileDef, DamageType, ModuleDef, ModuleKind,
    MountDef, MountKind, ProjectileKind, RefitShip, String, ToOwned, UtilityEffect, WeaponDef,
    format,
};

pub(crate) fn weapon_of<'a>(
    db: &'a ContentDb,
    module: Option<&ModuleDef>,
) -> Option<&'a WeaponDef> {
    let id = module.and_then(|module| module.effect.weapon())?;
    db.weapon(id).map(|weapon| &weapon.def)
}

pub(super) fn weapon_dps(weapon: &WeaponDef) -> f32 {
    crate::ship::weapon_spec(weapon).sustained_dps()
}

pub(super) fn effective_group(db: &ContentDb, ship: &RefitShip, mount: &MountDef) -> u8 {
    let fitting = ship
        .spawn
        .loadout
        .iter()
        .find(|fitting| fitting.mount == mount.id);
    fitting
        .and_then(|fitting| fitting.group)
        .unwrap_or_else(|| {
            let point_defence = fitting
                .and_then(|fitting| db.module(&fitting.module))
                .map(|module| &module.def)
                .and_then(|module| match &module.effect {
                    ModuleKind::Weapon { weapon } => db.weapon(weapon),
                    _ => None,
                })
                .and_then(|weapon| weapon.projectile.as_ref())
                .is_some_and(|projectile| projectile.anti_projectile);
            if point_defence { 2 } else { 1 }
        })
}

pub(super) fn group_setting(
    ship: &RefitShip,
    group: u8,
) -> Option<&alpha_content::defs::GroupSettingDef> {
    ship.spawn
        .group_settings
        .iter()
        .find(|setting| setting.group == group)
}

pub(super) fn autofire_label(ship: &RefitShip, group: u8) -> String {
    match group_setting(ship, group).and_then(|setting| setting.autofire) {
        Some(true) => "on".to_owned(),
        Some(false) => "off".to_owned(),
        None => "auto".to_owned(),
    }
}

pub(super) fn effective_priority(db: &ContentDb, ship: &RefitShip, group: u8) -> AutofirePriority {
    if let Some(setting) = group_setting(ship, group) {
        return setting.priority;
    }
    db.build_ship(&ship.spawn)
        .map_or(AutofirePriority::Target, |build| {
            crate::ship::group_defaults(&build, group).1
        })
}

pub(super) fn weapon_profile<'a>(
    db: &'a ContentDb,
    weapon: &WeaponDef,
) -> Option<&'a DamageProfileDef> {
    let combat = db.combat()?;
    Some(match weapon.damage_type {
        DamageType::Kinetic => &combat.damage_types.kinetic,
        DamageType::Thermal => &combat.damage_types.thermal,
        DamageType::Explosive => &combat.damage_types.explosive,
        DamageType::Ion => &combat.damage_types.ion,
    })
}

pub(super) fn weapon_seek_turn_rate(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.guidance.as_ref())
        .map(|guidance| guidance.aiming.turn_rate)
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn reload_amount(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .ammo
        .as_ref()
        .map(|ammo| ammo.reload_amount.unwrap_or(ammo.capacity) as f32)
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn max_reloads(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .ammo
        .as_ref()
        .and_then(|ammo| ammo.max_reloads)
        .map(|reloads| reloads as f32)
}

pub(super) fn damage_type_label(damage_type: DamageType) -> &'static str {
    match damage_type {
        DamageType::Kinetic => "kinetic",
        DamageType::Thermal => "thermal",
        DamageType::Explosive => "explosive",
        DamageType::Ion => "ion",
    }
}

pub(super) fn projectile_kind_label(kind: ProjectileKind) -> &'static str {
    match kind {
        ProjectileKind::Ballistic => "ballistic",
        ProjectileKind::Hitscan => "hitscan",
        ProjectileKind::Rocket => "rocket",
        ProjectileKind::Beam => "beam",
    }
}

pub(super) fn weapon_impulse(db: &ContentDb, weapon: &WeaponDef) -> f32 {
    db.combat().map_or(1.0, |combat| match weapon.damage_type {
        DamageType::Kinetic => combat.damage_types.kinetic.impulse,
        DamageType::Thermal => combat.damage_types.thermal.impulse,
        DamageType::Explosive => combat.damage_types.explosive.impulse,
        DamageType::Ion => combat.damage_types.ion.impulse,
    })
}

pub(crate) fn weapon_range(weapon: &WeaponDef) -> f32 {
    crate::ship::weapon_spec(weapon).projectile.nominal_range()
}

pub(super) fn weapon_projectile_kind(weapon: &WeaponDef) -> ProjectileKind {
    weapon
        .projectile
        .as_ref()
        .map_or(ProjectileKind::Ballistic, |projectile| projectile.kind)
}

pub(super) fn weapon_projectile_mass(weapon: &WeaponDef) -> f32 {
    weapon
        .projectile
        .as_ref()
        .map_or(0.02, |projectile| projectile.mass)
}

pub(super) fn weapon_projectile_radius(weapon: &WeaponDef) -> f32 {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.radius)
        .unwrap_or(weapon.projectile_radius)
}

pub(super) fn weapon_projectile_lifetime(weapon: &WeaponDef) -> f32 {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.lifetime)
        .unwrap_or(weapon.projectile_lifetime)
}

pub(super) fn weapon_projectile_drag(weapon: &WeaponDef) -> f32 {
    weapon
        .projectile
        .as_ref()
        .map_or(0.0, |projectile| projectile.drag)
}

pub(super) fn weapon_projectile_fuel(weapon: &WeaponDef) -> Option<alpha_content::defs::FuelDef> {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.thrust)
}

pub(super) fn weapon_projectile_falloff(weapon: &WeaponDef) -> f32 {
    weapon
        .projectile
        .as_ref()
        .map_or(0.0, |projectile| projectile.falloff_fraction)
}

pub(super) fn weapon_anti_projectile(weapon: &WeaponDef) -> bool {
    weapon
        .projectile
        .as_ref()
        .is_some_and(|projectile| projectile.anti_projectile)
}

pub(super) fn weapon_energy_per_shot(weapon: &WeaponDef) -> f32 {
    weapon.energy.map_or(0.0, |energy| energy.per_shot)
}

pub(super) fn weapon_energy_per_second(weapon: &WeaponDef) -> f32 {
    weapon.energy.map_or(0.0, |energy| energy.per_second)
}

pub(super) fn weapon_blind_fire(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.guidance.as_ref())
        .and_then(|guidance| guidance.blind_fire)
        .map(|blind| blind.time)
}

pub(super) fn weapon_seek_range(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.guidance.as_ref())
        .map(|guidance| guidance.aiming.seek_range)
}

pub(super) fn weapon_seek_cone(weapon: &WeaponDef) -> Option<f32> {
    weapon
        .projectile
        .as_ref()
        .and_then(|projectile| projectile.guidance.as_ref())
        .map(|guidance| guidance.aiming.seek_cone)
}

pub(super) fn weapon_has_guidance(weapon: &WeaponDef) -> bool {
    weapon
        .projectile
        .as_ref()
        .is_some_and(|projectile| projectile.guidance.is_some())
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn total_rounds(weapon: &WeaponDef) -> Option<f32> {
    let ammo = weapon.ammo.as_ref()?;
    let reloads = ammo.max_reloads?;
    Some((ammo.capacity + reloads * ammo.reload_amount.unwrap_or(ammo.capacity)) as f32)
}

pub(super) fn engine_energy(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Thruster {
            energy_per_thrust, ..
        } => Some(energy_per_thrust),
        _ => None,
    }
}

pub(super) fn armor_health(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Armor { health_bonus, .. } => Some(health_bonus),
        _ => None,
    }
}

pub(super) fn armor_structure(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Armor {
            structure_bonus, ..
        } => Some(structure_bonus),
        _ => None,
    }
}

pub(super) fn shield_upkeep(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Shield { upkeep, .. } => Some(upkeep),
        _ => None,
    }
}

pub(super) fn shield_regen_cost(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Shield { regen_cost, .. } => Some(regen_cost),
        _ => None,
    }
}

pub(super) fn shield_recharge_delay(module: &ModuleDef) -> Option<f32> {
    match module.effect {
        ModuleKind::Shield { recharge_delay, .. } => Some(recharge_delay),
        _ => None,
    }
}

pub(super) fn engine_of(module: Option<&ModuleDef>) -> Option<f32> {
    match &module?.effect {
        ModuleKind::Thruster { thrust, .. } => Some(*thrust),
        _ => None,
    }
}

pub(super) fn armor_of(module: Option<&ModuleDef>) -> Option<f32> {
    match &module?.effect {
        ModuleKind::Armor {
            armor_bonus,
            structure_bonus,
            ..
        } => Some(*armor_bonus + *structure_bonus),
        _ => None,
    }
}

pub(super) fn shield_of(module: Option<&ModuleDef>) -> Option<(f32, f32)> {
    match &module?.effect {
        ModuleKind::Shield {
            capacity, regen, ..
        } => Some((*capacity, *regen)),
        _ => None,
    }
}

pub(super) fn reactor_of(module: Option<&ModuleDef>) -> Option<f32> {
    match &module?.effect {
        ModuleKind::Reactor { power } => Some(*power),
        _ => None,
    }
}

pub(super) fn battery_of(module: Option<&ModuleDef>) -> Option<f32> {
    match &module?.effect {
        ModuleKind::Battery { capacity } => Some(*capacity),
        _ => None,
    }
}

pub(super) fn tags_of(module: Option<&ModuleDef>) -> Option<String> {
    let module = module?;
    if module.tags.is_empty() {
        Some("none".to_owned())
    } else {
        Some(module.tags.join(", "))
    }
}

// --------------------------------------------------------------------------
// Text builders
// --------------------------------------------------------------------------

/// The picker's one-line description: size and category, then the numbers.
pub(super) fn module_summary(db: &ContentDb, module: &ModuleDef) -> String {
    format!(
        "{} {}  |  {}",
        module.size.label(),
        module_category(db, module),
        module_numbers(db, module)
    )
}

/// What a module is, in one or two words.
pub(super) fn module_category(db: &ContentDb, module: &ModuleDef) -> String {
    match &module.effect {
        ModuleKind::Weapon { weapon } => db.weapon(weapon).map_or_else(
            || "weapon".to_owned(),
            |weapon| format!("{} weapon", weapon.class),
        ),
        ModuleKind::Thruster { .. } => "thruster".to_owned(),
        ModuleKind::Armor { .. } => "plating".to_owned(),
        ModuleKind::Shield { .. } => "shield".to_owned(),
        ModuleKind::Reactor { .. } => "reactor".to_owned(),
        ModuleKind::Battery { .. } => "battery".to_owned(),
        ModuleKind::Utility { effect } => effect.label().to_owned(),
    }
}

/// What a slot takes, for the picker header and the slot tooltip.
pub(super) fn slot_summary(mount: &MountDef) -> String {
    let size = mount.size.label();
    match mount.kind {
        MountKind::Weapon => format!(
            "{size} weapon slot  |  {} up to {size}  |  {}",
            mount.weapon_class.map_or_else(
                || "any weapon".to_owned(),
                |class| format!("{class} weapons")
            ),
            mount.mount_type.label()
        ),
        MountKind::Thruster => {
            format!("{size} thruster slot  |  any thruster up to {size}")
        }
        MountKind::System => {
            format!(
                "{size} system slot  |  any shield, reactor, battery or support module up to {size}"
            )
        }
        MountKind::Armor => format!(
            "{size} armour slot  |  plating up to {size}{}",
            mount
                .armor_region
                .as_deref()
                .map_or_else(String::new, |region| format!(" for the {region}"))
        ),
    }
}

/// Why a module does not fit a slot, in the picker's words.
pub(super) fn fit_reason(error: &BuildError) -> String {
    match error {
        BuildError::TooBig {
            mount_size,
            module_size,
            ..
        } => format!("too big: a {module_size} module in a {mount_size} slot"),
        BuildError::WrongWeaponClass {
            mount_class,
            weapon_class,
            ..
        } => format!("this slot takes {mount_class} weapons, not {weapon_class}"),
        BuildError::WrongKind {
            mount_kind,
            module_kind,
            ..
        } => format!("a {module_kind} module does not go in a {mount_kind} slot"),
        other => other.to_string(),
    }
}

fn module_numbers(db: &ContentDb, module: &ModuleDef) -> String {
    match &module.effect {
        ModuleKind::Weapon { weapon } => db.weapon(weapon).map_or_else(
            || "missing weapon".to_owned(),
            |weapon| {
                if let Some(dps) = weapon.beam_dps {
                    format!("{} dps beam", format_number(dps))
                } else {
                    format!(
                        "{} dmg, {} dps",
                        format_number(weapon.damage),
                        format_number(weapon_dps(weapon))
                    )
                }
            },
        ),
        ModuleKind::Thruster { thrust, .. } => format!("{thrust:.0} thrust"),
        ModuleKind::Armor {
            region,
            armor_bonus,
            health_bonus,
            structure_bonus,
        } => match region {
            Some(region) => format!("{region}: +{armor_bonus:.0} armour, +{health_bonus:.0} hp"),
            None => format!("+{structure_bonus:.0} structure"),
        },
        ModuleKind::Shield {
            capacity,
            regen,
            upkeep,
            regen_cost,
            ..
        } => format!("+{capacity:.0} shield, {regen:.1}/s, {upkeep:.1}+{regen_cost:.1} energy/s"),
        ModuleKind::Reactor { power } => format!("{power:.0} power"),
        ModuleKind::Battery { capacity } => format!("{capacity:.0} battery"),
        ModuleKind::Utility { effect } => match effect {
            UtilityEffect::CrewQuarters { repair_mult } => {
                format!("repairs x{repair_mult:.2} faster")
            }
            UtilityEffect::NanitePlating { armour_per_s } => {
                format!("{armour_per_s:.1}/s armour regeneration")
            }
            UtilityEffect::SurgeProtector { timeout_mult } => {
                format!("breach timeouts x{timeout_mult:.2}")
            }
            UtilityEffect::TargetingComputer {
                tracking_mult,
                spread_mult,
            } => format!("tracking x{tracking_mult:.2}, spread x{spread_mult:.2}"),
            UtilityEffect::SensorArray { seek_range_mult } => {
                format!("missile seek range x{seek_range_mult:.2}")
            }
            UtilityEffect::EcmSuite {
                radius,
                turn_penalty,
            } => format!(
                "jams missiles within {radius:.0}: turn rate -{:.0}%",
                turn_penalty * 100.0
            ),
            UtilityEffect::GyroStabiliser {
                hit_spin_mult,
                turn_mult,
            } => format!("hit spin x{hit_spin_mult:.2}, turn thrust x{turn_mult:.2}"),
            UtilityEffect::Afterburner { boost_bonus } => {
                format!("boost +{boost_bonus:.2}")
            }
            UtilityEffect::InertialDampers { angular_drag_add } => {
                format!("angular drag +{angular_drag_add:.2}")
            }
            UtilityEffect::ShieldBooster { capacity, regen } => {
                format!("+{capacity:.0} shield, +{regen:.1}/s")
            }
        },
    }
}

pub(super) fn format_number(value: f32) -> String {
    if value.abs() >= 100.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

pub(super) fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}
