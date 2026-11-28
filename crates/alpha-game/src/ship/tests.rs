//! Tests for the ship module: hull damage, module damage and repair, build
//! conversion and spawn behaviour.

use super::build::{ai_params_for_build, build_systems};
use super::*;
use alpha_content::defs::{ModuleKind, ShipSpawn};
use alpha_sim::collision::HullShape;
use alpha_sim::damage::{ArmorRegion, ShipHealth, Structure};
use bevy::mesh::Indices;

use alpha_content::defs::{MountKind, MountSize};
use alpha_content::id::ModuleId;

/// A square hull of half-size `half`, for tests.
pub(crate) fn square_hull(half: f32) -> HullShape {
    HullShape::new(vec![vec![
        Vec2::new(-half, -half),
        Vec2::new(half, -half),
        Vec2::new(half, half),
        Vec2::new(-half, half),
    ]])
}

pub(crate) fn module(name: &str, offset: Vec2, health: f32) -> ModuleRuntime {
    ModuleRuntime {
        mount: MountDef {
            id: name.into(),
            offset,
            angle: 0.0,
            size: MountSize::Small,
            kind: MountKind::System,
            weapon_class: None,
            armor_region: None,
            mount_type: alpha_content::defs::MountType::Hardpoint,
            arc: None,
            tracking_mult: None,
            damage_mult: None,
            blind: Vec::new(),
        },
        module: ModuleDef {
            id: ModuleId::new(format!("test.module.{name}")).unwrap(),
            name: name.into(),
            short_name: None,
            description: String::new(),
            size: MountSize::Small,
            mass: 1.0,
            health,
            tags: Vec::new(),
            grid_dependence: None,
            recipe: Vec::new(),
            tier: 0,
            effect: ModuleKind::Utility {
                effect: alpha_content::defs::UtilityEffect::SurgeProtector { timeout_mult: 1.0 },
            },
        },
        health,
        max_health: health,
        operational: true,
        disrupted: 0.0,
        grid_dependence: 0.0,
        thruster: None,
        weapon: None,
    }
}

/// Hits a fresh, unshielded ship takes at `point` before its first module
/// goes offline, and before the hull dies.
fn hits_until_module_off_and_dead(spawn: &ShipSpawn, point: Vec2, damage: f32) -> (usize, usize) {
    use alpha_content::load_mods;
    use alpha_sim::damage::{DamageRules, DamageType};
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
    let report = load_mods(&root);
    let build = report.db.build_ship(spawn).expect("ship builds");
    let hull = report.db.ship(&spawn.ship).expect("hull");
    let radius = HullShape::new(hull_polygons(hull)).bound();
    let rules = DamageRules::default();
    let (_, mut systems) = build_systems(&build, true);
    let mut health = Health::from_build(&build);
    health.shield = None;
    let total = systems.modules.len();
    let (mut first_off, mut hits) = (None, 0);
    while !health.is_destroyed() && hits < 5000 {
        hits += 1;
        // The shot travels towards the centre of the hull.
        let result =
            health.resolve_hit_along(point, -point, damage, DamageType::Kinetic, 1.0, &rules);
        let outcome = apply_internal_damage(
            &mut systems,
            &mut health,
            None,
            result.internal_point,
            result.internal_damage,
            radius * 0.4 * result.spread,
        );
        health.structure.damage(outcome.unabsorbed);
        if first_off.is_none() && systems.operational() < total {
            first_off = Some(hits);
        }
    }
    (first_off.unwrap_or(usize::MAX), hits)
}

