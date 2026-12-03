//! Semantic checks that need the whole content set, not just one file.
//!
//! File-level problems (bad RON, unknown fields, invalid IDs) are caught while
//! parsing. This module catches the rest: numbers that would make the sim
//! misbehave, references to definitions that do not exist, mount/loadout
//! mismatches, and IDs that ignore the mod-prefix convention.
//!
//! Problems are returned with the path of the definition that caused them, so
//! the log points at a file a modder can open.

use crate::defs::{
    CampaignStartDef, CombatDef, DefinitionKey, EconomyDef, FactionDef, FleetRole,
    FleetTemplateDef, GoodDef, HazardDef, HazardEffect, Ingredient, ModuleDef, ModuleKind,
    PrefitDef, ScenarioDef, ShipDef, StationArchetypeDef, SystemGenDef, UtilityEffect, WeaponDef,
};
use crate::error::ContentError;
use crate::registry::{ContentDb, Sourced};
use glam::Vec2;

fn positive(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

fn non_negative(value: f32) -> bool {
    value.is_finite() && value >= 0.0
}

fn polygon_area(polygon: &[Vec2]) -> f32 {
    let mut area = 0.0;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        area += a.perp_dot(b);
    }
    area * 0.5
}

fn polygon_is_convex_ccw(polygon: &[Vec2]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let mut saw_positive = false;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let c = polygon[(index + 2) % polygon.len()];
        let cross = (b - a).perp_dot(c - b);
        if cross < -1e-4 {
            return false;
        }
        if cross > 1e-4 {
            saw_positive = true;
        }
    }
    saw_positive && polygon_area(polygon) > 0.0
}

/// True when `point` lies inside a convex counter-clockwise polygon or within
/// `tolerance` of its border.
fn convex_contains(polygon: &[Vec2], point: Vec2, tolerance: f32) -> bool {
    (0..polygon.len()).all(|index| {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let edge = b - a;
        edge.perp_dot(point - a) >= -tolerance * edge.length()
    })
}

fn projection(polygon: &[Vec2], axis: Vec2) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for point in polygon {
        let value = point.dot(axis);
        min = min.min(value);
        max = max.max(value);
    }
    (min, max)
}

fn polygons_overlap(a: &[Vec2], b: &[Vec2]) -> bool {
    for polygon in [a, b] {
        for index in 0..polygon.len() {
            let edge = polygon[(index + 1) % polygon.len()] - polygon[index];
            if edge.length_squared() <= f32::EPSILON {
                continue;
            }
            let axis = Vec2::new(-edge.y, edge.x);
            let (min_a, max_a) = projection(a, axis);
            let (min_b, max_b) = projection(b, axis);
            if max_a <= min_b + 1e-4 || max_b <= min_a + 1e-4 {
                return false;
            }
        }
    }
    true
}

fn check_tags<T>(
    problems: &mut Vec<ContentError>,
    sourced: &Sourced<T>,
    key: &DefinitionKey,
    what: &str,
    tags: &[String],
) {
    let mut seen = std::collections::BTreeSet::new();
    for tag in tags {
        let valid = !tag.is_empty()
            && tag.len() <= 32
            && tag
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
            && !tag.starts_with('-')
            && !tag.starts_with('_');
        if !valid {
            problems.push(invalid(
                sourced,
                key.clone(),
                format!("{what} tag `{tag}` must be 1-32 lowercase letters, digits, `_` or `-`"),
            ));
        }
        if !seen.insert(tag) {
            problems.push(invalid(
                sourced,
                key.clone(),
                format!("{what} tag `{tag}` is listed twice"),
            ));
        }
    }
}

fn invalid<T>(
    sourced: &Sourced<T>,
    key: DefinitionKey,
    message: impl Into<String>,
) -> ContentError {
    ContentError::Invalid {
        path: sourced.path.clone(),
        key,
        message: message.into(),
    }
}

/// An ID is expected to start with the ID of the mod that defines it.
fn prefix_problem<T>(sourced: &Sourced<T>, key: DefinitionKey, raw: &str) -> Option<ContentError> {
    let prefix = sourced.mod_id.as_str();
    if raw == prefix || raw.starts_with(&format!("{prefix}.")) {
        None
    } else {
        Some(ContentError::UnprefixedId {
            path: sourced.path.clone(),
            key,
            mod_id: sourced.mod_id.clone(),
        })
    }
}

pub(crate) fn validate(db: &ContentDb) -> Vec<ContentError> {
    let mut problems = Vec::new();

    for ship in db.ships() {
        check_ship(&mut problems, ship);
        let key = DefinitionKey::Ship(ship.id.clone());
        check_recipe(&mut problems, db, ship, &key, &ship.recipe, ship.tier);
    }
    for weapon in db.weapons() {
        check_weapon(&mut problems, weapon);
    }
    for module in db.modules() {
        check_module(&mut problems, db, module);
        let key = DefinitionKey::Module(module.id.clone());
        check_recipe(&mut problems, db, module, &key, &module.recipe, module.tier);
    }
    for faction in db.factions() {
        check_faction(&mut problems, faction);
    }
    for scenario in db.scenarios() {
        check_scenario(&mut problems, db, scenario);
    }
    for combat in db.combats() {
        check_combat(&mut problems, combat);
    }
    for good in db.goods() {
        check_good(&mut problems, good);
    }
    for system_gen in db.system_gens() {
        check_system_gen(&mut problems, db, system_gen);
    }
    for template in db.fleet_templates() {
        check_fleet_template(&mut problems, db, template);
    }
    for prefit in db.prefits() {
        check_prefit(&mut problems, db, prefit);
    }
    for hazard in db.hazards() {
        check_hazard(&mut problems, hazard);
    }
    for start in db.campaign_starts() {
        check_campaign_start(&mut problems, db, start);
    }
    for economy in db.economies() {
        check_economy(&mut problems, db, economy);
    }
    for archetype in db.station_archetypes() {
        check_station_archetype(&mut problems, db, archetype);
    }

    if db.ships().next().is_none() {
        problems.push(ContentError::general(
            "no ships loaded: the game has nothing to fly",
        ));
    }
    if db.scenarios().next().is_none() {
        problems.push(ContentError::general(
            "no scenarios loaded: the game has nothing to start",
        ));
    }

    problems
}

