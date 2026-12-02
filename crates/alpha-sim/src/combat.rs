//! Weapons, projectiles and their resolved flight envelopes, without any ECS.
//!
//! A weapon is a cadence plus a `Shot` description; the game decides where the
//! shot spawns (a hardpoint or turret) and which entity owns it.

use crate::damage::DamageType;
use crate::energy::EnergyState;
use crate::rng::Rng;
use glam::Vec2;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectileKind {
    #[default]
    Ballistic,
    Hitscan,
    Rocket,
    Beam,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FuelSpec {
    /// Acceleration along the projectile's current heading while fuel remains.
    pub accel: f32,
    /// Seconds of fuel.
    pub fuel_time: f32,
}

impl Default for FuelSpec {
    fn default() -> Self {
        Self {
            accel: 0.0,
            fuel_time: 0.0,
        }
    }
}

/// Resolved projectile behaviour and its computed flight envelope.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GuidanceSpec {
    /// Time before the seeker activates. Zero acquires immediately.
    pub blind_fire: f32,
    /// Maximum heading change rate while fuel remains.
    pub turn_rate: f32,
    pub seek_range: f32,
    /// Half-angle around the projectile heading for acquisition.
    pub seek_cone: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProjectileSpec {
    pub kind: ProjectileKind,
    /// Muzzle speed relative to the shooter. Unused by hitscan/beam.
    pub speed: f32,
    /// Mass used for impulse transfer.
    pub mass: f32,
    pub radius: f32,
    pub lifetime: f32,
    /// 1/s velocity damping. 0 keeps constant speed.
    pub drag: f32,
    pub thrust: Option<FuelSpec>,
    /// Full-damage distance for hitscan/beam; the input for max range.
    pub damage_distance: Option<f32>,
    /// Fraction of `damage_distance` over which damage falls to zero.
    pub falloff_fraction: f32,
    pub blast_radius: Option<f32>,
    /// Hit points for point-defence-targetable rockets.
    pub health: Option<f32>,
    pub anti_projectile: bool,
    /// Armour penetration multiplier of a direct hit.
    pub penetration: f32,
    /// Armour penetration multiplier of the blast.
    pub blast_penetration: f32,
    pub guidance: Option<GuidanceSpec>,
    /// Share of an asteroid's ore that survives a hit from this weapon.
    pub mining_efficiency: f32,
}

impl Default for ProjectileSpec {
    fn default() -> Self {
        Self {
            kind: ProjectileKind::Ballistic,
            speed: 700.0,
            mass: 0.02,
            radius: 3.0,
            lifetime: 2.0,
            drag: 0.0,
            thrust: None,
            damage_distance: None,
            falloff_fraction: 0.05,
            blast_radius: None,
            health: None,
            anti_projectile: false,
            penetration: 1.0,
            blast_penetration: 0.5,
            guidance: None,
            mining_efficiency: 0.0,
        }
    }
}

impl ProjectileSpec {
    #[must_use]
    pub fn is_hitscan(self) -> bool {
        matches!(self.kind, ProjectileKind::Hitscan | ProjectileKind::Beam)
    }

    #[must_use]
    pub fn is_rocket(self) -> bool {
        matches!(self.kind, ProjectileKind::Rocket)
    }

    /// Nominal range for a shooter at rest relative to the target.
    #[must_use]
    pub fn nominal_range(self) -> f32 {
        if self.is_hitscan() {
            let distance = self.damage_distance.unwrap_or(0.0).max(0.0);
            distance * (1.0 + self.falloff_fraction.max(0.0))
        } else if self.is_rocket() {
            self.rocket_range()
        } else {
            ballistic_range(self.speed, self.lifetime, self.drag)
        }
    }

    /// Damage multiplier at a hit distance. Non-hitscan projectiles do full
    /// damage until they expire.
    #[must_use]
    pub fn damage_factor(self, distance: f32) -> f32 {
        let Some(damage_distance) = self.damage_distance.filter(|value| *value > 0.0) else {
            return 1.0;
        };
        if distance <= damage_distance {
            return 1.0;
        }
        let falloff = damage_distance * self.falloff_fraction.max(0.0);
        if falloff <= f32::EPSILON {
            return 0.0;
        }
        1.0 - ((distance - damage_distance) / falloff).clamp(0.0, 1.0)
    }

    fn rocket_range(self) -> f32 {
        let fuel = self.thrust.unwrap_or_default();
        let boost_time = fuel.fuel_time.clamp(0.0, self.lifetime.max(0.0));
        if fuel.accel <= 0.0 || boost_time <= 0.0 {
            return ballistic_range(self.speed, self.lifetime, self.drag);
        }
        let drag = self.drag.max(0.0);
        if drag <= f32::EPSILON {
            let boost_distance =
                self.speed * boost_time + 0.5 * fuel.accel * boost_time * boost_time;
            let end_speed = self.speed + fuel.accel * boost_time;
            return boost_distance + end_speed * (self.lifetime - boost_time).max(0.0);
        }
        let term = fuel.accel / drag;
        let boost_distance =
            term * boost_time + ((self.speed - term) / drag) * (1.0 - (-drag * boost_time).exp());
        let end_speed = term + (self.speed - term) * (-drag * boost_time).exp();
        boost_distance
            + (end_speed / drag) * (1.0 - (-drag * (self.lifetime - boost_time).max(0.0)).exp())
    }
}

/// Where to aim so a shot fired from `shooter` at `speed` meets a target
/// moving in a straight line. Shots inherit the shooter's velocity, so the
/// intercept is solved in the shooter's frame:
/// `|r + w·t| = speed·t` with `r` the relative position and `w` the relative
/// velocity. Hitscan weapons (infinite `speed`) aim at the target itself; when
/// no intercept exists the target's position is returned.
#[must_use]
pub fn lead_point(
    shooter: Vec2,
    shooter_vel: Vec2,
    target: Vec2,
    target_vel: Vec2,
    speed: f32,
) -> Vec2 {
    if !speed.is_finite() || speed <= f32::EPSILON {
        return target;
    }
    let offset = target - shooter;
    let relative = target_vel - shooter_vel;
    // Quadratic in t: (w·w − s²)t² + 2(r·w)t + r·r = 0.
    let quadratic = relative.length_squared() - speed * speed;
    let linear = 2.0 * offset.dot(relative);
    let constant = offset.length_squared();
    let time = if quadratic.abs() <= f32::EPSILON {
        (linear.abs() > f32::EPSILON).then(|| -constant / linear)
    } else {
        let discriminant = linear * linear - 4.0 * quadratic * constant;
        (discriminant >= 0.0).then(|| {
            let root = discriminant.sqrt();
            let first = (-linear - root) / (2.0 * quadratic);
            let second = (-linear + root) / (2.0 * quadratic);
            match (first > 0.0, second > 0.0) {
                (true, true) => first.min(second),
                (true, false) => first,
                _ => second,
            }
        })
    };
    match time.filter(|time| *time > 0.0) {
        Some(time) => target + relative * time,
        None => target,
    }
}

fn ballistic_range(speed: f32, lifetime: f32, drag: f32) -> f32 {
    if drag <= f32::EPSILON {
        speed.max(0.0) * lifetime.max(0.0)
    } else {
        (speed.max(0.0) / drag) * (1.0 - (-drag * lifetime.max(0.0)).exp())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FiringSpec {
    /// Shots in one trigger pull.
    pub burst: u32,
    /// Seconds between shots in a burst. Zero fires them in the same tick.
    pub interval: f32,
    /// Seconds after the last shot before another burst can start.
    pub cooldown: f32,
}

impl Default for FiringSpec {
    fn default() -> Self {
        Self {
            burst: 1,
            interval: 0.0,
            cooldown: 0.15,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AmmoSpec {
    pub capacity: u32,
    pub reload_time: f32,
    pub reload_amount: u32,
    /// `None` means unlimited reloads.
    pub max_reloads: Option<u32>,
}

impl Default for AmmoSpec {
    fn default() -> Self {
        Self {
            capacity: 1,
            reload_time: 1.0,
            reload_amount: 1,
            max_reloads: None,
        }
    }
}

/// Resolved weapon numbers, copied from content at spawn time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeaponSpec {
    pub damage: f32,
    pub damage_type: DamageType,
    pub firing: FiringSpec,
    pub ammo: Option<AmmoSpec>,
    /// Random cone half-angle in radians.
    pub spread: f32,
    pub projectile: ProjectileSpec,
    /// Damage per second for held beam weapons.
    pub beam_dps: Option<f32>,
    /// Energy paid in full for every projectile/pulse shot.
    pub energy_per_shot: f32,
    /// Energy drawn per second while a beam is firing. Also scales its DPS by
    /// the beam energy grant.
    pub energy_per_second: f32,
    /// Tracking rate used while slewing inside the mount's arc.
    pub turn_rate: f32,
}

impl Default for WeaponSpec {
    fn default() -> Self {
        Self {
            damage: 5.0,
            damage_type: DamageType::Kinetic,
            firing: FiringSpec::default(),
            ammo: None,
            spread: 0.0,
            projectile: ProjectileSpec::default(),
            beam_dps: None,
            energy_per_shot: 0.0,
            energy_per_second: 0.0,
            turn_rate: 0.0,
        }
    }
}

impl WeaponSpec {
    /// Damage per second over repeated trigger pulls, including burst cadence.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn sustained_dps(self) -> f32 {
        if let Some(dps) = self.beam_dps {
            return dps;
        }
        let burst = self.firing.burst.max(1);
        let cycle =
            (burst - 1) as f32 * self.firing.interval.max(0.0) + self.firing.cooldown.max(0.0);
        if cycle > f32::EPSILON {
            burst as f32 * self.damage / cycle
        } else {
            0.0
        }
    }
}

/// Per-weapon state that lives on a ship.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeaponState {
    cooldown: f32,
    burst_remaining: u32,
    burst_timer: f32,
    rounds: u32,
    reload_timer: f32,
    reloads_left: u32,
    ammo_capacity: u32,
    reload_amount: u32,
}

impl Default for WeaponState {
    fn default() -> Self {
        Self {
            cooldown: 0.0,
            burst_remaining: 0,
            burst_timer: 0.0,
            rounds: 0,
            reload_timer: 0.0,
            reloads_left: 0,
            ammo_capacity: 0,
            reload_amount: 0,
        }
    }
}

impl WeaponState {
    #[must_use]
    pub fn from_spec(spec: &WeaponSpec) -> Self {
        let (rounds, reloads_left, ammo_capacity, reload_amount) = match spec.ammo {
            Some(ammo) => (
                ammo.capacity,
                ammo.max_reloads.unwrap_or(u32::MAX),
                ammo.capacity,
                ammo.reload_amount,
            ),
            None => (u32::MAX, u32::MAX, u32::MAX, 0),
        };
        Self {
            cooldown: 0.0,
            burst_remaining: 0,
            burst_timer: 0.0,
            rounds,
            reload_timer: 0.0,
            reloads_left,
            ammo_capacity,
            reload_amount,
        }
    }

    #[must_use]
    pub fn ready(&self) -> bool {
        self.cooldown <= 0.0 && self.reload_timer <= 0.0
    }

    #[must_use]
    pub fn cooldown(&self) -> f32 {
        self.cooldown.max(0.0)
    }

    #[must_use]
    pub fn rounds(&self) -> u32 {
        self.rounds
    }

    #[must_use]
    pub fn reloading(&self) -> bool {
        self.reload_timer > 0.0
    }

    /// Seconds until the current reload finishes, 0 when not reloading.
    #[must_use]
    pub fn reload_remaining(&self) -> f32 {
        self.reload_timer.max(0.0)
    }

    #[must_use]
    pub fn reloads_left(&self) -> u32 {
        self.reloads_left
    }

    pub fn update(&mut self, dt: f32) {
        self.cooldown = (self.cooldown - dt).max(0.0);
        if self.reload_timer > 0.0 {
            let was_reloading = self.reload_timer;
            self.reload_timer = (self.reload_timer - dt).max(0.0);
            if was_reloading > 0.0 && self.reload_timer <= 0.0 {
                self.rounds = self
                    .rounds
                    .saturating_add(self.reload_amount)
                    .min(self.ammo_capacity);
            }
        }
        if self.burst_timer > 0.0 {
            self.burst_timer = (self.burst_timer - dt).max(0.0);
        }
    }

    /// Fire if the cooldown, burst cadence and ammo allow it.
    ///
    /// `aim` is the world-space firing angle. Spread is applied here so every
    /// projectile/hitscan follows the same deterministic rule. This variant is
    /// for unmetered callers and tests; the game uses
    /// [`Self::try_fire_with_energy`].
    pub fn try_fire(&mut self, spec: &WeaponSpec, aim: f32, rng: &mut Rng) -> Option<Shot> {
        self.try_fire_with_energy(spec, aim, rng, None)
    }

    /// Fire while paying the discrete per-shot energy cost.
    pub fn try_fire_with_energy(
        &mut self,
        spec: &WeaponSpec,
        aim: f32,
        rng: &mut Rng,
        energy: Option<&mut EnergyState>,
    ) -> Option<Shot> {
        if !self.ready() {
            return None;
        }
        if self.reload_timer > 0.0 {
            return None;
        }

        if self.burst_remaining == 0 {
            if self.cooldown > 0.0 {
                return None;
            }
            let Some(ammo) = spec.ammo else {
                self.burst_remaining = spec.firing.burst.max(1);
                self.burst_timer = 0.0;
                return self.fire_one(spec, aim, rng, energy);
            };
            if self.rounds == 0 {
                self.start_reload(ammo);
                return None;
            }
            self.burst_remaining = spec.firing.burst.max(1).min(self.rounds);
            self.burst_timer = 0.0;
        }

        if self.burst_timer > 0.0 {
            return None;
        }
        if let Some(ammo) = spec.ammo
            && self.rounds == 0
        {
            self.start_reload(ammo);
            return None;
        }
        self.fire_one(spec, aim, rng, energy)
    }

    fn fire_one(
        &mut self,
        spec: &WeaponSpec,
        aim: f32,
        rng: &mut Rng,
        energy: Option<&mut EnergyState>,
    ) -> Option<Shot> {
        if let Some(ammo) = spec.ammo
            && self.rounds == 0
        {
            self.start_reload(ammo);
            return None;
        }
        if let Some(energy) = energy
            && !energy.try_spend(spec.energy_per_shot)
        {
            return None;
        }
        if spec.ammo.is_some() {
            self.rounds -= 1;
        }
        self.burst_remaining = self.burst_remaining.saturating_sub(1);
        if self.burst_remaining > 0 {
            self.burst_timer = spec.firing.interval.max(0.0);
        } else {
            self.cooldown = spec.firing.cooldown.max(0.0);
        }
        if let Some(ammo) = spec.ammo
            && self.rounds == 0
            && self.reload_timer <= 0.0
        {
            self.start_reload(ammo);
        }

        let angle = aim + rng.symmetric(spec.spread);
        let direction = Vec2::from_angle(angle);
        Some(Shot {
            velocity: direction * spec.projectile.speed,
            damage: spec.damage,
            damage_type: spec.damage_type,
            projectile: spec.projectile,
        })
    }

    fn start_reload(&mut self, ammo: AmmoSpec) {
        if self.reload_timer > 0.0 || self.reloads_left == 0 || self.rounds >= ammo.capacity {
            return;
        }
        self.reload_timer = ammo.reload_time.max(0.0);
        self.reloads_left = self.reloads_left.saturating_sub(1);
        self.burst_remaining = 0;
    }
}

/// What a shot does when it leaves the barrel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub velocity: Vec2,
    pub damage: f32,
    pub damage_type: DamageType,
    pub projectile: ProjectileSpec,
}

/// A projectile in flight.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Projectile {
    pub pos: Vec2,
    pub vel: Vec2,
    pub damage: f32,
    pub damage_type: DamageType,
    pub projectile: ProjectileSpec,
    /// Seconds left before it despawns.
    pub ttl: f32,
    pub age: f32,
    /// Hit points for point-defence-targetable rockets.
    pub health: f32,
}

impl Projectile {
    #[must_use]
    pub fn from_shot(pos: Vec2, shot: &Shot) -> Self {
        Self {
            pos,
            vel: shot.velocity,
            damage: shot.damage,
            damage_type: shot.damage_type,
            projectile: shot.projectile,
            ttl: shot.projectile.lifetime,
            age: 0.0,
            health: shot.projectile.health.unwrap_or(0.0),
        }
    }

    /// Turn the velocity toward a desired heading while the projectile has fuel.
    pub fn steer(&mut self, desired_angle: f32, turn_rate: f32, dt: f32) {
        let Some(fuel) = self.projectile.thrust else {
            return;
        };
        if self.age >= fuel.fuel_time || turn_rate <= 0.0 {
            return;
        }
        let speed = self.vel.length();
        if speed <= f32::EPSILON {
            return;
        }
        let current = self.vel.to_angle();
        let difference = crate::math::angle_difference(current, desired_angle);
        let turn = difference.clamp(-turn_rate * dt, turn_rate * dt);
        self.vel = Vec2::from_angle(current + turn) * speed;
    }

    /// Advance the projectile and report whether it is still alive.
    ///
    /// Returns the position it travelled through, which a swept collision
    /// check can use at high speeds.
    pub fn step(&mut self, dt: f32) -> Option<(Vec2, Vec2)> {
        if let Some(fuel) = self.projectile.thrust
            && self.age < fuel.fuel_time
            && fuel.accel > 0.0
        {
            let direction = self.vel.normalize_or_zero();
            self.vel += direction * fuel.accel * dt;
        }
        self.vel /= 1.0 + self.projectile.drag.max(0.0) * dt;
        let from = self.pos;
        self.pos += self.vel * dt;
        self.ttl -= dt;
        self.age += dt;
        (self.ttl > 0.0).then_some((from, self.pos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_gates_firing() {
        let spec = WeaponSpec {
            firing: FiringSpec {
                cooldown: 0.5,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut state = WeaponState::from_spec(&spec);
        let mut rng = Rng::new(1);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_none());
        state.update(0.25);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_none());
        state.update(0.25);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
    }

    #[test]
    fn sustained_dps_accounts_for_bursts_and_beams() {
        let coilgun = WeaponSpec {
            damage: 12.0,
            firing: FiringSpec {
                burst: 3,
                interval: 0.08,
                cooldown: 0.4,
            },
            ..Default::default()
        };
        assert!((coilgun.sustained_dps() - 64.285_71).abs() < 1e-3);
        let beam = WeaponSpec {
            beam_dps: Some(45.0),
            ..coilgun
        };
        assert!((beam.sustained_dps() - 45.0).abs() < 1e-6);
    }

    #[test]
    fn burst_cadence_and_cooldown() {
        let spec = WeaponSpec {
            firing: FiringSpec {
                burst: 3,
                interval: 0.1,
                cooldown: 0.5,
            },
            ..Default::default()
        };
        let mut state = WeaponState::from_spec(&spec);
        let mut rng = Rng::new(1);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_none());
        state.update(0.1);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
        state.update(0.1);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_none());
        state.update(0.5);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
    }

    #[test]
    fn energy_cost_gates_shots_when_the_battery_is_empty() {
        use crate::energy::EnergyState;

        let spec = WeaponSpec {
            firing: FiringSpec {
                burst: 1,
                interval: 0.0,
                cooldown: 0.0,
            },
            energy_per_shot: 3.0,
            ..Default::default()
        };
        let mut energy = EnergyState::new(3.0, 0.0, true);
        let mut state = WeaponState::from_spec(&spec);
        let mut rng = Rng::new(1);
        assert!(
            state
                .try_fire_with_energy(&spec, 0.0, &mut rng, Some(&mut energy))
                .is_some()
        );
        assert!(
            state
                .try_fire_with_energy(&spec, 0.0, &mut rng, Some(&mut energy))
                .is_none(),
            "an empty battery must not fire an energy weapon"
        );
        assert!(!energy.try_spend(1.0));
    }

    #[test]
    fn magazine_reloads_after_empty() {
        let spec = WeaponSpec {
            firing: FiringSpec {
                burst: 1,
                interval: 0.0,
                cooldown: 0.0,
            },
            ammo: Some(AmmoSpec {
                capacity: 2,
                reload_time: 1.0,
                reload_amount: 2,
                max_reloads: None,
            }),
            ..Default::default()
        };
        let mut state = WeaponState::from_spec(&spec);
        let mut rng = Rng::new(2);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_none());
        assert!(state.reloading());
        state.update(1.0);
        assert!(!state.reloading());
        assert_eq!(state.rounds(), 2);
        assert!(state.try_fire(&spec, 0.0, &mut rng).is_some());
    }

    #[test]
    fn spread_stays_inside_the_cone() {
        let spec = WeaponSpec {
            spread: 0.1,
            firing: FiringSpec {
                cooldown: 0.0,
                ..Default::default()
            },
            projectile: ProjectileSpec {
                speed: 100.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut state = WeaponState::from_spec(&spec);
        let mut rng = Rng::new(9);
        for _ in 0..1000 {
            let shot = state.try_fire(&spec, 1.0, &mut rng).unwrap();
            let angle = shot.velocity.to_angle();
            assert!((angle - 1.0).abs() <= 0.1 + 1e-5);
            assert!((shot.velocity.length() - 100.0).abs() < 1e-3);
        }
    }

    #[test]
    fn projectiles_expire() {
        let shot = Shot {
            velocity: Vec2::X * 10.0,
            damage: 1.0,
            damage_type: DamageType::Kinetic,
            projectile: ProjectileSpec {
                speed: 10.0,
                lifetime: 0.5,
                radius: 1.0,
                ..Default::default()
            },
        };
        let mut projectile = Projectile::from_shot(Vec2::ZERO, &shot);
        let mut steps = 0;
        while projectile.step(0.1).is_some() {
            steps += 1;
        }
        assert!(steps > 0, "never travelled");
        assert!(projectile.ttl <= 0.0);
        assert!(
            projectile.pos.x > 4.0,
            "only travelled {}",
            projectile.pos.x
        );
    }

    #[test]
    fn ballistic_range_matches_speed_and_expiry() {
        let spec = ProjectileSpec {
            speed: 100.0,
            lifetime: 2.0,
            drag: 0.0,
            ..Default::default()
        };
        assert!((spec.nominal_range() - 200.0).abs() < 1e-4);
    }

    #[test]
    fn drag_reduces_ballistic_range() {
        let no_drag = ProjectileSpec {
            speed: 100.0,
            lifetime: 2.0,
            drag: 0.0,
            ..Default::default()
        };
        let with_drag = ProjectileSpec {
            drag: 0.5,
            ..no_drag
        };
        assert!(with_drag.nominal_range() < no_drag.nominal_range());
    }

    #[test]
    fn rocket_fuel_adds_range_and_then_coasts() {
        let rocket = ProjectileSpec {
            kind: ProjectileKind::Rocket,
            speed: 100.0,
            lifetime: 3.0,
            thrust: Some(FuelSpec {
                accel: 100.0,
                fuel_time: 1.0,
            }),
            ..Default::default()
        };
        assert!(rocket.nominal_range() > 300.0);
        let mut projectile = Projectile::from_shot(
            Vec2::ZERO,
            &Shot {
                velocity: Vec2::X * 100.0,
                damage: 1.0,
                damage_type: DamageType::Explosive,
                projectile: rocket,
            },
        );
        projectile.step(1.0);
        assert!(projectile.vel.x > 100.0, "fuel should accelerate");
        let speed_after_fuel = projectile.vel.x;
        projectile.step(1.0);
        assert!(
            (projectile.vel.x - speed_after_fuel).abs() < 1e-3,
            "coast should keep momentum"
        );
    }

    #[test]
    fn guided_rocket_can_steer_only_while_it_has_fuel() {
        let rocket = ProjectileSpec {
            kind: ProjectileKind::Rocket,
            speed: 100.0,
            lifetime: 5.0,
            thrust: Some(FuelSpec {
                accel: 20.0,
                fuel_time: 1.0,
            }),
            guidance: Some(GuidanceSpec {
                blind_fire: 0.0,
                turn_rate: std::f32::consts::FRAC_PI_2,
                seek_range: 500.0,
                seek_cone: 1.0,
            }),
            ..Default::default()
        };
        let mut projectile = Projectile::from_shot(
            Vec2::ZERO,
            &Shot {
                velocity: Vec2::X * 100.0,
                damage: 1.0,
                damage_type: DamageType::Explosive,
                projectile: rocket,
            },
        );
        projectile.steer(std::f32::consts::FRAC_PI_2, 10.0, 0.5);
        assert!(projectile.vel.y > 1.0, "rocket should turn");
        projectile.age = 2.0;
        let before = projectile.vel;
        projectile.steer(-std::f32::consts::FRAC_PI_2, 10.0, 0.5);
        assert_eq!(projectile.vel, before, "no fuel means no steering");
    }

    #[test]
    fn lead_point_meets_a_crossing_target() {
        let target = Vec2::new(300.0, 0.0);
        let target_vel = Vec2::new(0.0, 100.0);
        let aim = lead_point(Vec2::ZERO, Vec2::ZERO, target, target_vel, 600.0);
        // The shot and the target reach the aim point at the same time.
        let shot_time = aim.length() / 600.0;
        let target_time = (aim - target).length() / 100.0;
        assert!((shot_time - target_time).abs() < 1e-3);
        assert!(aim.y > 0.0, "aims ahead of the target");
    }

    #[test]
    fn lead_point_is_the_target_for_hitscan_and_hopeless_shots() {
        let target = Vec2::new(300.0, 0.0);
        let fleeing = Vec2::new(1000.0, 0.0);
        assert_eq!(
            lead_point(Vec2::ZERO, Vec2::ZERO, target, fleeing, f32::INFINITY),
            target
        );
        assert_eq!(
            lead_point(Vec2::ZERO, Vec2::ZERO, target, fleeing, 200.0),
            target
        );
    }

    #[test]
    fn lead_point_accounts_for_the_shooters_velocity() {
        // A shooter flying alongside the target needs no lead at all.
        let velocity = Vec2::new(0.0, 150.0);
        let target = Vec2::new(300.0, 0.0);
        let aim = lead_point(Vec2::ZERO, velocity, target, velocity, 600.0);
        assert!(aim.distance(target) < 1e-3);
    }

    #[test]
    fn laser_damage_falls_off_to_zero_at_max_range() {
        let laser = ProjectileSpec {
            kind: ProjectileKind::Hitscan,
            damage_distance: Some(100.0),
            falloff_fraction: 0.05,
            ..Default::default()
        };
        assert!((laser.nominal_range() - 105.0).abs() < 1e-4);
        assert_eq!(laser.damage_factor(100.0), 1.0);
        assert!(laser.damage_factor(102.5) < 1.0);
        assert_eq!(laser.damage_factor(105.0), 0.0);
    }
}