#[test]
fn a_big_shot_through_the_bastions_bow_reaches_its_enclosed_sections() {
    use alpha_content::load_mods;
    use alpha_sim::damage::{DamageRules, DamageType};
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
    let report = load_mods(&root);
    let scenario = report
        .db
        .scenario(&"base.scenario.taskforce".parse().unwrap())
        .expect("taskforce");
    let build = report.db.build_ship(&scenario.player).expect("cruiser");
    let mut health = Health::from_build(&build);
    health.shield = None;
    let rules = DamageRules::default();
    let before: Vec<f32> = health.armor.iter().map(|region| region.health).collect();
    // A spinal slug straight down the keel, nose first.
    let nose = Vec2::new(105.0, 0.0);
    health.resolve_hit_along(nose, -Vec2::X, 95.0, DamageType::Kinetic, 1.0, &rules);
    let hurt = |id: &str| {
        let index = health
            .armor
            .iter()
            .position(|region| region.id == id)
            .unwrap();
        health.armor[index].health < before[index]
    };
    assert!(hurt("bow"), "the struck region");
    assert!(hurt("fore"), "the enclosed section behind it");
    assert!(hurt("core"), "and the one behind that");
    assert!(
        !hurt("port") && !hurt("starboard"),
        "the flanks are off the path"
    );

    // A small round from the same spot only scratches the bow plating.
    let mut health = Health::from_build(&build);
    health.shield = None;
    health.resolve_hit_along(nose, -Vec2::X, 8.0, DamageType::Kinetic, 1.0, &rules);
    let index = health
        .armor
        .iter()
        .position(|region| region.id == "core")
        .unwrap();
    assert!((health.armor[index].health - before[index]).abs() < 1e-3);
}

#[test]
fn modules_survive_a_decent_number_of_hits_before_the_hull_gives_out() {
    use alpha_content::load_mods;
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
    let report = load_mods(&root);
    let scenario = report
        .db
        .scenario(&"base.scenario.taskforce".parse().unwrap())
        .expect("taskforce");
    // Autocannon-sized rounds into the nose of the cruiser and a fighter.
    let (cruiser_off, cruiser_dead) =
        hits_until_module_off_and_dead(&scenario.player, Vec2::new(95.0, 0.0), 20.0);
    let (fighter_off, fighter_dead) =
        hits_until_module_off_and_dead(&scenario.allies[0], Vec2::new(23.0, 0.0), 20.0);
    assert!(
        cruiser_off >= 40,
        "cruiser module off after {cruiser_off} hits"
    );
    assert!(
        fighter_off >= 8,
        "fighter module off after {fighter_off} hits"
    );
    assert!(
        cruiser_off < cruiser_dead && fighter_off < fighter_dead,
        "modules still give out before the ship does"
    );
}

#[test]
fn ai_range_comes_from_the_fitted_weapons() {
    use alpha_content::load_mods;
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
    let report = load_mods(&root);
    let scenario = report
        .db
        .scenario(&"base.scenario.skirmish".parse().unwrap())
        .expect("base skirmish");
    let build = report
        .db
        .build_ship(&scenario.player)
        .expect("Kestrel builds");
    let params = ai_params_for_build(&build);
    assert!(
        (params.engage_range - 630.0).abs() < 1.0,
        "pulse laser range should drive engagement, got {}",
        params.engage_range
    );
    assert!(params.standoff < params.engage_range);
    assert!(params.projectile_speed > 0.0);
}

#[test]
fn the_hull_mesh_is_the_armour_regions() {
    use alpha_content::load_mods;
    use bevy::mesh::VertexAttributeValues;
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
    let report = load_mods(&root);
    let kestrel = report
        .db
        .ship(&"base.ship.kestrel".parse().unwrap())
        .expect("kestrel");
    let mesh = hull_mesh(kestrel);

    let triangles: usize = kestrel
        .armor_regions
        .iter()
        .map(|region| region.polygon.len() - 2)
        .sum();
    assert_eq!(mesh.indices().map(Indices::len), Some(triangles * 3));
    let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("hull mesh has positions");
    };
    let corners: Vec<Vec2> = kestrel
        .armor_regions
        .iter()
        .flat_map(|region| region.polygon.iter().copied())
        .collect();
    assert!(
        positions
            .iter()
            .all(|[x, y, _]| corners.contains(&Vec2::new(*x, *y)))
    );
}

