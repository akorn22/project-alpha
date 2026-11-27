//! Analytic orbits: the position at any time is a pure function of the orbit
//! and the clock, so it never drifts and a save needs no body state.

use glam::DVec2;
use std::f64::consts::{PI, TAU};

/// A Keplerian orbit around its parent in the plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orbit {
    pub semi_major: f64,
    /// `0` is a circle; must stay below `1`.
    pub eccentricity: f64,
    /// Direction of the closest point, in radians.
    pub periapsis_angle: f64,
    /// Mean anomaly at day 0, in radians.
    pub mean_anomaly: f64,
    /// Days per revolution. Negative orbits clockwise.
    pub period_days: f64,
}

#[allow(clippy::cast_precision_loss)] // segment counts are tiny
impl Orbit {
    /// A circular orbit.
    #[must_use]
    pub fn circular(radius: f64, phase: f64, period_days: f64) -> Self {
        Self {
            semi_major: radius,
            eccentricity: 0.0,
            periapsis_angle: 0.0,
            mean_anomaly: phase,
            period_days,
        }
    }

    #[must_use]
    pub fn periapsis(&self) -> f64 {
        self.semi_major * (1.0 - self.eccentricity)
    }

    #[must_use]
    pub fn apoapsis(&self) -> f64 {
        self.semi_major * (1.0 + self.eccentricity)
    }

    /// Points around the whole orbit, relative to the parent, for drawing.
    pub fn outline(&self, segments: usize) -> impl Iterator<Item = DVec2> + '_ {
        let minor = self.semi_major * (1.0 - self.eccentricity * self.eccentricity).sqrt();
        let rotation = DVec2::from_angle(self.periapsis_angle);
        (0..=segments).map(move |index| {
            let anomaly = TAU * index as f64 / segments as f64;
            rotation.rotate(DVec2::new(
                self.semi_major * (anomaly.cos() - self.eccentricity),
                minor * anomaly.sin(),
            ))
        })
    }

    /// Position relative to the parent at `day`.
    #[must_use]
    pub fn position(&self, day: f64) -> DVec2 {
        let mean = self.mean_anomaly + TAU * day / self.period_days;
        let anomaly = solve_kepler(mean, self.eccentricity);
        let minor = self.semi_major * (1.0 - self.eccentricity * self.eccentricity).sqrt();
        let local = DVec2::new(
            self.semi_major * (anomaly.cos() - self.eccentricity),
            minor * anomaly.sin(),
        );
        DVec2::from_angle(self.periapsis_angle).rotate(local)
    }
}

/// Solve Kepler's equation `M = E - e sin E` for the eccentric anomaly `E` by
/// Newton's method (<https://en.wikipedia.org/wiki/Kepler%27s_equation>).
/// Converges in a few steps for `e < 0.9`.
#[must_use]
pub fn solve_kepler(mean: f64, eccentricity: f64) -> f64 {
    // Wrap into (-pi, pi] so large clocks keep full precision.
    let mean = (mean + PI).rem_euclid(TAU) - PI;
    let mut anomaly = mean + eccentricity * mean.sin();
    for _ in 0..16 {
        let step =
            (anomaly - eccentricity * anomaly.sin() - mean) / (1.0 - eccentricity * anomaly.cos());
        anomaly -= step;
        if step.abs() < 1e-12 {
            break;
        }
    }
    anomaly
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elliptic() -> Orbit {
        Orbit {
            semi_major: 100.0,
            eccentricity: 0.3,
            periapsis_angle: 0.7,
            mean_anomaly: 1.1,
            period_days: 40.0,
        }
    }

    #[test]
    fn kepler_solution_satisfies_the_equation() {
        for e in [0.0, 0.1, 0.5, 0.8] {
            for step in -20..=20 {
                let mean = f64::from(step) * 0.3;
                let anomaly = solve_kepler(mean, e);
                let wrapped = (mean + PI).rem_euclid(TAU) - PI;
                assert!((anomaly - e * anomaly.sin() - wrapped).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn circular_orbit_keeps_its_radius() {
        let orbit = Orbit::circular(50.0, 0.4, 10.0);
        for day in [0.0, 1.3, 7.7, 1234.5] {
            assert!((orbit.position(day).length() - 50.0).abs() < 1e-9);
        }
    }

    #[test]
    fn elliptic_orbit_stays_between_periapsis_and_apoapsis() {
        let orbit = elliptic();
        for step in 0..400 {
            let distance = orbit.position(f64::from(step) * 0.1).length();
            assert!(distance >= orbit.periapsis() - 1e-9);
            assert!(distance <= orbit.apoapsis() + 1e-9);
        }
    }

    #[test]
    fn the_outline_closes_and_stays_on_the_orbit() {
        let orbit = elliptic();
        let points: Vec<_> = orbit.outline(64).collect();
        assert!((points[0] - points[64]).length() < 1e-9);
        for point in points {
            let distance = point.length();
            assert!(distance >= orbit.periapsis() - 1e-9 && distance <= orbit.apoapsis() + 1e-9);
        }
    }

    #[test]
    fn position_repeats_each_period_and_retrograde_runs_backwards() {
        let orbit = elliptic();
        assert!((orbit.position(3.0) - orbit.position(43.0)).length() < 1e-6);
        let back = Orbit {
            period_days: -40.0,
            ..orbit
        };
        let angle = |orbit: &Orbit, day: f64| {
            let (a, b) = (orbit.position(day), orbit.position(day + 0.5));
            a.perp_dot(b)
        };
        assert!(angle(&orbit, 5.0) > 0.0);
        assert!(angle(&back, 5.0) < 0.0);
    }
}
