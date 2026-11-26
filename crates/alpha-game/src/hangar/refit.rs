//! The data side of the fleet refit screen.
//!
//! A [`FleetRefit`] is built from a scenario and holds one [`RefitShip`] per
//! player-side spawn. The scenario owns the hull, position, heading, faction
//! and AI order; this module only edits and validates the loadout. It has no
//! Bevy UI dependencies, which keeps the fitting rules testable and makes the
//! spawn override in `ship/arena.rs` a small, explicit seam.

use alpha_content::ContentDb;
use alpha_content::defs::{
    AutofirePriority, GroupSettingDef, ModuleDef, ModuleKind, MountDef, MountFitting, ScenarioDef,
    ShipSpawn, WeaponClass,
};
use alpha_content::id::{ModuleId, ScenarioId, ShipId};
use alpha_content::registry::{BuildError, ShipBuild};
use alpha_sim::flight::ThrusterControl;
use bevy::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefitRole {
    Player,
    Ally(usize),
}

/// One player-side ship in the refit, with its scenario baseline.
#[derive(Debug, Clone)]
pub struct RefitShip {
    pub role: RefitRole,
    /// Spawn data copied from the scenario. Only `loadout` is edited here.
    pub spawn: ShipSpawn,
    /// The loadout the scenario shipped with, used as the comparison baseline
    /// and for "reset this ship".
    pub default_loadout: Vec<MountFitting>,
    pub default_group_settings: Vec<GroupSettingDef>,
    /// Name of this individual ship, e.g. `Wayfarer`.
    pub name: String,
    /// Display label used in logs, e.g. `Wayfarer (Kestrel)`.
    pub label: String,
}

impl RefitShip {
    fn new(db: &ContentDb, role: RefitRole, spawn: &ShipSpawn) -> Self {
        let hull_name = db
            .ship(&spawn.ship)
            .map_or_else(|| spawn.ship.to_string(), |hull| hull.name.clone());
        let name = spawn.name.clone().unwrap_or_else(|| match role {
            RefitRole::Player => "Player".to_owned(),
            RefitRole::Ally(index) => format!("Wingman {}", index + 1),
        });
        let label = format!("{name} ({hull_name})");
        Self {
            role,
            spawn: spawn.clone(),
            default_loadout: spawn.loadout.clone(),
            default_group_settings: spawn.group_settings.clone(),
            name,
            label,
        }
    }
}

/// The working loadout for every player-side ship in the selected scenario.
///
/// This is the single source of truth for the hangar UI *and* for the spawn
/// override in `ship/arena.rs`, so what the player sees is exactly what launches.
#[derive(Resource, Debug, Clone, Default)]
pub struct FleetRefit {
    pub scenario: Option<ScenarioId>,
    pub ships: Vec<RefitShip>,
    pub selected: usize,
    pub selected_mount: usize,
}

impl FleetRefit {
    #[must_use]
    pub fn from_scenario(db: &ContentDb, scenario: &ScenarioDef) -> Self {
        let mut ships = Vec::with_capacity(1 + scenario.allies.len());
        ships.push(RefitShip::new(db, RefitRole::Player, &scenario.player));
        for (index, ally) in scenario.allies.iter().enumerate() {
            ships.push(RefitShip::new(db, RefitRole::Ally(index), ally));
        }
        Self {
            scenario: Some(scenario.id.clone()),
            ships,
            selected: 0,
            selected_mount: 0,
        }
    }

    /// True when this refit belongs to the same scenario slots, hulls and
    /// scenario defaults. Comparing the defaults too means a mod change to a
    /// scenario (or a content reload) rebuilds the refit instead of applying a
    /// stale baseline.
    #[must_use]
    pub fn covers(&self, scenario: &ScenarioDef) -> bool {
        self.scenario.as_ref() == Some(&scenario.id)
            && self.ships.len() == 1 + scenario.allies.len()
            && self
                .ships
                .first()
                .is_some_and(|ship| slot_matches(ship, &scenario.player))
            && self
                .ships
                .iter()
                .skip(1)
                .zip(&scenario.allies)
                .all(|(refit, ally)| slot_matches(refit, ally))
    }

