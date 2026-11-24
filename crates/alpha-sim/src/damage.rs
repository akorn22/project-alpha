//! Structure and regional armour damage resolution.
//!
//! The hull is a global `Structure` pool. Armour regions sit in front of it as
//! separate health pools with their own mitigation value. A hit finds the
//! region containing its hull-local impact point and splits the damage between
//! armour and structure using the weapon's damage type.
//!
//! Keeping this in `alpha-sim` makes the formula testable and replayable. The
//! game owns the polygon data and the visuals; this module only does geometry
//! and arithmetic.

use crate::collision::closest_point_on_segment;
use crate::shield::ShieldState;
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// The ship's global structural hit points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Structure {
    pub current: f32,
    pub max: f32,
}

impl Structure {
    #[must_use]
    pub fn new(max: f32) -> Self {
        let max = max.max(0.0);
        Self { current: max, max }
    }

    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.max <= 0.0 {
            0.0
        } else {
            (self.current / self.max).clamp(0.0, 1.0)
        }
    }

    #[must_use]
    pub fn is_destroyed(&self) -> bool {
        self.current <= 0.0
    }

    pub fn damage(&mut self, amount: f32) -> Damage {
        if amount <= 0.0 || self.is_destroyed() {
            return Damage::Ignored;
        }
        self.current = (self.current - amount).max(0.0);
        if self.is_destroyed() {
            Damage::Destroyed
        } else {
            Damage::Damaged
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Damage {
    /// Nothing happened (already dead, or zero damage).
    Ignored,
    Damaged,
    Destroyed,
}

/// A weapon's damage family. The multipliers are placeholders that can be
/// tuned without changing the resolver.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DamageType {
    #[default]
    Kinetic,
    Thermal,
    Explosive,
    Ion,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DamageProfile {
    /// Higher values make armour harder to penetrate.
    pub armor_resistance: f32,
    /// Efficiency against armour health.
    pub armor_damage: f32,
    /// Efficiency against structure.
    pub structure_damage: f32,
    /// Efficiency against shields (used by the later shield phase).
    pub shield_damage: f32,
    /// Momentum multiplier for physical impacts (later phase).
    pub impulse: f32,
    /// Internal-module damage multiplier.
    pub module_damage: f32,
    /// Damage against rockets/torpedoes (point defence).
    pub projectile_damage: f32,
}

impl DamageType {
    #[must_use]
    pub fn profile(self) -> DamageProfile {
        DamageRules::default().profile(self)
    }
}

/// The damage-type table from the global combat ruleset.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DamageRules {
    pub kinetic: DamageProfile,
    pub thermal: DamageProfile,
    pub explosive: DamageProfile,
    pub ion: DamageProfile,
}

impl Default for DamageRules {
    fn default() -> Self {
        Self {
            kinetic: DamageProfile {
                armor_resistance: 1.0,
                armor_damage: 0.8,
                structure_damage: 1.15,
                shield_damage: 0.5,
                impulse: 1.0,
                module_damage: 1.0,
                projectile_damage: 1.0,
            },
            thermal: DamageProfile {
                armor_resistance: 0.7,
                armor_damage: 1.1,
                structure_damage: 0.8,
                shield_damage: 1.0,
                impulse: 0.1,
                module_damage: 1.2,
                projectile_damage: 1.2,
            },
            explosive: DamageProfile {
                armor_resistance: 1.1,
                armor_damage: 1.5,
                structure_damage: 1.1,
                shield_damage: 0.7,
                impulse: 1.6,
                module_damage: 1.4,
                projectile_damage: 1.5,
            },
            ion: DamageProfile {
                armor_resistance: 0.4,
                armor_damage: 0.2,
                structure_damage: 0.25,
                shield_damage: 1.6,
                impulse: 0.2,
                module_damage: 1.8,
                projectile_damage: 0.3,
            },
        }
    }
}

impl DamageRules {
    #[must_use]
    pub fn profile(self, damage_type: DamageType) -> DamageProfile {
        match damage_type {
            DamageType::Kinetic => self.kinetic,
            DamageType::Thermal => self.thermal,
            DamageType::Explosive => self.explosive,
            DamageType::Ion => self.ion,
        }
    }
}

/// One hull armour region. `polygon` is hull-local and convex.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmorRegion {
    pub id: String,
    pub polygon: Vec<Vec2>,
    /// Mitigation value while the region is not stripped.
    pub armor: f32,
    pub health: f32,
    pub max_health: f32,
    pub stripped: bool,
}

