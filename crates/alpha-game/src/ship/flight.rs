//! Player input, AI input, and advancing every ship by one fixed tick.
//!
//! Input is sampled once per rendered frame in `RunFixedMainLoop`, before the
//! fixed step loop, and stored in [`PilotInput`]. The fixed systems then consume
//! it, which keeps the simulation independent of how many ticks run in a frame.
//!
//! Controls:
//!
//! | Input | Action |
//! |---|---|
//! | mouse | aim the ship |
//! | W / S (↑ / ↓) | thrust forward / reverse |
//! | A / D (← / →) | strafe left / right |
//! | Shift | boost |
//! | left mouse / Space | fire |
//! | Tab | tactical view (pauses, shows fleet orders) |
//! | Esc | pause (or close tactical view) |
//! | R | restart scenario |
//! | F5 | reload mods |
//!
//! Keyboard-only fallback: if no cursor is available, Q/E turn the ship.

use crate::combat::mining::Rock;
use alpha_content::defs::AiOrder;
use alpha_sim::ai;
use alpha_sim::energy::{EnergyDemand, EnergyGrants};
use alpha_sim::flight::ControlInput;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::ship::arena::Arena;
use crate::ship::fleet::{FleetCommand, FleetOrder, Tactical};
use crate::ship::{
    AiAvoid, AiPilot, AiTarget, FireRequest, Health, PlayerShip, SelectedTarget, ShipBody,
    ShipSystems, Team,
};
use crate::state::{AppState, Paused, playing};

pub struct FlightPlugin;

impl Plugin for FlightPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PilotInput>()
            .init_resource::<AutoStabilize>()
            .add_systems(
                RunFixedMainLoop,
                read_pilot_input.before(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                FixedUpdate,
                (
                    apply_player_input,
                    clear_dead_targets,
                    select_ai_targets,
                    apply_ai_input,
                    tick_power,
                    step_ships,
                )
                    .chain()
                    .run_if(playing),
            );
    }
}

/// How hard the ship turns towards the mouse, and how much it damps its own
/// angular velocity. Tuned against the base hulls; keep this a controller
/// constant, not hull data, so all ships feel consistent.
const AIM_TURN_GAIN: f32 = 5.0;
const AIM_TURN_DAMPING: f32 = 2.5;
/// Inside this distance the cursor is too close to define a heading.
const AIM_DEADZONE: f32 = 24.0;
/// Toggle with `Z`. Default on: releasing W/A/S/D brings the ship to rest.
#[derive(Resource, Debug, Clone, Copy)]
pub struct AutoStabilize(pub bool);

impl Default for AutoStabilize {
    fn default() -> Self {
        Self(true)
    }
}

#[derive(Resource, Default, Debug)]
pub struct PilotInput {
    pub control: ControlInput,
    pub fire: bool,
    /// Cursor in world space, for the reticle and camera look-ahead.
    pub cursor: Option<Vec2>,
    pub alpha_strike: bool,
}

/// Convert a window cursor position to world space through a 2D camera.
pub fn cursor_world(
    window: &Window,
    camera: &Camera,
    camera_transform: &GlobalTransform,
) -> Option<Vec2> {
    let cursor = window.cursor_position()?;
    camera.viewport_to_world_2d(camera_transform, cursor).ok()
}

