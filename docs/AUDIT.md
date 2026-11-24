# Code Audit

Date: 2026-11-24. Basis: commit `fa25b6d` plus the uncommitted working tree at
that time (energy, shields, refit layers and combat balance).

At audit time all tests passed and `cargo clippy --workspace --all-targets`
reported no warnings. Every finding of the previous audit (2026-11-23) had been
fixed.

## What this repo does

Project Alpha is a 2D top-down space combat game in Rust and Bevy. `alpha-sim`
holds the pure physics, combat, energy and shield rules; `alpha-content` loads
and checks the mods (RON data files on disk); `alpha-game` is the Bevy app that
runs a fixed 60 Hz loop.

**Load assumed:** one player on one machine, about a dozen ships and a few
hundred projectiles at once, mods written locally. "Safe" means bad mod data
must not crash the game or silently give wrong results. The game still plays
when content has validation errors, so anything that slips past (or fails)
validation reaches the sim.

## Must fix

### 1. A ship with only short-range weapons crashes the game at spawn

`crates/alpha-game/src/ship.rs:709`

- **What this is:** `ai_params_for_build` works out how close the AI likes to
  fight (`standoff`) from its weapons' average range.
- **Problem:** It calls `(engage_range * 0.45).clamp(80.0, engage_range * 0.8)`.
  `f32::clamp` panics when the lower bound is above the upper one, which
  happens whenever `engage_range < 100`. A hitscan weapon without
  `damage_distance` (range 0, which validation allows) or a ballistic gun with
  speed 200 and lifetime 0.4 (range 80) as the only weapon crashes on combat
  start.
- **Fix:** Order the bounds so the lower one never exceeds the upper one, and
  add a test that builds a ship whose only weapon has range 50.
- **If we skip it:** A modder's short-range weapon kills the game with a panic.

### 2. Beams pay about 1/6 of their energy cost and never brown out

`crates/alpha-game/src/combat.rs:336-393`, `crates/alpha-game/src/flight.rs:485-492`

- **What this is:** `tick_power` bills each beam `energy_per_second` for every
  tick its `beam_active` flag is set; `fire_weapons` sets the flag.
- **Problem:** `fire_weapons` clears `beam_active` every tick and sets it only
  on the tick that sends a damage pulse: 1 tick in 6 with the shipped
  `beam_pulse_interval: 0.1`. The Beam Lance costs about 2 energy/s instead of
  12. And because `tick_power` runs before firing, the tick that fires a pulse
  always sees the flag off, so the beam grant is always 1.0 and `power` never
  reduces beam damage during a brownout.
- **Fix:** Set `beam_active = true` as soon as the beam is held on target
  (after the `can_fire` check, before the `beam_timer > 0` early `continue`).
  Add a test: a beam held with an empty battery and no reactor deals reduced
  pulse damage.
- **If we skip it:** Beams are far cheaper than designed.

### 3. Hostile auto-fire looks for targets on its own team

`crates/alpha-game/src/combat.rs:222-231`, `279-288`

- **What this is:** `fire_control` picks a target for each auto-fire weapon
  group. Every AI ship has auto-fire on.
- **Problem:** `nearest_hostile` and the selected-target lookup filter on
  `candidate_team == Team::Hostile`, whatever the shooter's team. A corsair picks
  its nearest fellow corsair, `line_is_clear` rejects it (a friendly is on the
  line), and the group falls back to the pilot's aim. Hostile `Nearest` and
  `Target` groups never choose their own target.
- **Fix:** Compare against the shooter's team (`*candidate_team != *team`) in
  both places, as the rocket lookup already does. Add a test that a hostile's
  `Nearest` group aims at a `Team::Player` ship.
- **If we skip it:** Group priorities only work for the player's side.

## Should fix

### 4. DPS is computed three ways, all ignoring bursts

`crates/alpha-game/src/hangar/refit.rs:403`, `crates/alpha-game/src/hangar/ui.rs:2884`,
`crates/alpha-game/src/ship.rs:692-694`

- **What this is:** The refit stats, the module picker and the AI weapon
  weighting each compute damage per second.
- **Problem:** All use `damage / cooldown` and ignore `firing.burst`,
  `interval` and `firing.cooldown`. The coilgun shows 40 DPS but does about 64
  (3 × 12 / (0.4 + 2 × 0.08)). The ship stats also ignore `beam_dps`: the Beam
  Lance shows 10 DPS there and 45 in the picker.
- **Fix:** One `WeaponSpec::sustained_dps()` in `alpha-sim`: `beam_dps` if set,
  else `burst × damage / ((burst − 1) × interval + cooldown)`. Call it through
  `weapon_spec(def)` from all three places; add one test.
- **If we skip it:** Players compare weapons on wrong numbers.

### 5. The refit auto-fire toggle disagrees with what launches