impl ArmorRegion {
    #[must_use]
    pub fn new(id: impl Into<String>, polygon: Vec<Vec2>, armor: f32, health: f32) -> Self {
        let health = health.max(0.0);
        Self {
            id: id.into(),
            polygon,
            armor: armor.max(0.0),
            health,
            max_health: health,
            stripped: health <= 0.0,
        }
    }

    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.max_health <= 0.0 {
            0.0
        } else {
            (self.health / self.max_health).clamp(0.0, 1.0)
        }
    }
}

/// The full damage state of one ship.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShipHealth {
    pub structure: Structure,
    pub armor: Vec<ArmorRegion>,
    /// `None` (or a zero-capacity shield) behaves exactly like an unshielded
    /// ship. Shields absorb before armour and structure.
    pub shield: Option<ShieldState>,
}

impl ShipHealth {
    #[must_use]
    pub fn new(structure: Structure, armor: Vec<ArmorRegion>) -> Self {
        Self {
            structure,
            armor,
            shield: None,
        }
    }

    #[must_use]
    pub fn with_shield(
        structure: Structure,
        armor: Vec<ArmorRegion>,
        shield: Option<ShieldState>,
    ) -> Self {
        Self {
            structure,
            armor,
            shield,
        }
    }

    #[must_use]
    pub fn is_destroyed(&self) -> bool {
        self.structure.is_destroyed()
    }

    /// Resolve one hit at a hull-local impact point.
    ///
    /// A hull without regions behaves exactly like the old global hull: all
    /// damage goes to structure.
    pub fn resolve_hit(
        &mut self,
        local_point: Vec2,
        damage: f32,
        damage_type: DamageType,
    ) -> HitResult {
        self.resolve_hit_with_rules(local_point, damage, damage_type, &DamageRules::default())
    }

    pub fn resolve_hit_with_rules(
        &mut self,
        local_point: Vec2,
        damage: f32,
        damage_type: DamageType,
        rules: &DamageRules,
    ) -> HitResult {
        let region_index = nearest_region(&self.armor, local_point);
        self.resolve_hit_in_region_with_rules(region_index, damage, damage_type, rules)
    }

    /// Resolve a hit against a specific region. Exposed separately so callers
    /// that already selected a region (blasts, collisions) do not redo it.
    pub fn resolve_hit_in_region(
        &mut self,
        region_index: Option<usize>,
        damage: f32,
        damage_type: DamageType,
    ) -> HitResult {
        self.resolve_hit_in_region_with_rules(
            region_index,
            damage,
            damage_type,
            &DamageRules::default(),
        )
    }

