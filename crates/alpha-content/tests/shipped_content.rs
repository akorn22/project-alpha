//! Regression test for the content that ships with the game.
//!
//! This is the test that catches "I renamed a mount and forgot a loadout", the
//! most common data bug in a project like this. It runs in CI and needs no
//! display, GPU or Bevy.

use alpha_content::load_mods;
use std::path::Path;

fn mods_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../alpha-game/assets/mods")
}

#[test]
fn shipped_mods_load_without_errors() {
    let report = load_mods(&mods_root());
    assert!(
        report.errors.is_empty(),
        "shipped content has errors:\n{:#?}",
        report.errors
    );
    assert!(
        report
            .db
            .scenario(&"base.scenario.skirmish".parse().unwrap())
            .is_some()
    );
    assert!(
        report
            .db
            .ship(&"base.ship.kestrel".parse().unwrap())
            .is_some()
    );
    // The example mod's premade fit loads and validates with the rest.
    assert!(report.db.prefits().count() >= 1);
    // The base content must stay playable without the example mod.
    assert!(report.db.stats().ships >= 3);
    assert!(report.db.stats().weapons >= 2);
}

#[test]
fn every_shipped_scenario_resolves() {
    let report = load_mods(&mods_root());
    for scenario in report.db.scenarios() {
        report
            .db
            .build_ship(&scenario.player)
            .unwrap_or_else(|error| panic!("{} player: {error}", scenario.id));
        for (index, ally) in scenario.allies.iter().enumerate() {
            report
                .db
                .build_ship(ally)
                .unwrap_or_else(|error| panic!("{} ally #{index}: {error}", scenario.id));
        }
        for (index, hostile) in scenario.hostiles.iter().enumerate() {
            report
                .db
                .build_ship(hostile)
                .unwrap_or_else(|error| panic!("{} hostile #{index}: {error}", scenario.id));
        }
    }
    // Both the base and the example scenario are in the set.
    assert!(report.db.stats().scenarios >= 2);
}

#[test]
fn the_default_scenario_has_wingmen() {
    let report = load_mods(&mods_root());
    let scenario = report.db.default_scenario().expect("a default scenario");
    assert!(
        !scenario.allies.is_empty(),
        "the base skirmish should demonstrate fleet orders with at least one ally"
    );
}

#[test]
fn the_default_scenario_is_base_content() {
    let report = load_mods(&mods_root());
    let scenario = report.db.default_scenario().expect("a default scenario");
    assert_eq!(scenario.id.as_str(), "base.scenario.skirmish");
}

#[test]
fn base_hulls_have_regional_armour_and_plating_reinforces_it() {
    let report = load_mods(&mods_root());
    let scenario = report.db.default_scenario().expect("a default scenario");
    let hull = report
        .db
        .ship(&scenario.player.ship)
        .expect("the player hull exists");
    assert!(
        hull.armor_regions.len() >= 3,
        "base hulls should have several armour regions"
    );
    let build = report
        .db
        .build_ship(&scenario.player)
        .expect("the Kestrel builds");
    assert_eq!(build.armor_regions.len(), hull.armor_regions.len());
    let base_core = hull
        .armor_regions
        .iter()
        .find(|region| region.id == "core")
        .expect("the Kestrel has a core region");
    let fitted_core = build
        .armor_regions
        .iter()
        .find(|region| region.id == "core")
        .expect("the core region survives fitting");
    assert!(
        fitted_core.armor > base_core.armor && fitted_core.health > base_core.health,
        "light plating should reinforce the core region"
    );
}