fn check_mining_rules(
    problems: &mut Vec<ContentError>,
    combat: &Sourced<CombatDef>,
    key: &DefinitionKey,
) {
    let rules = &combat.mining;
    let mut bad = |message: String| problems.push(invalid(combat, key.clone(), message));
    for (field, value) in [
        ("mining.days_per_second", rules.days_per_second),
        ("mining.health_per_area", rules.health_per_area),
        ("mining.ore_per_area", rules.ore_per_area),
        ("mining.chunk_area", rules.chunk_area),
        ("mining.scatter_speed", rules.scatter_speed),
        ("mining.rock_density", rules.rock_density),
        ("mining.pull_speed", rules.pull_speed),
        ("mining.pull_ease", rules.pull_ease),
        ("mining.arena x", rules.arena[0]),
        ("mining.arena y", rules.arena[1]),
    ] {
        if !positive(value) {
            bad(format!("{field} must be > 0, got {value}"));
        }
    }
    let [radius_low, radius_high] = rules.rock_radius;
    if rules.rocks == 0 || !(positive(radius_low) && radius_high >= radius_low) {
        bad("mining needs rocks above 0 and an ordered rock_radius above 0".into());
    }
    if rules.flow == [0.0, 0.0] || !rules.flow.iter().all(|speed| speed.is_finite()) {
        bad("mining.flow must be a velocity that is not zero".into());
    }
    let [biggest, smallest] = rules.break_share;
    if !(0.0 < biggest && biggest <= smallest && smallest < 1.0)
        || rules.big_area <= rules.chunk_area
    {
        bad("mining.break_share must satisfy 0 < biggest <= smallest < 1, and big_area must exceed chunk_area".into());
    }
}

fn check_combat(problems: &mut Vec<ContentError>, combat: &Sourced<CombatDef>) {
    let key = DefinitionKey::Combat(combat.id.clone());
    check_mining_rules(problems, combat, &key);
    if combat.name.trim().is_empty() {
        problems.push(invalid(combat, key.clone(), "name is empty"));
    }
    for (field, value) in [
        ("impulse_gain", combat.impulse_gain),
        ("max_hit_delta_v", combat.max_hit_delta_v),
        ("max_hit_spin", combat.max_hit_spin),
        ("max_hit_spin_share", combat.max_hit_spin_share),
        ("collision_damage_scale", combat.collision_damage_scale),
        ("collision_min_impulse", combat.collision_min_impulse),
        ("shield_chargeup_time", combat.shield_chargeup_time),
        ("shield_overload_base", combat.shield_overload_base),
        (
            "shield_overload_per_damage",
            combat.shield_overload_per_damage,
        ),
        ("shield_overload_max", combat.shield_overload_max),
        ("shield_restart_fraction", combat.shield_restart_fraction),
        ("shield_disruption_time", combat.shield_disruption_time),
        ("module_min_exposure", combat.module_min_exposure),
        ("module_spread_radius", combat.module_spread_radius),
        ("stripped_armor_floor", combat.stripped_armor_floor),
        ("armor_size_ref", combat.armor_size_ref),
        ("armor_size_exponent", combat.armor_size_exponent),
        ("armor_size_min", combat.armor_size_min),
        ("armor_size_max", combat.armor_size_max),
        ("armor_depth_loss", combat.armor_depth_loss),
        ("module_repair_rate", combat.module_repair_rate),
    ] {
        if !non_negative(value) {
            problems.push(invalid(
                combat,
                key.clone(),
                format!("{field} must be >= 0, got {value}"),
            ));
        }
    }
    if !(0.0..=1.0).contains(&combat.module_online_fraction) {
        problems.push(invalid(
            combat,
            key.clone(),
            format!(
                "module_online_fraction must be between 0 and 1, got {}",
                combat.module_online_fraction
            ),
        ));
    }
    if !positive(combat.beam_pulse_interval) {
        problems.push(invalid(
            combat,
            key.clone(),
            format!(
                "beam_pulse_interval must be > 0, got {}",
                combat.beam_pulse_interval
            ),
        ));
    }
    for (damage_type, profile) in [
        ("kinetic", &combat.damage_types.kinetic),
        ("thermal", &combat.damage_types.thermal),
        ("explosive", &combat.damage_types.explosive),
        ("ion", &combat.damage_types.ion),
    ] {
        for (field, value) in [
            ("armor_resistance", profile.armor_resistance),
            ("armor_damage", profile.armor_damage),
            ("structure_damage", profile.structure_damage),
            ("shield_damage", profile.shield_damage),
            ("impulse", profile.impulse),
            ("module_damage", profile.module_damage),
            ("projectile_damage", profile.projectile_damage),
        ] {
            if !non_negative(value) {
                problems.push(invalid(
                    combat,
                    key.clone(),
                    format!("{damage_type}.{field} must be >= 0, got {value}"),
                ));
            }
        }
    }
    if let Some(problem) = prefix_problem(combat, key, combat.id.as_str()) {
        problems.push(problem);
    }
}

