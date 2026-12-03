//! Loading mods from a directory.
//!
//! Layout of a mod directory:
//!
//! ```text
//! assets/mods/base/
//! ├── mod.ron            # ModManifest
//! ├── ships/kestrel.ron  # one Definition per file
//! ├── weapons/pulse.ron
//! ├── modules/laser.ron
//! ├── factions/freeholds.ron
//! ├── goods/ore.ron
//! ├── stations/mining_outpost.ron
//! └── scenarios/skirmish.ron
//! ```
//!
//! Subdirectories are free-form: every `.ron` file below the mod root (except
//! `mod.ron` itself) is parsed, and files/directories starting with `_` are
//! skipped so content can be parked without unloading it. Load order is a
//! deterministic topological sort over `depends_on` / `load_after`, then by mod
//! ID. Later mods override earlier definitions with the same ID (with a
//! warning), which is how mods patch base content.
//!
//! Loading is synchronous and uses `std::fs`, so it works the same for the
//! game, tests and a future headless server. It does not need Bevy. Asset
//! hot-reload for mod files can be layered on later; the game reloads the whole
//! content set with F5 today.

use crate::defs::{Definition, ModManifest};
use crate::error::ContentError;
use crate::id::ModId;
use crate::registry::{ContentDb, ModInfo};
use crate::validate;
use crate::{CONTENT_API_VERSION, MIN_CONTENT_API_VERSION};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const MANIFEST_FILE: &str = "mod.ron";

/// Result of one content load, successful or not.
#[derive(Debug, Default)]
pub struct LoadReport {
    /// Everything that loaded. May be partial after errors.
    pub db: ContentDb,
    /// Enabled mods, in load order.
    pub mods: Vec<ModInfo>,
    pub errors: Vec<ContentError>,
    pub warnings: Vec<ContentError>,
}

impl LoadReport {
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    /// One line for the start-up log.
    #[must_use]
    pub fn summary(&self) -> String {
        let stats = self.db.stats();
        format!(
            "{} mod(s): {} ships, {} weapons, {} modules, {} factions, {} scenario(s), {} goods, {} station archetype(s); {} error(s), {} warning(s)",
            stats.mods,
            stats.ships,
            stats.weapons,
            stats.modules,
            stats.factions,
            stats.scenarios,
            stats.goods,
            stats.station_archetypes,
            self.errors.len(),
            self.warnings.len(),
        )
    }
}

/// Discover and load every enabled mod below `root`.
///
/// A missing `root` is an error, but an empty one is fine (the game then has no
/// content to run and says so).
#[must_use]
pub fn load_mods(root: &Path) -> LoadReport {
    let mut report = LoadReport::default();
    let (mut mods, mut errors, mut warnings) = discover(root);
    report.errors.append(&mut errors);
    report.warnings.append(&mut warnings);

    let (order, mut sort_errors) = load_order(&mods);
    report.errors.append(&mut sort_errors);

    // Keep the reported mod list in the same order the content was loaded.
    let by_id: BTreeMap<ModId, ModInfo> = mods.drain(..).map(|m| (m.id().clone(), m)).collect();
    let ordered_mods: Vec<ModInfo> = order
        .iter()
        .filter_map(|id| by_id.get(id).cloned())
        .collect();

    let mut db = ContentDb::new(ordered_mods.clone());
    for info in &ordered_mods {
        load_mod_content(&mut db, info, &mut report);
    }

    if db.mods().is_empty() {
        report.errors.push(ContentError::general(format!(
            "no enabled mods found in `{}`",
            root.display()
        )));
    }

    let validation = validate::validate(&db);
    for problem in validation {
        if matches!(
            problem,
            ContentError::UnprefixedId { .. } | ContentError::Override { .. }
        ) {
            report.warnings.push(problem);
        } else {
            report.errors.push(problem);
        }
    }

    report.mods = ordered_mods;
    report.db = db;
    report
}

