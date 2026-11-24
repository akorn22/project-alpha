# Roadmap

Ordered by dependency and by the agreed product direction: the scenario loop
first, then outfitting, then **single-player fleet combat and command**, then
content/art and depth. Multiplayer is explicitly deferred; the overworld, PvP
and scripting are stretch goals. The immediate priority is making the direct
controls and the command overlay satisfying for one player.

Each milestone has an exit criterion you can check. **M0-M2 are complete.** M3 is
in progress: the fleet refit UI is in, while the module-effect and balance pass
is deliberately waiting for playtesting (see
[DECISIONS.md](DECISIONS.md#0023--fleet-refit-screen-first-module-effects-later)).
The next combat/fitting design pass is written down in
[COMBAT_AND_FITTING_PLAN.md](COMBAT_AND_FITTING_PLAN.md): regional armour,
hardpoints/turrets, weapon mechanics, groups, shields and energy.

## M0 — Foundations ✅

Rust workspace, Nix dev shell, Bevy app, tests, documentation skeleton.

**Exit:** `cargo test` and `cargo run -p alpha-game` work from a fresh checkout
with the flake.

## M1 — Playable combat slice ✅ (this repository)

Goal: prove the flight and shooting loop is worth building on.

* Deterministic fixed-step flight model where every engine is a thruster at a
  mount, producing force and torque; mass/inertia from hull and modules.
* Data-driven hulls, weapons, modules, factions and scenarios.
* Modules can be disabled/destroyed by fire; engines and weapons stop working.
* Rectangular arena with a soft inward border push (no circular bounce).
* Optional linear stabilization (toggle) plus primitive engine/plume/exhaust
  visuals per fitted thruster.
* Violent ship-vs-ship collisions with hull/module damage, and a primitive
  AI strafe/brake avoidance nudge.
* **Separate mounts constrained by kind, size and fitting tags.**
* Mod loader: manifests, dependency order, overrides, validation, reload (F5).
* Registry resolves loadouts into effective stats, with file-specific errors.
* Player input, chase/hold/drift AI, projectiles with swept collision, hull
  damage, win/lose, pause, restart.
* HUD, parallax starfield, arena ring, debris; vector hulls.
* Content validator binary; generated content smoke tests.

**Exit:** fly, fit three weapons, kill three corsairs, die, restart — and change
one number in a `.ron` file and see it in game after F5.

Known rough edges: no menus, no hangar UI, no sound, `shield`/`reactor` data not
simulated, AI is a placeholder, no sprite support, module health/damage numbers
are still being tuned, and destroyed armour/shield modules do not yet remove
their passive effects.

## M2 — The loop shell ✅

Goal: make the game a repeatable loop instead of a single hard-coded encounter.

* Main menu (new game, mods list, settings, quit) and scenario picker.
* Scenario metadata used by the UI: name, description, difficulty, player
  flight/loadout summary, ally/hostile counts and arena size.
* Briefing → play → result screen → "retry / refit fleet / next / scenario select /
  main menu".
* Result stats: time, hull remaining, hostiles at start, lost systems.
* Settings: fullscreen applies; master-volume value and input rebinding are
  placeholders until audio/bindings exist.
* `SelectedScenario` drives the arena instead of the hard-coded default.

**Exit:** done — launch, pick either shipped scenario, fly, see a result, retry
or pick the other one, without editing files or restarting.

## M3 — Outfitting and fleet refit 🚧

Goal: make fitting a real, readable choice with the mount constraints from M1.

Shipped:

* A **fleet refit screen** between scenario select and combat. The scenario
  fixes every player-side hull; the player edits the modules fitted to the
  player ship and every AI wingman.
* Fleet list with one entry per ship: hull name on the first line, individual
  ship name on the second, and reserved space for later status indicators.
* The selected ship sits in the background as a world-space display that can be
  panned and zoomed. Mount sockets are clickable, colour-coded by kind, and show
  a fitted silhouette or an outline when empty; sockets are intentionally
  unnamed.
* Clicking a socket opens a component picker: every module that fits the socket,
  plus a side-by-side comparison of the selected and currently equipped module
  with unit-aware deltas and projected ship stats.
* The right-hand panel is the ship overview: a reserved lore/information section
  at the top and live stats (hull, mass, shield, acceleration, top speed, turn
  rate, DPS, systems, fitted mounts) compared with the scenario default.
* Per-ship and whole-fleet reset; retry keeps the refit, a different scenario
  builds a fresh one from its defaults. `cargo test` covers the refit data and
  the spawn override.

Deferred deliberately (see
[DECISIONS.md](DECISIONS.md#0023--fleet-refit-screen-first-module-effects-later)):

* Named, per-hull refit presets. Those belong to the meta/overworld layer and
  will need a saved schema (M7).
* Shields (capacity/regen), utility effects, and a weapon/engine balance pass.
  These are planned together **after** the refit UI has been playtested; the
  current model still parses shields/reactors but does not simulate them.
* Power/heat as fitting constraints. Decision: no for now; mass, tags and mount
  constraints remain the model.
* Adding a fourth support hull. The three shipped hulls stay as they are for now.

**Exit (revised):** refit the player and wingmen, compare components socket by
socket, launch, and see the changed loadout in combat. Then the deferred
effect/balance pass: two viable loadouts for the same scenario that a player can
argue about.

## M4 — Fleet combat and command (single-player)

Goal: the focus before any overworld. Several ships per side, one directly
flown ship, and an order interface that makes fleets interesting. Multiplayer
is out of scope until this is fun for one person.

* Keep polishing direct control: mouse aim, WASD translation, camera
  look-ahead, reticle, boost and fire feel.
* `Tab` tactical view: paused, whole-arena framing, order markers, clear readout
  of what every ally is doing.
* Scenario schema grows from `player` + `allies` to player flights
  (`players: Vec<FlightDef>` or equivalent), keeping old scenarios readable.
* Fleet builder: pick hulls and loadouts for a flight, assign AI wingmen.
* Orders: global (today), then per-flight/per-ship selection, attack specific
  enemy, rally, retreat, hold, regroup, focus fire; simple formations.
* Wingman AI obeys orders; hostile fleets use the same order model.
* Selection UI (hotkeys and mouse) and order feedback in the tactical view.
* Fleet-scale balance pass (4–8 ships per side) and a performance check.

**Exit:** fly one ship and command three AI wingmen through the tactical view,
using attack, rally and retreat orders, and beat a six-ship hostile flight.

## M5 — Art and content pipeline

Goal: replace placeholders with a real hand-drawn look, without blocking on an
artist.

* Mod-relative sprites loaded through Bevy's asset server (inside `assets` and
  via `ALPHA_MODS`), with validation and a clear error for a missing file.
* Faction tinting, engine flames, muzzle flashes, hit/death animation; sprite
  atlases and animation clips.
* Placeholder policy: generated vector stays as fallback; optional CC0 pack;
  final assets commissioned against the spec in [ART.md](ART.md).
* Art validation tooling: size, pivot, transparent background, naming.
* Audio pass (weapons, engines, impacts, UI), music hooks.
* `alpha-tools`: mod template, RON formatter, package command; CI validates and
  smoke-loads all shipped content.

**Exit:** a hull with a hand-drawn or CC0 sprite looks and animates correctly in
game, and a new ship + sprite + scenario is under ten minutes of data work.

## M6 — Encounters, objectives and AI depth

Goal: scenarios that ask different things of a fleet.

* Objectives beyond deathmatch: survive, escort, intercept, defend a station,
  disable rather than destroy.
* Waves/spawn logic, arena features (stations, debris, obstacles).
* Role-based AI (interceptor/escort/gunship), target selection, retreat/morale,
  fleet-level orders; difficulty settings.
* Scenario rewards placeholders that feed the meta layer later.

**Exit:** three scenarios feel different and require different fleet
compositions without changing the flight model.

## M7 — Meta layer and persistence

Goal: a reason to keep flying between scenarios.

* Credits/salvage/reputation placeholders, repairs and refits, unlocks.
* Ownership of hulls/modules; hangar inventory; loadout presets tied to a save.
* `alpha-save` crate: versioned schema, migrations, save/load UI.
* A run structure: scenario chain or contract list (still no overworld).
* Options: rebindable controls, audio/video settings, accessibility basics.

**Exit:** start a new game, earn a ship upgrade, quit, load, continue.

## M8 — Universe layer (deferred)

Only if still wanted after the fleet game is solid. Not designed in detail yet.

* Sector graph, travel/lanes, encounter generation from strategic state.
* Faction budgets, goals, fleets, territory; abstract off-screen simulation.
* Economy: production, demand, prices, trade routes, blockades.
* Colonisation: build/upgrade/defend stations and settlements.
* Universe save with deterministic time progression and seeded events.

**Exit:** leave a sector, come back, and find the war moved without you in a way
you can explain.

## M9 — Stretch goals

In rough order of value:

* **PvP multiplayer** — replay format from seed + input stream, a headless
  harness, then PvP over the network. Needs the deterministic core to hold up;
  no universe networking before single-player is excellent.
* **Local co-op (revisit)** — only if the single-player fleet command proves
  fun and there is demand. It multiplies input, camera and UI work, so it is
  deliberately not on the critical path.
* **Scripting** — only when a concrete mechanic cannot be expressed in data.
  Prefer WASM with a narrow, versioned host API; keep it out of the deterministic
  core until determinism is proven. See [DECISIONS.md](DECISIONS.md).

## Continuous work (every milestone)

* Balance tuning via data, driven by recorded fights.
* Performance: profile before optimising; keep the sim allocation-light.
* Documentation: update MODDING.md and the content API version with every
  breaking data change.
* Tests: every sim rule gets a unit test; every loader rule gets a fixture test;
  every shipped scenario is validated and resolved in CI.