#[allow(clippy::too_many_lines)]
fn check_weapon(problems: &mut Vec<ContentError>, weapon: &Sourced<WeaponDef>) {
    let key = DefinitionKey::Weapon(weapon.id.clone());
    if weapon.name.trim().is_empty() {
        problems.push(invalid(weapon, key.clone(), "name is empty"));
    }
    for (field, value) in [
        ("damage", weapon.damage),
        ("cooldown", weapon.cooldown),
        ("projectile_speed", weapon.projectile_speed),
        ("projectile_lifetime", weapon.projectile_lifetime),
        ("projectile_radius", weapon.projectile_radius),
    ] {
        if !positive(value) {
            problems.push(invalid(
                weapon,
                key.clone(),
                format!("{field} must be a positive number, got {value}"),
            ));
        }
    }
    if !(0.0..=1.0).contains(&weapon.mining_efficiency) {
        problems.push(invalid(
            weapon,
            key.clone(),
            format!(
                "mining_efficiency must be in 0..=1, got {}",
                weapon.mining_efficiency
            ),
        ));
    }
    if !non_negative(weapon.spread) {
        problems.push(invalid(
            weapon,
            key.clone(),
            format!("spread must be >= 0, got {}", weapon.spread),
        ));
    }
    if let Some(energy) = &weapon.energy {
        for (field, value) in [
            ("energy.per_shot", energy.per_shot),
            ("energy.per_second", energy.per_second),
        ] {
            if !non_negative(value) {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    format!("{field} must be >= 0, got {value}"),
                ));
            }
        }
    }
    if !positive(weapon.turn_rate) {
        problems.push(invalid(
            weapon,
            key.clone(),
            format!("turn_rate must be > 0, got {}", weapon.turn_rate),
        ));
    }
    if let Some(projectile) = &weapon.projectile {
        if let Some(speed) = projectile.speed
            && !positive(speed)
        {
            problems.push(invalid(
                weapon,
                key.clone(),
                format!("projectile.speed must be > 0, got {speed}"),
            ));
        }
        if let Some(radius) = projectile.radius
            && !positive(radius)
        {
            problems.push(invalid(
                weapon,
                key.clone(),
                format!("projectile.radius must be > 0, got {radius}"),
            ));
        }
        if let Some(lifetime) = projectile.lifetime
            && !positive(lifetime)
        {
            problems.push(invalid(
                weapon,
                key.clone(),
                format!("projectile.lifetime must be > 0, got {lifetime}"),
            ));
        }
        for (field, value) in [
            ("mass", projectile.mass),
            ("drag", projectile.drag),
            ("falloff_fraction", projectile.falloff_fraction),
        ] {
            if !non_negative(value) {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    format!("projectile.{field} must be >= 0, got {value}"),
                ));
            }
        }
        if let Some(fuel) = projectile.thrust {
            for (field, value) in [("accel", fuel.accel), ("fuel_time", fuel.fuel_time)] {
                if !non_negative(value) {
                    problems.push(invalid(
                        weapon,
                        key.clone(),
                        format!("projectile.thrust.{field} must be >= 0, got {value}"),
                    ));
                }
            }
        }
        if let Some(firing) = &weapon.firing {
            if firing.burst < 1 {
                problems.push(invalid(weapon, key.clone(), "firing.burst must be >= 1"));
            }
            if !non_negative(firing.interval) {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    format!("firing.interval must be >= 0, got {}", firing.interval),
                ));
            }
            if let Some(cooldown) = firing.cooldown
                && !non_negative(cooldown)
            {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    format!("firing.cooldown must be >= 0, got {cooldown}"),
                ));
            }
        }
        if let Some(ammo) = &weapon.ammo {
            if ammo.capacity < 1 {
                problems.push(invalid(weapon, key.clone(), "ammo.capacity must be >= 1"));
            }
            if !positive(ammo.reload_time) {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    format!("ammo.reload_time must be > 0, got {}", ammo.reload_time),
                ));
            }
            let reload_amount = ammo.reload_amount.unwrap_or(ammo.capacity);
            if reload_amount < 1 || reload_amount > ammo.capacity {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    format!(
                        "ammo.reload_amount must be in 1..={}, got {reload_amount}",
                        ammo.capacity
                    ),
                ));
            }
            if let Some(reloads) = ammo.max_reloads
                && reloads < 1
            {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    "ammo.max_reloads must be >= 1 when set",
                ));
            }
            if let Some(firing) = &weapon.firing
                && firing.burst > ammo.capacity
            {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    "firing.burst must not exceed ammo.capacity",
                ));
            }
        }
        if let Some(dps) = weapon.beam_dps
            && !positive(dps)
        {
            problems.push(invalid(
                weapon,
                key.clone(),
                format!("beam_dps must be > 0, got {dps}"),
            ));
        }
        if projectile.kind == crate::defs::ProjectileKind::Beam && weapon.beam_dps.is_none() {
            problems.push(invalid(
                weapon,
                key.clone(),
                "beam projectile requires beam_dps",
            ));
        }
        if let Some(distance) = projectile.damage_distance
            && !positive(distance)
        {
            problems.push(invalid(
                weapon,
                key.clone(),
                format!("projectile.damage_distance must be > 0, got {distance}"),
            ));
        }
        if let Some(health) = projectile.health
            && !positive(health)
        {
            problems.push(invalid(
                weapon,
                key.clone(),
                format!("projectile.health must be > 0, got {health}"),
            ));
        }
        if let Some(blast) = projectile.blast_radius
            && !positive(blast)
        {
            problems.push(invalid(
                weapon,
                key.clone(),
                format!("projectile.blast_radius must be > 0, got {blast}"),
            ));
        }
        for (field, value) in [
            ("penetration", projectile.penetration),
            ("blast_penetration", projectile.blast_penetration),
        ] {
            if !positive(value) {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    format!("projectile.{field} must be > 0, got {value}"),
                ));
            }
        }
        if projectile.anti_projectile
            && !matches!(
                projectile.kind,
                crate::defs::ProjectileKind::Ballistic | crate::defs::ProjectileKind::Hitscan
            )
        {
            problems.push(invalid(
                weapon,
                key.clone(),
                "anti_projectile is only valid on ballistic or hitscan projectiles",
            ));
        }
        if projectile.health.is_some() && projectile.kind != crate::defs::ProjectileKind::Rocket {
            problems.push(invalid(
                weapon,
                key.clone(),
                "projectile.health is only valid on rockets",
            ));
        }
        if projectile.thrust.is_some() && projectile.kind != crate::defs::ProjectileKind::Rocket {
            problems.push(invalid(
                weapon,
                key.clone(),
                "projectile.thrust is only valid on rockets",
            ));
        }
        if let Some(guidance) = &projectile.guidance {
            if projectile.kind != crate::defs::ProjectileKind::Rocket {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    "guidance is only valid on rocket projectiles",
                ));
            }
            if projectile.thrust.is_none() {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    "guidance requires projectile thrust so the rocket can steer",
                ));
            }
            if let Some(blind) = guidance.blind_fire
                && !non_negative(blind.time)
            {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    "guidance.blind_fire.time must be >= 0",
                ));
            }
            if !positive(guidance.aiming.turn_rate)
                || !positive(guidance.aiming.seek_range)
                || !positive(guidance.aiming.seek_cone)
                || guidance.aiming.seek_cone > std::f32::consts::PI
            {
                problems.push(invalid(
                    weapon,
                    key.clone(),
                    "guidance aiming turn_rate/seek_range/seek_cone are invalid",
                ));
            }
        }
    }
    if let Some(problem) = prefix_problem(weapon, key, weapon.id.as_str()) {
        problems.push(problem);
    }
}

