//! Structure and regional armour damage resolution.
//!
//! The hull is a global `Structure` pool. Armour regions sit in front of it as
//! separate health pools with their own mitigation value. A hit finds the
//! region containing its hull-local impact point and splits the damage between
//! armour and what gets through. What gets through is split once more, by the
//! weapon's damage type, into hull damage (the structure pool) and internal
//! damage (ship modules), so nothing is counted twice. Intact armour shields
//! the internals: they are exposed in proportion to how worn the region is.
//!
//! A shot with a direction crosses the regions along its path, not only the
//! one it entered: what gets through one region (a little less for the
//! distance) meets the next, up to `max_layers`, so enclosed regions behind
//! the outer plating are real bulkheads. Armour damage is biased heavily
//! towards large single hits (see `size_factor`), and a stripped region still
//! keeps a small share of its armour value.
//!
//! Keeping this in `alpha-sim` makes the formula testable and replayable. The
//! game owns the polygon data and the visuals; this module only does geometry
//! and arithmetic.

use crate::collision::{closest_point_on_segment, segment_polygon_span};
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
    /// Share of the damage that gets through armour that goes to the hull
    /// structure; the rest goes to internal modules.
    pub hull_share: f32,
    /// Multiplier on the radius over which internal damage is spread.
    pub spread: f32,
    /// How much a shield breach by this type counts for: it scales the
    /// overflow, and with it the lockout and the grid timeouts.
    pub overflow_factor: f32,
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
    /// Share of the internal damage that reaches modules behind an intact
    /// armour region. It rises to 1 as the region wears down.
    pub min_exposure: f32,
    /// Share of its armour value a stripped region keeps.
    pub stripped_armor_floor: f32,
    /// Hit size, in damage, at which armour damage is unscaled.
    pub armor_size_ref: f32,
    /// How steeply armour damage grows with hit size: the factor is
    /// `(damage / armor_size_ref) ^ armor_size_exponent`.
    pub armor_size_exponent: f32,
    /// Bounds of that factor.
    pub armor_size_min: f32,
    pub armor_size_max: f32,
    /// Share of the damage that gets through a region that is lost crossing it
    /// before it meets the next one.
    pub depth_loss: f32,
    /// Most armour regions one shot can cross.
    pub max_layers: u8,
}

impl DamageRules {
    /// How much a single hit of `damage` strips armour, relative to its
    /// nominal armour damage: small hits barely scratch plating, large ones
    /// tear it open.
    #[must_use]
    pub fn size_factor(&self, damage: f32) -> f32 {
        let ratio = damage.max(0.0) / self.armor_size_ref.max(f32::EPSILON);
        ratio.powf(self.armor_size_exponent).clamp(
            self.armor_size_min,
            self.armor_size_max.max(self.armor_size_min),
        )
    }
}

