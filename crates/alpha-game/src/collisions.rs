//! Ship-vs-ship collision: hulls overlap where their armour regions do. The
//! ships are separated, bounced with an impulse at the contact point (so an
//! off-centre impact spins them), and both hulls and a nearby module take
//! damage that grows with the impact's impulse (`collision_damage_scale` per
//! unit above `collision_min_impulse`), so heavy ships and high closing speeds
//! hurt. Ramming is meant to be dangerous; the AI gets a matching
//! avoidance nudge in `flight::apply_ai_input`.

use alpha_sim::collision::{ContactResponse, HullShape, RigidBody, hull_contact, resolve_contact};
use alpha_sim::damage::DamageType;
use bevy::ecs::system::ParamSet;
use bevy::prelude::*;
use std::collections::BTreeMap;

use crate::content::CombatRules;
use crate::ship::{Health, PlayerShip, ShipBody, ShipEnergy, ShipSystems, set_module_online};
use crate::state::AppState;
use crate::visuals::{self, FxRng};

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
    let mut bodies: Vec<(Entity, RigidBody, f32, HullShape)> = {
        let live = sets.p0();
        live.iter()
            .filter(|(_, _, health)| !health.is_destroyed())
            .map(|(entity, body, _)| {
                (
                    entity,
                    RigidBody {
                        pos: body.state.pos,
                        vel: body.state.vel,
                        angular_vel: body.state.angular_vel,
                        mass: body.params.mass,
                        inertia: body.params.inertia,
                    },
                    body.state.heading,
                    body.hull.clone(),
                )
            })
            .collect()
    };
    bodies.sort_by_key(|(entity, ..)| entity.to_bits());

    let rules = rules
        .as_ref()
        .map_or_else(CombatRules::default, |rules| **rules);
    let max_spin = rules.max_hit_spin.max(0.0);
    let mut impacts: Vec<(Entity, Entity, ContactResponse, Vec2)> = Vec::new();
    for i in 0..bodies.len() {
        for j in (i + 1)..bodies.len() {
            let (head, tail) = bodies.split_at_mut(j);
            let (entity_a, a, heading_a, hull_a) = &mut head[i];
            let (entity_b, b, heading_b, hull_b) = &mut tail[0];
            if let Some(contact) =
                hull_contact(a.pos, *heading_a, hull_a, b.pos, *heading_b, hull_b)
            {
                let spin = (a.angular_vel, b.angular_vel);
                let response = resolve_contact(a, b, &contact, 0.55);
                // Hull inertia is tuned for responsive flight, which would let
                // one impact spin a ship wildly; cap the spin it adds.
                a.angular_vel = spin.0 + (a.angular_vel - spin.0).clamp(-max_spin, max_spin);
                b.angular_vel = spin.1 + (b.angular_vel - spin.1).clamp(-max_spin, max_spin);
                impacts.push((*entity_a, *entity_b, response, contact.point));
            }
        }
    }

    if impacts.is_empty() {
        return;
    }

    let mut p1 = sets.p1();
    for (entity, body, _, _) in &bodies {
        if let Ok((_, mut live_body, _, _, _, _)) = p1.get_mut(*entity) {
            live_body.state.pos = body.pos;
            live_body.state.vel = body.vel;
            live_body.state.angular_vel = body.angular_vel;
        }
    }

    let mut damage: BTreeMap<Entity, (f32, Vec2)> = BTreeMap::new();
    for (a, b, response, point) in &impacts {
        let amount = rules.collision_damage_scale.max(0.0)
            * (response.impulse - rules.collision_min_impulse).max(0.0);
        if amount > 0.0 {
            info!(
                closing = response.closing_speed,
                impulse = response.impulse,
                damage = amount,
                "ship collision"
            );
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
                burst_count(response.closing_speed),
            );
        }
    }

    for (entity, (amount, point)) in damage {
        let Ok((_, body, mut health, mut systems, player, mut energy)) = p1.get_mut(entity) else {
            continue;
        };

        let local_impact = Vec2::from_angle(-body.state.heading).rotate(point - body.state.pos);
        let result =
            health.resolve_hit_with_rules(local_impact, amount, DamageType::Kinetic, &rules.damage);
        let module_damage =
            result.structure_damage * rules.damage.profile(DamageType::Kinetic).module_damage * 0.5;
        if module_damage > 0.0
            && let Some(index) = systems.nearest_module(local_impact, body.radius() * 2.0)
        {
            let module_name = systems.modules[index].module.name.clone();
            let disabled_module = systems.modules[index].module.clone();
            if systems.damage_module(index, module_damage) {
                set_module_online(
                    &mut health,
                    energy.as_deref_mut().map(|energy| &mut energy.0),
                    &disabled_module,
                    false,
                );
                info!("module disabled by collision: {module_name}");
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
    use alpha_sim::damage::{ShipHealth, Structure};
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
                    mass: 50.0,
                    ..Default::default()
                },
                hull: crate::ship::tests::square_hull(10.0),
                control: ControlInput::default(),
            },
            Health(ShipHealth::new(Structure::new(hull), Vec::new())),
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

    #[test]
    fn a_glancing_collision_spins_both_ships_within_the_cap() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<FxRng>()
            .init_resource::<NextState<AppState>>()
            .add_systems(Update, ship_collisions);

        // The hulls only overlap at one corner, above a's centre line.
        let (a_body, a_health, a_systems) = test_ship(Vec2::ZERO, Vec2::new(100.0, 0.0), 100.0);
        let (b_body, b_health, b_systems) =
            test_ship(Vec2::new(18.0, 15.0), Vec2::new(-100.0, 0.0), 100.0);
        let a = app.world_mut().spawn((a_body, a_health, a_systems)).id();
        let b = app.world_mut().spawn((b_body, b_health, b_systems)).id();
        app.update();

        let max_spin = CombatRules::default().max_hit_spin;
        for ship in [a, b] {
            let spin = app.world().get::<ShipBody>(ship).unwrap().state.angular_vel;
            assert!(spin.abs() > 0.01, "a glancing hit should spin the ship");
            assert!(spin.abs() <= max_spin + 1e-4, "spin {spin} exceeds the cap");
        }
    }

    /// Collision damage taken by ship `a` when two ships of `mass` meet head
    /// on at `closing` speed.
    fn head_on_damage(mass: f32, closing: f32) -> f32 {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<FxRng>()
            .init_resource::<NextState<AppState>>()
            .add_systems(Update, ship_collisions);
        let (mut a_body, a_health, a_systems) =
            test_ship(Vec2::ZERO, Vec2::new(closing * 0.5, 0.0), 1000.0);
        let (mut b_body, b_health, b_systems) =
            test_ship(Vec2::new(19.0, 0.0), Vec2::new(-closing * 0.5, 0.0), 1000.0);
        a_body.params.mass = mass;
        b_body.params.mass = mass;
        let a = app.world_mut().spawn((a_body, a_health, a_systems)).id();
        app.world_mut().spawn((b_body, b_health, b_systems));
        app.update();
        1000.0 - app.world().get::<Health>(a).unwrap().structure.current
    }

    #[test]
    fn collision_damage_follows_the_impulse() {
        assert_eq!(
            head_on_damage(50.0, 20.0),
            0.0,
            "a slow bump does no damage"
        );
        let light = head_on_damage(50.0, 200.0);
        let heavy = head_on_damage(400.0, 200.0);
        assert!(light > 0.0);
        assert!(heavy > light * 4.0, "light {light}, heavy {heavy}");
    }
}