#[allow(clippy::too_many_lines)]
fn check_module(problems: &mut Vec<ContentError>, db: &ContentDb, module: &Sourced<ModuleDef>) {
    let key = DefinitionKey::Module(module.id.clone());
    if module.name.trim().is_empty() {
        problems.push(invalid(module, key.clone(), "name is empty"));
    }
    if !non_negative(module.mass) {
        problems.push(invalid(
            module,
            key.clone(),
            format!("mass must be >= 0, got {}", module.mass),
        ));
    }
    if !positive(module.health) {
        problems.push(invalid(
            module,
            key.clone(),
            format!("health must be > 0, got {}", module.health),
        ));
    }
    check_tags(problems, module, &key, "module", &module.tags);
    match &module.effect {
        ModuleKind::Weapon { weapon } => {
            if db.weapon(weapon).is_none() {
                problems.push(invalid(
                    module,
                    key.clone(),
                    format!("references unknown weapon `{weapon}`"),
                ));
            }
        }
        ModuleKind::Armor {
            region,
            armor_bonus,
            health_bonus,
            structure_bonus,
        } => {
            for (field, value) in [
                ("armor_bonus", *armor_bonus),
                ("health_bonus", *health_bonus),
                ("structure_bonus", *structure_bonus),
            ] {
                if !non_negative(value) {
                    problems.push(invalid(
                        module,
                        key.clone(),
                        format!("{field} must be >= 0, got {value}"),
                    ));
                }
            }
            if let Some(region) = region
                && region.trim().is_empty()
            {
                problems.push(invalid(module, key.clone(), "armor region id is empty"));
            }
        }
        ModuleKind::Shield {
            capacity,
            regen,
            upkeep,
            regen_cost,
            recharge_delay,
        } => {
            for (field, value) in [
                ("capacity", *capacity),
                ("regen", *regen),
                ("upkeep", *upkeep),
                ("regen_cost", *regen_cost),
                ("recharge_delay", *recharge_delay),
            ] {
                if !non_negative(value) {
                    problems.push(invalid(
                        module,
                        key.clone(),
                        format!("shield {field} must be >= 0, got {value}"),
                    ));
                }
            }
        }
        ModuleKind::Thruster {
            thrust,
            energy_per_thrust,
        } => {
            if !positive(*thrust) {
                problems.push(invalid(
                    module,
                    key.clone(),
                    format!("thruster thrust must be > 0, got {thrust}"),
                ));
            }
            if !non_negative(*energy_per_thrust) {
                problems.push(invalid(
                    module,
                    key.clone(),
                    format!("thruster energy_per_thrust must be >= 0, got {energy_per_thrust}"),
                ));
            }
        }
        ModuleKind::Reactor { power } => {
            if !non_negative(*power) {
                problems.push(invalid(
                    module,
                    key.clone(),
                    format!("reactor power must be >= 0, got {power}"),
                ));
            }
        }
        ModuleKind::Battery { capacity } => {
            if !non_negative(*capacity) {
                problems.push(invalid(
                    module,
                    key.clone(),
                    format!("battery capacity must be >= 0, got {capacity}"),
                ));
            }
        }
        ModuleKind::Utility { effect } => {
            let (field, value, ok) = match effect.clone() {
                UtilityEffect::CrewQuarters { repair_mult } => (
                    "repair_mult",
                    repair_mult,
                    repair_mult.is_finite() && repair_mult > 0.0,
                ),
                UtilityEffect::NanitePlating { armour_per_s } => {
                    ("armour_per_s", armour_per_s, non_negative(armour_per_s))
                }
                UtilityEffect::SurgeProtector { timeout_mult } => (
                    "timeout_mult",
                    timeout_mult,
                    timeout_mult.is_finite() && timeout_mult > 0.0,
                ),
                UtilityEffect::TargetingComputer {
                    tracking_mult,
                    spread_mult,
                } => (
                    "tracking_mult and spread_mult",
                    tracking_mult.min(spread_mult),
                    tracking_mult.is_finite() && tracking_mult > 0.0 && non_negative(spread_mult),
                ),
                UtilityEffect::SensorArray { seek_range_mult } => (
                    "seek_range_mult",
                    seek_range_mult,
                    seek_range_mult.is_finite() && seek_range_mult > 0.0,
                ),
                UtilityEffect::EcmSuite {
                    radius,
                    turn_penalty,
                    lock_break,
                } => (
                    "radius, turn_penalty and lock_break",
                    radius.min(turn_penalty).min(lock_break),
                    non_negative(radius)
                        && (0.0..=1.0).contains(&turn_penalty)
                        && non_negative(lock_break),
                ),
                UtilityEffect::GyroStabiliser {
                    hit_spin_mult,
                    turn_mult,
                } => (
                    "hit_spin_mult and turn_mult",
                    hit_spin_mult.min(turn_mult),
                    non_negative(hit_spin_mult) && turn_mult.is_finite() && turn_mult > 0.0,
                ),
                UtilityEffect::Afterburner { boost_bonus } => {
                    ("boost_bonus", boost_bonus, non_negative(boost_bonus))
                }
                UtilityEffect::InertialDampers { angular_drag_add } => (
                    "angular_drag_add",
                    angular_drag_add,
                    non_negative(angular_drag_add),
                ),
                UtilityEffect::ShieldBooster { capacity, regen } => (
                    "capacity and regen",
                    capacity.min(regen),
                    non_negative(capacity) && non_negative(regen),
                ),
                UtilityEffect::Cargo { capacity } => ("capacity", capacity, positive(capacity)),
                UtilityEffect::HazardProtection { hazard, reduction } => {
                    if let Some(id) = &hazard
                        && db.hazard(id).is_none()
                    {
                        problems.push(invalid(
                            module,
                            key.clone(),
                            format!("hazard protection names unknown hazard `{id}`"),
                        ));
                    }
                    (
                        "reduction",
                        reduction,
                        reduction.is_finite()
                            && (0.0..=1.0).contains(&reduction)
                            && reduction > 0.0,
                    )
                }
                UtilityEffect::Salvage { bonus, pull_range } => (
                    "bonus and pull_range",
                    bonus.min(pull_range),
                    (0.0..1.0).contains(&bonus)
                        && non_negative(pull_range)
                        && pull_range.is_finite()
                        && (bonus > 0.0 || pull_range > 0.0),
                ),
            };
            if !ok {
                problems.push(invalid(
                    module,
                    key.clone(),
                    format!("{} {field} is out of range, got {value}", effect.label()),
                ));
            }
        }
    }
    if let Some(problem) = prefix_problem(module, key, module.id.as_str()) {
        problems.push(problem);
    }
}