    /// Rebuild from the scenario when needed, and repair loadouts that no longer
    /// build (for example after a mod edit and a content reload).
    pub fn ensure_for(&mut self, db: &ContentDb, scenario: &ScenarioDef) {
        if !self.covers(scenario) {
            *self = Self::from_scenario(db, scenario);
            return;
        }
        for ship in &mut self.ships {
            if db.build_ship(&ship.spawn).is_err() {
                warn!(
                    ship = %ship.label,
                    "refit loadout no longer builds; resetting that ship to the scenario default"
                );
                ship.spawn.loadout.clone_from(&ship.default_loadout);
                if db.build_ship(&ship.spawn).is_err() {
                    error!(
                        ship = %ship.label,
                        "scenario default loadout is invalid after a content change; spawning a bare hull"
                    );
                    ship.spawn.loadout.clear();
                }
            }
        }
        self.selected = self.selected.min(self.ships.len().saturating_sub(1));
    }

    #[must_use]
    pub fn ship_at(&self, index: usize) -> Option<&RefitShip> {
        self.ships.get(index)
    }

    #[must_use]
    pub fn selected_ship(&self) -> Option<&RefitShip> {
        self.ships.get(self.selected)
    }

    /// Fit `module` into `mount` on the selected ship, validating the result
    /// as a complete ship before committing it.
    ///
    /// # Errors
    ///
    /// Returns the registry's [`BuildError`] when the module does not fit, so
    /// the UI can show the same reason the loader would.
    pub fn fit(
        &mut self,
        db: &ContentDb,
        mount: &str,
        module: &ModuleId,
    ) -> Result<(), BuildError> {
        let Some(ship) = self.ships.get_mut(self.selected) else {
            return Ok(());
        };
        let mut candidate = ship.spawn.clone();
        let previous = candidate
            .loadout
            .iter()
            .find(|fitting| fitting.mount == mount)
            .cloned();
        candidate.loadout.retain(|fitting| fitting.mount != mount);
        let group = previous.as_ref().and_then(|fitting| fitting.group);
        let autofire = previous.as_ref().and_then(|fitting| fitting.autofire);
        candidate.loadout.push(MountFitting {
            mount: mount.to_owned(),
            module: module.clone(),
            group,
            autofire,
        });
        sort_loadout(db, &mut candidate);
        db.build_ship(&candidate)?;
        ship.spawn = candidate;
        Ok(())
    }

    /// Empty a mount.
    pub fn clear(&mut self, mount: &str) {
        if let Some(ship) = self.ships.get_mut(self.selected) {
            ship.spawn.loadout.retain(|fitting| fitting.mount != mount);
        }
    }

    pub fn set_group(&mut self, mount: &str, group: u8) {
        if let Some(ship) = self.ships.get_mut(self.selected)
            && let Some(fitting) = ship
                .spawn
                .loadout
                .iter_mut()
                .find(|fitting| fitting.mount == mount)
        {
            fitting.group = Some(group.clamp(1, 5));
        }
    }

    /// Regroup the selected ship's weapons (see [`super::autogroup`]). Group
    /// settings are rebuilt: point defence and sustained groups fire on their
    /// own, special groups stay manual on the player's ship.
    pub fn auto_groups(&mut self, db: &ContentDb) {
        let Some(ship) = self.ships.get_mut(self.selected) else {
            return;
        };
        let plan = super::autogroup::plan(db, ship);
        for (mount, group) in &plan.groups {
            if let Some(fitting) = ship
                .spawn
                .loadout
                .iter_mut()
                .find(|fitting| fitting.mount == *mount)
            {
                fitting.group = Some(*group);
            }
        }
        let player = ship.role == RefitRole::Player;
        ship.spawn.group_settings = plan
            .point_defence_groups
            .iter()
            .map(|&group| (group, AutofirePriority::PointDefence, true))
            .chain(
                plan.sustained_groups
                    .iter()
                    .map(|&group| (group, AutofirePriority::Target, true)),
            )
            .chain(
                plan.special_groups
                    .iter()
                    .filter(|_| player)
                    .map(|&group| (group, AutofirePriority::Target, false)),
            )
            .map(|(group, priority, autofire)| GroupSettingDef {
                group,
                priority,
                autofire: Some(autofire),
            })
            .collect();
        ship.spawn
            .group_settings
            .sort_by_key(|setting| setting.group);
    }