#[test]
fn short_range_weapons_keep_the_standoff_inside_the_engage_range() {
    use alpha_content::load_mods;
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
    let report = load_mods(&root);
    let scenario = report
        .db
        .scenario(&"base.scenario.skirmish".parse().unwrap())
        .expect("base skirmish");
    let mut build = report
        .db
        .build_ship(&scenario.player)
        .expect("Kestrel builds");
    let index = build
        .fitted
        .iter()
        .position(|fitted| fitted.weapon.is_some())
        .expect("the Kestrel carries a weapon");
    let mut fitted = build.fitted.remove(index);
    let weapon = fitted.weapon.as_mut().expect("a fitted weapon");
    weapon.projectile = None;
    weapon.projectile_speed = 50.0;
    weapon.projectile_lifetime = 1.0;
    build.fitted.clear();
    build.fitted.push(fitted);

    let params = ai_params_for_build(&build);
    assert!((params.engage_range - 50.0).abs() < 1e-4);
    assert!(params.standoff <= params.engage_range);
}

#[test]
fn player_point_defence_groups_autofire_in_the_refit_and_at_spawn() {
    use crate::hangar::FleetRefit;
    use alpha_content::load_mods;
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
    let report = load_mods(&root);
    let scenario = report
        .db
        .scenario(&"base.scenario.torpedo_run".parse().unwrap())
        .expect("torpedo run");
    let refit = FleetRefit::from_scenario(&report.db, scenario);
    assert!(
        refit.group_autofire(&report.db, 2),
        "the player's point-defence group should report auto-fire on"
    );

    let build = report
        .db
        .build_ship(&scenario.player)
        .expect("the Mauler builds");
    let (_, systems) = build_systems(&build, true);
    assert_ne!(
        systems.autofire_groups & (1 << 1),
        0,
        "group 2 should launch with auto-fire on"
    );
}

#[test]
fn an_off_centre_impulse_pushes_and_spins() {
    let mut body = ShipBody {
        state: ShipState::default(),
        prev: ShipState::default(),
        params: FlightParams {
            mass: 10.0,
            inertia: 100.0,
            ..Default::default()
        },
        hull: crate::ship::tests::square_hull(10.0),
        control: ControlInput::default(),
    };
    body.apply_impulse(Vec2::new(0.0, 10.0), Vec2::new(10.0, 0.0), 60.0, 2.0);
    assert!((body.state.vel.x - 1.0).abs() < 1e-5);
    assert!(body.state.angular_vel < 0.0, "off-centre hit should spin");
}

#[test]
fn a_heavy_hit_is_capped_in_shove_and_spin() {
    let mut body = ShipBody {
        state: ShipState::default(),
        prev: ShipState::default(),
        params: FlightParams {
            mass: 10.0,
            inertia: 100.0,
            ..Default::default()
        },
        hull: crate::ship::tests::square_hull(10.0),
        control: ControlInput::default(),
    };
    // Uncapped this would be 500 u/s and -500 rad/s.
    body.apply_impulse(Vec2::new(0.0, 10.0), Vec2::new(5000.0, 0.0), 60.0, 2.0);
    assert!((body.state.vel.length() - 60.0).abs() < 1e-3);
    assert!(body.state.vel.x > 0.0, "the shove keeps its direction");
    assert!((body.state.angular_vel + 2.0).abs() < 1e-5);
}

