//! Semantic checks that need the whole content set, not just one file.
//!
//! File-level problems (bad RON, unknown fields, invalid IDs) are caught while
//! parsing. This module catches the rest: numbers that would make the sim
//! misbehave, references to definitions that do not exist, mount/loadout
//! mismatches, and IDs that ignore the mod-prefix convention.
//!
//! Problems are returned with the path of the definition that caused them, so
//! the log points at a file a modder can open.

use crate::defs::{DefinitionKey, ModuleKind, ScenarioDef, ShipDef};
use crate::error::ContentError;
use crate::registry::{ContentDb, Sourced};

fn positive(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

fn non_negative(value: f32) -> bool {
    value.is_finite() && value >= 0.0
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

#[allow(clippy::too_many_lines)]
pub(crate) fn validate(db: &ContentDb) -> Vec<ContentError> {
    let mut problems = Vec::new();

    for ship in db.ships() {
        check_ship(&mut problems, ship);
    }
    for weapon in db.weapons() {
        let key = DefinitionKey::Weapon(weapon.id.clone());
        let name = &weapon.name;
        if name.trim().is_empty() {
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
        if !non_negative(weapon.spread) {
            problems.push(invalid(
                weapon,
                key.clone(),
                format!("spread must be >= 0, got {}", weapon.spread),
            ));
        }
        if let Some(problem) = prefix_problem(weapon, key, weapon.id.as_str()) {
            problems.push(problem);
        }
    }
    for module in db.modules() {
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
        check_tags(&mut problems, module, &key, "module", &module.tags);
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
            ModuleKind::Armor { hull_bonus } => {
                if !non_negative(*hull_bonus) {
                    problems.push(invalid(
                        module,
                        key.clone(),
                        format!("hull_bonus must be >= 0, got {hull_bonus}"),
                    ));
                }
            }
            ModuleKind::Shield { capacity, regen } => {
                if !non_negative(*capacity) || !non_negative(*regen) {
                    problems.push(invalid(
                        module,
                        key.clone(),
                        format!("shield capacity/regen must be >= 0, got {capacity}/{regen}"),
                    ));
                }
            }
            ModuleKind::Engine { thrust, .. } => {
                if !positive(*thrust) {
                    problems.push(invalid(
                        module,
                        key.clone(),
                        format!("engine thrust must be > 0, got {thrust}"),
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
            ModuleKind::Utility => {}
        }
        if let Some(problem) = prefix_problem(module, key, module.id.as_str()) {
            problems.push(problem);
        }
    }
    for faction in db.factions() {
        let key = DefinitionKey::Faction(faction.id.clone());
        if faction.name.trim().is_empty() {
            problems.push(invalid(faction, key.clone(), "name is empty"));
        }
        if let Some(problem) = prefix_problem(faction, key, faction.id.as_str()) {
            problems.push(problem);
        }
    }
    for scenario in db.scenarios() {
        check_scenario(&mut problems, db, scenario);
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
    for (field, value) in [
        ("mass", ship.mass),
        ("radius", ship.radius),
        ("length", ship.length),
    ] {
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
        }
        if !mount.angle.is_finite() {
            problems.push(invalid(
                ship,
                key.clone(),
                format!("mount `{}` has a non-finite angle", mount.id),
            ));
        }
        check_tags(
            problems,
            ship,
            &key,
            &format!("mount `{}` accepts", mount.id),
            &mount.accepts,
        );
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
        problems.push(invalid(scenario, key, format!("{what}: {error}")));
    }
}
