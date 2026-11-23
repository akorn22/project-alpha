//! A tiny deterministic PRNG for weapon spread, AI variation and future
//! procedural content.
//!
//! The simulation must be reproducible: same seed + same inputs ⇒ same result,
//! regardless of platform or Bevy's task scheduling. That rules out `rand`'s
//! thread-local generator. This is SplitMix64: three lines, good enough
//! statistics and identical on every target (all integer ops except the final
//! conversion to `f32`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rng {
    state: u64,
}

impl Default for Rng {
    fn default() -> Self {
        Self::new(0x5EED_CAFE_F00D_1234)
    }
}

impl Rng {
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Uniform in `[0, 1)`.
    pub fn f32(&mut self) -> f32 {
        // Top 24 bits: exactly the f32 mantissa, so no bias and no rounding to 1.0.
        let bits = (self.next_u64() >> 40) as u32;
        bits as f32 / (1u32 << 24) as f32
    }

    /// Uniform in `[min, max)`.
    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.f32()
    }

    /// Uniform in `[-magnitude, magnitude)`.
    pub fn symmetric(&mut self, magnitude: f32) -> f32 {
        self.range(-magnitude, magnitude)
    }

    /// True with probability `chance` (clamped to `[0, 1]`).
    pub fn chance(&mut self, chance: f32) -> bool {
        self.f32() < chance.clamp(0.0, 1.0)
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = (self.next_u64() % (i as u64 + 1)) as usize;
            items.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_sequence() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        for _ in 0..1000 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        assert_ne!(Rng::new(1).next_u64(), Rng::new(2).next_u64());
    }

    #[test]
    fn floats_are_in_range() {
        let mut rng = Rng::new(7);
        for _ in 0..10_000 {
            let value = rng.f32();
            assert!((0.0..1.0).contains(&value));
            let ranged = rng.range(10.0, 20.0);
            assert!((10.0..20.0).contains(&ranged));
        }
    }

    #[test]
    fn chance_extremes() {
        let mut rng = Rng::new(1);
        assert!(!rng.chance(0.0));
        assert!(rng.chance(1.0));
    }

    #[test]
    fn shuffling_is_deterministic_and_keeps_elements() {
        let mut a: Vec<u32> = (0..20).collect();
        let mut b = a.clone();
        Rng::new(3).shuffle(&mut a);
        Rng::new(3).shuffle(&mut b);
        assert_eq!(a, b);
        let mut sorted = a.clone();
        sorted.sort();
        assert_eq!(sorted, (0..20).collect::<Vec<_>>());
    }
}