#[test]
fn hit_spin_is_a_share_of_the_ships_own_turn_rate() {
    use alpha_sim::flight::Thruster;
    let mut params = FlightParams {
        inertia: 100.0,
        angular_drag: 0.5,
        thrusters: vec![Thruster::new(
            Vec2::new(0.0, 10.0),
            Vec2::new(-1.0, 0.0),
            50.0,
        )],
        ..Default::default()
    };
    params.allocate();
    // Torque 500 over inertia x drag 50: it holds 10 rad/s.
    assert!((params.turn_rate() - 10.0).abs() < 1e-4);
    let body = |params| ShipBody {
        state: ShipState::default(),
        prev: ShipState::default(),
        params,
        hull: crate::ship::tests::square_hull(10.0),
        control: ControlInput::default(),
    };
    assert!((body(params.clone()).hit_spin_cap(100.0, 0.3) - 3.0).abs() < 1e-4);
    assert!((body(params.clone()).hit_spin_cap(2.0, 0.3) - 2.0).abs() < 1e-4);
    // Without working turn thrusters a hit still spins the ship a little.
    params.thrusters[0].enabled = false;
    assert!((body(params).hit_spin_cap(2.0, 0.3) - 0.15).abs() < 1e-4);
}

#[test]
fn internal_damage_is_shared_with_the_nearest_module_taking_the_most() {
    let systems = ShipSystems {
        modules: vec![
            module("nose", Vec2::new(28.0, 0.0), 20.0),
            module("mid", Vec2::new(10.0, 0.0), 20.0),
            module("engine", Vec2::new(-24.0, 0.0), 20.0),
        ],
        ..ShipSystems::default()
    };
    let shares = systems.spread_damage(Vec2::new(24.0, 3.0), 10.0, 30.0);
    let total: f32 = shares.iter().map(|(_, damage)| damage).sum();
    assert!(
        (total - 10.0).abs() < 1e-4,
        "the shares add up to the damage"
    );
    let share = |index: usize| {
        shares
            .iter()
            .find(|(i, _)| *i == index)
            .map_or(0.0, |(_, damage)| *damage)
    };
    assert!(share(0) > share(1), "nearest takes the most");
    assert!(share(1) > 0.0, "a neighbour takes part");
    assert_eq!(share(2), 0.0, "a module out of reach is spared");
}

#[test]
fn a_distant_impact_still_lands_on_the_nearest_module() {
    let systems = ShipSystems {
        modules: vec![module("nose", Vec2::new(28.0, 0.0), 20.0)],
        ..ShipSystems::default()
    };
    let shares = systems.spread_damage(Vec2::new(0.0, 200.0), 5.0, 10.0);
    assert_eq!(shares.len(), 1);
    assert!((shares[0].1 - 5.0).abs() < 1e-4);
}

#[test]
fn armour_plating_is_not_a_target_for_internal_damage() {
    let mut systems = ShipSystems {
        modules: vec![
            module("plating", Vec2::new(0.0, 0.0), 80.0),
            module("weapon", Vec2::new(30.0, 0.0), 20.0),
        ],
        ..ShipSystems::default()
    };
    systems.modules[0].module.effect = ModuleKind::Armor {
        region: None,
        armor_bonus: 1.0,
        health_bonus: 1.0,
        structure_bonus: 0.0,
    };
    let shares = systems.spread_damage(Vec2::ZERO, 4.0, 50.0);
    assert_eq!(shares.len(), 1);
    assert_eq!(shares[0].0, 1);
}

#[test]
fn a_plate_on_a_region_mount_loses_its_bonus_when_disabled() {
    let mut health = Health(ShipHealth::new(
        Structure::new(100.0),
        vec![ArmorRegion::new(
            "core",
            vec![
                Vec2::new(-10.0, -10.0),
                Vec2::new(10.0, -10.0),
                Vec2::new(10.0, 10.0),
                Vec2::new(-10.0, 10.0),
            ],
            8.0,
            100.0,
        )],
    ));
    // The plate names no region; it reinforces its mount's.
    let mut module = module("plate", Vec2::ZERO, 1.0);
    module.module.effect = ModuleKind::Armor {
        region: None,
        armor_bonus: 3.0,
        health_bonus: 30.0,
        structure_bonus: 0.0,
    };
    module.mount.armor_region = Some("core".into());
    set_module_online(&mut health, None, &module, false);
    assert_eq!(health.armor[0].armor, 5.0);
    assert_eq!(health.armor[0].max_health, 70.0);
    assert!(health.armor[0].health <= 70.0);
}