`crates/alpha-game/src/hangar/refit.rs:214-235` vs `crates/alpha-game/src/ship.rs:612-621`

- **What this is:** `FleetRefit::group_autofire` tells the UI whether a group
  auto-fires; the toggle flips it.
- **Problem:** The spawn code auto-fires a player group that is mostly point
  defence; the refit copy lacks that rule and assumes unset fittings are in
  group 1, while the registry puts point defence in group 2. On the player's
  point-defence group the first click sets "on" (already on), so turning it off
  takes two clicks. The point-defence-majority rule is written a third time in
  `effective_priority` (`ui.rs:2931`).
- **Fix:** One shared function that derives each group's default auto-fire and
  priority from a `ShipBuild`, called from `build_systems`, `group_autofire` and
  `effective_priority`.
- **If we skip it:** The screen shows the wrong state, and the next rule change
  misses a copy.

### 6. An empty shield collapses again on every hit after an overload

`crates/alpha-sim/src/shield.rs:103-130`

- **What this is:** A collapsing shield enters overload (8 s) and disrupts two
  random systems for 3 s.
- **Problem:** After overload the shield is `Up` at 0. The next hit, however
  small, collapses it again: another overload and two more disrupted systems.
  Under steady fire a shielded ship is disrupted every ~8 s; an unshielded ship
  never is.
- **Fix:** In `absorb`, an `Up` shield with `current <= 0` passes the hit
  through without collapsing. Add one test.
- **If we skip it:** Fitting a shield can make a ship worse under fire.

### 7. `comparison_rows` is a 783-line function where every row is written twice

`crates/alpha-game/src/hangar/ui.rs:2014-2797`

- **What this is:** It builds the candidate-vs-equipped comparison table.
- **Problem:** Each of about 60 rows repeats its getter for `candidate` and
  `equipped`, plus decimals, unit and "higher is better". Adding a stat means
  copying 10–20 lines.
- **Fix:** Describe rows as a table of `(label, getter, decimals, unit,
  higher_better)` and loop over it, applying each getter to both sides. About
  -350 lines.
- **If we skip it:** The largest file keeps growing by copy and paste.

### 8. `Health` copies `ShipHealth` and swaps it in and out on every hit

`crates/alpha-game/src/ship.rs:104-164`

- **What this is:** The game's `Health` component has the same three fields as
  `alpha_sim::damage::ShipHealth`.
- **Problem:** `resolve_hit_with_rules` builds a `ShipHealth` with `mem::take`,
  resolves, and copies the fields back. A field added to one struct is silently
  dropped by the swap.
- **Fix:** Make `Health` a `Deref`/`DerefMut` newtype around `ShipHealth` and
  delete the copy-back. About -25 lines.
- **If we skip it:** The first new health field gets lost on every hit.

### 9. Leftover duplicates in weapon and shield state

`crates/alpha-sim/src/combat.rs:211`, `crates/alpha-sim/src/shield.rs:112`,
`crates/alpha-game/src/combat.rs:890`, `crates/alpha-game/src/collisions.rs:128`

- **What this is:** `WeaponSpec::cooldown` ("legacy, kept in sync") and
  `ShieldState::overload_time`, set at spawn.
- **Problem:** Nothing reads `WeaponSpec::cooldown`; firing uses
  `firing.cooldown`. `overload_time` is written at spawn, again on every bullet
  hit, again on every collision, and once more inside `absorb` from an argument
  that is its own field.
- **Fix:** Delete the field, the two per-hit assignments and the `absorb`
  parameter. About -15 lines.
- **If we skip it:** No bug today, more places to keep in step.

## Nice to have

### 10. A symlink loop in a mod folder overflows the stack

`crates/alpha-content/src/mods.rs:316`. `collect_ron_files` follows symlinks via
`path.is_dir()`; `mods/foo/self -> .` recurses until the stack overflows, on
start and on every F5. Use `entry.file_type()?.is_dir()`.

### 11. Rockets can be despawned twice in one tick

`crates/alpha-game/src/combat.rs:557-560`, `836-843`. Two point-defence hits on
the same rocket, or a rocket that hits a ship and is shot down in the same
tick, call `despawn()` twice; Bevy 0.20 logs a warning each time. Use
`try_despawn()`.

Two smaller items were left out.

## Summary

- **Verdict:** Fix 1 first (a crash reachable from valid content), then 2 and 3
  (combat rules that silently do the wrong thing).
- **Lean:** about -400 lines possible, no dependencies to remove.
- **Not checked:** The game was not launched. `hud.rs`, `menu.rs`,
  `visuals.rs`, `camera.rs`, `hangar/scene.rs` and `tools/alpha_bridge.py` were
  not read; `bridge.rs` was only checked for its loopback bind. `sim/ai.rs`,
  `sim/flight.rs` and `sim/collision.rs` were only re-checked against the
  previous audit; `defs.rs` and `validate.rs` were read in part.