#[allow(clippy::too_many_arguments)]
fn read_pilot_input(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform, &Projection), With<Camera2d>>,
    player: Query<&ShipBody, With<PlayerShip>>,
    mut systems: Query<&mut ShipSystems, With<PlayerShip>>,
    mut selected: Query<&mut SelectedTarget, With<PlayerShip>>,
    mut shields: Query<&mut Health, With<PlayerShip>>,
    ships: Query<(Entity, &ShipBody, &Team), Without<super::Shrouded>>,
    state: Res<State<AppState>>,
    paused: Res<Paused>,
    tactical: Res<Tactical>,
    mut pilot: ResMut<PilotInput>,
) {
    if *state.get() != AppState::Combat || paused.0 || tactical.active {
        *pilot = PilotInput::default();
        return;
    }

    let axis = |positive: KeyCode, negative: KeyCode| {
        let positive = u8::from(keys.pressed(positive));
        let negative = u8::from(keys.pressed(negative));
        f32::from(positive) - f32::from(negative)
    };

    let mut control = ControlInput {
        throttle: axis(KeyCode::KeyW, KeyCode::KeyS) + axis(KeyCode::ArrowUp, KeyCode::ArrowDown),
        strafe: axis(KeyCode::KeyD, KeyCode::KeyA) + axis(KeyCode::ArrowRight, KeyCode::ArrowLeft),
        turn: 0.0,
        boost: keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight),
    };

    let cursor = match (window.single(), camera.single()) {
        (Ok(window), Ok((camera, transform, _))) => cursor_world(window, camera, transform),
        _ => None,
    };
    pilot.cursor = cursor;

    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let alt = keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight);
    if let Ok(mut systems) = systems.single_mut() {
        for (index, key) in [
            KeyCode::Digit1,
            KeyCode::Digit2,
            KeyCode::Digit3,
            KeyCode::Digit4,
            KeyCode::Digit5,
        ]
        .iter()
        .enumerate()
        {
            if !keys.just_pressed(*key) {
                continue;
            }
            let bit = 1_u8 << index;
            if alt {
                systems.autofire_groups ^= bit;
            } else if shift {
                systems.selected_groups ^= bit;
            } else {
                systems.selected_groups = bit;
            }
        }
    }
    pilot.alpha_strike = keys.just_pressed(KeyCode::KeyF);

    if keys.just_pressed(KeyCode::KeyX)
        && let Ok(mut health) = shields.single_mut()
        && let Some(shield) = &mut health.shield
    {
        shield.toggle_manual();
    }

    // At least 8 units, and about 14 screen pixels when zoomed out.
    let pick_slack = match camera.single() {
        Ok((_, _, Projection::Orthographic(ortho))) => (14.0 * ortho.scale).max(8.0),
        _ => 8.0,
    };
    if keys.just_pressed(KeyCode::KeyT)
        && let Some(cursor) = cursor
        && let Ok(mut selected) = selected.single_mut()
    {
        let hovered = ships
            .iter()
            .filter(|(_, body, team)| {
                **team == Team::Hostile
                    && body.state.pos.distance(cursor) <= body.radius() + pick_slack
            })
            .min_by(|(entity_a, body_a, _), (entity_b, body_b, _)| {
                body_a
                    .state
                    .pos
                    .distance_squared(cursor)
                    .total_cmp(&body_b.state.pos.distance_squared(cursor))
                    .then_with(|| entity_a.to_bits().cmp(&entity_b.to_bits()))
            })
            .map(|(entity, _, _)| entity);
        selected.entity = if selected.entity == hovered {
            None
        } else {
            hovered
        };
    }

    if let Some(cursor) = cursor
        && let Ok(body) = player.single()
        && (cursor - body.state.pos).length() > AIM_DEADZONE
    {
        let turn =
            alpha_sim::flight::aim_turn(&body.state, cursor, AIM_TURN_GAIN, AIM_TURN_DAMPING);
        control.turn = if turn.abs() < 0.01 { 0.0 } else { turn };
    }

    // Keyboard turn is an explicit override (useful for testing/accessibility).
    let keyboard_turn = axis(KeyCode::KeyQ, KeyCode::KeyE);
    if keyboard_turn != 0.0 {
        control.turn = keyboard_turn;
    }

    pilot.control = control.clamped();
    pilot.fire = keys.pressed(KeyCode::Space) || mouse.pressed(MouseButton::Left);
}