#[test]
fn the_crew_does_not_repair_armour_plating() {
    let mut plate = module("plate", Vec2::ZERO, 10.0);
    plate.module.effect = ModuleKind::Armor {
        region: None,
        armor_bonus: 3.0,
        health_bonus: 30.0,
        structure_bonus: 0.0,
    };
    let mut systems = ShipSystems {
        modules: vec![plate, module("engine", Vec2::ZERO, 10.0)],
        ..ShipSystems::default()
    };
    systems.damage_module(0, 10.0);
    systems.damage_module(1, 4.0);

    for _ in 0..3000 {
        systems.repair(alpha_sim::FIXED_DT, 0.1, 0.5);
    }
    assert!(!systems.modules[0].operational, "plating stays offline");
    assert_eq!(systems.modules[0].health, 0.0);
    assert!((systems.modules[1].health - 10.0).abs() < 1e-4);
    assert_eq!(systems.repair_target, None);
}

#[test]
fn a_repaired_reactor_gives_its_output_back() {
    let mut reactor = module("reactor", Vec2::ZERO, 10.0);
    reactor.module.effect = ModuleKind::Reactor { power: 6.0 };
    let mut health = Health(ShipHealth::new(Structure::new(100.0), Vec::new()));
    let mut energy = EnergyState::new(10.0, 6.0, true);
    set_module_online(&mut health, Some(&mut energy), &reactor, false);
    assert!(energy.output.abs() < 1e-5);
    set_module_online(&mut health, Some(&mut energy), &reactor, true);
    assert!((energy.output - 6.0).abs() < 1e-5);
}

#[test]
fn the_crew_repairs_offline_modules_first_one_at_a_time() {
    let mut systems = ShipSystems {
        modules: vec![
            module("damaged", Vec2::ZERO, 10.0),
            module("first", Vec2::ZERO, 10.0),
            module("second", Vec2::ZERO, 10.0),
        ],
        ..ShipSystems::default()
    };
    systems.damage_module(0, 5.0);
    systems.damage_module(2, 10.0);
    systems.damage_module(1, 10.0);

    // 10% per second, online at half health: five seconds per module.
    let mut online = Vec::new();
    for _ in 0..600 {
        if let Some(index) = systems.repair(alpha_sim::FIXED_DT, 0.1, 0.5) {
            online.push((index, systems.modules[0].health));
        }
    }
    assert_eq!(online.len(), 2);
    assert_eq!(online[0].0, 1, "offline modules go in fitting order");
    assert_eq!(online[1].0, 2);
    assert!(
        (online[1].1 - 5.0).abs() < 1e-4,
        "the damaged working module waits until nothing is offline"
    );
    assert!(systems.modules[2].operational);
    assert!((systems.modules[2].health - 5.0).abs() < 0.1);

    // Then everything is patched up to full, one module at a time.
    for _ in 0..3000 {
        systems.repair(alpha_sim::FIXED_DT, 0.1, 0.5);
    }
    assert!(
        systems
            .modules
            .iter()
            .all(|module| (module.health - module.max_health).abs() < 1e-4)
    );
    assert_eq!(systems.repair_target, None);
}

#[test]
fn the_crew_finishes_the_offline_module_it_started() {
    let mut systems = ShipSystems {
        modules: vec![module("a", Vec2::ZERO, 10.0), module("b", Vec2::ZERO, 10.0)],
        ..ShipSystems::default()
    };
    systems.damage_module(1, 10.0);
    systems.repair(1.0, 0.1, 0.5);
    assert_eq!(systems.repair_target, Some(1));
    systems.damage_module(0, 10.0);
    systems.repair(1.0, 0.1, 0.5);
    assert_eq!(
        systems.repair_target,
        Some(1),
        "the crew finishes the offline module it started"
    );
}