/// Find mod directories below `root` and parse their manifests.
fn discover(root: &Path) -> (Vec<ModInfo>, Vec<ContentError>, Vec<ContentError>) {
    let mut mods = Vec::new();
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(source) => {
            errors.push(ContentError::Io {
                path: root.to_path_buf(),
                source,
            });
            return (mods, errors, warnings);
        }
    };

    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) if entry.path().is_dir() => dirs.push(entry.path()),
            Ok(_) => {}
            Err(source) => errors.push(ContentError::Io {
                path: root.to_path_buf(),
                source,
            }),
        }
    }
    dirs.sort();

    for dir in dirs {
        let manifest_path = dir.join(MANIFEST_FILE);
        if !manifest_path.is_file() {
            warnings.push(ContentError::general(format!(
                "{}: directory has no {MANIFEST_FILE}, skipping it",
                dir.display()
            )));
            continue;
        }
        let text = match fs::read_to_string(&manifest_path) {
            Ok(text) => text,
            Err(source) => {
                errors.push(ContentError::Io {
                    path: manifest_path,
                    source,
                });
                continue;
            }
        };
        let manifest: ModManifest = match ron::from_str(&text) {
            Ok(manifest) => manifest,
            Err(source) => {
                errors.push(ContentError::Parse {
                    path: manifest_path,
                    source,
                });
                continue;
            }
        };

        if manifest.api_version > CONTENT_API_VERSION {
            errors.push(ContentError::ApiVersion {
                mod_id: manifest.id.clone(),
                found: manifest.api_version,
                supported: CONTENT_API_VERSION,
            });
        }
        if manifest.api_version < MIN_CONTENT_API_VERSION {
            errors.push(ContentError::ApiVersionTooOld {
                mod_id: manifest.id.clone(),
                found: manifest.api_version,
                minimum: MIN_CONTENT_API_VERSION,
            });
        }
        if manifest.version.trim().is_empty() {
            warnings.push(ContentError::Manifest {
                path: manifest_path.clone(),
                message: "no version given; setting one helps players report bugs".into(),
            });
        }

        if !manifest.enabled {
            warnings.push(ContentError::general(format!(
                "mod `{}` is disabled in its manifest, skipping it",
                manifest.id
            )));
            continue;
        }

        mods.push(ModInfo { manifest, dir });
    }

    (mods, errors, warnings)
}

/// Topologically sort the mods, deterministically.
fn load_order(mods: &[ModInfo]) -> (Vec<ModId>, Vec<ContentError>) {
    let mut errors = Vec::new();
    let present: BTreeSet<ModId> = mods.iter().map(|m| m.id().clone()).collect();

    // id -> set of mods that must load before it
    let mut pending: BTreeMap<ModId, BTreeSet<ModId>> = BTreeMap::new();
    for info in mods {
        let mut deps = BTreeSet::new();
        for dep in &info.manifest.depends_on {
            if present.contains(dep) {
                deps.insert(dep.clone());
            } else {
                errors.push(ContentError::MissingDependency {
                    mod_id: info.id().clone(),
                    missing: dep.clone(),
                });
            }
        }
        for dep in &info.manifest.load_after {
            if present.contains(dep) {
                deps.insert(dep.clone());
            }
        }
        pending.insert(info.id().clone(), deps);
    }

    let mut order = Vec::with_capacity(mods.len());
    loop {
        let ready: Vec<ModId> = pending
            .iter()
            .filter(|(_, deps)| deps.is_empty())
            .map(|(id, _)| id.clone())
            .collect();
        if ready.is_empty() {
            break;
        }
        for id in ready {
            pending.remove(&id);
            for deps in pending.values_mut() {
                deps.remove(&id);
            }
            order.push(id);
        }
    }

    if !pending.is_empty() {
        let mods: Vec<ModId> = pending.keys().cloned().collect();
        errors.push(ContentError::DependencyCycle { mods: mods.clone() });
        // Still load the rest, in a stable order, so a cycle does not hide
        // unrelated content. The error above makes the problem visible.
        order.extend(mods);
    }

    (order, errors)
}

