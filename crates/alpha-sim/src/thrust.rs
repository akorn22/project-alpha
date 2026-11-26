//! Thruster allocation: which thrusters fire for which pilot channel.
//!
//! A hull may put a thruster anywhere and point it anywhere. For each of the
//! six pilot channels (forward, retro, strafe left/right, turn left/right)
//! this works out how hard every enabled thruster should fire so the ship
//! moves along that channel and nothing else, where its thrusters allow it:
//!
//! * A thruster's pull is a vector `(force x, force y, torque / arm)`, all in
//!   force units, where `arm` is the largest thruster offset on the ship.
//! * A thruster is a candidate for a channel when its pull points mostly the
//!   channel's way (see [`MEMBER_COS`]), so a main drive never helps the ship
//!   turn only because it sits off-centre.
//! * Among the candidates the largest *pure* motion is found: the biggest
//!   target along the channel's axis that a bounded least-squares fit (each
//!   thruster between 0 and 1) reproduces with no force or torque left over.
//!   Opposing thrusters form couples this way, so two lateral thrusters at
//!   the bow and stern turn the ship without pushing it sideways.
//! * When no pure motion exists (a single lateral thruster at the bow, say),
//!   every candidate fires at full input and the ship moves crookedly, which
//!   is what the hull physically does.
//!
//! The result is one weight per thruster and channel, cached on the thruster
//! and recomputed only when the enabled set changes. Everything here is
//! deterministic: fixed sweep and bisection counts, no randomness.
//! Bounded least squares by cyclic coordinate descent:
//! <https://en.wikipedia.org/wiki/Coordinate_descent>.

use glam::Vec3;

use crate::flight::{Thruster, ThrusterControl};

/// Minimum cosine between a thruster's pull and a channel's axis for the
/// thruster to be a candidate for that channel.
pub const MEMBER_COS: f32 = 0.5;
/// Coordinate-descent sweeps per fit.
const SWEEPS: usize = 400;
/// Bisection steps when looking for the largest pure motion.
const BISECTIONS: usize = 18;
/// Largest leftover (relative to the target) still counted as pure motion.
const PURE_TOLERANCE: f32 = 1e-4;
/// Share of the one-sided maximum below which a channel has no pure motion.
const MIN_PURE_SHARE: f32 = 0.05;
/// Fitted weights below this are treated as zero.
const NOISE: f32 = 0.01;

/// Set the per-channel weights of every thruster. Disabled thrusters get zero.
pub fn allocate(thrusters: &mut [Thruster]) {
    let arm = thrusters
        .iter()
        .map(|thruster| thruster.offset.length())
        .fold(1.0_f32, f32::max);
    let pulls: Vec<Vec3> = thrusters
        .iter()
        .map(|thruster| {
            let force = thruster.direction * thruster.thrust;
            Vec3::new(force.x, force.y, thruster.offset.perp_dot(force) / arm)
        })
        .collect();
    for thruster in thrusters.iter_mut() {
        thruster.weights = [0.0; 6];
    }
    for channel in ThrusterControl::ALL {
        let axis = channel.axis();
        let members: Vec<usize> = (0..thrusters.len())
            .filter(|&index| {
                let pull = pulls[index];
                thrusters[index].enabled
                    && pull.length() > f32::EPSILON
                    && pull.dot(axis) >= MEMBER_COS * pull.length()
            })
            .collect();
        if members.is_empty() {
            continue;
        }
        let columns: Vec<Vec3> = members.iter().map(|&index| pulls[index]).collect();
        let weights = channel_weights(&columns, axis);
        for (slot, &index) in members.iter().enumerate() {
            thrusters[index].weights[channel.index()] = weights[slot];
        }
    }
}

/// Weights in `[0, 1]` for the candidate pulls of one channel.
fn channel_weights(columns: &[Vec3], axis: Vec3) -> Vec<f32> {
    let reach: f32 = columns.iter().map(|pull| pull.dot(axis).max(0.0)).sum();
    let mut weights = vec![0.0; columns.len()];
    if reach <= f32::EPSILON {
        return weights;
    }
    let pure = |target: f32, weights: &mut Vec<f32>| {
        let leftover = fit(columns, axis * target, weights);
        leftover <= PURE_TOLERANCE * target
    };
    if pure(reach, &mut weights) {
        return weights;
    }
    let (mut low, mut high) = (0.0_f32, reach);
    for _ in 0..BISECTIONS {
        let middle = f32::midpoint(low, high);
        if pure(middle, &mut weights) {
            low = middle;
        } else {
            high = middle;
        }
    }
    if low < MIN_PURE_SHARE * reach {
        // No clean motion exists: everything that pushes this way fires.
        return columns
            .iter()
            .map(|pull| if pull.dot(axis) > 0.0 { 1.0 } else { 0.0 })
            .collect();
    }
    pure(low, &mut weights);
    // Bisection stops just inside the tolerance; weights that small are fit
    // noise, not a thruster that belongs in the solution.
    for weight in &mut weights {
        if *weight < NOISE {
            *weight = 0.0;
        }
    }
    weights
}