#[test]
fn a_breach_times_out_modules_by_grid_dependence_without_hurting_them() {
    let mut systems = ShipSystems {
        modules: vec![
            module("beam", Vec2::new(10.0, 0.0), 20.0),
            module("cannon", Vec2::new(-10.0, 0.0), 20.0),
            module("reactor", Vec2::new(0.0, 10.0), 20.0),
        ],
        ..ShipSystems::default()
    };
    systems.modules[0].grid_dependence = 1.0;
    systems.modules[1].grid_dependence = 0.3;
    systems.modules[2].grid_dependence = 0.0;

    // A breach as big as the shield, 6 s for a fully grid-bound system.
    let affected = systems.disrupt_by_grid(1.0, 6.0);
    assert_eq!(
        affected,
        vec![0, 1],
        "the reactor does not depend on the grid"
    );
    assert!((systems.modules[0].disrupted - 6.0).abs() < 1e-5);
    assert!((systems.modules[1].disrupted - 1.8).abs() < 1e-5);
    assert_eq!(systems.modules[2].disrupted, 0.0);
    assert!(
        systems
            .modules
            .iter()
            .all(|module| (module.health - 20.0).abs() < 1e-5)
    );
    assert_eq!(systems.disrupted_names().len(), 2);

    // A weaker breach leaves the longer timeouts alone and never shortens.
    assert_eq!(systems.disrupt_by_grid(0.1, 6.0), Vec::<usize>::new());
    assert!((systems.modules[0].disrupted - 6.0).abs() < 1e-5);
    // The timeout is capped however hard the breach was.
    let mut other = ShipSystems {
        modules: vec![module("beam", Vec2::ZERO, 20.0)],
        ..ShipSystems::default()
    };
    other.modules[0].grid_dependence = 1.0;
    other.disrupt_by_grid(5.0, 6.0);
    assert!((other.modules[0].disrupted - 6.0).abs() < 1e-5);

    systems.update_disruption(6.0);
    assert_eq!(systems.disrupted_names().len(), 0);
}

#[test]
fn damage_disables_a_module_and_hits_skip_it() {
    let mut systems = ShipSystems {
        modules: vec![
            module("nose", Vec2::new(28.0, 0.0), 10.0),
            module("plating", Vec2::ZERO, 30.0),
        ],
        ..ShipSystems::default()
    };
    assert!(systems.damage_module(0, 10.0));
    assert!(!systems.modules[0].operational);
    assert_eq!(systems.operational(), 1);
    assert_eq!(systems.offline_names(), vec!["nose"]);
    let shares = systems.spread_damage(Vec2::new(25.0, 0.0), 1.0, 40.0);
    assert_eq!(shares.len(), 1, "an offline module takes no more damage");
    assert_eq!(shares[0].0, 1);
}

fn utility(name: &str, effect: alpha_content::defs::UtilityEffect) -> ModuleRuntime {
    let mut utility = module(name, Vec2::ZERO, 20.0);
    utility.module.effect = ModuleKind::Utility { effect };
    utility
}

#[test]
fn working_utilities_scale_repair_and_breach_timeouts() {
    use alpha_content::defs::UtilityEffect::{CrewQuarters, SurgeProtector};
    let mut systems = ShipSystems {
        modules: vec![
            utility("crew", CrewQuarters { repair_mult: 1.5 }),
            utility("surge", SurgeProtector { timeout_mult: 0.5 }),
            module("beam", Vec2::new(10.0, 0.0), 20.0),
        ],
        ..ShipSystems::default()
    };
    systems.modules[2].grid_dependence = 1.0;
    assert!((systems.repair_mult() - 1.5).abs() < 1e-6);
    systems.disrupt_by_grid(1.0, 6.0);
    assert!((systems.modules[2].disrupted - 3.0).abs() < 1e-5);

    // An offline or disrupted utility does nothing.
    systems.modules[0].operational = false;
    systems.modules[1].disrupted = 1.0;
    assert_eq!(systems.repair_mult(), 1.0);
    assert_eq!(systems.breach_timeout_mult(), 1.0);
}

