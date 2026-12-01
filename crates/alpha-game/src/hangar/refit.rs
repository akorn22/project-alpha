//! The data side of the fleet refit screen.
//!
//! A [`FleetRefit`] is built from a scenario and holds one [`RefitShip`] per
//! player-side spawn. The scenario owns the hull, position, heading, faction
//! and AI order; this module only edits and validates the loadout. It has no
//! Bevy UI dependencies, which keeps the fitting rules testable and makes the
//! spawn override in `ship/arena.rs` a small, explicit seam.

use std::collections::BTreeMap;

use alpha_content::ContentDb;
use alpha_content::defs::{
    AutofirePriority, GroupSettingDef, ModuleDef, ModuleKind, MountDef, MountFitting, ScenarioDef,
    ShipSpawn, WeaponClass,
};
use alpha_content::id::{ModuleId, ScenarioId, ShipId};
use alpha_content::registry::{BuildError, ShipBuild};
use alpha_save::fits::Fit;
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

/// What applying a saved fit could not do: the mount, the module and why.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FitReport {
    pub skipped: Vec<(String, ModuleId, String)>,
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
    /// In a campaign: how many of each module the player owns in total, fitted
    /// or spare. Only owned modules can be fitted. `None` offers everything, as
    /// a scenario refit does.
    pub inventory: Option<BTreeMap<ModuleId, u32>>,
    /// In a campaign: cargo volume in the hold, which the fleet's capacity must
    /// not drop below.
    pub cargo_volume: f64,
}

/// Why a refit change was refused.
#[derive(Debug, Clone)]
pub enum RefitError {
    Build(BuildError),
    /// The player owns none of that module that is not already fitted.
    NotOwned(ModuleId),
    /// The change would leave the hold too small for the cargo in it.
    HoldTooSmall,
    /// The module in that mount is damaged; it has to be repaired first.
    Damaged,
    /// A saved fit is for another hull.
    WrongHull,
}

impl std::fmt::Display for RefitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RefitError::Build(error) => write!(f, "{error}"),
            RefitError::NotOwned(module) => write!(f, "no spare {module}"),
            RefitError::HoldTooSmall => write!(f, "the hold would be too small for the cargo"),
            RefitError::Damaged => write!(f, "repair the damaged module first"),
            RefitError::WrongHull => write!(f, "that fit is for another hull"),
        }
    }
}