#[test]
fn base_content_has_a_combat_ruleset() {
    let report = load_mods(&mods_root());
    let combat = report.db.combat().expect("base combat rules exist");
    assert_eq!(combat.id.as_str(), "base.combat.default");
    assert_eq!(combat.damage_types.kinetic.structure_damage, 1.75);
    assert_eq!(combat.damage_types.thermal.armor_resistance, 0.7);
    assert!(
        combat.damage_types.ion.overflow_factor > combat.damage_types.kinetic.overflow_factor,
        "ion breaches shields harder"
    );
    assert!(combat.damage_types.ion.hull_share < combat.damage_types.kinetic.hull_share);
    assert!(combat.beam_pulse_interval > 0.0);
}

#[test]
fn slugs_pierce_armour_better_than_rounds_and_blasts_worse() {
    let report = load_mods(&mods_root());
    let penetration = |id: &str| {
        let weapon = report
            .db
            .weapon(&id.parse().unwrap())
            .expect("weapon exists");
        // A weapon without a projectile block is a plain round.
        weapon.projectile.as_ref().map_or((1.0, 0.5), |projectile| {
            (projectile.penetration, projectile.blast_penetration)
        })
    };
    assert!(penetration("base.weapon.spinal_mass_driver").0 > penetration("base.weapon.coilgun").0);
    assert!(penetration("base.weapon.coilgun").0 > penetration("base.weapon.autocannon").0);
    let (direct, blast) = penetration("base.weapon.torpedo_tube");
    assert!(blast < direct, "fragments penetrate worse than the warhead");
}

#[test]
fn shipped_weapons_declare_their_damage_type() {
    use alpha_content::defs::DamageType;

    let report = load_mods(&mods_root());
    let pulse = report
        .db
        .weapon(&"base.weapon.pulse_laser".parse().unwrap())
        .expect("pulse laser exists");
    let autocannon = report
        .db
        .weapon(&"base.weapon.autocannon".parse().unwrap())
        .expect("autocannon exists");
    assert_eq!(pulse.damage_type, DamageType::Thermal);
    assert_eq!(autocannon.damage_type, DamageType::Kinetic);
}

#[test]
fn turret_and_hardpoint_mounts_do_not_limit_weapon_fitting() {
    let report = load_mods(&mods_root());
    let kestrel = "base.ship.kestrel".parse().unwrap();
    let pulse = "base.module.pulse_laser".parse().unwrap();
    let coilgun = "base.module.coilgun".parse().unwrap();
    let beam = "base.module.beam_lance".parse().unwrap();
    let pd = "base.module.point_defence".parse().unwrap();

    assert!(
        report
            .db
            .check_fitting(&kestrel, "left_wing", &pulse)
            .is_ok(),
        "the pulse laser fits a turret"
    );
    assert!(
        report.db.check_fitting(&kestrel, "nose", &coilgun).is_ok(),
        "the coilgun fits the nose hardpoint"
    );
    assert!(
        report
            .db
            .check_fitting(&kestrel, "left_wing", &beam)
            .is_ok(),
        "a previously hardpoint-only weapon may still be fitted to a turret"
    );
    assert!(
        report.db.check_fitting(&kestrel, "nose", &pd).is_ok(),
        "a turret weapon may still be fitted to a hardpoint"
    );
}

#[test]
fn guided_and_point_defence_weapons_have_the_expected_data() {
    let report = load_mods(&mods_root());
    let seeker = report
        .db
        .weapon(&"base.weapon.seeker_missile".parse().unwrap())
        .expect("seeker exists");
    assert!(
        seeker
            .projectile
            .as_ref()
            .and_then(|projectile| projectile.guidance.as_ref())
            .is_some()
    );
    let pd = report
        .db
        .weapon(&"base.weapon.point_defence".parse().unwrap())
        .expect("point defence exists");
    assert!(
        pd.projectile
            .as_ref()
            .is_some_and(|projectile| projectile.anti_projectile)
    );
}