impl Default for DamageRules {
    fn default() -> Self {
        Self {
            kinetic: DamageProfile {
                armor_resistance: 1.0,
                armor_damage: 0.8,
                structure_damage: 1.75,
                shield_damage: 0.5,
                impulse: 1.0,
                module_damage: 1.0,
                projectile_damage: 1.0,
                hull_share: 0.65,
                spread: 1.0,
                overflow_factor: 1.0,
            },
            thermal: DamageProfile {
                armor_resistance: 0.7,
                armor_damage: 1.1,
                structure_damage: 1.6,
                shield_damage: 1.0,
                impulse: 0.1,
                module_damage: 1.2,
                projectile_damage: 1.2,
                hull_share: 0.5,
                spread: 1.0,
                overflow_factor: 1.0,
            },
            explosive: DamageProfile {
                armor_resistance: 1.1,
                armor_damage: 1.5,
                structure_damage: 2.4,
                shield_damage: 0.7,
                impulse: 1.6,
                module_damage: 1.4,
                projectile_damage: 1.5,
                hull_share: 0.45,
                spread: 1.5,
                overflow_factor: 1.0,
            },
            ion: DamageProfile {
                armor_resistance: 0.4,
                armor_damage: 0.2,
                structure_damage: 0.25,
                shield_damage: 1.6,
                impulse: 0.2,
                module_damage: 1.8,
                projectile_damage: 0.3,
                hull_share: 0.1,
                spread: 1.2,
                overflow_factor: 2.0,
            },
            min_exposure: 0.4,
            stripped_armor_floor: 0.08,
            armor_size_ref: 15.0,
            armor_size_exponent: 1.5,
            armor_size_min: 0.1,
            armor_size_max: 4.0,
            depth_loss: 0.15,
            max_layers: 3,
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

    /// Resolve one hit at a hull-local impact point, against the region it
    /// strikes only. See [`Self::resolve_hit_along`] for shots with a path.
    pub fn resolve_hit_with_rules(
        &mut self,
        local_point: Vec2,
        damage: f32,
        damage_type: DamageType,
        rules: &DamageRules,
    ) -> HitResult {
        self.resolve_hit_along(local_point, Vec2::ZERO, damage, damage_type, 1.0, rules)
    }

    /// Resolve one hit entering the hull at `local_point` and travelling along
    /// `direction` (hull-local, need not be normalised; zero means it only
    /// meets the region it strikes). Damage that gets through a region goes on
    /// to the next region along the path, up to `rules.max_layers`.
    /// `penetration` multiplies the damage when it meets armour (above 1 for
    /// armour-piercing shots, below 1 for fragments); it does not change the
    /// damage dealt to plating or what the shield absorbs.
    pub fn resolve_hit_along(
        &mut self,
        local_point: Vec2,
        direction: Vec2,
        damage: f32,
        damage_type: DamageType,
        penetration: f32,
        rules: &DamageRules,
    ) -> HitResult {
        if damage <= 0.0 || self.is_destroyed() {
            return HitResult::ignored(nearest_region(&self.armor, local_point));
        }

        let profile = rules.profile(damage_type);
        let mut shield_damage = 0.0;
        let mut shield_collapsed = false;
        let mut shield_overflow = 0.0;
        let mut shield_severity = 0.0;
        let mut damage = damage;
        if let Some(shield) = &mut self.shield {
            let absorb = shield.absorb(damage, profile.shield_damage, profile.overflow_factor);
            shield_damage = absorb.absorbed;
            shield_collapsed = absorb.collapsed;
            shield_overflow = absorb.overflow;
            shield_severity = absorb.severity;
            damage = absorb.bleed;
        }
        if damage <= 0.0 {
            return HitResult {
                shield_damage,
                shield_collapsed,
                shield_overflow,
                shield_severity,
                ignored: shield_damage <= 0.0,
                ..HitResult::ignored(None)
            };
        }

        let layers = self.layers_along(local_point, direction, rules.max_layers);
        let mut armor_damage = 0.0;
        let mut newly_stripped = false;
        // What reaches the hull and the internals, how exposed the last region
        // left them, and where the shot ended.
        let mut through = damage;
        let mut exposure = 1.0;
        let mut internal_point = local_point;
        let mut incoming = damage;
        for &(index, entry) in &layers {
            if incoming <= MIN_LAYER_DAMAGE {
                through = 0.0;
                break;
            }
            let Some(region) = self.armor.get_mut(index) else {
                continue;
            };
            let floor = if region.stripped {
                rules.stripped_armor_floor
            } else {
                1.0
            };
            let effective_armor = region.armor.max(0.0) * profile.armor_resistance * floor;
            let power = incoming * penetration.max(0.0);
            let share = (power / (power + effective_armor).max(f32::EPSILON)).clamp(0.0, 1.0);
            if !region.stripped {
                let dealt = incoming * profile.armor_damage * rules.size_factor(incoming);
                armor_damage += dealt;
                region.health = (region.health - dealt).max(0.0);
                if region.health <= 0.0 {
                    region.stripped = true;
                    newly_stripped = true;
                }
            }
            through = incoming * share;
            incoming = through * (1.0 - rules.depth_loss.clamp(0.0, 1.0));
            internal_point = entry;
            exposure = if region.stripped {
                1.0
            } else {
                let min_exposure = rules.min_exposure.clamp(0.0, 1.0);
                min_exposure + (1.0 - min_exposure) * (1.0 - region.fraction())
            };
        }

        let hull_share = profile.hull_share.clamp(0.0, 1.0);
        let structure_damage = through * hull_share * profile.structure_damage;
        let internal_damage = through * (1.0 - hull_share) * profile.module_damage * exposure;

        let outcome = self.structure.damage(structure_damage);
        HitResult {
            region: layers.first().map(|&(index, _)| index),
            armor_damage,
            structure_damage,
            internal_damage,
            internal_point,
            layers: u8::try_from(layers.len()).unwrap_or(u8::MAX),
            spread: profile.spread,
            destroyed: outcome == Damage::Destroyed,
            newly_stripped,
            ignored: outcome == Damage::Ignored && armor_damage <= 0.0 && internal_damage <= 0.0,
            shield_damage,
            shield_collapsed,
            shield_overflow,
            shield_severity,
        }
    }

    /// The armour regions a shot crosses, in order, with the hull-local point
    /// where it enters each. The struck region comes first; with a direction,
    /// the regions further along the path follow, nearest first, up to
    /// `max_layers`. Regions the path only grazes are skipped.
    fn layers_along(&self, point: Vec2, direction: Vec2, max_layers: u8) -> Vec<(usize, Vec2)> {
        let Some(first) = nearest_region(&self.armor, point) else {
            return Vec::new();
        };
        let mut layers = vec![(first, point)];
        let direction = direction.normalize_or_zero();
        if direction == Vec2::ZERO || max_layers <= 1 {
            return layers;
        }
        let reach = self
            .armor
            .iter()
            .flat_map(|region| region.polygon.iter())
            .map(|vertex| vertex.distance(point))
            .fold(0.0_f32, f32::max)
            + 1.0;
        let to = point + direction * reach;
        let mut behind: Vec<(f32, usize)> = self
            .armor
            .iter()
            .enumerate()
            .filter(|(index, region)| *index != first && region.polygon.len() >= 3)
            .filter_map(|(index, region)| {
                let (enter, exit) = segment_polygon_span(point, to, &region.polygon, 0.0)?;
                ((exit - enter) * reach >= MIN_LAYER_THICKNESS).then_some((enter, index))
            })
            .collect();
        behind.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        layers.extend(
            behind
                .into_iter()
                .take(usize::from(max_layers) - 1)
                .map(|(enter, index)| (index, point + direction * (enter * reach))),
        );
        layers
    }
}

/// Damage below this is gone after crossing a region.
const MIN_LAYER_DAMAGE: f32 = 1.0;
/// A region the path crosses for less than this is only grazed and ignored.
const MIN_LAYER_THICKNESS: f32 = 1.0;

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitResult {
    pub region: Option<usize>,
    pub armor_damage: f32,
    /// Damage dealt to the hull structure pool.
    pub structure_damage: f32,
    /// Damage for the ship's modules, already scaled by the damage type and by
    /// how exposed the struck region left them. The caller spreads it over the
    /// modules around the impact.
    pub internal_damage: f32,
    /// Hull-local point where the shot ended, the centre of the internal damage:
    /// where it entered the last region it reached.
    pub internal_point: Vec2,
    /// How many armour regions the shot crossed.
    pub layers: u8,
    /// The damage type's multiplier on the spread radius.
    pub spread: f32,
    pub destroyed: bool,
    pub newly_stripped: bool,
    pub ignored: bool,
    /// Effective damage removed by the shield.
    pub shield_damage: f32,
    /// True when this hit collapsed the shield and triggered an overload.
    pub shield_collapsed: bool,
    /// How far the breaking hit overran the shield, in shield-damage units.
    pub shield_overflow: f32,
    /// The overflow as a share of the shield's capacity.
    pub shield_severity: f32,
}

impl HitResult {
    #[must_use]
    pub fn ignored(region: Option<usize>) -> Self {
        Self {
            region,
            armor_damage: 0.0,
            structure_damage: 0.0,
            internal_damage: 0.0,
            internal_point: Vec2::ZERO,
            layers: 0,
            spread: 1.0,
            destroyed: false,
            newly_stripped: false,
            ignored: true,
            shield_damage: 0.0,
            shield_collapsed: false,
            shield_overflow: 0.0,
            shield_severity: 0.0,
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
    fn a_breach_absorbs_the_whole_hit_and_reports_how_far_it_overran() {
        use crate::shield::ShieldState;

        let mut health = ShipHealth::with_shield(
            Structure::new(100.0),
            vec![region("core", 10.0, 100.0)],
            Some(ShieldState::new(10.0, 5.0, 4.0)),
        );
        let rules = DamageRules::default();
        // 50 kinetic x 0.5 = 25 effective against a pool of 10.
        let hit = health.resolve_hit_with_rules(Vec2::ZERO, 50.0, DamageType::Kinetic, &rules);
        assert!(hit.shield_collapsed);
        assert!((hit.shield_overflow - 15.0).abs() < 1e-4);
        assert!((hit.shield_severity - 1.5).abs() < 1e-4);
        assert_eq!(hit.structure_damage, 0.0);
        assert_eq!(hit.internal_damage, 0.0);
        assert_eq!(hit.armor_damage, 0.0);
        assert_eq!(health.structure.current, 100.0);
        assert_eq!(health.armor[0].health, 100.0);
    }

    #[test]
    fn ion_overruns_a_shield_harder_than_kinetic() {
        use crate::shield::ShieldState;

        let overflow = |damage_type| {
            let mut health = ShipHealth::with_shield(
                Structure::new(100.0),
                Vec::new(),
                Some(ShieldState::new(10.0, 5.0, 4.0)),
            );
            health
                .resolve_hit_with_rules(Vec2::ZERO, 30.0, damage_type, &DamageRules::default())
                .shield_severity
        };
        // Same damage, but ion is both more efficient against shields and
        // counts double for the breach.
        assert!(overflow(DamageType::Ion) > 2.0 * overflow(DamageType::Kinetic));
    }

    #[test]
    fn what_gets_through_is_split_once_between_hull_and_internals() {
        let mut health = ShipHealth::new(Structure::new(1000.0), Vec::new());
        let rules = DamageRules::default();
        let profile = rules.profile(DamageType::Kinetic);
        let hit = health.resolve_hit_with_rules(Vec2::ZERO, 100.0, DamageType::Kinetic, &rules);
        assert!(
            (hit.structure_damage - 100.0 * profile.hull_share * profile.structure_damage).abs()
                < 1e-3
        );
        assert!(
            (hit.internal_damage - 100.0 * (1.0 - profile.hull_share) * profile.module_damage)
                .abs()
                < 1e-3,
            "no armour: fully exposed"
        );
    }

    #[test]
    fn intact_armour_shields_the_internals_and_a_worn_region_exposes_them() {
        let rules = DamageRules::default();
        let internal = |health_fraction: f32| {
            let mut regions = vec![region("core", 10.0, 1000.0)];
            regions[0].health = 1000.0 * health_fraction;
            let mut health = ShipHealth::new(Structure::new(1000.0), regions);
            health
                .resolve_hit_with_rules(Vec2::ZERO, 40.0, DamageType::Kinetic, &rules)
                .internal_damage
        };
        assert!(internal(1.0) < internal(0.5));
        assert!(internal(0.5) < internal(0.1));
    }

    #[test]
    fn a_stripped_region_exposes_the_internals_fully() {
        let rules = DamageRules::default();
        let mut stripped = region("core", 10.0, 5.0);
        stripped.stripped = true;
        stripped.health = 0.0;
        let mut health = ShipHealth::new(Structure::new(1000.0), vec![stripped]);
        let profile = rules.profile(DamageType::Kinetic);
        let hit = health.resolve_hit_with_rules(Vec2::ZERO, 40.0, DamageType::Kinetic, &rules);
        let floor = 10.0 * profile.armor_resistance * rules.stripped_armor_floor;
        let through = 40.0 * 40.0 / (40.0 + floor);
        assert!(
            (hit.internal_damage - through * (1.0 - profile.hull_share) * profile.module_damage)
                .abs()
                < 1e-3
        );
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
    fn small_hits_barely_scratch_the_plate_and_mostly_stop() {
        let mut health = ShipHealth::new(Structure::new(100.0), vec![region("core", 20.0, 100.0)]);
        let hit = health.resolve_hit(Vec2::ZERO, 10.0, DamageType::Kinetic);
        assert_eq!(hit.region, Some(0));
        assert!(
            hit.armor_damage < 10.0 * 0.8,
            "a small hit does less than the unscaled armour damage: {}",
            hit.armor_damage
        );
        assert!(health.structure.current > 95.0);
        assert!(health.armor[0].health < 100.0);
    }

    #[test]
    fn armour_damage_is_biased_towards_large_hits() {
        let rules = DamageRules::default();
        let strip = |damage: f32| {
            let mut health =
                ShipHealth::new(Structure::new(10_000.0), vec![region("core", 20.0, 1000.0)]);
            health
                .resolve_hit_with_rules(Vec2::ZERO, damage, DamageType::Kinetic, &rules)
                .armor_damage
        };
        // Per point of damage, a big slug strips far more plating than a small
        // round, and the effect is not capped by the armour value.
        assert!(strip(95.0) / 95.0 > 2.0 * (strip(20.0) / 20.0));
        assert!(strip(500.0) > 4.0 * strip(95.0));
        // A beam pulse is a tiny instance.
        assert!(strip(4.5) / 4.5 < 0.3 * (strip(20.0) / 20.0));
        let factors = [1.0, 20.0, 40.0, 95.0, 1000.0].map(|damage| rules.size_factor(damage));
        assert!(factors.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!((factors[0] - rules.armor_size_min).abs() < 1e-6);
        assert!((factors[4] - rules.armor_size_max).abs() < 1e-6);
    }

    #[test]
    fn penetration_multiplies_what_gets_through_armour_but_not_the_plating_damage() {
        let rules = DamageRules::default();
        let hit = |penetration: f32| {
            let mut health =
                ShipHealth::new(Structure::new(10_000.0), vec![region("core", 30.0, 1000.0)]);
            health.resolve_hit_along(
                Vec2::ZERO,
                Vec2::ZERO,
                40.0,
                DamageType::Kinetic,
                penetration,
                &rules,
            )
        };
        let plain = hit(1.0);
        let piercing = hit(1.5);
        let fragments = hit(0.5);
        let through = |hit: &HitResult| hit.structure_damage + hit.internal_damage;
        assert!(through(&piercing) > through(&plain));
        assert!(through(&plain) > through(&fragments));
        assert!((piercing.armor_damage - plain.armor_damage).abs() < 1e-4);
        assert!((fragments.armor_damage - plain.armor_damage).abs() < 1e-4);
    }

    #[test]
    fn a_stripped_region_still_turns_a_little() {
        let rules = DamageRules::default();
        let through = |armor: f32| {
            let mut stripped = region("core", armor, 5.0);
            stripped.stripped = true;
            stripped.health = 0.0;
            let mut health = ShipHealth::new(Structure::new(10_000.0), vec![stripped]);
            let hit = health.resolve_hit_with_rules(Vec2::ZERO, 20.0, DamageType::Kinetic, &rules);
            hit.structure_damage + hit.internal_damage
        };
        let bare = through(0.0);
        let heavy = through(100.0);
        assert!(
            heavy < bare,
            "heavy armour keeps turning damage when stripped"
        );
        assert!(heavy > 0.5 * bare, "but only a little");
    }

    /// Three plates in a row along +X: outer, middle, inner.
    fn bulkheads(armor: f32, health: f32) -> ShipHealth {
        let plate = |id: &str, from: f32| {
            ArmorRegion::new(
                id,
                vec![
                    Vec2::new(from, -10.0),
                    Vec2::new(from + 10.0, -10.0),
                    Vec2::new(from + 10.0, 10.0),
                    Vec2::new(from, 10.0),
                ],
                armor,
                health,
            )
        };
        ShipHealth::new(
            Structure::new(10_000.0),
            vec![
                plate("outer", 0.0),
                plate("middle", 10.0),
                plate("inner", 20.0),
            ],
        )
    }

    #[test]
    fn a_big_shot_crosses_the_regions_along_its_path_and_a_small_one_stops() {
        let rules = DamageRules::default();
        let mut big = bulkheads(10.0, 1000.0);
        let hit = big.resolve_hit_along(
            Vec2::new(0.0, 0.0),
            Vec2::X,
            400.0,
            DamageType::Kinetic,
            1.0,
            &rules,
        );
        assert_eq!(hit.layers, 3);
        assert!(
            big.armor.iter().all(|region| region.health < 1000.0),
            "all three are struck"
        );
        assert!(hit.internal_point.x >= 20.0, "it ends in the inner plate");

        let mut small = bulkheads(40.0, 1000.0);
        let hit = small.resolve_hit_along(
            Vec2::new(0.0, 0.0),
            Vec2::X,
            8.0,
            DamageType::Kinetic,
            1.0,
            &rules,
        );
        assert!(hit.layers >= 1);
        assert!(
            small.armor[2].health >= 1000.0,
            "a small hit never reaches the inner plate"
        );
    }

    #[test]
    fn enclosed_regions_are_only_reached_through_the_outer_ones() {
        let rules = DamageRules::default();
        let mut health = bulkheads(10.0, 1000.0);
        // Without a path, only the struck region is touched.
        health.resolve_hit_with_rules(Vec2::new(0.0, 0.0), 400.0, DamageType::Kinetic, &rules);
        assert!(health.armor[0].health < 1000.0);
        assert!((health.armor[1].health - 1000.0).abs() < 1e-3);
        assert!((health.armor[2].health - 1000.0).abs() < 1e-3);
    }

    #[test]
    fn depth_loss_and_the_layer_limit_cap_how_far_a_shot_goes() {
        let limited = DamageRules {
            max_layers: 2,
            ..DamageRules::default()
        };
        let mut health = bulkheads(10.0, 1000.0);
        let hit = health.resolve_hit_along(
            Vec2::ZERO,
            Vec2::X,
            400.0,
            DamageType::Kinetic,
            1.0,
            &limited,
        );
        assert_eq!(hit.layers, 2);
        assert!((health.armor[2].health - 1000.0).abs() < 1e-3);

        let lossy = DamageRules {
            depth_loss: 1.0,
            ..DamageRules::default()
        };
        let mut health = bulkheads(10.0, 1000.0);
        let hit =
            health.resolve_hit_along(Vec2::ZERO, Vec2::X, 400.0, DamageType::Kinetic, 1.0, &lossy);
        assert!(hit.layers >= 1);
        assert!(
            (health.armor[1].health - 1000.0).abs() < 1e-3,
            "nothing left to cross"
        );
    }

    #[test]
    fn a_path_that_only_grazes_a_region_ignores_it() {
        let rules = DamageRules::default();
        let mut health = bulkheads(10.0, 1000.0);
        // Diagonally out through the corner where the next plate begins.
        let hit = health.resolve_hit_along(
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 1.0),
            400.0,
            DamageType::Kinetic,
            1.0,
            &rules,
        );
        assert_eq!(hit.layers, 1);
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
        let hit = health.resolve_hit(Vec2::ZERO, 20.0, DamageType::Kinetic);
        assert_eq!(hit.region, None);
        assert!(hit.destroyed);
        assert!(health.is_destroyed());
    }
}