fn load_mod_content(db: &mut ContentDb, info: &ModInfo, report: &mut LoadReport) {
    let mut files = Vec::new();
    if let Err(source) = collect_ron_files(&info.dir, &mut files) {
        report.errors.push(ContentError::Io {
            path: info.dir.clone(),
            source,
        });
        return;
    }
    files.sort();

    let mod_id = info.id().clone();
    db.mix_fingerprint(&[mod_id.as_str().as_bytes()]);
    for path in files {
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) => {
                report.errors.push(ContentError::Io { path, source });
                continue;
            }
        };
        let relative = path.strip_prefix(&info.dir).unwrap_or(&path);
        db.mix_fingerprint(&[relative.to_string_lossy().as_bytes(), text.as_bytes()]);
        let def: Definition = match ron::from_str(&text) {
            Ok(def) => def,
            Err(source) => {
                report.errors.push(ContentError::Parse { path, source });
                continue;
            }
        };
        if let Some((key, previous)) = db.insert(def, &mod_id, &path) {
            report.warnings.push(ContentError::Override {
                path,
                key,
                previous,
                current: mod_id.clone(),
            });
        }
    }
}

/// Recursively collect `.ron` content files, skipping the manifest, files and
/// directories starting with `_`, and hidden directories.
fn collect_ron_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        if entry.file_type()?.is_dir() {
            if name.starts_with('_') {
                continue;
            }
            collect_ron_files(&path, out)?;
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("ron")
            && name != MANIFEST_FILE
            && !name.starts_with('_')
        {
            out.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn scratch_dir(label: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "alpha-content-test-{}-{label}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    const SHIP: &str = r#"(
        kind: "ship", id: "test.ship.kestrel", name: "Kestrel",
        hull: 90.0, length: 14.0,
        handling: (linear_drag: 0.3, angular_drag: 0.5),
        mounts: [(id: "nose", offset: (8.0, 0.0), kind: weapon, size: small)],
    )"#;

    const WEAPON: &str = r#"(
        kind: "weapon", id: "test.weapon.pulse", name: "Pulse",
        class: energy, damage: 6.0, turn_rate: 2.0, cooldown: 0.15, projectile_speed: 700.0,
    )"#;

    const MODULE: &str = r#"(
        kind: "module", id: "test.module.pulse", name: "Pulse",
        size: small, effect: (type: "weapon", weapon: "test.weapon.pulse"),
    )"#;

    const SCENARIO: &str = r#"(
        kind: "scenario", id: "test.scenario.skirmish", name: "Skirmish",
        player: (ship: "test.ship.kestrel", loadout: [(mount: "nose", module: "test.module.pulse")]),
        hostiles: [(ship: "test.ship.kestrel", position: (200.0, 0.0), ai: drift)],
    )"#;

    fn write_test_mod(root: &Path, id: &str, manifest_extra: &str) {
        write(
            &root.join(id).join("mod.ron"),
            &format!("(id: \"{id}\", name: \"Test\", version: \"1.0.0\" {manifest_extra})"),
        );
        write(&root.join(id).join("ships/kestrel.ron"), SHIP);
        write(&root.join(id).join("weapons/pulse.ron"), WEAPON);
        write(&root.join(id).join("modules/pulse.ron"), MODULE);
        write(&root.join(id).join("scenarios/skirmish.ron"), SCENARIO);
    }

    #[test]
    fn campaign_defs_are_validated() {
        let root = scratch_dir("campaign");
        write_test_mod(&root, "test", "");
        write(
            &root.join("test/goods/ore.ron"),
            r#"(kind: "good", id: "test.good.ore", name: "Ore", base_value: 10.0)"#,
        );
        write(
            &root.join("test/stations/mine.ron"),
            r#"(kind: "station_archetype", id: "test.station.mine", name: "Mine",
                produces: [(good: "test.good.ore", rate: 5.0)])"#,
        );
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        assert_eq!(report.db.goods().count(), 1);
        assert_eq!(report.db.station_archetypes().count(), 1);

        write(
            &root.join("test/stations/bad.ron"),
            r#"(kind: "station_archetype", id: "test.station.bad", name: "Bad",
                produces: [(good: "test.good.missing", rate: 5.0)],
                consumes: [(good: "test.good.ore", rate: 0.0), (good: "test.good.ore", rate: 1.0)])"#,
        );
        write(
            &root.join("test/goods/free.ron"),
            r#"(kind: "good", id: "test.good.free", name: "Free", base_value: 0.0)"#,
        );
        let report = load_mods(&root);
        assert_eq!(report.errors.len(), 4, "{:#?}", report.errors);
    }

    #[test]
    fn system_gen_orbits_must_not_be_able_to_overlap() {
        let root = scratch_dir("system-gen");
        write_test_mod(&root, "test", "");
        let def = |ratio: &str| {
            format!(
                r#"(kind: "system_gen", id: "test.system_gen.x", name: "X",
                star_names: ["A"],
                star_classes: [(id: "g", name: "G", weight: 1.0, color: [255, 255, 255], radius: 30.0, frost_line: 1000.0, habitable_zone: [400.0, 800.0])],
                planet_count: [3, 5], belt_chance: 0.2, moon_chance: 0.5, max_moons: 2,
                inner_orbit: 200.0, orbit_ratio: {ratio}, max_eccentricity: 0.12,
                inner_period_days: 20.0, satellite_period_days: 0.5, moon_zone_fraction: 0.12,
                rocky_radius: [5.0, 9.0], giant_radius: [14.0, 22.0], station_count: [4, 6],
                edge_factor: [2.0, 3.0], darkening_fraction: 0.5)"#
            )
        };
        write(&root.join("test/systems/x.ron"), &def("[1.45, 1.9]"));
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        assert!(report.db.system_gen().is_some());

        write(&root.join("test/systems/x.ron"), &def("[1.2, 1.9]"));
        let report = load_mods(&root);
        assert_eq!(report.errors.len(), 1, "{:#?}", report.errors);
    }

    #[test]
    fn belt_ores_must_be_known_raw_goods_with_a_sound_richness() {
        let root = scratch_dir("belt-ores");
        write_test_mod(&root, "test", "");
        write(
            &root.join("test/goods/ore.ron"),
            r#"(kind: "good", id: "test.good.ore", name: "Ore", base_value: 10.0, tags: ["raw"])"#,
        );
        write(
            &root.join("test/goods/gear.ron"),
            r#"(kind: "good", id: "test.good.gear", name: "Gear", base_value: 10.0)"#,
        );
        let def = |belts: &str| {
            format!(
                r#"(kind: "system_gen", id: "test.system_gen.x", name: "X",
                star_names: ["A"],
                star_classes: [(id: "g", name: "G", weight: 1.0, color: [255, 255, 255], radius: 30.0, frost_line: 1000.0, habitable_zone: [400.0, 800.0])],
                planet_count: [3, 5], belt_chance: 0.2, moon_chance: 0.5, max_moons: 2,
                inner_orbit: 200.0, orbit_ratio: [1.45, 1.9], max_eccentricity: 0.12,
                inner_period_days: 20.0, satellite_period_days: 0.5, moon_zone_fraction: 0.12,
                rocky_radius: [5.0, 9.0], giant_radius: [14.0, 22.0], station_count: [4, 6],
                edge_factor: [2.0, 3.0], darkening_fraction: 0.5, {belts})"#
            )
        };
        let errors = |belts: &str| {
            write(&root.join("test/systems/x.ron"), &def(belts));
            load_mods(&root).errors.len()
        };
        assert_eq!(
            errors(r#"belt_ores: [(good: "test.good.ore", weight: 1.0)]"#),
            0
        );
        assert_eq!(
            errors(r#"belt_ores: [(good: "test.good.gear", weight: 1.0)]"#),
            1,
            "not raw"
        );
        assert_eq!(
            errors(r#"belt_ores: [(good: "test.good.nope", weight: 1.0)]"#),
            1,
            "unknown"
        );
        assert_eq!(
            errors(r#"belt_ores: [(good: "test.good.ore", weight: 0.0)]"#),
            1,
            "weight"
        );
        assert_eq!(errors("belt_richness: [2.0, 1.0]"), 1, "unordered richness");
    }

    #[test]
    fn hazards_protection_and_coronas_must_be_sound() {
        let root = scratch_dir("hazards");
        write_test_mod(&root, "test", "");
        let hazard = |effect: &str| {
            format!(r#"(kind: "hazard", id: "test.hazard.heat", name: "Heat", effect: ({effect}))"#)
        };
        let hazard_errors = |effect: &str| {
            write(&root.join("test/hazards/heat.ron"), &hazard(effect));
            load_mods(&root).errors.len()
        };
        assert_eq!(
            hazard_errors(r#"type: "damage", structure_fraction_per_day: 0.2"#),
            0
        );
        assert_eq!(
            hazard_errors(r#"type: "damage", structure_fraction_per_day: 0.0"#),
            1
        );
        assert_eq!(hazard_errors(r#"type: "slow", factor: 0.5"#), 0);
        assert_eq!(hazard_errors(r#"type: "slow", factor: 1.5"#), 1);

        write(
            &root.join("test/hazards/heat.ron"),
            &hazard(r#"type: "slow", factor: 0.5"#),
        );
        let shield = |hazard: &str, reduction: &str| {
            write(
                &root.join("test/modules/shield.ron"),
                &format!(
                    r#"(kind: "module", id: "test.module.shield", name: "Shield", size: small,
                    mass: 1.0, health: 10.0, grid_dependence: 0.0,
                    effect: (type: "utility", effect: (type: "hazard_protection", hazard: {hazard}, reduction: {reduction})))"#
                ),
            );
            load_mods(&root).errors.len()
        };
        assert_eq!(shield(r#"Some("test.hazard.heat")"#, "0.5"), 0);
        assert_eq!(shield("None", "1.0"), 0, "a general, total protection");
        assert_eq!(
            shield(r#"Some("test.hazard.nope")"#, "0.5"),
            1,
            "unknown hazard"
        );
        assert_eq!(shield("None", "0.0"), 1, "does nothing");
        assert_eq!(shield("None", "1.5"), 1, "more than all of it");

        std::fs::remove_file(root.join("test/modules/shield.ron")).unwrap();
        let class = |corona: &str| {
            write(
                &root.join("test/systems/x.ron"),
                &format!(
                    r#"(kind: "system_gen", id: "test.system_gen.x", name: "X",
                    star_names: ["A"],
                    star_classes: [(id: "g", name: "G", weight: 1.0, color: [255, 255, 255], radius: 30.0, frost_line: 1000.0, habitable_zone: [400.0, 800.0], {corona})],
                    planet_count: [3, 5], belt_chance: 0.2, moon_chance: 0.5, max_moons: 2,
                    inner_orbit: 200.0, orbit_ratio: [1.45, 1.9], max_eccentricity: 0.12,
                    inner_period_days: 20.0, satellite_period_days: 0.5, moon_zone_fraction: 0.12,
                    rocky_radius: [5.0, 9.0], giant_radius: [14.0, 22.0], station_count: [4, 6],
                    edge_factor: [2.0, 3.0], darkening_fraction: 0.5)"#
                ),
            );
            load_mods(&root).errors.len()
        };
        assert_eq!(
            class(r#"corona: Some((hazard: "test.hazard.heat", radius: 80.0))"#),
            0
        );
        assert_eq!(
            class(r#"corona: Some((hazard: "test.hazard.nope", radius: 80.0))"#),
            1
        );
        assert_eq!(
            class(r#"corona: Some((hazard: "test.hazard.heat", radius: 170.0))"#),
            1,
            "reaches the nearest planet"
        );
        assert_eq!(
            class(r#"corona: Some((hazard: "test.hazard.heat", radius: 10.0))"#),
            1,
            "inside the star"
        );
    }

    #[test]
    fn the_fingerprint_follows_the_content() {
        let root = scratch_dir("fingerprint");
        write_test_mod(&root, "test", "");
        let first = load_mods(&root).db.fingerprint();
        assert_eq!(
            load_mods(&root).db.fingerprint(),
            first,
            "same files, same hash"
        );

        write(
            &root.join("test/weapons/pulse.ron"),
            &WEAPON.replace("6.0", "7.0"),
        );
        let changed = load_mods(&root).db.fingerprint();
        assert_ne!(changed, first, "an edited file changes it");

        write(
            &root.join("test/weapons/extra.ron"),
            &WEAPON.replace("pulse", "extra"),
        );
        assert_ne!(
            load_mods(&root).db.fingerprint(),
            changed,
            "so does a new file"
        );
    }

    #[test]
    fn loads_a_valid_mod() {
        let root = scratch_dir("valid");
        write_test_mod(&root, "test", "");

        let report = load_mods(&root);
        assert!(
            report.errors.is_empty(),
            "unexpected errors: {:#?}",
            report.errors
        );
        assert_eq!(report.db.ships().count(), 1);
        assert_eq!(report.db.weapons().count(), 1);
        assert_eq!(report.db.modules().count(), 1);
        assert_eq!(report.db.scenarios().count(), 1);

        let scenario = report.db.default_scenario().expect("scenario");
        let build = report.db.build_ship(&scenario.player).expect("build");
        assert_eq!(
            build
                .fitted
                .iter()
                .filter(|fitted| fitted.weapon.is_some())
                .count(),
            1
        );
        assert_eq!(build.hull, 90.0);
        assert_eq!(build.ship.as_str(), "test.ship.kestrel");
    }

    #[test]
    fn a_bad_file_does_not_stop_the_others() {
        let root = scratch_dir("badfile");
        write_test_mod(&root, "test", "");
        write(&root.join("test/ships/broken.ron"), "(kind: \"ship\", id: ");

        let report = load_mods(&root);
        assert!(
            report
                .errors
                .iter()
                .any(|e| matches!(e, ContentError::Parse { .. }))
        );
        assert_eq!(report.db.ships().count(), 1);
    }

    #[test]
    fn mods_load_in_dependency_order_and_overrides_win() {
        let root = scratch_dir("order");
        write_test_mod(&root, "test", "");
        // A second mod that depends on test and replaces the weapon.
        write(
            &root.join("patch/mod.ron"),
            r#"(id: "patch", name: "Patch", version: "1.0.0", depends_on: ["test"])"#,
        );
        write(
            &root.join("patch/weapons/pulse.ron"),
            r#"(
                kind: "weapon", id: "test.weapon.pulse", name: "Pulse Mk2",
                class: energy, damage: 9.0, turn_rate: 2.0, cooldown: 0.1, projectile_speed: 900.0,
            )"#,
        );

        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        assert_eq!(
            report
                .mods
                .iter()
                .map(|m| m.id().as_str())
                .collect::<Vec<_>>(),
            vec!["test", "patch"]
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|w| matches!(w, ContentError::Override { .. })),
            "{:#?}",
            report.warnings
        );
        assert_eq!(
            report
                .db
                .weapon(&"test.weapon.pulse".parse().unwrap())
                .unwrap()
                .name,
            "Pulse Mk2"
        );
    }

    #[test]
    fn missing_dependencies_are_reported() {
        let root = scratch_dir("missing-dep");
        write(
            &root.join("lonely/mod.ron"),
            r#"(id: "lonely", name: "Lonely", version: "1.0.0", depends_on: ["nope"])"#,
        );
        let report = load_mods(&root);
        assert!(report.errors.iter().any(|e| matches!(
            e,
            ContentError::MissingDependency { missing, .. } if missing.as_str() == "nope"
        )));
    }

    #[test]
    fn dependency_cycles_are_reported() {
        let root = scratch_dir("cycle");
        write(
            &root.join("a/mod.ron"),
            r#"(id: "a", name: "A", version: "1", depends_on: ["b"])"#,
        );
        write(
            &root.join("b/mod.ron"),
            r#"(id: "b", name: "B", version: "1", depends_on: ["a"])"#,
        );
        let report = load_mods(&root);
        assert!(
            report
                .errors
                .iter()
                .any(|e| matches!(e, ContentError::DependencyCycle { .. }))
        );
    }

    #[test]
    fn dependencies_with_a_newer_api_are_rejected() {
        let root = scratch_dir("api");
        write(
            &root.join("future/mod.ron"),
            &format!(
                r#"(id: "future", name: "Future", version: "1", api_version: {})"#,
                CONTENT_API_VERSION + 1
            ),
        );
        let report = load_mods(&root);
        assert!(
            report
                .errors
                .iter()
                .any(|e| matches!(e, ContentError::ApiVersion { .. }))
        );
    }

    #[test]
    fn underscore_files_are_skipped() {
        let root = scratch_dir("disabled-content");
        write_test_mod(&root, "test", "");
        write(&root.join("test/ships/_wip.ron"), "not even valid ron");
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
    }

    #[test]
    fn mounting_respects_weapon_class() {
        let root = scratch_dir("tags");
        write(
            &root.join("test/mod.ron"),
            r#"(id: "test", name: "Test", version: "1.0.0")"#,
        );
        write(
            &root.join("test/ships/gunboat.ron"),
            r#"(
                kind: "ship", id: "test.ship.gunboat", name: "Gunboat",
                hull: 40.0, length: 12.0,
                handling: (linear_drag: 0.3, angular_drag: 0.5),
                mounts: [(id: "nose", size: small, kind: weapon, weapon_class: Some(energy))],
            )"#,
        );
        write(
            &root.join("test/weapons/gun.ron"),
            r#"(
                kind: "weapon", id: "test.weapon.gun", name: "Gun", class: ballistic,
                damage: 1.0, turn_rate: 2.0, cooldown: 0.1, projectile_speed: 100.0,
            )"#,
        );
        write(
            &root.join("test/weapons/beam.ron"),
            r#"(
                kind: "weapon", id: "test.weapon.beam", name: "Beam", class: energy,
                damage: 1.0, turn_rate: 2.0, cooldown: 0.1, projectile_speed: 100.0,
            )"#,
        );
        write(
            &root.join("test/modules/laser.ron"),
            r#"(
                kind: "module", id: "test.module.laser", name: "Laser",
                size: small, tags: ["laser"],
                effect: (type: "weapon", weapon: "test.weapon.beam"),
            )"#,
        );
        write(
            &root.join("test/modules/kinetic.ron"),
            r#"(
                kind: "module", id: "test.module.kinetic", name: "Slug",
                size: small, tags: ["kinetic"],
                effect: (type: "weapon", weapon: "test.weapon.gun"),
            )"#,
        );
        write(
            &root.join("test/scenarios/good.ron"),
            r#"(
                kind: "scenario", id: "test.scenario.good", name: "Good",
                player: (ship: "test.ship.gunboat", loadout: [(mount: "nose", module: "test.module.laser")]),
            )"#,
        );
        write(
            &root.join("test/scenarios/bad.ron"),
            r#"(
                kind: "scenario", id: "test.scenario.bad", name: "Bad",
                player: (ship: "test.ship.gunboat", loadout: [(mount: "nose", module: "test.module.kinetic")]),
            )"#,
        );

        let report = load_mods(&root);
        assert!(
            report.errors.iter().any(|error| matches!(
                error,
                ContentError::Invalid { message, .. } if message.contains("takes energy weapons")
            )),
            "{:#?}",
            report.errors
        );
        // The valid scenario still resolves.
        let good = report
            .db
            .scenario(&"test.scenario.good".parse().unwrap())
            .unwrap();
        assert!(report.db.build_ship(&good.player).is_ok());
    }

    #[test]
    fn a_ship_with_a_bad_fitting_is_reported() {
        let root = scratch_dir("bad-fitting");
        write_test_mod(&root, "test", "");
        write(
            &root.join("test/scenarios/bad.ron"),
            r#"(
                kind: "scenario", id: "test.scenario.bad", name: "Bad",
                player: (ship: "test.ship.kestrel", loadout: [(mount: "nose", module: "test.module.missing")]),
            )"#,
        );
        let report = load_mods(&root);
        assert!(
            report.errors.iter().any(|e| matches!(
                e,
                ContentError::Invalid { message, .. } if message.contains("test.module.missing")
            )),
            "{:#?}",
            report.errors
        );
    }

    #[test]
    fn a_mount_outside_the_armour_regions_is_reported() {
        let root = scratch_dir("mount-outside-hull");
        write_test_mod(&root, "test", "");
        write(
            &root.join("test/ships/kestrel.ron"),
            r#"(
                kind: "ship", id: "test.ship.kestrel", name: "Kestrel",
                hull: 90.0, length: 20.0,
                handling: (linear_drag: 0.3, angular_drag: 0.5),
                armor_regions: [(
                    id: "core", armor: 5.0, health: 50.0,
                    polygon: [(-10.0, -6.0), (10.0, -6.0), (10.0, 6.0), (-10.0, 6.0)],
                )],
                mounts: [
                    (id: "nose", offset: (10.0, 0.0), kind: weapon, size: small),
                    (id: "wing", offset: (0.0, 9.0), kind: weapon, size: small),
                ],
            )"#,
        );
        let report = load_mods(&root);
        let outside: Vec<&str> = report
            .errors
            .iter()
            .filter_map(|error| match error {
                ContentError::Invalid { message, .. }
                    if message.contains("outside every armour region") =>
                {
                    Some(message.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(outside.len(), 1, "{:#?}", report.errors);
        assert!(
            outside[0].contains("`wing`"),
            "the mount on the border is fine"
        );
    }

    #[test]
    fn plating_goes_to_its_mount_region_unless_it_is_restricted() {
        use crate::defs::ShipSpawn;
        use crate::registry::BuildError;

        let root = scratch_dir("plating-regions");
        write_test_mod(&root, "test", "");
        write(
            &root.join("test/ships/kestrel.ron"),
            r#"(
                kind: "ship", id: "test.ship.kestrel", name: "Kestrel",
                hull: 90.0, length: 20.0,
                handling: (linear_drag: 0.3, angular_drag: 0.5),
                armor_regions: [
                    (id: "nose", armor: 5.0, health: 50.0,
                     polygon: [(0.0, -6.0), (10.0, -6.0), (10.0, 6.0), (0.0, 6.0)]),
                    (id: "core", armor: 5.0, health: 50.0,
                     polygon: [(-10.0, -6.0), (0.0, -6.0), (0.0, 6.0), (-10.0, 6.0)]),
                ],
                mounts: [
                    (id: "nose", offset: (10.0, 0.0), kind: weapon, size: small),
                    (id: "plating_nose", offset: (5.0, 0.0), kind: armor, size: small, armor_region: "nose"),
                    (id: "plating_core", offset: (-5.0, 0.0), kind: armor, size: small, armor_region: "core"),
                ],
            )"#,
        );
        write(
            &root.join("test/modules/plate.ron"),
            r#"(
                kind: "module", id: "test.module.plate", name: "Plate", size: small,
                effect: (type: "armor", armor_bonus: 2.0, health_bonus: 10.0),
            )"#,
        );
        write(
            &root.join("test/modules/core_plate.ron"),
            r#"(
                kind: "module", id: "test.module.core_plate", name: "Core Plate", size: small,
                effect: (type: "armor", region: "core", armor_bonus: 4.0, health_bonus: 20.0),
            )"#,
        );
        let report = load_mods(&root);
        assert!(report.errors.is_empty(), "{:#?}", report.errors);
        let spawn = |mount: &str, module: &str| -> ShipSpawn {
            ron::from_str(&format!(
                r#"(ship: "test.ship.kestrel", loadout: [(mount: "{mount}", module: "{module}")])"#
            ))
            .unwrap()
        };
        let armour = |spawn: &ShipSpawn, id: &str| {
            let build = report.db.build_ship(spawn).unwrap();
            let region = build.armor_regions.iter().find(|r| r.id == id).unwrap();
            (region.armor, region.health)
        };

        let nose = spawn("plating_nose", "test.module.plate");
        assert_eq!(armour(&nose, "nose"), (7.0, 60.0));
        assert_eq!(armour(&nose, "core"), (5.0, 50.0));
        let core = spawn("plating_core", "test.module.core_plate");
        assert_eq!(armour(&core, "core"), (9.0, 70.0));
        assert!(matches!(
            report
                .db
                .build_ship(&spawn("plating_nose", "test.module.core_plate")),
            Err(BuildError::ArmorRegionMismatch { .. })
        ));
    }
}