fn check_hazard(problems: &mut Vec<ContentError>, hazard: &Sourced<HazardDef>) {
    let key = DefinitionKey::Hazard(hazard.id.clone());
    if hazard.name.trim().is_empty() {
        problems.push(invalid(hazard, key.clone(), "name is empty"));
    }
    let ok = match hazard.effect {
        HazardEffect::Damage {
            structure_fraction_per_day,
        } => positive(structure_fraction_per_day),
        HazardEffect::Slow { factor } => factor > 0.0 && factor < 1.0,
    };
    if !ok {
        problems.push(invalid(
            hazard,
            key.clone(),
            format!("effect is out of range: {:?}", hazard.effect),
        ));
    }
    if let Some(problem) = prefix_problem(hazard, key, hazard.id.as_str()) {
        problems.push(problem);
    }
}

fn check_faction(problems: &mut Vec<ContentError>, faction: &Sourced<FactionDef>) {
    let key = DefinitionKey::Faction(faction.id.clone());
    if faction.name.trim().is_empty() {
        problems.push(invalid(faction, key.clone(), "name is empty"));
    }
    if let Some(problem) = prefix_problem(faction, key, faction.id.as_str()) {
        problems.push(problem);
    }
}

fn check_good(problems: &mut Vec<ContentError>, good: &Sourced<GoodDef>) {
    let key = DefinitionKey::Good(good.id.clone());
    if good.name.trim().is_empty() {
        problems.push(invalid(good, key.clone(), "name is empty"));
    }
    for (field, value) in [("base_value", good.base_value), ("volume", good.volume)] {
        if !positive(value) {
            problems.push(invalid(
                good,
                key.clone(),
                format!("{field} must be > 0, got {value}"),
            ));
        }
    }
    if good.family.is_some() && good.grade == 0 {
        problems.push(invalid(good, key.clone(), "grade must be 1 or more"));
    }
    if let Some(problem) = prefix_problem(good, key, good.id.as_str()) {
        problems.push(problem);
    }
}

/// Recipes name known goods and families, with positive quantities, and the
/// tier is one the reputation bands know.
fn check_recipe<T>(
    problems: &mut Vec<ContentError>,
    db: &ContentDb,
    item: &Sourced<T>,
    key: &DefinitionKey,
    recipe: &[Ingredient],
    tier: u8,
) {
    let mut bad = |message: String| problems.push(invalid(item, key.clone(), message));
    if tier > 2 {
        bad(format!("tier must be 0, 1 or 2, got {tier}"));
    }
    for ingredient in recipe {
        if ingredient.qty() == 0 {
            bad("a recipe ingredient has quantity 0".into());
        }
        match ingredient {
            Ingredient::Good { good, .. } => {
                if db.good(good).is_none() {
                    bad(format!("recipe references unknown good `{good}`"));
                }
            }
            Ingredient::Family {
                family, min_grade, ..
            } => {
                let known = db
                    .goods()
                    .any(|good| good.family.as_deref() == Some(family) && good.grade >= *min_grade);
                if !known {
                    bad(format!(
                        "recipe needs family `{family}` at grade {min_grade}, which no good provides"
                    ));
                }
            }
        }
    }
}

fn check_fleet_template(
    problems: &mut Vec<ContentError>,
    db: &ContentDb,
    template: &Sourced<FleetTemplateDef>,
) {
    let key = DefinitionKey::FleetTemplate(template.id.clone());
    let mut bad = |message: String| problems.push(invalid(template, key.clone(), message));
    if template.name.trim().is_empty() {
        bad("name is empty".into());
    }
    if !positive(template.speed) || !positive(template.weight) {
        bad("speed and weight must be > 0".into());
    }
    if template.ships.is_empty() {
        bad("a fleet needs at least one ship".into());
    }
    let mut cargo = 0.0;
    for (index, ship) in template.ships.iter().enumerate() {
        match db.build_ship(ship) {
            Ok(build) => cargo += build.cargo,
            Err(error) => bad(format!("ship #{} does not build: {error}", index + 1)),
        }
    }
    if template.role == FleetRole::Trader && cargo <= 0.0 {
        bad("a trader needs cargo space".into());
    }
    if let Some(problem) = prefix_problem(template, key.clone(), template.id.as_str()) {
        problems.push(problem);
    }
}

fn check_prefit(problems: &mut Vec<ContentError>, db: &ContentDb, prefit: &Sourced<PrefitDef>) {
    let key = DefinitionKey::Prefit(prefit.id.clone());
    let mut bad = |message: String| problems.push(invalid(prefit, key.clone(), message));
    if prefit.name.trim().is_empty() {
        bad("name is empty".into());
    }
    let spawn = crate::defs::ShipSpawn {
        ship: prefit.ship.clone(),
        name: None,
        loadout: prefit.loadout.clone(),
        position: glam::Vec2::ZERO,
        heading: 0.0,
        faction: None,
        ai: None,
        group_settings: prefit.group_settings.clone(),
        condition: None,
    };
    if let Err(error) = db.build_ship(&spawn) {
        bad(format!("does not build: {error}"));
    }
    if prefit
        .loadout
        .iter()
        .any(|f| f.group.is_some_and(|g| !(1..=5).contains(&g)))
        || prefit
            .group_settings
            .iter()
            .any(|s| !(1..=5).contains(&s.group))
    {
        bad("groups must be in 1..=5".into());
    }
    if let Some(problem) = prefix_problem(prefit, key.clone(), prefit.id.as_str()) {
        problems.push(problem);
    }
}