#[allow(clippy::type_complexity)]
fn apply_player_input(
    pilot: Res<PilotInput>,
    assist: Res<AutoStabilize>,
    mut player: Query<
        (&mut ShipBody, &mut FireRequest, &ShipSystems),
        (With<PlayerShip>, Without<super::Shrouded>),
    >,
) {
    let translating = pilot.control.throttle != 0.0 || pilot.control.strafe != 0.0;
    for (mut body, mut fire, systems) in &mut player {
        body.control = pilot.control;
        if assist.0 && !translating {
            // Cancel drift; a steered turn (mouse or keys) is never overridden.
            let correction = alpha_sim::flight::stabilize_linear(
                &body.state,
                &body.params,
                &alpha_sim::flight::StabilizeConfig::default(),
            );
            body.control.throttle = correction.throttle;
            body.control.strafe = correction.strafe;
        }
        // Aiming, when the cursor asks for a turn, damps spin on its own; the
        // assist takes over when the pilot is not steering.
        if assist.0 && body.control.turn == 0.0 {
            body.control.turn = alpha_sim::flight::stabilize_angular(&body.state, AIM_TURN_DAMPING);
        }
        fire.trigger = pilot.fire;
        fire.aim = pilot.cursor;
        fire.manual = true;
        fire.selected_groups = systems.selected_groups;
        fire.autofire_groups = systems.autofire_groups;
        fire.alpha_strike = pilot.alpha_strike;
    }
}

#[derive(Debug, Clone, Copy)]
struct Contact {
    entity: Entity,
    position: Vec2,
    velocity: Vec2,
    team: Team,
    radius: f32,
}

fn clear_dead_targets(mut selected: Query<&mut SelectedTarget>, health: Query<&Health>) {
    for mut target in &mut selected {
        if let Some(entity) = target.entity
            && health
                .get(entity)
                .map_or(true, |health| health.is_destroyed())
        {
            target.entity = None;
        }
    }
}

/// Pick a target for every AI ship once per fixed tick.
///
/// Hostiles pick the nearest ship on the player's team. Allies obey the fleet
/// command: an explicit attack target if valid, otherwise the nearest hostile.
/// Storing position/velocity alongside the entity keeps the control system free
/// of cross-entity queries and avoids stale references after a death.
#[allow(clippy::type_complexity)]
fn select_ai_targets(
    command: Res<FleetCommand>,
    ships: Query<(Entity, &ShipBody, &Team), Without<super::Shrouded>>,
    rocks: Query<(Entity, &Rock)>,
    mut ai: Query<
        (
            Entity,
            &ShipBody,
            &Team,
            &AiPilot,
            &mut AiTarget,
            &mut AiAvoid,
            &mut SelectedTarget,
        ),
        Without<PlayerShip>,
    >,
) {
    let contacts: Vec<Contact> = ships
        .iter()
        .map(|(entity, body, team)| Contact {
            entity,
            position: body.state.pos,
            velocity: body.state.vel,
            team: *team,
            radius: body.radius(),
        })
        .collect();

    for (entity, body, team, _pilot, mut target, mut avoid, mut selected) in &mut ai {
        let preferred = if *team == Team::Player {
            match command.order {
                FleetOrder::Attack(target) => Some(target),
                _ => None,
            }
        } else {
            None
        };

        let chosen = preferred
            .and_then(|preferred| {
                contacts
                    .iter()
                    .find(|contact| contact.entity == preferred && contact.team != *team)
            })
            .copied()
            .or_else(|| {
                contacts
                    .iter()
                    .filter(|contact| contact.entity != entity && contact.team != *team)
                    .min_by(|a, b| {
                        let da = a.position.distance_squared(body.state.pos);
                        let db = b.position.distance_squared(body.state.pos);
                        da.total_cmp(&db)
                            .then_with(|| a.entity.to_bits().cmp(&b.entity.to_bits()))
                    })
                    .copied()
            })
            // With no hostile to shoot at, the player's ships work the rocks.
            .or_else(|| {
                if *team != Team::Player {
                    return None;
                }
                rocks
                    .iter()
                    .min_by(|a, b| {
                        let da = a.1.0.pos.distance_squared(body.state.pos);
                        let db = b.1.0.pos.distance_squared(body.state.pos);
                        da.total_cmp(&db)
                            .then_with(|| a.0.to_bits().cmp(&b.0.to_bits()))
                    })
                    .map(|(rock_entity, rock)| Contact {
                        entity: rock_entity,
                        position: rock.0.pos,
                        velocity: rock.0.vel,
                        team: Team::Hostile,
                        radius: rock.0.bound,
                    })
            });

        if let Some(contact) = chosen {
            target.entity = Some(contact.entity);
            target.position = contact.position;
            target.velocity = contact.velocity;
        } else {
            target.entity = None;
            target.position = body.state.pos;
            target.velocity = Vec2::ZERO;
        }

        selected.entity = chosen.map(|contact| contact.entity);

        let nearest = contacts
            .iter()
            .filter(|contact| contact.entity != entity)
            .min_by(|a, b| {
                let da = a.position.distance_squared(body.state.pos);
                let db = b.position.distance_squared(body.state.pos);
                da.total_cmp(&db)
                    .then_with(|| a.entity.to_bits().cmp(&b.entity.to_bits()))
            })
            .copied();
        match nearest {
            Some(contact) => {
                avoid.position = contact.position;
                avoid.velocity = contact.velocity;
                avoid.radius = contact.radius;
            }
            None => *avoid = AiAvoid::default(),
        }
    }
}