#[test]
fn nanites_restore_armour_but_not_a_stripped_region() {
    let mut health = Health(alpha_sim::damage::ShipHealth::new(
        alpha_sim::damage::Structure::new(100.0),
        vec![
            alpha_sim::damage::ArmorRegion::new("a", unit_square(), 5.0, 50.0),
            alpha_sim::damage::ArmorRegion::new("b", unit_square(), 5.0, 50.0),
        ],
    ));
    health.armor[0].health = 10.0;
    health.armor[1].health = 0.0;
    health.armor[1].stripped = true;
    health.regenerate_armour(5.0);
    assert_eq!(health.armor[0].health, 15.0);
    assert_eq!(health.armor[1].health, 0.0);
    health.regenerate_armour(100.0);
    assert_eq!(health.armor[0].health, 50.0, "capped at the maximum");
}

#[test]
fn a_shield_booster_adds_and_loses_capacity_with_its_module() {
    use alpha_content::defs::UtilityEffect::ShieldBooster;
    let mut health = Health(alpha_sim::damage::ShipHealth::with_shield(
        alpha_sim::damage::Structure::new(100.0),
        Vec::new(),
        Some(alpha_sim::shield::ShieldState::new(40.0, 5.0, 4.0)),
    ));
    let booster = utility(
        "booster",
        ShieldBooster {
            capacity: 60.0,
            regen: 3.0,
        },
    );
    set_module_online(&mut health, None, &booster, true);
    assert_eq!(health.shield.as_ref().unwrap().max, 100.0);
    set_module_online(&mut health, None, &booster, false);
    assert_eq!(health.shield.as_ref().unwrap().max, 40.0);
}

fn unit_square() -> Vec<Vec2> {
    vec![
        Vec2::new(-1.0, -1.0),
        Vec2::new(1.0, -1.0),
        Vec2::new(1.0, 1.0),
        Vec2::new(-1.0, 1.0),
    ]
}

#[test]
fn fire_control_modules_stack_and_need_to_be_working() {
    use alpha_content::defs::UtilityEffect::{EcmSuite, SensorArray, TargetingComputer};
    let mut systems = ShipSystems {
        modules: vec![
            utility(
                "computer",
                TargetingComputer {
                    tracking_mult: 1.5,
                    spread_mult: 0.5,
                },
            ),
            utility(
                "sensors",
                SensorArray {
                    seek_range_mult: 2.0,
                },
            ),
            utility(
                "ecm",
                EcmSuite {
                    radius: 200.0,
                    turn_penalty: 0.6,
                    lock_break: 0.5,
                },
            ),
        ],
        ..ShipSystems::default()
    };
    let control = systems.fire_control();
    assert_eq!(
        (control.tracking, control.spread, control.seek_range),
        (1.5, 0.5, 2.0)
    );
    assert_eq!(
        systems.jamming(),
        Some(crate::ship::Jamming {
            radius: 200.0,
            penalty: 0.6,
            lock_break: 0.5
        })
    );

    systems.modules[2].operational = false;
    systems.modules[0].disrupted = 2.0;
    assert_eq!(systems.jamming(), None);
    assert_eq!(systems.fire_control().tracking, 1.0);
}

#[test]
fn flight_modules_add_up_while_they_work() {
    use alpha_content::defs::UtilityEffect::{Afterburner, GyroStabiliser, InertialDampers};
    let mut systems = ShipSystems {
        modules: vec![
            utility("burner", Afterburner { boost_bonus: 0.5 }),
            utility(
                "dampers",
                InertialDampers {
                    angular_drag_add: 0.4,
                },
            ),
            utility(
                "gyro",
                GyroStabiliser {
                    hit_spin_mult: 0.5,
                    turn_mult: 1.2,
                },
            ),
        ],
        ..ShipSystems::default()
    };
    let bonus = systems.flight_bonus();
    assert_eq!(
        (bonus.boost, bonus.angular_drag, bonus.turn_thrust),
        (0.5, 0.4, 1.2)
    );
    assert_eq!(systems.hit_spin_mult(), 0.5);
    systems.modules[2].operational = false;
    assert_eq!(systems.hit_spin_mult(), 1.0);
    assert_eq!(systems.flight_bonus().turn_thrust, 1.0);
}