fn check_campaign_start(
    problems: &mut Vec<ContentError>,
    db: &ContentDb,
    start: &Sourced<CampaignStartDef>,
) {
    let key = DefinitionKey::CampaignStart(start.id.clone());
    let mut bad = |message: String| problems.push(invalid(start, key.clone(), message));
    if start.name.trim().is_empty() {
        bad("name is empty".into());
    }
    if start.credits < 0 {
        bad(format!("credits must be >= 0, got {}", start.credits));
    }
    if start.ships.is_empty() {
        bad("a campaign needs at least one ship".into());
    }
    for (index, ship) in start.ships.iter().enumerate() {
        if let Err(error) = db.build_ship(ship) {
            bad(format!("ship #{} does not build: {error}", index + 1));
        }
    }
    for stack in &start.modules {
        if db.module(&stack.module).is_none() {
            bad(format!("modules lists unknown module `{}`", stack.module));
        }
        if stack.count == 0 {
            bad(format!("modules lists 0 of `{}`", stack.module));
        }
    }
    if let Some(problem) = prefix_problem(start, key.clone(), start.id.as_str()) {
        problems.push(problem);
    }
}

fn check_economy(problems: &mut Vec<ContentError>, db: &ContentDb, def: &Sourced<EconomyDef>) {
    let key = DefinitionKey::Economy(def.id.clone());
    let mut bad = |message: String| problems.push(invalid(def, key.clone(), message));
    if db.good(&def.food).is_none() {
        bad(format!("food references unknown good `{}`", def.food));
    }
    for (field, value) in [
        ("target_days", def.target_days),
        ("exchange_target", def.exchange_target),
    ] {
        if !positive(value) {
            bad(format!("{field} must be > 0, got {value}"));
        }
    }
    let [price_low, price_high] = def.price_range;
    if !(positive(price_low) && price_low <= 1.0 && price_high >= 1.0 && price_high.is_finite()) {
        bad("price_range must be positive and contain 1".into());
    }
    let [start, cap] = def.throttle;
    if !(start > 1.0 && cap > start && cap.is_finite()) {
        bad("throttle must be two increasing values above 1".into());
    }
    if !(0.0..1.0).contains(&def.spread) {
        bad(format!("spread must be in 0..1, got {}", def.spread));
    }
    for (field, value) in [
        ("growth_per_day", def.growth_per_day),
        ("decline_per_day", def.decline_per_day),
    ] {
        if !(0.0..=1.0).contains(&value) {
            bad(format!("{field} must be in 0..=1, got {value}"));
        }
    }
    if !(non_negative(def.starving_ratio) && def.fed_ratio > def.starving_ratio) {
        bad("fed_ratio must be above starving_ratio, which must not be negative".into());
    }
    if !(0.0..1.0).contains(&def.abandon_below) {
        bad("abandon_below must be in 0..1".into());
    }
    if let Some(problem) = prefix_problem(def, key.clone(), def.id.as_str()) {
        problems.push(problem);
    }
}

#[allow(clippy::too_many_lines)]
fn check_system_gen(
    problems: &mut Vec<ContentError>,
    db: &ContentDb,
    gen_def: &Sourced<SystemGenDef>,
) {
    let key = DefinitionKey::SystemGen(gen_def.id.clone());
    let mut bad = |message: String| problems.push(invalid(gen_def, key.clone(), message));
    if gen_def.name.trim().is_empty() {
        bad("name is empty".into());
    }
    if gen_def.star_names.is_empty() {
        bad("star_names is empty".into());
    }
    if gen_def.star_classes.is_empty() {
        bad("star_classes is empty".into());
    }
    for ore in &gen_def.belt_ores {
        if !positive(ore.weight) {
            bad(format!("belt ore `{}`: weight must be > 0", ore.good));
        }
        if db
            .good(&ore.good)
            .is_none_or(|good| !good.tags.iter().any(|t| t == "raw"))
        {
            bad(format!(
                "belt_ores lists `{}`, which is not a known raw good",
                ore.good
            ));
        }
    }
    if !(0.0..=1.0).contains(&gen_def.anomaly_chance) {
        bad("anomaly_chance must be between 0 and 1".into());
    }
    for rule in &gen_def.hazards {
        let [low, high] = rule.radius;
        if db.hazard(&rule.hazard).is_none() {
            bad(format!("hazards names unknown hazard `{}`", rule.hazard));
        }
        if !(0.0..=1.0).contains(&rule.chance) {
            bad(format!(
                "hazard `{}`: chance must be between 0 and 1",
                rule.hazard
            ));
        }
        if !(positive(low) && high >= low && high.is_finite()) {
            bad(format!(
                "hazard `{}`: radius must be an ordered range above 0",
                rule.hazard
            ));
        }
    }
    let [richness_low, richness_high] = gen_def.belt_richness;
    if !(positive(richness_low) && richness_high >= richness_low && richness_high.is_finite()) {
        bad("belt_richness must be an ordered range above 0".into());
    }
    for class in &gen_def.star_classes {
        let [low, high] = class.habitable_zone;
        if !positive(class.weight) || !positive(class.radius) || !positive(class.frost_line) {
            bad(format!(
                "star class `{}`: weight, radius and frost_line must be > 0",
                class.id
            ));
        }
        if !(non_negative(low) && high >= low && high.is_finite()) {
            bad(format!(
                "star class `{}`: habitable_zone is not ordered",
                class.id
            ));
        }
        if let Some(corona) = &class.corona {
            if db.hazard(&corona.hazard).is_none() {
                bad(format!(
                    "star class `{}`: corona names unknown hazard `{}`",
                    class.id, corona.hazard
                ));
            }
            if !(corona.radius.is_finite() && corona.radius >= class.radius) {
                bad(format!(
                    "star class `{}`: corona radius must be at least the star's radius",
                    class.id
                ));
            }
        }
    }
    for (field, [low, high]) in [
        ("traders", gen_def.traders),
        ("patrols", gen_def.patrols),
        ("pirates", gen_def.pirates),
    ] {
        if high < low {
            bad(format!("{field} must be an ordered range"));
        }
    }
    for (field, [low, high]) in [
        ("planet_count", gen_def.planet_count),
        ("station_count", gen_def.station_count),
    ] {
        if low == 0 || high < low {
            bad(format!(
                "{field} must be an ordered range starting at 1 or more"
            ));
        }
    }
    for (field, [low, high]) in [
        ("rocky_radius", gen_def.rocky_radius),
        ("giant_radius", gen_def.giant_radius),
    ] {
        if !(positive(low) && high >= low && high.is_finite()) {
            bad(format!("{field} must be an ordered range above 0"));
        }
    }
    for (field, value) in [
        ("belt_chance", gen_def.belt_chance),
        ("moon_chance", gen_def.moon_chance),
        ("core_chance", gen_def.core_chance),
        ("hostile_station_chance", gen_def.hostile_station_chance),
    ] {
        if !(0.0..=1.0).contains(&value) {
            bad(format!("{field} must be in 0..=1, got {value}"));
        }
    }
    let ecc = gen_def.max_eccentricity;
    if !(0.0..0.5).contains(&ecc) {
        bad(format!("max_eccentricity must be in 0..0.5, got {ecc}"));
    }
    // Neighbouring orbits must never cross, even at their extremes.
    let [ratio_low, ratio_high] = gen_def.orbit_ratio;
    if !(ratio_low > (1.0 + ecc) / (1.0 - ecc) * 1.1 && ratio_high >= ratio_low) {
        bad(format!(
            "orbit_ratio must be ordered and at least 1.1 x (1 + e) / (1 - e) = {:.2} so orbits and belts never overlap",
            (1.0 + ecc) / (1.0 - ecc) * 1.1
        ));
    }
    let [edge_low, edge_high] = gen_def.edge_factor;
    if !(edge_low > 1.0 && edge_high >= edge_low && edge_high.is_finite()) {
        bad("edge_factor must be an ordered range above 1".into());
    }
    if !(0.0..0.3).contains(&gen_def.moon_zone_fraction) {
        bad("moon_zone_fraction must be in 0..0.3".into());
    }
    for (field, value) in [
        ("inner_orbit", gen_def.inner_orbit),
        ("inner_period_days", gen_def.inner_period_days),
        ("satellite_period_days", gen_def.satellite_period_days),
        ("darkening_fraction", gen_def.darkening_fraction),
    ] {
        if !positive(value) {
            bad(format!("{field} must be > 0, got {value}"));
        }
    }
    if let Some(problem) = prefix_problem(gen_def, key.clone(), gen_def.id.as_str()) {
        problems.push(problem);
    }
}