    pub fn resolve_hit_in_region_with_rules(
        &mut self,
        region_index: Option<usize>,
        damage: f32,
        damage_type: DamageType,
        rules: &DamageRules,
    ) -> HitResult {
        if damage <= 0.0 || self.is_destroyed() {
            return HitResult::ignored(region_index);
        }

        let profile = rules.profile(damage_type);
        let mut shield_damage = 0.0;
        let mut shield_collapsed = false;
        let mut damage = damage;
        if let Some(shield) = &mut self.shield {
            let absorb = shield.absorb(damage, profile.shield_damage, shield.overload_time);
            shield_damage = absorb.absorbed;
            shield_collapsed = absorb.collapsed;
            damage = absorb.bleed;
        }
        if damage <= 0.0 {
            return HitResult {
                region: None,
                armor_damage: 0.0,
                structure_damage: 0.0,
                destroyed: false,
                newly_stripped: false,
                ignored: shield_damage <= 0.0,
                shield_damage,
                shield_collapsed,
            };
        }

        let mut armor_damage = 0.0;
        let mut structure_damage = damage * profile.structure_damage;
        let mut newly_stripped = false;

        if let Some(index) = region_index
            && let Some(region) = self.armor.get_mut(index)
        {
            if region.stripped {
                structure_damage = damage * profile.structure_damage;
            } else {
                let effective_armor = region.armor.max(0.0) * profile.armor_resistance;
                let denominator = (damage + effective_armor).max(f32::EPSILON);
                let penetration = (damage / denominator).clamp(0.0, 1.0);
                armor_damage = damage * (1.0 - penetration) * profile.armor_damage;
                structure_damage = damage * penetration * profile.structure_damage;

                region.health = (region.health - armor_damage).max(0.0);
                if region.health <= 0.0 {
                    region.stripped = true;
                    newly_stripped = true;
                }
            }
        }

        let outcome = self.structure.damage(structure_damage);
        HitResult {
            region: region_index,
            armor_damage,
            structure_damage,
            destroyed: outcome == Damage::Destroyed,
            newly_stripped,
            ignored: outcome == Damage::Ignored && armor_damage <= 0.0,
            shield_damage,
            shield_collapsed,
        }
    }
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitResult {
    pub region: Option<usize>,
    pub armor_damage: f32,
    pub structure_damage: f32,
    pub destroyed: bool,
    pub newly_stripped: bool,
    pub ignored: bool,
    /// Effective damage removed by the shield.
    pub shield_damage: f32,
    /// True when this hit collapsed the shield and triggered an overload.
    pub shield_collapsed: bool,
}

impl HitResult {
    #[must_use]
    pub fn ignored(region: Option<usize>) -> Self {
        Self {
            region,
            armor_damage: 0.0,
            structure_damage: 0.0,
            destroyed: false,
            newly_stripped: false,
            ignored: true,
            shield_damage: 0.0,
            shield_collapsed: false,
        }
    }
}

fn nearest_region(regions: &[ArmorRegion], point: Vec2) -> Option<usize> {
    if regions.is_empty() {
        return None;
    }
    if let Some(index) = regions
        .iter()
        .position(|region| polygon_contains(&region.polygon, point))
    {
        return Some(index);
    }
    regions
        .iter()
        .enumerate()
        .map(|(index, region)| {
            let distance = polygon_edge_distance(&region.polygon, point);
            (index, distance)
        })
        .min_by(|(index_a, distance_a), (index_b, distance_b)| {
            distance_a
                .total_cmp(distance_b)
                .then_with(|| index_a.cmp(index_b))
        })
        .map(|(index, _)| index)
}

#[must_use]
pub fn polygon_contains(polygon: &[Vec2], point: Vec2) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let mut sign = 0.0_f32;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let cross = (b - a).perp_dot(point - a);
        if cross.abs() <= f32::EPSILON {
            continue;
        }
        if sign == 0.0 {
            sign = cross;
        } else if sign * cross < 0.0 {
            return false;
        }
    }
    true
}