impl From<BuildError> for RefitError {
    fn from(error: BuildError) -> Self {
        RefitError::Build(error)
    }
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
            inventory: None,
            cargo_volume: 0.0,
        }
    }

    /// A refit of the campaign fleet. `spares` are the modules in the hold;
    /// together with what is fitted they are everything the player owns.
    #[must_use]
    pub fn from_campaign(
        db: &ContentDb,
        ships: &[ShipSpawn],
        spares: &BTreeMap<ModuleId, u32>,
        cargo_volume: f64,
    ) -> Self {
        let mut inventory = spares.clone();
        for fitting in ships.iter().flat_map(|ship| &ship.loadout) {
            *inventory.entry(fitting.module.clone()).or_insert(0) += 1;
        }
        Self {
            scenario: None,
            ships: ships
                .iter()
                .enumerate()
                .map(|(index, spawn)| {
                    let role = if index == 0 {
                        RefitRole::Player
                    } else {
                        RefitRole::Ally(index - 1)
                    };
                    RefitShip::new(db, role, spawn)
                })
                .collect(),
            selected: 0,
            selected_mount: 0,
            inventory: Some(inventory),
            cargo_volume,
        }
    }

    fn fitted_count(&self, module: &ModuleId) -> u32 {
        let fitted = self
            .ships
            .iter()
            .flat_map(|ship| &ship.spawn.loadout)
            .filter(|fitting| &fitting.module == module)
            .count();
        u32::try_from(fitted).unwrap_or(u32::MAX)
    }

    /// Spare copies of `module`; `None` when the refit has no inventory and
    /// every module is on offer.
    #[must_use]
    pub fn spare(&self, module: &ModuleId) -> Option<u32> {
        let owned = self.inventory.as_ref()?.get(module).copied().unwrap_or(0);
        Some(owned.saturating_sub(self.fitted_count(module)))
    }

    /// Every module's spare count, for writing back to the hold. Empty without
    /// an inventory.
    #[must_use]
    pub fn spares(&self) -> BTreeMap<ModuleId, u32> {
        self.inventory
            .iter()
            .flat_map(|inventory| inventory.keys())
            .filter_map(|module| Some((module.clone(), self.spare(module)?)))
            .filter(|(_, count)| *count > 0)
            .collect()
    }

    /// Whether `module` can be fitted now. `replacing` is what the mount holds:
    /// fitting it again is always fine, and fitting something else gives it back.
    #[must_use]
    pub fn available(&self, module: &ModuleId, replacing: Option<&ModuleId>) -> bool {
        replacing == Some(module) || self.spare(module).is_none_or(|spare| spare > 0)
    }

    /// Cargo volume the fleet would carry with these loadouts.
    fn capacity(db: &ContentDb, ships: impl Iterator<Item = ShipSpawn>) -> Option<f64> {
        ships
            .map(|spawn| {
                db.build_ship(&spawn)
                    .ok()
                    .map(|build| f64::from(build.cargo))
            })
            .sum()
    }

    /// True when a refit with `changed` in place of the selected ship keeps the
    /// hold big enough for the cargo.
    fn hold_fits(&self, db: &ContentDb, changed: &ShipSpawn) -> bool {
        if self.inventory.is_none() {
            return true;
        }
        let ships = self.ships.iter().enumerate().map(|(index, ship)| {
            if index == self.selected {
                changed.clone()
            } else {
                ship.spawn.clone()
            }
        });
        Self::capacity(db, ships).is_some_and(|capacity| capacity + 1e-6 >= self.cargo_volume)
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
    ) -> Result<(), RefitError> {
        let Some(current) = self.ships.get(self.selected) else {
            return Ok(());
        };
        let replacing = loadout_module(&current.spawn, mount).cloned();
        if damaged(&current.spawn, mount) {
            return Err(RefitError::Damaged);
        }
        if !self.available(module, replacing.as_ref()) {
            return Err(RefitError::NotOwned(module.clone()));
        }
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
        if !self.hold_fits(db, &candidate) {
            return Err(RefitError::HoldTooSmall);
        }
        if let Some(ship) = self.ships.get_mut(self.selected) {
            ship.spawn = candidate;
        }
        Ok(())
    }

    /// Empty a mount.
    ///
    /// # Errors
    /// When the module is a cargo hold the cargo in the hold needs.
    pub fn clear(&mut self, db: &ContentDb, mount: &str) -> Result<(), RefitError> {
        let Some(ship) = self.ships.get(self.selected) else {
            return Ok(());
        };
        if damaged(&ship.spawn, mount) {
            return Err(RefitError::Damaged);
        }
        let mut candidate = ship.spawn.clone();
        candidate.loadout.retain(|fitting| fitting.mount != mount);
        if !self.hold_fits(db, &candidate) {
            return Err(RefitError::HoldTooSmall);
        }
        if let Some(ship) = self.ships.get_mut(self.selected) {
            ship.spawn = candidate;
        }
        Ok(())
    }

    /// The selected ship's loadout and fire groups as a fit called `name`.
    #[must_use]
    pub fn to_fit(&self, name: &str) -> Option<Fit> {
        let ship = self.selected_ship()?;
        Some(Fit {
            name: name.to_owned(),
            ship: ship.spawn.ship.clone(),
            loadout: ship.spawn.loadout.clone(),
            group_settings: ship.spawn.group_settings.clone(),
        })
    }

    /// Fit the selected ship as `fit` says. What cannot be fitted (a module
    /// the player does not own, one that no longer exists or fits, a mount
    /// holding a damaged module) is left out and reported, and the rest is
    /// applied. Modules the ship carried come back to the spares first.
    ///
    /// # Errors
    /// When the fit is for another hull, or the result would leave the hold
    /// too small; nothing changes then.
    pub fn apply_fit(&mut self, db: &ContentDb, fit: &Fit) -> Result<FitReport, RefitError> {
        let Some(ship) = self.ships.get(self.selected) else {
            return Ok(FitReport::default());
        };
        if ship.spawn.ship != fit.ship {
            return Err(RefitError::WrongHull);
        }
        let original = ship.spawn.clone();
        let selected = self.selected;
        // Damaged modules stay: taking one off would repair it for free.
        let kept: Vec<MountFitting> = original
            .loadout
            .iter()
            .filter(|fitting| damaged(&original, &fitting.mount))
            .cloned()
            .collect();
        let mut spawn = original.clone();
        spawn.loadout = kept;
        spawn.group_settings.clone_from(&fit.group_settings);
        self.ships[selected].spawn = spawn.clone();
        let mut report = FitReport::default();
        for fitting in &fit.loadout {
            let refusal = if spawn.loadout.iter().any(|kept| kept.mount == fitting.mount) {
                Some("the module there is damaged".to_owned())
            } else if !self.available(&fitting.module, None) {
                Some("none left".to_owned())
            } else {
                let mut candidate = spawn.clone();
                candidate.loadout.push(fitting.clone());
                match db.build_ship(&candidate) {
                    Ok(_) => {
                        spawn = candidate;
                        self.ships[selected].spawn = spawn.clone();
                        None
                    }
                    Err(error) => Some(error.to_string()),
                }
            };
            if let Some(reason) = refusal {
                report
                    .skipped
                    .push((fitting.mount.clone(), fitting.module.clone(), reason));
            }
        }
        sort_loadout(db, &mut spawn);
        if !self.hold_fits(db, &spawn) {
            self.ships[selected].spawn = original;
            return Err(RefitError::HoldTooSmall);
        }
        self.ships[selected].spawn = spawn;
        Ok(report)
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

    /// Restore the selected ship to its default loadout (the scenario's, or the
    /// campaign fleet's when the refit began). With an inventory, a default
    /// module another ship has taken since stays off.
    pub fn reset_selected(&mut self) {
        let selected = self.selected;
        self.restore(&[selected]);
    }

    /// Restore every ship to its default.
    pub fn reset_all(&mut self) {
        let all: Vec<usize> = (0..self.ships.len()).collect();
        self.restore(&all);
    }

    fn restore(&mut self, indices: &[usize]) {
        for &index in indices {
            if let Some(ship) = self.ships.get_mut(index) {
                ship.spawn.loadout.clear();
                ship.spawn
                    .group_settings
                    .clone_from(&ship.default_group_settings);
            }
        }
        // Put the defaults back one fitting at a time, so a module that is no
        // longer spare is skipped instead of being fitted twice.
        for &index in indices {
            let defaults = self
                .ships
                .get(index)
                .map(|ship| ship.default_loadout.clone())
                .unwrap_or_default();
            for fitting in defaults {
                if self.available(&fitting.module, None)
                    && let Some(ship) = self.ships.get_mut(index)
                {
                    ship.spawn.loadout.push(fitting);
                }
            }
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

/// Whether the module fitted to `mount` carries damage. Spare modules have no
/// condition, so moving a damaged one to the hold would repair it for free.
fn damaged(spawn: &ShipSpawn, mount: &str) -> bool {
    let (Some(condition), Some(module)) = (&spawn.condition, loadout_module(spawn, mount)) else {
        return false;
    };
    condition.module(mount, module).is_some()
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
pub(crate) fn module_category(db: &ContentDb, module: &ModuleDef) -> String {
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
    available: &dyn Fn(&ModuleId) -> bool,
) -> Vec<ModuleId> {
    let mut modules: Vec<_> = db
        .modules()
        .filter(|module| available(&module.id))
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

    fn content() -> alpha_content::LoadReport {
        alpha_content::fixtures::load()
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
    fn a_saved_fit_comes_back_and_skips_what_the_player_does_not_own() {
        let report = content();
        let db = &report.db;
        let scenario = default_scenario(&report);
        let mut refit = FleetRefit::from_scenario(db, scenario);
        // A fit that differs from the default: no nose weapon.
        refit.clear(db, "nose").unwrap();
        let fit = refit.to_fit("Mine").unwrap();
        assert_eq!(fit.ship, refit.ships[0].spawn.ship);
        assert!(fit.loadout.iter().all(|fitting| fitting.mount != "nose"));

        // Anything on offer: it comes back whole, after a reset.
        refit.reset_all();
        assert_ne!(refit.ships[0].spawn.loadout, fit.loadout);
        let applied = refit.apply_fit(db, &fit).unwrap();
        assert!(applied.skipped.is_empty(), "{applied:?}");
        let by_mount = |loadout: &[MountFitting]| {
            let mut sorted = loadout.to_vec();
            sorted.sort_by(|a, b| a.mount.cmp(&b.mount));
            sorted
        };
        assert_eq!(
            by_mount(&refit.ships[0].spawn.loadout),
            by_mount(&fit.loadout)
        );

        // Owning no reactor: the rest is applied, and the reactor is reported.
        let reactor = loadout_module(&refit.ships[0].spawn, "reactor")
            .unwrap()
            .clone();
        refit.reset_all();
        let mut inventory = BTreeMap::new();
        for fitting in fit.loadout.iter().filter(|f| f.module != reactor) {
            *inventory.entry(fitting.module.clone()).or_insert(0) += 1;
        }
        refit.inventory = Some(inventory);
        let applied = refit.apply_fit(db, &fit).unwrap();
        assert!(
            applied
                .skipped
                .iter()
                .any(|(mount, module, _)| mount == "reactor" && *module == reactor),
            "{applied:?}"
        );
        assert_eq!(loadout_module(&refit.ships[0].spawn, "reactor"), None);
        assert_eq!(
            refit.ships[0].spawn.loadout.len(),
            fit.loadout.len() - applied.skipped.len()
        );

        // Another hull's fit is refused and changes nothing.
        let before = refit.ships[0].spawn.clone();
        let mut other = fit.clone();
        other.ship = "base.ship.tender".parse().unwrap();
        assert!(matches!(
            refit.apply_fit(db, &other),
            Err(RefitError::WrongHull)
        ));
        assert_eq!(refit.ships[0].spawn, before);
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
    fn a_damaged_module_stays_where_it_is() {
        let report = content();
        let scenario = default_scenario(&report);
        let mut refit = FleetRefit::from_scenario(&report.db, scenario);
        let nose = loadout_module(&refit.ships[0].spawn, "nose")
            .unwrap()
            .clone();
        refit.ships[0].spawn.condition = Some(alpha_content::defs::ShipCondition {
            structure: 1.0,
            armor: Vec::new(),
            modules: vec![alpha_content::defs::ModuleCondition {
                mount: "nose".into(),
                module: nose.clone(),
                health: 0.5,
                offline: false,
            }],
        });
        assert!(matches!(
            refit.clear(&report.db, "nose"),
            Err(RefitError::Damaged)
        ));
        assert!(matches!(
            refit.fit(&report.db, "nose", &nose),
            Err(RefitError::Damaged)
        ));
        assert_eq!(loadout_module(&refit.ships[0].spawn, "nose"), Some(&nose));
    }

    #[test]
    fn clearing_and_resetting_work_per_ship() {
        let report = content();
        let scenario = default_scenario(&report);
        let mut refit = FleetRefit::from_scenario(&report.db, scenario);

        refit.clear(&report.db, "nose").unwrap();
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

        let all = visible_modules(&report.db, &refit.ships[0].spawn.ship, nose, true, &|_| {
            true
        });
        let fitting = visible_modules(&report.db, &refit.ships[0].spawn.ship, nose, false, &|_| {
            true
        });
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
        let listed = visible_modules(db, &bastion, slot, false, &|_| true);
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

    /// The campaign's starting fleet and spares, as a refit.
    fn campaign_refit(report: &alpha_content::LoadReport, cargo_volume: f64) -> FleetRefit {
        let start = report
            .db
            .campaign_start()
            .expect("base content has a start");
        let spares = start
            .modules
            .iter()
            .map(|stack| (stack.module.clone(), stack.count))
            .collect();
        FleetRefit::from_campaign(&report.db, &start.ships, &spares, cargo_volume)
    }

    fn hold() -> ModuleId {
        "base.module.cargo_hold_small".parse().unwrap()
    }

    #[test]
    fn a_campaign_refit_counts_what_the_player_owns() {
        let report = content();
        let refit = campaign_refit(&report, 0.0);
        // Four fitted and two spare small holds in all.
        assert_eq!(refit.inventory.as_ref().unwrap()[&hold()], 6);
        assert_eq!(refit.spare(&hold()), Some(2));
        assert_eq!(refit.spares().get(&hold()), Some(&2));
        // Nothing else is spare, so a laser is not on offer.
        let pulse: ModuleId = "base.module.pulse_laser".parse().unwrap();
        assert_eq!(refit.spare(&pulse), Some(0));
        assert!(!refit.available(&pulse, None));
        // A scenario refit offers everything.
        let scenario = default_scenario(&report);
        let scenario_refit = FleetRefit::from_scenario(&report.db, scenario);
        assert_eq!(scenario_refit.spare(&pulse), None);
        assert!(scenario_refit.available(&pulse, None));
    }

    #[test]
    fn fitting_uses_spares_and_emptying_returns_them() {
        let report = content();
        let mut refit = campaign_refit(&report, 0.0);
        refit.fit(&report.db, "support_5", &hold()).unwrap();
        refit.fit(&report.db, "support_6", &hold()).unwrap();
        assert_eq!(refit.spare(&hold()), Some(0));
        // None left for a seventh mount.
        assert!(matches!(
            refit.fit(&report.db, "shield", &hold()),
            Err(RefitError::NotOwned(_))
        ));
        refit.clear(&report.db, "support_5").unwrap();
        assert_eq!(refit.spare(&hold()), Some(1));
        // Swapping one hold for another in the same mount is always fine.
        refit.fit(&report.db, "support_1", &hold()).unwrap();
        assert_eq!(refit.spare(&hold()), Some(1));
    }

    #[test]
    fn the_hold_cannot_shrink_below_the_cargo_in_it() {
        let report = content();
        // 120 volume in all: the tender's 40 and four small holds.
        let mut refit = campaign_refit(&report, 110.0);
        assert!(matches!(
            refit.clear(&report.db, "support_1"),
            Err(RefitError::HoldTooSmall)
        ));
        assert_eq!(
            refit.spare(&hold()),
            Some(2),
            "a refused change changes nothing"
        );
        refit.fit(&report.db, "support_5", &hold()).unwrap();
        // With an extra hold fitted one can go.
        refit.clear(&report.db, "support_1").unwrap();
    }

    #[test]
    fn resetting_never_fits_a_module_twice() {
        let report = content();
        let mut refit = campaign_refit(&report, 0.0);
        // Move a hold to another mount, then reset: the defaults come back and
        // the extra fitting does not.
        refit.fit(&report.db, "support_5", &hold()).unwrap();
        refit.fit(&report.db, "support_6", &hold()).unwrap();
        refit.reset_selected();
        assert_eq!(refit.ships[0].spawn.loadout, refit.ships[0].default_loadout);
        assert_eq!(refit.spare(&hold()), Some(2));
        refit.reset_all();
        assert_eq!(refit.spare(&hold()), Some(2));
    }
}