#[allow(clippy::type_complexity)]
fn apply_ai_input(
    command: Res<FleetCommand>,
    arena: Option<Res<Arena>>,
    mut pilots: Query<
        (
            &mut ShipBody,
            &AiPilot,
            &AiTarget,
            &AiAvoid,
            &Team,
            &ShipSystems,
            &mut FireRequest,
        ),
        Without<PlayerShip>,
    >,
) {
    for (mut body, pilot, target, avoid, team, systems, mut fire) in &mut pilots {
        let has_target = target.entity.is_some();
        let mut fire_wanted = false;

        let control = if *team == Team::Player {
            // Allies follow the player's fleet order.
            match command.order {
                FleetOrder::EngageNearest | FleetOrder::Attack(_) => {
                    if has_target {
                        let decision = ai::pursue(
                            &body.state,
                            target.position,
                            target.velocity,
                            &pilot.params,
                        );
                        fire_wanted = decision.fire;
                        decision.input
                    } else {
                        ControlInput::default()
                    }
                }
                FleetOrder::Rally(point) => {
                    fire_wanted =
                        has_target && ai::hold(&body.state, target.position, &pilot.params).fire;
                    ai::goto(&body.state, point, &pilot.params)
                }
                FleetOrder::Retreat => match &arena {
                    // Fall back to our own edge; in a campaign fight, leaving
                    // there takes the ship out of the round.
                    Some(arena) => ai::goto(
                        &body.state,
                        Vec2::new(arena.retreat_x(*team), body.state.pos.y),
                        &pilot.params,
                    ),
                    None => ControlInput::default(),
                },
                FleetOrder::Hold => {
                    if has_target {
                        let decision = ai::hold(&body.state, target.position, &pilot.params);
                        fire_wanted = decision.fire;
                        decision.input
                    } else {
                        ControlInput::default()
                    }
                }
            }
        } else {
            // Hostiles ignore the player's command and use their scenario order.
            match pilot.order {
                AiOrder::Chase if has_target => {
                    let decision =
                        ai::pursue(&body.state, target.position, target.velocity, &pilot.params);
                    fire_wanted = decision.fire;
                    decision.input
                }
                AiOrder::Hold if has_target => {
                    let decision = ai::hold(&body.state, target.position, &pilot.params);
                    fire_wanted = decision.fire;
                    decision.input
                }
                AiOrder::Retreat => match &arena {
                    Some(arena) => ai::goto(
                        &body.state,
                        Vec2::new(arena.retreat_x(*team), body.state.pos.y),
                        &pilot.params,
                    ),
                    None => ControlInput::default(),
                },
                AiOrder::Chase | AiOrder::Hold | AiOrder::Drift => ControlInput::default(),
            }
        };

        // Collision avoidance is additive on strafe and can brake, but never
        // overrides the turn/aim channel.
        let mut control = control;
        let avoidance = ai::avoid(&body.state, avoid.position, avoid.velocity, avoid.radius);
        if avoidance.strafe != 0.0 {
            control.strafe = (control.strafe + avoidance.strafe).clamp(-1.0, 1.0);
        }
        if avoidance.throttle < 0.0 {
            control.throttle = avoidance.throttle;
        }

        body.control = control;
        fire.trigger = fire_wanted;
        fire.manual = false;
        fire.selected_groups = systems.selected_groups;
        fire.autofire_groups = systems.autofire_groups;
        fire.alpha_strike = false;
        fire.aim = has_target.then(|| {
            let lead_time = if pilot.params.projectile_speed > 1.0 {
                body.state.pos.distance(target.position) / pilot.params.projectile_speed
            } else {
                0.0
            };
            target.position + target.velocity * lead_time
        });
    }
}

