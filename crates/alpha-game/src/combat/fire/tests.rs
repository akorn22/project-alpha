//! Tests for fire control and weapon firing.

use super::super::projectiles::step_bullets;
use super::*;
use crate::ship::{Health, PlayerShip};
use alpha_sim::combat::ProjectileSpec;
use alpha_sim::damage::{ShipHealth, Structure};

#[test]
fn autofire_aims_at_the_selected_target() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    app.add_systems(Update, fire_control);

    let enemy = app
        .world_mut()
        .spawn((
            ShipBody {
                state: alpha_sim::flight::ShipState {
                    pos: Vec2::new(200.0, 0.0),
                    ..Default::default()
                },
                prev: alpha_sim::flight::ShipState::default(),
                params: alpha_sim::flight::FlightParams::default(),
                hull: crate::ship::tests::square_hull(10.0),
                control: alpha_sim::flight::ControlInput::default(),
            },
            Team::Hostile,
            Health(ShipHealth::new(Structure::new(100.0), Vec::new())),
        ))
        .id();
    let player = app
        .world_mut()
        .spawn((
            ShipBody {
                state: alpha_sim::flight::ShipState::default(),
                prev: alpha_sim::flight::ShipState::default(),
                params: alpha_sim::flight::FlightParams::default(),
                hull: crate::ship::tests::square_hull(10.0),
                control: alpha_sim::flight::ControlInput::default(),
            },
            Team::Player,
            ShipSystems {
                autofire_groups: 0b11,
                group_priorities: {
                    let mut priorities = [alpha_content::defs::AutofirePriority::Target; 5];
                    priorities[1] = alpha_content::defs::AutofirePriority::PointDefenceThenTarget;
                    priorities
                },
                ..ShipSystems::default()
            },
            SelectedTarget {
                entity: Some(enemy),
            },
            FireRequest::default(),
        ))
        .id();
    app.update();
    let request = app.world().get::<FireRequest>(player).unwrap();
    assert_eq!(
        request.autofire_targets[0].map(|target| target.entity),
        Some(enemy),
        "autofire should aim at the selected enemy"
    );
    assert_eq!(
        request.autofire_targets[1].map(|target| target.entity),
        Some(enemy),
        "point defence then target should aim at the selected enemy when no rocket is near"
    );
}

#[test]
fn a_hostile_nearest_group_aims_at_the_player() {
    use alpha_content::defs::AutofirePriority;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    app.add_systems(Update, fire_control);

    let body_at = |pos: Vec2| ShipBody {
        state: alpha_sim::flight::ShipState {
            pos,
            ..Default::default()
        },
        prev: alpha_sim::flight::ShipState::default(),
        params: alpha_sim::flight::FlightParams::default(),
        hull: crate::ship::tests::square_hull(10.0),
        control: alpha_sim::flight::ControlInput::default(),
    };

    let player = app
        .world_mut()
        .spawn((body_at(Vec2::new(200.0, 0.0)), Team::Player))
        .id();
    app.world_mut()
        .spawn((body_at(Vec2::new(0.0, 50.0)), Team::Hostile));
    let shooter = app
        .world_mut()
        .spawn((
            body_at(Vec2::ZERO),
            Team::Hostile,
            ShipSystems {
                autofire_groups: 1,
                group_priorities: [AutofirePriority::Nearest; 5],
                ..ShipSystems::default()
            },
            SelectedTarget { entity: None },
            FireRequest::default(),
        ))
        .id();

    app.update();
    let request = app.world().get::<FireRequest>(shooter).unwrap();
    assert_eq!(
        request.autofire_targets[0].map(|target| target.entity),
        Some(player),
        "a hostile nearest group should aim at the player"
    );
}