    #[must_use]
    pub fn group_priority(&self, group: u8) -> AutofirePriority {
        self.selected_ship()
            .and_then(|ship| {
                ship.spawn
                    .group_settings
                    .iter()
                    .find(|setting| setting.group == group)
            })
            .map_or(AutofirePriority::Target, |setting| setting.priority)
    }

    #[must_use]
    pub fn group_autofire(&self, db: &ContentDb, group: u8) -> bool {
        let Some(ship) = self.selected_ship() else {
            return false;
        };
        let Ok(build) = db.build_ship(&ship.spawn) else {
            return false;
        };
        let explicit = build
            .group_settings
            .iter()
            .find(|setting| setting.group == group)
            .and_then(|setting| setting.autofire)
            .or_else(|| {
                build
                    .fitted
                    .iter()
                    .find(|fitted| fitted.group == group)
                    .and_then(|fitted| fitted.autofire)
            });
        explicit.unwrap_or_else(|| {
            ship.role != RefitRole::Player || crate::ship::group_defaults(&build, group).0
        })
    }

    pub fn set_group_priority(&mut self, group: u8, priority: AutofirePriority) {
        if let Some(ship) = self.ships.get_mut(self.selected) {
            if let Some(setting) = ship
                .spawn
                .group_settings
                .iter_mut()
                .find(|setting| setting.group == group)
            {
                setting.priority = priority;
            } else {
                ship.spawn.group_settings.push(GroupSettingDef {
                    group,
                    priority,
                    autofire: None,
                });
            }
            ship.spawn
                .group_settings
                .sort_by_key(|setting| setting.group);
        }
    }

    pub fn set_group_autofire(&mut self, group: u8, autofire: bool) {
        if let Some(ship) = self.ships.get_mut(self.selected) {
            if let Some(setting) = ship
                .spawn
                .group_settings
                .iter_mut()
                .find(|setting| setting.group == group)
            {
                setting.autofire = Some(autofire);
            } else {
                ship.spawn.group_settings.push(GroupSettingDef {
                    group,
                    priority: AutofirePriority::Target,
                    autofire: Some(autofire),
                });
            }
            ship.spawn
                .group_settings
                .sort_by_key(|setting| setting.group);
        }
    }

    /// Restore the selected ship to the scenario's default loadout.
    pub fn reset_selected(&mut self) {
        if let Some(ship) = self.ships.get_mut(self.selected) {
            ship.spawn.loadout.clone_from(&ship.default_loadout);
            ship.spawn
                .group_settings
                .clone_from(&ship.default_group_settings);
        }
    }

    /// Restore every ship to its scenario default.
    pub fn reset_all(&mut self) {
        for ship in &mut self.ships {
            ship.spawn.loadout.clone_from(&ship.default_loadout);
            ship.spawn
                .group_settings
                .clone_from(&ship.default_group_settings);
        }
    }
}

/// Keep the loadout list in mount order so two identical fits always produce
/// the same spawn order (useful for tests and future replays).
fn sort_loadout(db: &ContentDb, spawn: &mut ShipSpawn) {
    let Some(hull) = db.ship(&spawn.ship) else {
        return;
    };
    let order: std::collections::BTreeMap<&str, usize> = hull
        .mounts
        .iter()
        .enumerate()
        .map(|(index, mount)| (mount.id.as_str(), index))
        .collect();
    spawn.loadout.sort_by_key(|fitting| {
        order
            .get(fitting.mount.as_str())
            .copied()
            .unwrap_or(usize::MAX)
    });
}