/// Grant this tick's continuous energy demand, advance shield/disruption
/// timers and let the crew repair, before flight and weapons consume the
/// grants.
pub(crate) fn tick_power(
    rules: Option<Res<crate::content::CombatRules>>,
    mut ships: Query<(
        &ShipBody,
        &mut ShipSystems,
        &mut Health,
        Option<&mut crate::ship::ShipEnergy>,
    )>,
) {
    let dt = alpha_sim::FIXED_DT;
    let rules = rules.as_deref().copied().unwrap_or_default();
    for (body, mut systems, mut health, mut energy) in &mut ships {
        let mut grants = EnergyGrants::default();
        if let Some(energy) = energy.as_deref_mut() {
            let shield_demand = health
                .shield
                .as_ref()
                .map_or(0.0, |shield| shield.demand(dt));
            let beam_demand = systems
                .modules
                .iter()
                .filter(|module| module.operational && module.disrupted <= 0.0)
                .filter_map(|module| module.weapon.as_ref())
                .filter(|weapon| weapon.beam_active)
                .map(|weapon| weapon.spec.energy_per_second.max(0.0) * dt)
                .sum();
            grants = energy.tick(
                dt,
                EnergyDemand {
                    thrusters: alpha_sim::flight::thruster_energy_demand(
                        &body.params,
                        body.control,
                        dt,
                    ),
                    shields: shield_demand,
                    beams: beam_demand,
                },
            );
        }
        if let Some(shield) = &mut health.shield {
            shield.tick(dt, grants.shields);
        }
        systems.update_disruption(dt);
        let nanites = systems.armour_regeneration();
        if nanites > 0.0 {
            health.regenerate_armour(nanites * dt);
        }
        let repair_rate = rules.module_repair_rate * systems.repair_mult();
        if let Some(index) = systems.repair(dt, repair_rate, rules.module_online_fraction) {
            let module = systems.modules[index].clone();
            crate::ship::set_module_online(
                &mut health,
                energy.as_deref_mut().map(|energy| &mut energy.0),
                &module,
                true,
            );
            info!("module back online: {}", module.module.name);
        }
    }
}