#[test]
fn a_held_beam_browns_out_on_an_empty_battery() {
    use alpha_sim::combat::WeaponSpec;
    use alpha_sim::energy::EnergyState;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<SimRng>()
        .init_resource::<ProjectileIds>()
        .add_message::<FxEvent>()
        .add_systems(
            Update,
            (crate::ship::flight::tick_power, fire_weapons).chain(),
        );

    let spec = WeaponSpec {
        beam_dps: Some(45.0),
        energy_per_second: 12.0,
        projectile: ProjectileSpec {
            kind: ProjectileKind::Beam,
            damage_distance: Some(450.0),
            ..ProjectileSpec::default()
        },
        ..WeaponSpec::default()
    };
    let module = weapon_module("beam", spec, 1);
    let request = FireRequest {
        autofire_groups: 1,
        autofire_targets: [
            Some(AutofireTarget {
                entity: Entity::PLACEHOLDER,
                position: Vec2::new(100.0, 0.0),
                velocity: Vec2::ZERO,
            }),
            None,
            None,
            None,
            None,
        ],
        ..FireRequest::default()
    };
    app.world_mut().spawn((
        ShipBody {
            state: alpha_sim::flight::ShipState::default(),
            prev: alpha_sim::flight::ShipState::default(),
            params: alpha_sim::flight::FlightParams::default(),
            hull: crate::ship::tests::square_hull(10.0),
            control: alpha_sim::flight::ControlInput::default(),
        },
        Team::Player,
        ShipSystems {
            modules: vec![module],
            autofire_groups: 1,
            ..ShipSystems::default()
        },
        SelectedTarget { entity: None },
        request,
        ShipEnergy(EnergyState::new(0.0, 0.0, true)),
        Health(ShipHealth::new(Structure::new(100.0), Vec::new())),
    ));

    for _ in 0..10 {
        app.update();
    }
    let world = app.world_mut();
    let mut query = world.query::<&Hitscan>();
    let damage: Vec<f32> = query.iter(world).map(|hitscan| hitscan.damage).collect();
    assert!(damage.len() >= 2, "the beam should pulse repeatedly");
    assert!(damage[0] > 0.0);
    assert!(
        damage[1] < damage[0],
        "an empty battery should weaken the next beam pulse"
    );
}

/// A turret with a half-circle arc carrying `spec`, in fire group `group`.
fn weapon_module(
    name: &str,
    spec: alpha_sim::combat::WeaponSpec,
    group: u8,
) -> crate::ship::ModuleRuntime {
    let mut module = crate::ship::tests::module(name, Vec2::ZERO, 10.0);
    module.mount.kind = alpha_content::defs::MountKind::Weapon;
    module.mount.mount_type = alpha_content::defs::MountType::Turret;
    module.mount.arc = Some(std::f32::consts::PI);
    module.weapon = Some(crate::ship::WeaponRuntime {
        state: alpha_sim::combat::WeaponState::from_spec(&spec),
        spec,
        current_angle: 0.0,
        beam_timer: 0.0,
        beam_active: false,
        group,
    });
    module
}

/// Rounds in the test laser's magazine; fewer means it fired.
const MAGAZINE: u32 = 150;

fn point_defence_laser() -> alpha_sim::combat::WeaponSpec {
    alpha_sim::combat::WeaponSpec {
        damage: 4.0,
        ammo: Some(alpha_sim::combat::AmmoSpec {
            capacity: MAGAZINE,
            reload_time: 3.0,
            reload_amount: MAGAZINE,
            max_reloads: None,
        }),
        damage_type: DamageType::Thermal,
        firing: alpha_sim::combat::FiringSpec {
            burst: 3,
            interval: 0.02,
            cooldown: 0.15,
        },
        turn_rate: 6.0,
        projectile: ProjectileSpec {
            kind: ProjectileKind::Hitscan,
            damage_distance: Some(320.0),
            anti_projectile: true,
            ..ProjectileSpec::default()
        },
        ..alpha_sim::combat::WeaponSpec::default()
    }
}

