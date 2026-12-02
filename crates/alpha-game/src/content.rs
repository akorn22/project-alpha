//! Loading mods into a Bevy resource.
//!
//! All the parsing and validation lives in `alpha-content`; this plugin only
//! decides *where* mods come from, logs the report, and drives the state
//! machine around it. Reloading is a full re-read: cheap at this scale, and it
//! means a modder can edit data and press F5 without restarting the game.

use alpha_content::defs::DamageProfileDef;
use alpha_content::{ContentDb, LoadReport, load_mods};
use alpha_sim::damage::{DamageProfile, DamageRules};
use bevy::prelude::*;
use std::path::{Path, PathBuf};

use crate::state::AppState;

pub struct ContentPlugin;

impl Plugin for ContentPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CombatRules>()
            .add_systems(OnEnter(AppState::Reload), reload);
    }
}

/// Resolved global combat tuning used by damage and impact systems.
#[derive(Resource, Debug, Clone, Copy)]
pub struct CombatRules {
    pub damage: DamageRules,
    pub impulse_gain: f32,
    /// Largest change in speed one hit may cause, in u/s.
    pub max_hit_delta_v: f32,
    /// Largest change in angular speed one hit or collision may cause, in rad/s.
    pub max_hit_spin: f32,
    /// Largest change in angular speed one hit or recoil may cause, as a share
    /// of the ship's own turn rate.
    pub max_hit_spin_share: f32,
    /// Collision damage per unit of impulse above `collision_min_impulse`.
    pub collision_damage_scale: f32,
    /// Collision impulse below which ships only bump.
    pub collision_min_impulse: f32,
    pub beam_pulse_interval: f32,
    /// Longest grid timeout a breach causes, in seconds.
    pub shield_disruption_time: f32,
    /// Radius over which internal damage spreads, as a share of the hull
    /// radius.
    pub module_spread_radius: f32,
    pub module_repair_rate: f32,
    pub module_online_fraction: f32,
    pub mining: alpha_content::defs::MiningRulesDef,
}

impl Default for CombatRules {
    fn default() -> Self {
        Self {
            damage: DamageRules::default(),
            impulse_gain: 1.0,
            max_hit_delta_v: 60.0,
            max_hit_spin: 2.0,
            max_hit_spin_share: 0.3,
            collision_damage_scale: 0.013,
            collision_min_impulse: 1550.0,
            beam_pulse_interval: 0.1,
            shield_disruption_time: 6.0,
            module_spread_radius: 0.4,
            module_repair_rate: 0.05,
            module_online_fraction: 0.5,
            mining: alpha_content::defs::MiningRulesDef::default(),
        }
    }
}

#[derive(Resource)]
pub struct GameContent {
    pub report: LoadReport,
    pub root: PathBuf,
}

impl GameContent {
    pub fn db(&self) -> &ContentDb {
        &self.report.db
    }
}

/// Where mods are read from, in order:
///
/// 1. `$ALPHA_MODS`, if set.
/// 2. `./assets/mods` (running from the repository root).
/// 3. `<crate>/assets/mods` (running from anywhere else; baked in at build time,
///    which is fine for development and wrong for packaging).
pub fn mods_root() -> PathBuf {
    if let Ok(path) = std::env::var("ALPHA_MODS") {
        return PathBuf::from(path);
    }
    let from_cwd = Path::new("assets/mods");
    if from_cwd.is_dir() {
        return from_cwd.to_path_buf();
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods")
}

fn combat_rules(db: &ContentDb) -> CombatRules {
    db.combat().map_or_else(CombatRules::default, |combat| {
        let table = &combat.damage_types;
        CombatRules {
            damage: DamageRules {
                kinetic: damage_profile(&table.kinetic),
                thermal: damage_profile(&table.thermal),
                explosive: damage_profile(&table.explosive),
                ion: damage_profile(&table.ion),
                min_exposure: combat.module_min_exposure,
                stripped_armor_floor: combat.stripped_armor_floor,
                armor_size_ref: combat.armor_size_ref,
                armor_size_exponent: combat.armor_size_exponent,
                armor_size_min: combat.armor_size_min,
                armor_size_max: combat.armor_size_max,
                depth_loss: combat.armor_depth_loss,
                max_layers: combat.armor_max_layers,
            },
            impulse_gain: combat.impulse_gain,
            max_hit_delta_v: combat.max_hit_delta_v,
            max_hit_spin: combat.max_hit_spin,
            max_hit_spin_share: combat.max_hit_spin_share,
            collision_damage_scale: combat.collision_damage_scale,
            collision_min_impulse: combat.collision_min_impulse,
            beam_pulse_interval: combat.beam_pulse_interval,
            shield_disruption_time: combat.shield_disruption_time,
            module_spread_radius: combat.module_spread_radius,
            module_repair_rate: combat.module_repair_rate,
            module_online_fraction: combat.module_online_fraction,
            mining: combat.mining,
        }
    })
}

fn damage_profile(def: &DamageProfileDef) -> DamageProfile {
    DamageProfile {
        armor_resistance: def.armor_resistance,
        armor_damage: def.armor_damage,
        structure_damage: def.structure_damage,
        shield_damage: def.shield_damage,
        impulse: def.impulse,
        module_damage: def.module_damage,
        projectile_damage: def.projectile_damage,
        hull_share: def.hull_share,
        spread: def.spread,
        overflow_factor: def.overflow_factor,
    }
}

fn reload(mut commands: Commands, mut next: ResMut<NextState<AppState>>) {
    let root = mods_root();
    let report = load_mods(&root);

    for error in &report.errors {
        error!("content: {error}");
    }
    for warning in &report.warnings {
        warn!("content: {warning}");
    }
    info!("loaded {} from {}", report.summary(), root.display());

    let playable = report.db.default_scenario().is_some();
    commands.insert_resource(combat_rules(&report.db));
    commands.insert_resource(GameContent { report, root });
    next.set(if playable {
        AppState::MainMenu
    } else {
        AppState::Boot
    });
}