/// Fit `sum(weights[i] * columns[i]) ~ target` with every weight in `[0, 1]`
/// and a small ridge so the answer is unique. Returns the leftover length.
fn fit(columns: &[Vec3], target: Vec3, weights: &mut [f32]) -> f32 {
    let (total, count) = columns
        .iter()
        .fold((0.0_f32, 0.0_f32), |(total, count), pull| {
            (total + pull.length_squared(), count + 1.0)
        });
    let ridge = 1e-5 * total / count.max(1.0);
    weights.fill(0.0);
    let mut leftover = target;
    for _ in 0..SWEEPS {
        for (index, pull) in columns.iter().enumerate() {
            let wanted =
                (pull.dot(leftover) - ridge * weights[index]) / (pull.length_squared() + ridge);
            let updated = (weights[index] + wanted).clamp(0.0, 1.0);
            leftover -= *pull * (updated - weights[index]);
            weights[index] = updated;
        }
    }
    leftover.length()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    fn thruster(offset: Vec2, angle: f32, thrust: f32) -> Thruster {
        Thruster::new(offset, Vec2::from_angle(angle), thrust)
    }

    /// Net force and torque of a channel at full input.
    fn effect(thrusters: &[Thruster], channel: ThrusterControl) -> (Vec2, f32) {
        let (mut force, mut torque) = (Vec2::ZERO, 0.0);
        for thruster in thrusters {
            let level = thruster.weights[channel.index()].clamp(0.0, 1.0);
            let pushed = thruster.direction * thruster.thrust * level;
            force += pushed;
            torque += thruster.offset.perp_dot(pushed);
        }
        (force, torque)
    }

    #[test]
    fn a_symmetric_pair_of_mains_fires_together_without_yaw() {
        let mut thrusters = vec![
            thruster(Vec2::new(-24.0, 5.0), 0.0, 1900.0),
            thruster(Vec2::new(-24.0, -5.0), 0.0, 1900.0),
        ];
        allocate(&mut thrusters);
        let (force, torque) = effect(&thrusters, ThrusterControl::Main);
        assert!((force.x - 3800.0).abs() < 40.0, "force {force}");
        assert!(torque.abs() < 40.0, "torque {torque}");
    }

    #[test]
    fn a_lost_main_drive_is_compensated_by_the_other_one() {
        let mut thrusters = vec![
            thruster(Vec2::new(-24.0, 5.0), 0.0, 1900.0),
            thruster(Vec2::new(-24.0, -5.0), 0.0, 1900.0),
            thruster(Vec2::new(-24.0, 12.0), 0.0, 1900.0),
        ];
        thrusters[2].enabled = false;
        allocate(&mut thrusters);
        let (force, torque) = effect(&thrusters, ThrusterControl::Main);
        assert!(force.x > 1000.0, "still pushes forward, got {force}");
        assert!(torque.abs() < 0.05 * force.x * 12.0, "torque {torque}");
    }

    #[test]
    fn a_bow_and_stern_couple_turns_without_a_sideways_push() {
        let mut thrusters = vec![
            thruster(Vec2::new(40.0, 0.0), std::f32::consts::FRAC_PI_2, 100.0),
            thruster(Vec2::new(-40.0, 0.0), -std::f32::consts::FRAC_PI_2, 100.0),
            thruster(Vec2::new(-40.0, 0.0), 0.0, 1000.0),
        ];
        allocate(&mut thrusters);
        let (force, torque) = effect(&thrusters, ThrusterControl::TurnLeft);
        assert!(force.length() < 5.0, "no net push, got {force}");
        assert!((torque - 8000.0).abs() < 200.0, "torque {torque}");
        assert_eq!(
            thrusters[2].weights[ThrusterControl::TurnLeft.index()],
            0.0,
            "a main drive is not a turn thruster"
        );
    }

    #[test]
    fn a_lone_lateral_thruster_fires_and_the_ship_turns_crookedly() {
        let mut thrusters = vec![thruster(
            Vec2::new(22.0, -15.0),
            std::f32::consts::FRAC_PI_2,
            28.0,
        )];
        allocate(&mut thrusters);
        assert_eq!(thrusters[0].weights[ThrusterControl::TurnLeft.index()], 1.0);
        assert_eq!(
            thrusters[0].weights[ThrusterControl::TurnRight.index()],
            0.0
        );
    }

    #[test]
    fn an_angled_off_centre_thruster_still_contributes_to_forward() {
        let mut thrusters = vec![
            thruster(Vec2::new(-20.0, 8.0), 0.3, 1000.0),
            thruster(Vec2::new(-20.0, -8.0), -0.3, 1000.0),
        ];
        allocate(&mut thrusters);
        let (force, torque) = effect(&thrusters, ThrusterControl::Main);
        assert!(force.x > 1800.0 && force.y.abs() < 40.0, "force {force}");
        assert!(torque.abs() < 100.0, "torque {torque}");
    }

    #[test]
    fn disabled_thrusters_never_fire() {
        let mut thrusters = vec![thruster(Vec2::new(-20.0, 0.0), 0.0, 1000.0)];
        thrusters[0].enabled = false;
        allocate(&mut thrusters);
        assert_eq!(thrusters[0].weights, [0.0; 6]);
    }
}
