//! Ship-vs-ship collision: separate, bounce, damage both hulls and a nearby
//! module. High closing speeds are meant to hurt; the AI gets a matching
//! avoidance nudge in `flight::apply_ai_input`.

use alpha_content::defs::ModuleKind;
use alpha_sim::collision::{CircleBody, collide_circles};
use alpha_sim::damage::DamageType;
use bevy::ecs::system::ParamSet;
use bevy::prelude::*;
use std::collections::BTreeMap;

use crate::content::CombatRules;
use crate::ship::{Health, PlayerShip, ShipBody, ShipEnergy, ShipSystems};
use crate::state::AppState;
use crate::visuals::{self, FxRng};

/// Closing speed below this is a bump, not damage.
const DAMAGE_THRESHOLD: f32 = 40.0;
const DAMAGE_PER_SPEED: f32 = 0.5;
const MAX_COLLISION_DAMAGE: f32 = 140.0;

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn burst_count(closing: f32) -> usize {
    // Visual-only count; closing is a positive speed.
    ((closing / 25.0) as usize).clamp(4, 18)
}

#[allow(clippy::type_complexity, clippy::too_many_lines)]
pub fn ship_collisions(
    mut commands: Commands,
    mut fx: ResMut<FxRng>,
    rules: Option<Res<CombatRules>>,
    mut sets: ParamSet<(
        Query<(Entity, &ShipBody, &Health)>,
        Query<(
            Entity,
            &mut ShipBody,
            &mut Health,
            &mut ShipSystems,
            Option<&PlayerShip>,
            Option<&mut ShipEnergy>,
        )>,
    )>,
    mut next: ResMut<NextState<AppState>>,
) {
    // Snapshot every living ship. Sort by entity so the response is
    // deterministic regardless of query iteration order.
    let mut bodies: Vec<(Entity, CircleBody)> = {
        let live = sets.p0();
        live.iter()
            .filter(|(_, _, health)| !health.is_destroyed())
            .map(|(entity, body, _)| {
                (
                    entity,
                    CircleBody {
                        pos: body.state.pos,
                        vel: body.state.vel,
                        radius: body.radius,
                        mass: body.params.mass,
                    },
                )
            })
            .collect()
    };
    bodies.sort_by_key(|(entity, _)| entity.to_bits());

    let mut impacts: Vec<(Entity, Entity, f32, Vec2)> = Vec::new();
    for i in 0..bodies.len() {
        for j in (i + 1)..bodies.len() {
            let (entity_a, body_a) = bodies[i];
            let (entity_b, body_b) = bodies[j];
            let mut a = body_a;
            let mut b = body_b;
            if let Some(impact) = collide_circles(&mut a, &mut b, 0.55) {
                bodies[i].1 = a;
                bodies[j].1 = b;
                impacts.push((entity_a, entity_b, impact.closing_speed, impact.point));
            }
        }
    }

    if impacts.is_empty() {
        return;
    }

    let rules = rules
        .as_ref()
        .map_or_else(CombatRules::default, |rules| **rules);
    let mut p1 = sets.p1();
    for (entity, body) in &bodies {
        if let Ok((_, mut live_body, _, _, _, _)) = p1.get_mut(*entity) {
            live_body.state.pos = body.pos;
            live_body.state.vel = body.vel;
        }
    }

    let mut damage: BTreeMap<Entity, (f32, Vec2)> = BTreeMap::new();
    for (a, b, closing, point) in &impacts {
        let amount =
            ((closing - DAMAGE_THRESHOLD).max(0.0) * DAMAGE_PER_SPEED).min(MAX_COLLISION_DAMAGE);
        if amount > 0.0 {
            info!(closing = closing, damage = amount, "ship collision");
            damage
                .entry(*a)
                .and_modify(|entry| entry.0 += amount)
                .or_insert((amount, *point));
            damage
                .entry(*b)
                .and_modify(|entry| entry.0 += amount)
                .or_insert((amount, *point));
            visuals::spawn_burst(
                &mut commands,
                &mut fx.0,
                *point,
                Color::srgb(1.0, 0.8, 0.45),
                burst_count(*closing),
            );
        }
    }

    for (entity, (amount, point)) in damage {
        let Ok((_, body, mut health, mut systems, player, mut energy)) = p1.get_mut(entity) else {
            continue;
        };

        let local_impact = Vec2::from_angle(-body.state.heading).rotate(point - body.state.pos);
        if let Some(shield) = &mut health.shield {
            shield.overload_time = rules.shield_overload_time;
        }
        let result =
            health.resolve_hit_with_rules(local_impact, amount, DamageType::Kinetic, &rules.damage);
        let module_damage =
            result.structure_damage * rules.damage.profile(DamageType::Kinetic).module_damage * 0.5;
        if module_damage > 0.0
            && let Some(index) = systems.nearest_module(local_impact, body.radius * 2.0)
        {
            let module_name = systems.modules[index].module.name.clone();
            let disabled_module = systems.modules[index].module.clone();
            if systems.damage_module(index, module_damage) {
                health.apply_disabled_module(&disabled_module);
                if let Some(energy) = energy.as_deref_mut() {
                    match disabled_module.effect {
                        ModuleKind::Reactor { power } => energy.disable_reactor(power),
                        ModuleKind::Battery { capacity } => energy.disable_battery(capacity),
                        _ => {}
                    }
                }
                info!("module destroyed by collision: {module_name}");
            }
        }

        if result.shield_collapsed {
            let mut rng = systems.rng;
            let disrupted = systems.disrupt(
                rules.shield_disruption_count as usize,
                rules.shield_disruption_time,
                &mut rng,
            );
            systems.rng = rng;
            for index in disrupted {
                let name = systems.modules[index].module.name.clone();
                info!(module = %name, "collision shield collapse disrupted a system");
            }
        }

        if result.destroyed {
            commands.entity(entity).despawn();
            if player.is_some() {
                next.set(AppState::Dead);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_sim::damage::Structure;
    use alpha_sim::flight::{ControlInput, FlightParams, ShipState};

    fn test_ship(pos: Vec2, vel: Vec2, hull: f32) -> (ShipBody, Health, ShipSystems) {
        (
            ShipBody {
                state: ShipState {
                    pos,
                    vel,
                    ..Default::default()
                },
                prev: ShipState::default(),
                params: FlightParams {
                    mass: 10.0,
                    ..Default::default()
                },
                radius: 10.0,
                control: ControlInput::default(),
            },
            Health {
                structure: Structure::new(hull),
                armor: Vec::new(),
                shield: None,
            },
            ShipSystems::default(),
        )
    }

    #[test]
    fn overlapping_ships_are_separated_and_damaged() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<FxRng>()
            .init_resource::<NextState<AppState>>()
            .add_systems(Update, ship_collisions);

        let (a_body, a_health, a_systems) = test_ship(Vec2::ZERO, Vec2::new(100.0, 0.0), 100.0);
        let (b_body, b_health, b_systems) =
            test_ship(Vec2::new(15.0, 0.0), Vec2::new(-100.0, 0.0), 100.0);
        let a = app.world_mut().spawn((a_body, a_health, a_systems)).id();
        let b = app.world_mut().spawn((b_body, b_health, b_systems)).id();

        app.update();

        let a_body = app.world().get::<ShipBody>(a).unwrap();
        let b_body = app.world().get::<ShipBody>(b).unwrap();
        assert!(
            a_body.state.pos.distance(b_body.state.pos) > 19.9,
            "positions {} / {}",
            a_body.state.pos,
            b_body.state.pos
        );
        assert!(
            app.world().get::<Health>(a).unwrap().structure.current < 100.0,
            "a should take collision damage"
        );
        assert!(
            app.world().get::<Health>(b).unwrap().structure.current < 100.0,
            "b should take collision damage"
        );
        assert!(a_body.state.vel.x < 0.0, "a should be bounced back");
        assert!(b_body.state.vel.x > 0.0, "b should be bounced back");
    }
}