#[must_use]
pub fn polygon_edge_distance(polygon: &[Vec2], point: Vec2) -> f32 {
    if polygon.is_empty() {
        return f32::INFINITY;
    }
    let mut best = f32::INFINITY;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let closest = closest_point_on_segment(a, b, point);
        best = best.min(closest.distance_squared(point));
    }
    best.sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(id: &str, armor: f32, health: f32) -> ArmorRegion {
        ArmorRegion::new(
            id,
            vec![
                Vec2::new(-10.0, -10.0),
                Vec2::new(10.0, -10.0),
                Vec2::new(10.0, 10.0),
                Vec2::new(-10.0, 10.0),
            ],
            armor,
            health,
        )
    }

    #[test]
    fn shields_absorb_before_armour_and_bleed_on_collapse() {
        use crate::shield::ShieldState;

        let mut health = ShipHealth::with_shield(
            Structure::new(100.0),
            Vec::new(),
            Some(ShieldState::new(10.0, 5.0, 4.0)),
        );
        let rules = DamageRules::default();
        let first = health.resolve_hit_with_rules(Vec2::ZERO, 20.0, DamageType::Kinetic, &rules);
        assert!(first.shield_collapsed);
        assert!(first.shield_damage > 0.0);
        assert!(
            first.structure_damage.abs() < 1e-5,
            "exact pool absorbs the hit"
        );

        // Overloaded: the next hit goes straight through.
        let second = health.resolve_hit_with_rules(Vec2::ZERO, 10.0, DamageType::Kinetic, &rules);
        assert!(!second.shield_collapsed);
        assert!(second.structure_damage > 0.0);
    }

    #[test]
    fn a_manually_disabled_shield_never_collapses() {
        use crate::shield::ShieldState;

        let mut shield = ShieldState::new(10.0, 5.0, 4.0);
        shield.toggle_manual();
        let mut health = ShipHealth::with_shield(Structure::new(100.0), Vec::new(), Some(shield));
        let result = health.resolve_hit_with_rules(
            Vec2::ZERO,
            10.0,
            DamageType::Kinetic,
            &DamageRules::default(),
        );
        assert!(!result.shield_collapsed);
        assert!(result.structure_damage > 0.0);
    }

    #[test]
    fn damage_types_have_distinct_profiles() {
        let kinetic = DamageType::Kinetic.profile();
        let thermal = DamageType::Thermal.profile();
        let explosive = DamageType::Explosive.profile();
        let ion = DamageType::Ion.profile();
        assert!(kinetic.armor_resistance > thermal.armor_resistance);
        assert!(explosive.armor_damage > kinetic.armor_damage);
        assert!(ion.shield_damage > kinetic.shield_damage);
        assert!(ion.structure_damage < kinetic.structure_damage);
    }

    #[test]
    fn point_in_polygon_handles_edges_and_outside() {
        let polygon = region("test", 0.0, 10.0).polygon;
        assert!(polygon_contains(&polygon, Vec2::ZERO));
        assert!(polygon_contains(&polygon, Vec2::new(10.0, 0.0)));
        assert!(!polygon_contains(&polygon, Vec2::new(20.0, 0.0)));
    }

    #[test]
    fn low_damage_is_mostly_absorbed_by_armour() {
        let mut health = ShipHealth::new(Structure::new(100.0), vec![region("core", 20.0, 100.0)]);
        let hit = health.resolve_hit(Vec2::ZERO, 10.0, DamageType::Kinetic);
        assert_eq!(hit.region, Some(0));
        assert!(hit.armor_damage > hit.structure_damage);
        assert!(health.structure.current > 95.0);
        assert!(health.armor[0].health < 100.0);
    }

    #[test]
    fn stripping_a_region_lets_the_next_hit_reach_structure() {
        let mut health = ShipHealth::new(Structure::new(100.0), vec![region("core", 10.0, 5.0)]);
        let first = health.resolve_hit(Vec2::ZERO, 20.0, DamageType::Kinetic);
        assert!(first.newly_stripped);
        assert!(health.armor[0].stripped);
        let structure_before = health.structure.current;
        let second = health.resolve_hit(Vec2::ZERO, 20.0, DamageType::Kinetic);
        assert_eq!(second.armor_damage, 0.0);
        assert!(second.structure_damage > first.structure_damage);
        assert!(health.structure.current < structure_before);
    }

    #[test]
    fn gaps_use_the_nearest_region() {
        let mut health = ShipHealth::new(
            Structure::new(100.0),
            vec![
                ArmorRegion::new(
                    "left",
                    vec![
                        Vec2::new(-20.0, -5.0),
                        Vec2::new(-10.0, -5.0),
                        Vec2::new(-10.0, 5.0),
                        Vec2::new(-20.0, 5.0),
                    ],
                    100.0,
                    100.0,
                ),
                ArmorRegion::new(
                    "right",
                    vec![
                        Vec2::new(10.0, -5.0),
                        Vec2::new(20.0, -5.0),
                        Vec2::new(20.0, 5.0),
                        Vec2::new(10.0, 5.0),
                    ],
                    100.0,
                    100.0,
                ),
            ],
        );
        let hit = health.resolve_hit(Vec2::new(15.0, 0.0), 4.0, DamageType::Kinetic);
        assert_eq!(hit.region, Some(1));
    }

    #[test]
    fn a_hull_without_regions_still_dies() {
        let mut health = ShipHealth::new(Structure::new(10.0), Vec::new());
        let hit = health.resolve_hit(Vec2::ZERO, 10.0, DamageType::Kinetic);
        assert_eq!(hit.region, None);
        assert!(hit.destroyed);
        assert!(health.is_destroyed());
    }
}