#[test]
fn every_shipped_loadout_can_fly_in_every_direction() {
    use alpha_content::load_mods;
    use alpha_sim::flight::ThrusterControl as Channel;
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
    let report = load_mods(&root);
    for scenario in report.db.scenarios() {
        let ships = std::iter::once(&scenario.player)
            .chain(&scenario.allies)
            .chain(&scenario.hostiles);
        for spawn in ships {
            let build = report.db.build_ship(spawn).expect("builds");
            let flight = crate::ship::thruster_preview(&build);
            let force = |channel| flight.channel_effect(channel);
            let label = format!("{} in {}", build.name, scenario.id);
            assert!(force(Channel::Main).0.x > 0.0, "{label} cannot go forward");
            assert!(force(Channel::Retro).0.x < 0.0, "{label} cannot brake");
            assert!(
                force(Channel::StrafeLeft).0.y > 0.0,
                "{label} cannot strafe left"
            );
            assert!(
                force(Channel::StrafeRight).0.y < 0.0,
                "{label} cannot strafe right"
            );
            assert!(force(Channel::TurnLeft).1 > 0.0, "{label} cannot turn left");
            assert!(
                force(Channel::TurnRight).1 < 0.0,
                "{label} cannot turn right"
            );
            // Straight flight must not yaw much: the drives are balanced.
            let (push, yaw) = force(Channel::Main);
            assert!(
                yaw.abs() < 0.1 * push.x * build.length,
                "{label} yaws {yaw} under main thrust {}",
                push.x
            );
            println!(
                "{label}: fwd {:.0} retro {:.0} strafe {:.0}/{:.0} turn {:.0}/{:.0}",
                push.x,
                -force(Channel::Retro).0.x,
                force(Channel::StrafeLeft).0.y,
                -force(Channel::StrafeRight).0.y,
                force(Channel::TurnLeft).1,
                -force(Channel::TurnRight).1,
            );
        }
    }
}

#[test]
fn a_condition_survives_the_trip_out_of_a_fight_and_back() {
    let fresh = || {
        let health = Health(ShipHealth::new(
            Structure::new(100.0),
            vec![ArmorRegion::new("core", vec![Vec2::ZERO; 3], 8.0, 100.0)],
        ));
        let mut plate = module("plate", Vec2::ZERO, 10.0);
        plate.module.effect = ModuleKind::Armor {
            region: None,
            armor_bonus: 3.0,
            health_bonus: 30.0,
            structure_bonus: 0.0,
        };
        plate.mount.armor_region = Some("core".into());
        let systems = ShipSystems {
            modules: vec![plate, module("radar", Vec2::ZERO, 10.0)],
            ..Default::default()
        };
        (health, systems)
    };
    let (health, systems) = fresh();
    assert_eq!(condition_of(&health, &systems), None, "undamaged");

    let (mut health, mut systems) = fresh();
    systems.modules[0].health = 0.0;
    systems.modules[0].operational = false;
    let plate = systems.modules[0].clone();
    set_module_online(&mut health, None, &plate, false);
    systems.modules[1].health = 4.0;
    health.armor[0].health = 35.0;
    health.structure.current = 60.0;
    let condition = condition_of(&health, &systems).unwrap();

    let (mut again, mut rebuilt) = fresh();
    apply_condition(&condition, &mut again, &mut rebuilt, None);
    assert_eq!(condition_of(&again, &rebuilt).as_ref(), Some(&condition));
    assert_eq!(again.armor[0].max_health, 70.0, "the plate's bonus is off");
    assert!((again.armor[0].health - 35.0).abs() < 1e-4);
    assert!((again.structure.current - 60.0).abs() < 1e-4);
    assert!(!rebuilt.modules[0].operational && rebuilt.modules[1].operational);
}