pub(super) fn loadout_module<'a>(spawn: &'a ShipSpawn, mount: &str) -> Option<&'a ModuleId> {
    spawn
        .loadout
        .iter()
        .find(|fitting| fitting.mount == mount)
        .map(|fitting| &fitting.module)
}

fn slot_matches(ship: &RefitShip, spawn: &ShipSpawn) -> bool {
    ship.spawn.ship == spawn.ship
        && ship.spawn.name == spawn.name
        && ship.default_loadout == spawn.loadout
        && ship.default_group_settings == spawn.group_settings
        && ship.spawn.position == spawn.position
        && ship.spawn.heading.to_bits() == spawn.heading.to_bits()
        && ship.spawn.faction == spawn.faction
        && ship.spawn.ai == spawn.ai
}

#[must_use]
pub(super) fn loadout_differs(ship: &RefitShip) -> bool {
    // Compare in mount order so a scenario file that lists its fittings in a
    // different order does not look modified before the player touches it.
    let mut current: Vec<&MountFitting> = ship.spawn.loadout.iter().collect();
    let mut default: Vec<&MountFitting> = ship.default_loadout.iter().collect();
    current.sort_by(|a, b| a.mount.cmp(&b.mount));
    default.sort_by(|a, b| a.mount.cmp(&b.mount));
    current != default || ship.spawn.group_settings != ship.default_group_settings
}

/// Effective numbers for the stat panel and module previews.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShipStats {
    pub hull: f32,
    pub mass: f32,
    pub shield: f32,
    pub shield_regen: f32,
    pub reactor_output: f32,
    pub battery_capacity: f32,
    /// Continuous draw at full use (thrusters, active shields and beams).
    pub sustained_draw: f32,
    /// One simultaneous volley of every per-shot weapon.
    pub alpha_draw: f32,
    /// Seconds until an empty battery at sustained draw; `None` is stable.
    pub time_to_empty: Option<f32>,
    pub inertia: f32,
    pub linear_drag: f32,
    pub angular_drag: f32,
    pub main_thrust: f32,
    pub retro_thrust: f32,
    pub strafe_thrust: f32,
    pub turn_torque: f32,
    pub dps: f32,
    pub weapons: usize,
    pub modules: usize,
}

impl ShipStats {
    #[must_use]
    pub fn from_build(build: &ShipBuild) -> Self {
        let mut stats = Self {
            hull: build.hull,
            mass: build.mass,
            shield: build.shield,
            shield_regen: build.shield_regen,
            reactor_output: build.reactor_output,
            battery_capacity: build.battery_capacity,
            inertia: build.inertia,
            linear_drag: build.handling.linear_drag,
            angular_drag: build.handling.angular_drag,
            modules: build.fitted.len(),
            ..Default::default()
        };
        stats.sustained_draw = build.shield_upkeep + build.shield_regen_cost;
        for fitted in &build.fitted {
            if let Some(weapon) = &fitted.weapon {
                stats.weapons += 1;
                stats.dps += crate::ship::weapon_spec(weapon).sustained_dps();
                if let Some(energy) = &weapon.energy {
                    stats.sustained_draw += energy.per_second;
                    stats.alpha_draw += energy.per_shot;
                }
            }
            if let ModuleKind::Thruster {
                thrust,
                energy_per_thrust,
            } = &fitted.module.effect
            {
                stats.sustained_draw += thrust * energy_per_thrust;
            }
        }

        // What each pilot channel gets out of the fitted thrusters.
        let flight = crate::ship::thruster_preview(build);
        let force = |channel| flight.channel_effect(channel).0;
        stats.main_thrust = force(ThrusterControl::Main).x.max(0.0);
        stats.retro_thrust = (-force(ThrusterControl::Retro).x).max(0.0);
        stats.strafe_thrust = force(ThrusterControl::StrafeLeft)
            .y
            .max(-force(ThrusterControl::StrafeRight).y)
            .max(0.0);
        stats.turn_torque = flight
            .channel_effect(ThrusterControl::TurnLeft)
            .1
            .max(-flight.channel_effect(ThrusterControl::TurnRight).1)
            .max(0.0);
        let net = stats.sustained_draw - stats.reactor_output;
        stats.time_to_empty = (net > f32::EPSILON && stats.battery_capacity > 0.0)
            .then(|| stats.battery_capacity / net);
        stats
    }