/// The player ship at the origin with one point-defence turret in group 2.
fn spawn_point_defence_ship(app: &mut App, cursor: Option<Vec2>) -> Entity {
    let mut priorities = [alpha_content::defs::AutofirePriority::Target; 5];
    priorities[1] = alpha_content::defs::AutofirePriority::PointDefence;
    app.world_mut()
        .spawn((
            PlayerShip,
            ShipBody {
                state: alpha_sim::flight::ShipState::default(),
                prev: alpha_sim::flight::ShipState::default(),
                params: alpha_sim::flight::FlightParams::default(),
                hull: crate::ship::tests::square_hull(10.0),
                control: alpha_sim::flight::ControlInput::default(),
            },
            Team::Player,
            ShipSystems {
                modules: vec![weapon_module("pd", point_defence_laser(), 2)],
                autofire_groups: 0b10,
                group_priorities: priorities,
                ..ShipSystems::default()
            },
            SelectedTarget { entity: None },
            FireRequest {
                aim: cursor,
                manual: true,
                selected_groups: 0b01,
                autofire_groups: 0b10,
                ..FireRequest::default()
            },
        ))
        .id()
}

fn combat_app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<SimRng>()
        .init_resource::<ProjectileIds>()
        .add_message::<ProjectileImpact>()
        .add_message::<crate::combat::mining::RockImpact>()
        .add_message::<FxEvent>()
        .add_systems(
            Update,
            (
                crate::ship::flight::step_ships,
                fire_control,
                fire_weapons,
                resolve_hitscans,
                step_bullets,
            )
                .chain(),
        );
    app
}