fn check_station_archetype(
    problems: &mut Vec<ContentError>,
    db: &ContentDb,
    archetype: &Sourced<StationArchetypeDef>,
) {
    let key = DefinitionKey::StationArchetype(archetype.id.clone());
    if archetype.name.trim().is_empty() {
        problems.push(invalid(archetype, key.clone(), "name is empty"));
    }
    if !positive(archetype.weight) {
        problems.push(invalid(
            archetype,
            key.clone(),
            format!("weight must be > 0, got {}", archetype.weight),
        ));
    }
    let [size_low, size_high] = archetype.size;
    if !(positive(size_low) && size_high >= size_low && size_high.is_finite()) {
        problems.push(invalid(
            archetype,
            key.clone(),
            "size must be an ordered range above 0",
        ));
    }
    for (list, flows) in [
        ("produces", &archetype.produces),
        ("consumes", &archetype.consumes),
    ] {
        for (index, flow) in flows.iter().enumerate() {
            if db.good(&flow.good).is_none() {
                problems.push(invalid(
                    archetype,
                    key.clone(),
                    format!("{list} references unknown good `{}`", flow.good),
                ));
            }
            if !positive(flow.rate) {
                problems.push(invalid(
                    archetype,
                    key.clone(),
                    format!("{list} rate must be > 0, got {}", flow.rate),
                ));
            }
            if flows[..index].iter().any(|other| other.good == flow.good) {
                problems.push(invalid(
                    archetype,
                    key.clone(),
                    format!("{list} lists `{}` twice", flow.good),
                ));
            }
        }
    }
    if let Some(problem) = prefix_problem(archetype, key, archetype.id.as_str()) {
        problems.push(problem);
    }
}

