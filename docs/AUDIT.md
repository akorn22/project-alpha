# Code Audit

Date: 2026-11-23. Basis: commit `bd311c2` plus the uncommitted working tree at
that time (including the new `crates/alpha-game/src/collisions.rs`).

At audit time all 72 tests passed and `cargo clippy --workspace --all-targets`
reported no warnings.

## What this repo does

Project Alpha is a 2D top-down space combat game in Rust and Bevy. There are
three crates: `alpha-sim` holds the pure physics, combat and AI math;
`alpha-content` loads and checks the mods, which are RON data files (a text
data format) from disk; `alpha-game` is the Bevy app that runs a fixed 60 Hz
loop.

**Load assumed:** one player on one machine, about 11 ships and a few hundred
bullets at a time, and mods written by the player or other modders on their own
disk. Nothing here runs on a server and there are no users to protect from each
other, so "safe" was judged as "bad mod data must not crash or corrupt the
game".

## Must fix

### 1. Dying while you kill the last enemy shows "AREA CLEAR"

`crates/alpha-game/src/combat.rs:211-227`

- **What this is:** `check_outcome` runs at the end of every tick. If no
  hostiles are left, it switches the game to the Victory screen.
- **Problem:** Say you ram the last corsair and both ships die in the same tick.
  `ship_collisions` sets `Dead` and despawns your ship. Then `check_outcome`
  sees no player and no hostiles and sets `Victory`. The last call to
  `next.set` wins, so you get "AREA CLEAR". The guard on line 216 never fires,
  because the dead player was already despawned. The same thing happens when a
  bullet kills you in the tick where you kill the last enemy.
- **Fix:** Replace the guard with `let Ok(_) = player.single() else { return };`,
  so no player means no victory. Add one small Bevy test, like the one in
  `collisions.rs`: spawn a player and a hostile that kill each other, run one
  update, and assert the next state is `Dead`.
- **If we skip it:** Any suicide ram on the last enemy counts as a win.

### 2. Allies sent to a rally point never settle; they back away from it

`crates/alpha-sim/src/ai.rs:149-178`

- **What this is:** `goto` flies an ally to the rally point set with right-click
  in the tactical view.
- **Problem:** Inside 50 units it always sets full reverse thrust (`-1.0`), and
  inside 4 units it sets `-0.2`. It does this whatever way the ship is moving.
  An ally that stops 30 units short, facing the point, speeds up backwards and
  away from it. Past 50 units it pushes forward again, so it swings back and
  forth around the point. The test `goto_closes_the_distance_and_brakes` only
  checks the sign of the throttle, so it doesn't catch this.
- **Fix:** Inside the arrival zone, brake against the actual velocity:
  `throttle = -(state.vel.dot(state.forward()) / 40.0).clamp(-1.0, 1.0)`, and
  use the same at under 4 units. Add a test that steps the flight model for a
  few seconds and asserts the ship stays within about 50 units of the point.
- **If we skip it:** "Rally" looks broken. Allies hover around the marker and
  never hold it.

## Should fix

### 3. Visual effects use up the simulation's random numbers, in no fixed order

`crates/alpha-game/src/visuals.rs:60`, `crates/alpha-game/src/combat.rs:175,188`,
`crates/alpha-game/src/collisions.rs:98`

- **What this is:** `SimRng` is the seeded random generator that weapon spread
  uses, so that a replay gives the same result. `FxRng` exists so effects never
  touch it, and its own comment says so.
- **Problem:** `spawn_starfield` takes 1,100 numbers from `SimRng`, and nothing
  orders it against `spawn_arena`, which seeds `SimRng`. Both run on entering
  combat. Depending on which runs first, the first shot's spread changes. Debris
  bursts on hits and collisions also draw from `SimRng`. That means changing a
  particle count changes weapon spread.
- **Fix:** Have `spawn_starfield` and the three `spawn_burst` callers take
  `ResMut<FxRng>` instead. Make `FxRng` `pub(crate)`. About 6 lines changed.
- **If we skip it:** Replays and lockstep netcode (keeping several machines'
  simulations in step), which the sim crate is built for, break the first time
  anyone adds a system or tweaks an effect.

### 4. The validator checks a different folder than the game loads

`crates/alpha-content/src/bin/alpha-validate.rs:46`, compared with
`crates/alpha-game/src/content.rs:40`

- **What this is:** There are two separate functions that decide where mods
  live.
- **Problem:** The game reads `$ALPHA_MODS` first, as the README describes. The
  validator ignores it. Set `ALPHA_MODS=~/mymods` and run `alpha-validate`: it
  checks the shipped mods, prints "content OK", and the game then loads the
  broken folder.
- **Fix:** Add the same `std::env::var("ALPHA_MODS")` check as the first line of
  `default_root`. One line.
- **If we skip it:** CI or a pre-commit hook can pass content that fails in the
  game.

### 5. The same turn controller is written five times

`crates/alpha-sim/src/ai.rs:72,164,194,211`, `crates/alpha-sim/src/flight.rs:261`

- **What this is:** A PD controller ("proportional-derivative") turns the ship
  towards an angle: the error times a gain, minus the spin times a damping
  factor.
- **Problem:** `pursue`, `goto`, `retreat` and `hold` each have their own copy,
  including the 0.02 dead zone. `aim_turn` has a fifth copy with a different
  dead zone. A tuning change has to be made in four places, and one copy will
  be missed.