#[test]
fn a_selected_group_tracks_the_cursor_without_firing() {
    let mut app = combat_app();
    let mut pd = weapon_module("pd", point_defence_laser(), 1);
    pd.mount.angle = 0.0;
    let ship = app
        .world_mut()
        .spawn((
            PlayerShip,
            ShipBody {
                state: alpha_sim::flight::ShipState::default(),
                prev: alpha_sim::flight::ShipState::default(),
                params: alpha_sim::flight::FlightParams::default(),
                hull: crate::ship::tests::square_hull(10.0),
                control: alpha_sim::flight::ControlInput::default(),
            },
            Team::Player,
            ShipSystems {
                modules: vec![pd],
                selected_groups: 0b01,
                ..ShipSystems::default()
            },
            SelectedTarget { entity: None },
            FireRequest {
                aim: Some(Vec2::new(0.0, 100.0)),
                manual: true,
                selected_groups: 0b01,
                ..FireRequest::default()
            },
        ))
        .id();

    for _ in 0..60 {
        app.update();
    }
    let systems = app.world().get::<ShipSystems>(ship).unwrap();
    let weapon = systems.modules[0].weapon.as_ref().unwrap();
    assert!(
        (weapon.current_angle - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
        "the turret should point at the cursor, got {}",
        weapon.current_angle
    );
    assert_eq!(
        weapon.state.rounds(),
        MAGAZINE,
        "tracking alone must not fire"
    );
}

#[test]
fn point_defence_shoots_down_a_crossing_rocket() {
    let mut app = combat_app();
    let ship = spawn_point_defence_ship(&mut app, None);
    let rocket_spec = ProjectileSpec {
        kind: ProjectileKind::Rocket,
        speed: 180.0,
        radius: 4.0,
        lifetime: 10.0,
        health: Some(12.0),
        ..ProjectileSpec::default()
    };
    let start = Vec2::new(250.0, -150.0);
    let rocket = app
        .world_mut()
        .spawn((
            Bullet {
                projectile: Projectile {
                    pos: start,
                    vel: Vec2::new(0.0, 180.0),
                    damage: 20.0,
                    damage_type: DamageType::Explosive,
                    projectile: rocket_spec,
                    ttl: 10.0,
                    age: 0.0,
                    health: 12.0,
                },
                prev: start,
                owner: ship,
                team: Team::Hostile,
                order: 1,
                selected_target: None,
                target: None,
                seeker_failed: false,
            },
            Transform::from_translation(start.extend(2.0)),
        ))
        .id();

    for _ in 0..90 {
        app.update();
    }
    assert!(
        app.world().get::<Bullet>(rocket).is_none(),
        "the point-defence laser should burn the rocket down while it crosses"
    );
}

#[test]
fn point_defence_without_a_rocket_holds_fire() {
    let mut app = combat_app();
    let ship = spawn_point_defence_ship(&mut app, Some(Vec2::new(100.0, 0.0)));
    for _ in 0..30 {
        app.update();
    }
    let systems = app.world().get::<ShipSystems>(ship).unwrap();
    let rounds = systems.modules[0].weapon.as_ref().unwrap().state.rounds();
    assert_eq!(rounds, MAGAZINE, "no shot may be fired at the cursor");
}

#[test]
fn an_autofire_group_tracks_its_target_and_fires_once_in_range() {
    let mut app = combat_app();
    let ship = app
        .world_mut()
        .spawn((
            PlayerShip,
            ShipBody {
                state: alpha_sim::flight::ShipState::default(),
                prev: alpha_sim::flight::ShipState::default(),
                params: alpha_sim::flight::FlightParams::default(),
                hull: crate::ship::tests::square_hull(10.0),
                control: alpha_sim::flight::ControlInput::default(),
            },
            Team::Player,
            ShipSystems {
                modules: vec![weapon_module("laser", point_defence_laser(), 2)],
                autofire_groups: 0b10,
                selected_groups: 0b01,
                ..ShipSystems::default()
            },
            SelectedTarget { entity: None },
            FireRequest {
                aim: Some(Vec2::new(-100.0, 0.0)),
                manual: true,
                selected_groups: 0b01,
                autofire_groups: 0b10,
                ..FireRequest::default()
            },
        ))
        .id();
    // 600 units straight up: beyond the laser's 336-unit range.
    let hostile = app
        .world_mut()
        .spawn((
            ShipBody {
                state: alpha_sim::flight::ShipState {
                    pos: Vec2::new(0.0, 600.0),
                    ..Default::default()
                },
                prev: alpha_sim::flight::ShipState::default(),
                params: alpha_sim::flight::FlightParams::default(),
                hull: crate::ship::tests::square_hull(10.0),
                control: alpha_sim::flight::ControlInput::default(),
            },
            Team::Hostile,
        ))
        .id();

    for _ in 0..60 {
        app.update();
    }
    let weapon = |app: &App| {
        app.world().get::<ShipSystems>(ship).unwrap().modules[0]
            .weapon
            .clone()
            .unwrap()
    };
    let tracked = weapon(&app);
    assert!(
        (tracked.current_angle - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
        "an unselected autofire group tracks its target, got {}",
        tracked.current_angle
    );
    assert_eq!(tracked.state.rounds(), MAGAZINE, "out of range: no shot");

    app.world_mut()
        .get_mut::<ShipBody>(hostile)
        .unwrap()
        .state
        .pos = Vec2::new(0.0, 200.0);
    for _ in 0..10 {
        app.update();
    }
    assert!(weapon(&app).state.rounds() < MAGAZINE, "in range: it fires");
}

#[test]
fn kestrel_coilgun_time_to_kill_stays_in_band() {
    use alpha_sim::combat::WeaponState;

    let report = alpha_content::fixtures::load();
    let scenario = report
        .db
        .scenario(&"base.scenario.skirmish".parse().unwrap())
        .expect("base skirmish");
    let mut spawn = scenario.player.clone();
    spawn.loadout.retain(|fitting| fitting.mount != "nose");
    spawn.loadout.push(alpha_content::defs::MountFitting {
        mount: "nose".into(),
        module: "base.module.coilgun".parse().unwrap(),
        group: Some(1),
        autofire: None,
    });
    let build = report
        .db
        .build_ship(&spawn)
        .expect("coilgun Kestrel builds");
    let weapon_def = build
        .fitted
        .iter()
        .find_map(|fitted| fitted.weapon.as_ref())
        .expect("a weapon");
    let spec = crate::ship::weapon_spec(weapon_def);
    let mut state = WeaponState::from_spec(&spec);
    let mut health = Health::from_build(&build);
    let rules = alpha_sim::damage::DamageRules::default();
    let mut rng = alpha_sim::rng::Rng::new(1);
    let dt = 1.0 / 60.0;
    let mut elapsed = 0.0_f32;
    while !health.is_destroyed() && elapsed < 90.0 {
        elapsed += dt;
        state.update(dt);
        if state.try_fire(&spec, 0.0, &mut rng).is_some() {
            health.resolve_hit_with_rules(
                Vec2::new(10.0, 0.0),
                spec.damage,
                spec.damage_type,
                &rules,
            );
        }
    }
    assert!(health.is_destroyed(), "the target should eventually die");
    assert!(
        (25.0..=40.0).contains(&elapsed),
        "one coilgun should kill the Kestrel in 25-40 s, got {elapsed:.2}s"
    );
}

#[test]
fn a_bullet_hits_the_rock_in_front_of_a_ship_with_its_weapons_efficiency() {
    use crate::combat::mining::{Rock, RockImpact};
    use alpha_sim::asteroid::{Asteroid, AsteroidRules};

    #[derive(Resource, Default)]
    struct Seen(Vec<(Entity, f32, f32)>);
    fn collect(mut impacts: MessageReader<RockImpact>, mut seen: ResMut<Seen>) {
        seen.0.extend(
            impacts
                .read()
                .map(|impact| (impact.target, impact.damage, impact.efficiency)),
        );
    }

    let mut app = combat_app();
    app.init_resource::<Seen>()
        .add_systems(Update, collect.after(step_bullets));
    let rock = app
        .world_mut()
        .spawn(Rock(Asteroid::random(
            Vec2::new(100.0, 0.0),
            Vec2::ZERO,
            20.0,
            &AsteroidRules::default(),
            &mut alpha_sim::rng::Rng::new(7),
        )))
        .id();
    // A hostile ship behind the rock: the rock takes the shot.
    app.world_mut().spawn((
        ShipBody {
            state: alpha_sim::flight::ShipState {
                pos: Vec2::new(300.0, 0.0),
                ..Default::default()
            },
            prev: alpha_sim::flight::ShipState::default(),
            params: alpha_sim::flight::FlightParams::default(),
            hull: crate::ship::tests::square_hull(10.0),
            control: alpha_sim::flight::ControlInput::default(),
        },
        Team::Hostile,
        Health(ShipHealth::new(Structure::new(100.0), Vec::new())),
    ));
    let spec = ProjectileSpec {
        speed: 600.0,
        mining_efficiency: 0.7,
        ..ProjectileSpec::default()
    };
    let bullet = app
        .world_mut()
        .spawn((
            Bullet {
                projectile: Projectile {
                    pos: Vec2::ZERO,
                    vel: Vec2::new(600.0, 0.0),
                    damage: 5.0,
                    damage_type: DamageType::Kinetic,
                    projectile: spec,
                    ttl: 2.0,
                    age: 0.0,
                    health: 1.0,
                },
                prev: Vec2::ZERO,
                owner: Entity::PLACEHOLDER,
                team: Team::Player,
                order: 1,
                selected_target: None,
                target: None,
                seeker_failed: false,
            },
            Transform::default(),
        ))
        .id();
    for _ in 0..30 {
        app.update();
    }
    assert!(
        app.world().get::<Bullet>(bullet).is_none(),
        "the bullet is spent"
    );
    assert_eq!(app.world().resource::<Seen>().0, vec![(rock, 5.0, 0.7)]);
}