pub(crate) fn step_ships(
    arena: Option<Res<Arena>>,
    mut ships: Query<(
        &mut ShipBody,
        &mut ShipSystems,
        Option<&crate::ship::ShipEnergy>,
    )>,
) {
    let bounds = arena.as_ref().map(|arena| arena.0);
    for (mut body, mut systems, energy) in &mut ships {
        let control = body.control;
        let thrust_grant = energy.map_or(1.0, |energy| energy.grants().thrusters);

        // Sync thruster enable flags and weapon cooldowns from module state.
        let mut reallocate = false;
        for index in 0..systems.modules.len() {
            let disruptive = systems.modules[index].disrupted > 0.0;
            let operational = systems.modules[index].operational;
            if let Some(thruster_index) = systems.modules[index].thruster
                && let Some(thruster) = body.params.thrusters.get_mut(thruster_index)
            {
                let enabled = operational && !disruptive;
                if thruster.enabled != enabled {
                    thruster.enabled = enabled;
                    reallocate = true;
                }
            }
            if let Some(weapon) = &mut systems.modules[index].weapon {
                weapon.state.update(alpha_sim::FIXED_DT);
            }
        }

        if reallocate {
            body.params.allocate();
        }
        body.params.bonus = systems.flight_bonus();
        let ShipBody {
            state,
            prev,
            params,
            ..
        } = &mut *body;
        *prev = *state;
        alpha_sim::flight::step_with_power(
            state,
            control,
            params,
            alpha_sim::FIXED_DT,
            thrust_grant,
        );

        if let Some(bounds) = &bounds {
            alpha_sim::arena::apply_border(state, bounds, alpha_sim::FIXED_DT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_sim::asteroid::{Asteroid, AsteroidRules};

    fn ai_ship(app: &mut App, team: Team, x: f32) -> Entity {
        app.world_mut()
            .spawn((
                ShipBody {
                    state: alpha_sim::flight::ShipState {
                        pos: Vec2::new(x, 0.0),
                        ..Default::default()
                    },
                    prev: alpha_sim::flight::ShipState::default(),
                    params: alpha_sim::flight::FlightParams::default(),
                    hull: crate::ship::tests::square_hull(10.0),
                    control: ControlInput::default(),
                },
                team,
                AiPilot {
                    order: AiOrder::Chase,
                    params: alpha_sim::ai::AiParams::default(),
                },
                AiTarget::default(),
                AiAvoid::default(),
                SelectedTarget { entity: None },
            ))
            .id()
    }

    fn rock(app: &mut App, x: f32) -> Entity {
        app.world_mut()
            .spawn(Rock(Asteroid::random(
                Vec2::new(x, 0.0),
                Vec2::ZERO,
                30.0,
                &AsteroidRules::default(),
                &mut alpha_sim::rng::Rng::new(1),
            )))
            .id()
    }

    #[test]
    fn the_players_ships_work_the_nearest_rock_when_there_is_no_hostile() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<FleetCommand>()
            .add_systems(Update, select_ai_targets);
        let near = rock(&mut app, 200.0);
        rock(&mut app, 600.0);
        let ally = ai_ship(&mut app, Team::Player, 0.0);
        let hostile = ai_ship(&mut app, Team::Hostile, 5000.0);
        app.update();
        // With a hostile about, it is the target; a hostile's own targets are
        // the player's ships, never rocks.
        assert_eq!(
            app.world().get::<AiTarget>(ally).unwrap().entity,
            Some(hostile)
        );
        assert_eq!(
            app.world().get::<AiTarget>(hostile).unwrap().entity,
            Some(ally)
        );

        app.world_mut().entity_mut(hostile).despawn();
        app.update();
        assert_eq!(
            app.world().get::<AiTarget>(ally).unwrap().entity,
            Some(near)
        );
    }

    #[test]
    fn a_hostile_never_targets_a_rock() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<FleetCommand>()
            .add_systems(Update, select_ai_targets);
        rock(&mut app, 100.0);
        let hostile = ai_ship(&mut app, Team::Hostile, 0.0);
        app.update();
        assert_eq!(app.world().get::<AiTarget>(hostile).unwrap().entity, None);
    }
}