#[test]
fn the_default_player_has_power_and_shields() {
    let report = load_mods(&mods_root());
    let scenario = report.db.default_scenario().expect("a default scenario");
    let build = report
        .db
        .build_ship(&scenario.player)
        .expect("the Kestrel builds");

    assert!(
        build.reactor_output > 0.0,
        "the player should have a reactor"
    );
    assert!(
        build.battery_capacity > 0.0,
        "the player should have a battery"
    );
    assert!(build.shield > 0.0, "the player should have a shield");
    assert!(
        build.shield_upkeep > 0.0 || build.shield_regen_cost > 0.0,
        "shields should draw energy"
    );
    let kestrel = "base.ship.kestrel".parse().unwrap();
    assert!(
        report
            .db
            .check_fitting(
                &kestrel,
                "battery",
                &"base.module.battery_bank".parse().unwrap()
            )
            .is_ok()
    );
}

#[test]
fn the_remaining_weapon_families_are_shipped() {
    let report = load_mods(&mods_root());
    for id in [
        "base.weapon.spinal_mass_driver",
        "base.weapon.plasma_projector",
        "base.weapon.ion_disruptor",
        "base.weapon.torpedo_tube",
        "base.weapon.point_defence_laser",
    ] {
        assert!(
            report.db.weapon(&id.parse().unwrap()).is_some(),
            "missing weapon family {id}"
        );
    }
    let pd_laser = report
        .db
        .weapon(&"base.weapon.point_defence_laser".parse().unwrap())
        .expect("hitscan PD exists");
    let projectile = pd_laser.projectile.as_ref().expect("PD projectile");
    assert!(projectile.anti_projectile);
    assert_eq!(
        projectile.kind,
        alpha_content::defs::ProjectileKind::Hitscan
    );
}

#[test]
fn the_balance_scenarios_fit_their_mechanics() {
    let report = load_mods(&mods_root());
    let storm = report
        .db
        .scenario(&"base.scenario.storm_duel".parse().unwrap())
        .expect("storm duel exists");
    assert!(
        storm
            .player
            .loadout
            .iter()
            .any(|fitting| fitting.module.as_str() == "base.module.ion_disruptor")
    );
    report.db.build_ship(&storm.player).unwrap();

    let torpedo = report
        .db
        .scenario(&"base.scenario.torpedo_run".parse().unwrap())
        .expect("torpedo run exists");
    assert!(
        torpedo
            .player
            .loadout
            .iter()
            .any(|fitting| fitting.module.as_str() == "base.module.torpedo_tube")
    );
    assert!(
        torpedo
            .player
            .loadout
            .iter()
            .any(|fitting| fitting.module.as_str() == "base.module.point_defence_laser")
    );
    report.db.build_ship(&torpedo.player).unwrap();
}

#[test]
fn base_ships_are_built_from_engines_and_inertia() {
    use alpha_content::defs::ModuleKind;

    let report = load_mods(&mods_root());
    let scenario = report.db.default_scenario().expect("a default scenario");
    let build = report
        .db
        .build_ship(&scenario.player)
        .expect("the Kestrel builds");

    assert!(
        build.inertia > 0.0,
        "inertia should be derived from the hull"
    );
    assert!(
        build.mass > 45.0,
        "fitted modules should add mass, got {}",
        build.mass
    );
    let engines = build
        .fitted
        .iter()
        .filter(|fitted| matches!(fitted.module.effect, ModuleKind::Thruster { .. }))
        .count();
    assert!(engines >= 8, "expected a full thruster fit, got {engines}");
    assert!(
        build
            .fitted
            .iter()
            .filter(|fitted| fitted.weapon.is_some())
            .count()
            >= 3
    );
}