- **Fix:** Add one `fn steer(state, desired_angle, params) -> f32` in `ai.rs`
  and call it from all four. Saves about 20 lines.
- **If we skip it:** The AI behaviours drift apart the next time someone tunes
  turning.

### 6. A copy of the AI "can I fire?" check

`crates/alpha-game/src/flight.rs:326,381-386`

- **What this is:** `can_fire` decides whether an ally on a Rally order may
  shoot.
- **Problem:** It repeats the range and fire-cone test that `ai::hold` already
  returns as `.fire`. Change one, and Rally allies fire differently from Hold
  allies.
- **Fix:** In the Rally arm, use
  `has_target && ai::hold(&body.state, target.position, &pilot.params).fire`
  and delete `can_fire`. Saves about 6 lines.
- **If we skip it:** Allies fire by two slightly different rules.

### 7. Projectiles are built by hand next to a constructor that exists for this

`crates/alpha-game/src/combat.rs:90-96`, `crates/alpha-sim/src/combat.rs`

- **What this is:** `Projectile::from_shot` turns a `Shot` into a `Projectile`.
- **Problem:** The game never calls it and copies the fields by hand. Only tests
  use `from_shot`. `Shot::dir` is read by nothing.
- **Fix:** `let mut projectile = Projectile::from_shot(muzzle, &shot);
  projectile.vel += body.state.vel;` and remove `Shot::dir`.
- **If we skip it:** A new projectile field, such as damage type, has to be
  added in two places.

### 8. Weapons are looked up twice

`crates/alpha-game/src/ship.rs:278`, `crates/alpha-content/src/registry.rs`
(`ShipBuild::weapons`)

- **What this is:** `build_ship` already finds every weapon and fails if one is
  missing. `build_systems` then looks each one up again with `db.weapon(...)`
  and quietly skips it if it's missing.
- **Problem:** That gives two lists, `fitted` and `weapons`, that have to stay
  in step. The quiet `None` branch can't happen today, but it would hide a real
  bug if the two drift apart.
- **Fix:** Put `weapon: Option<WeaponDef>` on `FittedModule`, drop
  `ShipBuild::weapons`, and read it in `build_systems`. The AI projectile speed
  comes from the first fitted module that has a weapon. Saves about 10 lines.
- **If we skip it:** It works, but it is easy to break.

### 9. Sim helpers that nothing calls

`crates/alpha-sim/src/rng.rs:36,62`, `crates/alpha-sim/src/math.rs:29`,
`crates/alpha-sim/src/collision.rs:13`, `crates/alpha-sim/src/flight.rs:165`,
`crates/alpha-game/src/ship.rs:101`

- **What this is:** `Rng::shuffle`, `Rng::next_u32`, `turn_towards`,
  `circles_overlap`, `ShipState::angular_speed`, and `AiAvoid::distance`, which
  is written every tick and never read.
- **Problem:** A grep of the whole tree finds only their own tests using them.
  About 50 lines of code and tests to maintain for features that don't exist.
- **Fix:** Delete them and their tests. Git keeps them if they are needed later.
- **If we skip it:** Only lean cost, no bug.

### 10. A scenario with no hostiles is "won" on the first tick

`crates/alpha-game/src/combat.rs:220-226`

- **What this is:** The victory check, again.
- **Problem:** `hostiles` defaults to empty. A modder who writes a free-flight or
  test scenario gets "AREA CLEAR" right away, and validation says nothing.
- **Fix:** Either add a warning in `check_scenario` when `hostiles` is empty, or
  skip the Victory check when the scenario has no hostiles.
- **If we skip it:** Modders have to work around it with a dummy hostile.

## Nice to have

### 11. `segment_hits_circle` repeats `closest_point_on_segment`

`crates/alpha-sim/src/collision.rs:98-107`. The body can be one line:
`closest_point_on_segment(from, to, center).distance_squared(center) <= radius * radius`.
Saves 8 lines.

### 12. The Q/E fallback runs twice

`crates/alpha-game/src/flight.rs:147-150`. The `else` branch sets the turn from
Q/E, and the override right below sets it again. Delete the `else` branch.
Saves 3 lines.

### 13. `STABILIZE` copies `StabilizeConfig::default()`

`crates/alpha-game/src/flight.rs:70`. The values are the same. Pass
`&StabilizeConfig::default()` instead, so there is one place to tune.

### 14. Comments that don't match the code

`AppState::Restart` (`crates/alpha-game/src/state.rs`) says it "reloads its
content", but it only re-enters Combat. `crates/alpha-game/src/main.rs` says
the game starts in "the first scenario of the first loaded mod", but
`ContentDb::default_scenario` picks the lowest ID across all mods.

Three smaller items were left out. Example: `update_tactical` filters
`Option<&PlayerShip>` on a query that already requires `AiPilot`, which the
player never has.

## Summary

- **Verdict:** Fix 1 and 2 first, since both are visible gameplay bugs. Then
  fix 3, before any replay or netcode work depends on the seed.
- **Lean:** about -100 lines possible, no dependencies to remove.
- **Not checked:** The game was not launched, so nothing was tested in play.
  `crates/alpha-content/src/defs.rs` was only skimmed;
  `crates/alpha-content/tests/shipped_content.rs` and the RON asset values were
  not read. `docs/` was only grepped for shield, energy and sprite. Shields,
  reactors, `energy_cost` and `sprite` are documented as "parsed, not simulated
  yet", so they count as decisions, not findings.