#[allow(clippy::too_many_lines)]
fn check_ship(problems: &mut Vec<ContentError>, ship: &Sourced<ShipDef>) {
    let key = DefinitionKey::Ship(ship.id.clone());
    if ship.name.trim().is_empty() {
        problems.push(invalid(ship, key.clone(), "name is empty"));
    }
    if !positive(ship.hull) {
        problems.push(invalid(
            ship,
            key.clone(),
            format!("hull must be > 0, got {}", ship.hull),
        ));
    }
    for (field, value) in [("mass", ship.mass), ("length", ship.length)] {
        if !positive(value) {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("{field} must be > 0, got {value}"),
            ));
        }
    }
    if let Some(width) = ship.width
        && !positive(width)
    {
        problems.push(invalid(
            ship,
            key.clone(),
            format!("width must be > 0, got {width}"),
        ));
    }

    let handling = &ship.handling;
    for (field, value) in [
        ("linear_drag", handling.linear_drag),
        ("angular_drag", handling.angular_drag),
    ] {
        if !non_negative(value) {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("handling.{field} must be >= 0, got {value}"),
            ));
        }
    }
    for (field, value) in [
        ("boost_multiplier", handling.boost_multiplier),
        ("inertia_multiplier", handling.inertia_multiplier),
    ] {
        if !positive(value) {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("handling.{field} must be > 0, got {value}"),
            ));
        }
    }

    let mut region_ids = std::collections::BTreeSet::new();
    for region in &ship.armor_regions {
        if region.id.trim().is_empty() {
            problems.push(invalid(
                ship,
                key.clone(),
                "an armour region has an empty id",
            ));
        }
        if !region_ids.insert(region.id.clone()) {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("armour region id `{}` is used more than once", region.id),
            ));
        }
        if !non_negative(region.armor) {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("armour region `{}` armor must be >= 0", region.id),
            ));
        }
        if !positive(region.health) {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("armour region `{}` health must be > 0", region.id),
            ));
        }
        if !(3..=8).contains(&region.polygon.len()) {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("armour region `{}` must have 3-8 vertices", region.id),
            ));
            continue;
        }
        if !polygon_is_convex_ccw(&region.polygon) {
            problems.push(invalid(
                ship,
                key.clone(),
                format!(
                    "armour region `{}` must be convex and counter-clockwise",
                    region.id
                ),
            ));
        }
    }
    for (index, a) in ship.armor_regions.iter().enumerate() {
        for b in ship.armor_regions.iter().skip(index + 1) {
            if polygons_overlap(&a.polygon, &b.polygon) {
                problems.push(invalid(
                    ship,
                    key.clone(),
                    format!("armour regions `{}` and `{}` overlap", a.id, b.id),
                ));
            }
        }
    }

    let mut mount_ids = std::collections::BTreeSet::new();
    for mount in &ship.mounts {
        if mount.id.trim().is_empty() {
            problems.push(invalid(ship, key.clone(), "a mount has an empty id"));
        }
        if !mount_ids.insert(mount.id.clone()) {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("mount id `{}` is used more than once", mount.id),
            ));
        }
        if !mount.offset.is_finite() {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("mount `{}` has a non-finite offset", mount.id),
            ));
        } else if !ship.armor_regions.is_empty()
            && !ship
                .armor_regions
                .iter()
                .any(|region| convex_contains(&region.polygon, mount.offset, 0.01))
        {
            // The armour regions are the drawn hull, so every module sits on it.
            problems.push(invalid(
                ship,
                key.clone(),
                format!(
                    "mount `{}` at ({}, {}) is outside every armour region",
                    mount.id, mount.offset.x, mount.offset.y
                ),
            ));
        }
        if !mount.angle.is_finite() {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("mount `{}` has a non-finite angle", mount.id),
            ));
        }
        if let Some(arc) = mount.arc
            && (!arc.is_finite() || arc <= 0.0 || arc > std::f32::consts::PI)
        {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("mount `{}` arc must be in (0, PI], got {arc}", mount.id),
            ));
        }
        for (field, value) in [
            ("tracking_mult", mount.tracking_mult),
            ("damage_mult", mount.damage_mult),
        ] {
            if let Some(value) = value
                && (!value.is_finite() || value <= 0.0)
            {
                problems.push(invalid(
                    ship,
                    key.clone(),
                    format!("mount `{}` {field} must be > 0, got {value}", mount.id),
                ));
            }
        }
        if mount
            .blind
            .iter()
            .any(|&(from, to)| !from.is_finite() || !to.is_finite())
        {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("mount `{}` has a non-finite blind sector", mount.id),
            ));
        }
        if let Some(region) = &mount.armor_region
            && !region_ids.contains(region)
        {
            problems.push(invalid(
                ship,
                key.clone(),
                format!(
                    "mount `{}` names unknown armour region `{region}`",
                    mount.id
                ),
            ));
        }
    }

    if let Some(problem) = prefix_problem(ship, key, ship.id.as_str()) {
        problems.push(problem);
    }
}

fn check_scenario(
    problems: &mut Vec<ContentError>,
    db: &ContentDb,
    scenario: &Sourced<ScenarioDef>,
) {
    let key = DefinitionKey::Scenario(scenario.id.clone());
    if scenario.name.trim().is_empty() {
        problems.push(invalid(scenario, key.clone(), "name is empty"));
    }
    if let Some(field) = scenario.asteroids {
        let [low, high] = field.radius;
        if field.count == 0
            || !(positive(low) && high >= low && high.is_finite())
            || !field.flow.iter().all(|speed| speed.is_finite())
            || field.flow == [0.0, 0.0]
        {
            problems.push(invalid(
                scenario,
                key.clone(),
                "asteroids needs a count above 0, an ordered radius range above 0 and a flow that is not zero",
            ));
        }
    }
    if let Some(arena) = scenario.arena
        && (!positive(arena.x) || !positive(arena.y))
    {
        problems.push(invalid(
            scenario,
            key.clone(),
            format!("arena size must be positive, got {arena:?}"),
        ));
    }

    check_spawn(problems, db, scenario, &scenario.player, "player");
    for (index, ally) in scenario.allies.iter().enumerate() {
        check_spawn(problems, db, scenario, ally, &format!("allies[{index}]"));
    }
    for (index, hostile) in scenario.hostiles.iter().enumerate() {
        check_spawn(
            problems,
            db,
            scenario,
            hostile,
            &format!("hostiles[{index}]"),
        );
    }

    for spawn in std::iter::once(&scenario.player)
        .chain(&scenario.allies)
        .chain(&scenario.hostiles)
    {
        if let Some(faction) = &spawn.faction
            && db.faction(faction).is_none()
        {
            problems.push(invalid(
                scenario,
                key.clone(),
                format!("references unknown faction `{faction}`"),
            ));
        }
    }

    if let Some(problem) = prefix_problem(scenario, key, scenario.id.as_str()) {
        problems.push(problem);
    }
}

fn check_spawn(
    problems: &mut Vec<ContentError>,
    db: &ContentDb,
    scenario: &Sourced<ScenarioDef>,
    spawn: &crate::defs::ShipSpawn,
    what: &str,
) {
    let key = DefinitionKey::Scenario(scenario.id.clone());
    if let Err(error) = db.build_ship(spawn) {
        problems.push(invalid(scenario, key.clone(), format!("{what}: {error}")));
    }
    for fitting in &spawn.loadout {
        if let Some(group) = fitting.group
            && !(1..=5).contains(&group)
        {
            problems.push(invalid(
                scenario,
                key.clone(),
                format!("{what}: mount `{}` group must be in 1..=5", fitting.mount),
            ));
        }
    }
    let mut groups = std::collections::BTreeSet::new();
    for setting in &spawn.group_settings {
        if !(1..=5).contains(&setting.group) {
            problems.push(invalid(
                scenario,
                key.clone(),
                format!("{what}: group_settings group must be in 1..=5"),
            ));
        }
        if !groups.insert(setting.group) {
            problems.push(invalid(
                scenario,
                key.clone(),
                format!("{what}: group_settings lists group {} twice", setting.group),
            ));
        }
    }
}