#[test]
fn plating_reinforces_the_region_of_its_mount() {
    use alpha_content::defs::MountFitting;

    let report = load_mods(&mods_root());
    let db = &report.db;
    let scenario = db.default_scenario().expect("a default scenario");
    let region = |spawn: &alpha_content::defs::ShipSpawn, id: &str| {
        let build = db.build_ship(spawn).expect("the loadout builds");
        let region = build
            .armor_regions
            .iter()
            .find(|region| region.id == id)
            .expect("the region exists")
            .clone();
        (region.armor, region.health)
    };
    let fit = |mount: &str, module: &str| MountFitting {
        mount: mount.to_owned(),
        module: module.parse().unwrap(),
        group: None,
        autofire: None,
    };

    let base = scenario.player.clone();
    let (nose_armor, nose_health) = region(&base, "nose");
    let (rear_armor, rear_health) = region(&base, "rear");
    let core_before = region(&base, "core");

    let mut plated = base.clone();
    plated
        .loadout
        .retain(|fitting| !fitting.mount.starts_with("plating_"));
    plated
        .loadout
        .push(fit("plating_nose", "base.module.composite_plating"));
    plated
        .loadout
        .push(fit("plating_rear", "base.module.light_plating"));
    assert_eq!(
        region(&plated, "nose"),
        (nose_armor + 6.0, nose_health + 60.0)
    );
    assert_eq!(
        region(&plated, "rear"),
        (rear_armor + 3.0, rear_health + 135.0)
    );
    assert_eq!(
        region(&plated, "core"),
        core_before,
        "other regions are untouched"
    );
}

#[test]
fn bombs_are_slow_rockets_that_keep_the_bombers_velocity() {
    use alpha_content::defs::ProjectileKind;

    let report = load_mods(&mods_root());
    for id in ["base.weapon.gravity_bomb", "base.weapon.cluster_bomb"] {
        let bomb = report
            .db
            .weapon(&id.parse().unwrap())
            .unwrap_or_else(|| panic!("{id} exists"));
        let projectile = bomb.projectile.as_ref().expect("bombs have a projectile");
        assert_eq!(projectile.kind, ProjectileKind::Rocket);
        assert!(projectile.thrust.is_none(), "{id} has no motor");
        assert!(projectile.guidance.is_none(), "{id} is unguided");
        assert!(
            projectile.speed.unwrap() <= 40.0,
            "{id} is dropped, not fired"
        );
        assert!(projectile.blast_radius.unwrap() >= 40.0);
        assert!(projectile.health.is_some(), "{id} can be shot down");
    }
}

#[test]
fn big_hulls_have_big_system_slots_and_the_fit_rule_is_size_and_class() {
    let report = load_mods(&mods_root());
    let db = &report.db;
    let fits = |ship: &str, mount: &str, module: &str| {
        db.check_fitting(
            &format!("base.ship.{ship}").parse().unwrap(),
            mount,
            &format!("base.module.{module}").parse().unwrap(),
        )
    };
    // A cruiser's shield slot takes the projector; a corvette's does not.
    assert!(fits("bastion", "shield_fore", "shield_projector").is_ok());
    assert!(fits("bastion", "shield_fore", "shield_cell").is_ok());
    assert!(fits("mauler", "shield", "shield_projector").is_err());
    // Any system module goes in any system slot of enough size.
    assert!(fits("bastion", "reactor_port", "shield_generator").is_ok());
    // A thruster slot takes any thruster that is small enough, whatever its job.
    assert!(fits("kestrel", "turn_left", "rcs_jet").is_ok());
    assert!(fits("kestrel", "turn_left", "thruster").is_err());
    // A classed weapon slot rejects other classes.
    assert!(fits("hornet", "bomb_center", "gravity_bomb").is_ok());
    assert!(fits("hornet", "bomb_center", "pulse_laser").is_err());
}

#[test]
fn campaign_content_is_self_consistent() {
    let report = load_mods(&mods_root());
    let db = &report.db;
    assert!(db.stats().goods >= 5);
    assert!(db.station_archetypes().any(|station| station.shipyard));
    // Every consumed good has a producer somewhere, and vice versa, so no
    // station is built on a good that cannot exist.
    for archetype in db.station_archetypes() {
        for flow in &archetype.consumes {
            assert!(
                db.station_archetypes()
                    .any(|other| other.produces.iter().any(|made| made.good == flow.good)),
                "{} consumes {} but nothing produces it",
                archetype.id,
                flow.good
            );
        }
    }
}