    #[must_use]
    pub fn accel(&self) -> f32 {
        if self.mass > 0.0 {
            self.main_thrust / self.mass
        } else {
            0.0
        }
    }

    #[must_use]
    pub fn top_speed(&self) -> f32 {
        if self.mass > 0.0 && self.linear_drag > 0.0 {
            self.main_thrust / (self.mass * self.linear_drag)
        } else {
            f32::INFINITY
        }
    }

    #[must_use]
    pub fn turn_rate(&self) -> f32 {
        if self.inertia > 0.0 && self.angular_drag > 0.0 {
            self.turn_torque / (self.inertia * self.angular_drag)
        } else {
            0.0
        }
    }
}

// --------------------------------------------------------------------------

/// What a module is, in one or two words: the keyword the picker groups by.
pub(super) fn module_category(db: &ContentDb, module: &ModuleDef) -> String {
    match &module.effect {
        ModuleKind::Weapon { weapon } => db.weapon(weapon).map_or_else(
            || "weapon".to_owned(),
            |weapon| format!("{} weapon", weapon.class),
        ),
        ModuleKind::Thruster { .. } => "thruster".to_owned(),
        ModuleKind::Armor { .. } => "plating".to_owned(),
        ModuleKind::Shield { .. } => "shield".to_owned(),
        ModuleKind::Reactor { .. } => "reactor".to_owned(),
        ModuleKind::Battery { .. } => "battery".to_owned(),
        ModuleKind::Utility { effect } => effect.label().to_owned(),
    }
}

/// Where a category sits in the picker: weapons by class, then thrusters,
/// shields, reactors, batteries, support systems, plating.
fn category_rank(db: &ContentDb, module: &ModuleDef) -> u8 {
    match &module.effect {
        ModuleKind::Weapon { weapon } => db.weapon(weapon).map_or(3, |weapon| match weapon.class {
            WeaponClass::Ballistic => 0,
            WeaponClass::Energy => 1,
            WeaponClass::Missile => 2,
        }),
        ModuleKind::Thruster { .. } => 4,
        ModuleKind::Shield { .. } => 5,
        ModuleKind::Reactor { .. } => 6,
        ModuleKind::Battery { .. } => 7,
        ModuleKind::Utility { .. } => 8,
        ModuleKind::Armor { .. } => 9,
    }
}

/// The modules that fit `mount` (all of its kind with `show_all`), grouped by
/// category and, inside a category, biggest first, then by name. A large slot
/// therefore lists all its batteries together, best first.
pub(super) fn visible_modules(
    db: &ContentDb,
    ship: &ShipId,
    mount: &MountDef,
    show_all: bool,
) -> Vec<ModuleId> {
    let mut modules: Vec<_> = db
        .modules()
        .filter(|module| show_all || db.check_fitting(ship, &mount.id, &module.id).is_ok())
        .collect();
    modules.sort_by_cached_key(|module| {
        (
            category_rank(db, module),
            module_category(db, module),
            std::cmp::Reverse(module.size),
            module.name.clone(),
        )
    });
    modules
        .into_iter()
        .map(|module| module.id.clone())
        .collect()
}

// --------------------------------------------------------------------------
// Tests
// --------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use alpha_content::load_mods;
    use std::path::Path;

    fn content() -> alpha_content::LoadReport {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mods");
        load_mods(&root)
    }

    fn default_scenario(
        report: &alpha_content::LoadReport,
    ) -> &alpha_content::Sourced<ScenarioDef> {
        report
            .db
            .scenario(&"base.scenario.skirmish".parse().unwrap())
            .expect("the base skirmish ships with the game")
    }

    #[test]
    fn the_refit_contains_the_player_and_every_ally() {
        let report = content();
        let scenario = default_scenario(&report);
        let refit = FleetRefit::from_scenario(&report.db, scenario);
        assert_eq!(refit.ships.len(), 1 + scenario.allies.len());
        assert_eq!(refit.ships[0].role, RefitRole::Player);
        assert_eq!(refit.ships[0].spawn.ship, scenario.player.ship);
        assert!(refit.covers(scenario));
        for (index, ship) in refit.ships.iter().skip(1).enumerate() {
            assert_eq!(ship.role, RefitRole::Ally(index));
            assert_eq!(ship.spawn.ship, scenario.allies[index].ship);
        }
    }

    #[test]
    fn fitting_replaces_the_module_in_that_mount() {
        let report = content();
        let scenario = default_scenario(&report);
        let mut refit = FleetRefit::from_scenario(&report.db, scenario);
        let module: ModuleId = "base.module.pulse_laser".parse().unwrap();

        refit.fit(&report.db, "nose", &module).unwrap();
        let nose = loadout_module(&refit.ships[0].spawn, "nose");
        assert_eq!(nose, Some(&module));
        // Only one fitting per mount.
        assert_eq!(
            refit.ships[0]
                .spawn
                .loadout
                .iter()
                .filter(|fitting| fitting.mount == "nose")
                .count(),
            1
        );
    }

    #[test]
    fn a_module_that_does_not_fit_is_rejected_and_changes_nothing() {
        let report = content();
        let scenario = default_scenario(&report);
        let mut refit = FleetRefit::from_scenario(&report.db, scenario);
        let before = refit.ships[0].spawn.loadout.clone();
        let autocannon: ModuleId = "base.module.autocannon".parse().unwrap();

        // The Kestrel's small laser nose cannot take a medium kinetic module.
        let error = refit.fit(&report.db, "nose", &autocannon);
        assert!(
            error.is_err(),
            "autocannon should not fit a small laser mount"
        );
        assert_eq!(refit.ships[0].spawn.loadout, before);
    }

    #[test]
    fn group_assignment_survives_a_module_replacement() {
        let report = content();
        let scenario = default_scenario(&report);
        let mut refit = FleetRefit::from_scenario(&report.db, scenario);
        let coilgun: ModuleId = "base.module.coilgun".parse().unwrap();
        refit.set_group("nose", 2);
        refit.set_group_autofire(2, true);
        refit.fit(&report.db, "nose", &coilgun).unwrap();
        let fitting = refit.ships[0]
            .spawn
            .loadout
            .iter()
            .find(|fitting| fitting.mount == "nose")
            .unwrap();
        assert_eq!(fitting.module, coilgun);
        assert_eq!(fitting.group, Some(2));
        assert!(refit.group_autofire(&report.db, 2));
    }

    #[test]
    fn auto_groups_assign_every_weapon_and_keep_point_defence_apart() {
        let report = content();
        let scenario = default_scenario(&report);
        let mut refit = FleetRefit::from_scenario(&report.db, scenario);
        refit.auto_groups(&report.db);
        let ship = &refit.ships[0];
        let hull = report.db.ship(&ship.spawn.ship).unwrap();
        for mount in hull
            .mounts
            .iter()
            .filter(|mount| loadout_module(&ship.spawn, &mount.id).is_some())
        {
            let module = loadout_module(&ship.spawn, &mount.id)
                .and_then(|id| report.db.module(id))
                .unwrap();
            if matches!(module.effect, ModuleKind::Weapon { .. }) {
                let fitting = ship.spawn.loadout.iter().find(|f| f.mount == mount.id);
                assert!(fitting.and_then(|f| f.group).is_some(), "{}", mount.id);
            }
        }
        // Idempotent: grouping again changes nothing.
        let once = refit.ships[0].spawn.clone();
        refit.auto_groups(&report.db);
        assert_eq!(refit.ships[0].spawn.loadout, once.loadout);
        assert_eq!(refit.ships[0].spawn.group_settings, once.group_settings);
    }

    #[test]
    fn clearing_and_resetting_work_per_ship() {
        let report = content();
        let scenario = default_scenario(&report);
        let mut refit = FleetRefit::from_scenario(&report.db, scenario);

        refit.clear("nose");
        assert!(loadout_module(&refit.ships[0].spawn, "nose").is_none());
        refit.reset_selected();
        assert_eq!(refit.ships[0].spawn.loadout, refit.ships[0].default_loadout);
        assert!(!loadout_differs(&refit.ships[0]));
    }

    #[test]
    fn stats_come_from_the_fitted_modules() {
        let report = content();
        let scenario = default_scenario(&report);
        let build = report.db.build_ship(&scenario.player).unwrap();
        let stats = ShipStats::from_build(&build);
        assert!(stats.mass > 40.0, "module mass should count");
        assert!(stats.main_thrust > 0.0, "the Kestrel has main drives");
        assert!(stats.turn_torque > 0.0, "the Kestrel has turn thrusters");
        assert!(stats.dps > 0.0, "the Kestrel has weapons");
        assert!(stats.accel().is_finite() && stats.accel() > 0.0);
        assert!(stats.top_speed().is_finite() && stats.top_speed() > 0.0);
        assert!(stats.turn_rate() > 0.0);
    }

    #[test]
    fn the_visible_module_list_respects_the_filter() {
        let report = content();
        let scenario = default_scenario(&report);
        let refit = FleetRefit::from_scenario(&report.db, scenario);
        let hull = report.db.ship(&refit.ships[0].spawn.ship).unwrap();
        let nose = hull.mounts.iter().find(|mount| mount.id == "nose").unwrap();

        let all = visible_modules(&report.db, &refit.ships[0].spawn.ship, nose, true);
        let fitting = visible_modules(&report.db, &refit.ships[0].spawn.ship, nose, false);
        assert_eq!(all.len(), report.db.stats().modules);
        assert!(fitting.len() < all.len());
        assert!(fitting.contains(&"base.module.pulse_laser".parse().unwrap()));
        assert!(!fitting.contains(&"base.module.autocannon".parse().unwrap()));
    }

    #[test]
    fn a_stale_refit_is_rebuilt_for_another_scenario() {
        let report = content();
        let scenario = default_scenario(&report);
        let other = report
            .db
            .scenario(&"example.scenario.raiders".parse().unwrap())
            .unwrap();
        let mut refit = FleetRefit::from_scenario(&report.db, scenario);
        assert!(refit.covers(scenario));
        assert!(!refit.covers(other));
        refit.ensure_for(&report.db, other);
        assert!(refit.covers(other));
    }

    #[test]
    fn a_large_system_slot_lists_each_category_together_biggest_first() {
        let report = content();
        let db = &report.db;
        let bastion = "base.ship.bastion".parse().unwrap();
        let ship = db.ship(&bastion).expect("bastion");
        let slot = ship
            .mounts
            .iter()
            .find(|mount| mount.id == "shield_fore")
            .expect("a large system slot");
        let listed = visible_modules(db, &bastion, slot, false);
        let categories: Vec<String> = listed
            .iter()
            .map(|id| module_category(db, &db.module(id).unwrap().def))
            .collect();
        // Contiguous groups: a category never reappears after another began.
        let mut seen: Vec<&String> = Vec::new();
        for category in &categories {
            if seen.last() != Some(&category) {
                assert!(
                    !seen.contains(&category),
                    "{category} is split: {categories:?}"
                );
                seen.push(category);
            }
        }
        // All the batteries together, the biggest first.
        let batteries: Vec<_> = listed
            .iter()
            .filter(|id| module_category(db, &db.module(id).unwrap().def) == "battery")
            .map(|id| db.module(id).unwrap().def.size)
            .collect();
        assert!(batteries.len() >= 3);
        assert!(batteries.windows(2).all(|pair| pair[0] >= pair[1]));
    }
}