#[test]
fn every_base_item_can_be_built_somewhere() {
    use alpha_content::defs::Ingredient;
    let report = load_mods(&mods_root());
    let db = &report.db;
    let base = |id: &str| id.starts_with("base.");
    let mut recipes = Vec::new();
    for module in db.modules().filter(|m| base(m.id.as_str())) {
        recipes.push((module.id.to_string(), &module.recipe, module.tier));
    }
    for ship in db.ships().filter(|s| base(s.id.as_str())) {
        recipes.push((ship.id.to_string(), &ship.recipe, ship.tier));
    }
    for (id, recipe, tier) in recipes {
        assert!(!recipe.is_empty(), "{id} has no recipe");
        assert!(tier <= 2);
        for ingredient in recipe {
            // Some archetype must make the good, or a good of the family at
            // that grade, or the item could never be built.
            let makes = |good: &alpha_content::prelude::GoodId| {
                db.station_archetypes()
                    .any(|a| a.produces.iter().any(|flow| &flow.good == good))
            };
            let possible = match ingredient {
                Ingredient::Good { good, .. } => makes(good),
                Ingredient::Family {
                    family, min_grade, ..
                } => db.goods().any(|good| {
                    good.family.as_deref() == Some(family)
                        && good.grade >= *min_grade
                        && makes(&good.id)
                }),
            };
            assert!(possible, "{id}: nothing makes {ingredient:?}");
        }
    }
    // Cargo: the hull has some, the holds add some, and the tender is a hauler.
    let tender = db.ship(&"base.ship.tender".parse().unwrap()).unwrap();
    assert!(tender.cargo >= 40.0);
    assert!(
        db.module(&"base.module.cargo_hold_large".parse().unwrap())
            .is_some()
    );
}

#[test]
fn cargo_holds_add_to_the_hulls_own_cargo() {
    use alpha_content::defs::{MountFitting, ShipSpawn};
    let report = load_mods(&mods_root());
    let db = &report.db;
    let spawn = |holds: usize| ShipSpawn {
        ship: "base.ship.tender".parse().unwrap(),
        name: None,
        loadout: (1..=holds)
            .map(|index| MountFitting {
                mount: format!("support_{index}"),
                module: "base.module.cargo_hold_small".parse().unwrap(),
                group: None,
                autofire: None,
            })
            .collect(),
        position: glam::Vec2::ZERO,
        heading: 0.0,
        faction: None,
        ai: None,
        group_settings: Vec::new(),
        condition: None,
    };
    let bare = db.build_ship(&spawn(0)).unwrap().cargo;
    let loaded = db.build_ship(&spawn(3)).unwrap().cargo;
    assert!((bare - 40.0).abs() < 1e-3, "bare tender carries {bare}");
    assert!(
        (loaded - bare - 60.0).abs() < 1e-3,
        "three small holds add 60, got {}",
        loaded - bare
    );
}

#[test]
fn every_fleet_role_has_a_template() {
    use alpha_content::defs::FleetRole;
    let report = load_mods(&mods_root());
    let db = &report.db;
    for role in [FleetRole::Trader, FleetRole::Patrol, FleetRole::Pirate] {
        assert!(
            db.fleet_templates().any(|template| template.role == role),
            "no template for {role:?}"
        );
    }
    // Pirates belong to a hostile faction, so the player is not welcome with them.
    for template in db.fleet_templates().filter(|t| t.role == FleetRole::Pirate) {
        let faction = template.ships[0]
            .faction
            .as_ref()
            .expect("pirates name a faction");
        assert_eq!(
            db.faction(faction).unwrap().relation,
            alpha_content::defs::Relation::Hostile
        );
    }
}
