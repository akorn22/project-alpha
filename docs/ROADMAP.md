# Roadmap

Ordered by dependency and by the agreed product direction: the scenario loop
first, then outfitting, then **fleets and local co-op**, then content/art and
depth. The overworld is explicitly deferred; PvP and scripting are stretch goals.

Each milestone has an exit criterion you can check. The repository is at the end
of **M1**.

## M0 — Foundations ✅

Rust workspace, Nix dev shell, Bevy app, tests, documentation skeleton.

**Exit:** `cargo test` and `cargo run -p alpha-game` work from a fresh checkout
with the flake.

## M1 — Playable combat slice ✅ (this repository)

Goal: prove the flight and shooting loop is worth building on.

* Deterministic fixed-step flight model (thrust, drag, turn, boost, drift).
* Data-driven hulls, weapons, modules, factions and scenarios.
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
simulated, AI is a placeholder, no sprite support.

## M2 — The loop shell

Goal: make the game a repeatable loop instead of a single hard-coded encounter.

* Main menu (new game, mods list, quit) and scenario picker.
* Scenario metadata used by the UI: name, description, difficulty, player
  count, recommended loadout, arena size.
* Briefing → play → result screen → "next / retry / back to scenarios".
* Reuse the arena/state machinery; no overworld, no campaign.
* Basic settings: window mode, master volume placeholder, input rebind stub.

**Exit:** launch, pick the example scenario, fly, see a result, go back and pick
the other one, without editing files or restarting.

## M3 — Outfitting and hangar

Goal: make fitting a real, readable choice with the mount constraints from M1.

* Hangar UI: hull picker, visual mount layout, module browser filtered by what
  actually fits, live stat comparison.
* Show tag/kind/size rejection reasons in the UI, not just the log.
* Save, load and rename loadout presets; carry a loadout into a scenario.
* More module effects: shields (capacity/regen), engines (already), utility;
  decide whether power/heat joins the fitting model.
* Three hulls with distinct identities (fast interceptor, armoured corvette,
  support/utility), all moddable.

**Exit:** two players can argue about the best loadout for the same scenario,
both are viable, and the UI explains why a module is unavailable.

## M4 — Fleet combat and organisation (local co-op)

Goal: the focus before any overworld. Several ships per side, at least two local
players, and enough organisation to make fleets interesting.

* Scenario schema grows from one `player` spawn to player-controlled ships and
  flights (`players: Vec<FlightDef>`), keeping old single-player scenarios
  readable or auto-migrated.
* Per-ship ownership: `ControlledBy(player_id)` instead of the global
  `PlayerShip` marker; one camera/input context per local player.
* Local co-op: keyboard + gamepad (and two gamepads) mapping, join/leave in the
  menu, shared camera with dynamic zoom, pause-all semantics.
* Fleet builder: pick hulls and loadouts for a flight, assign AI wingmen.
* Orders: attack my target, hold position, regroup, focus fire; simple
  formations. AI wingmen and hostile fleets obey the same order model.
* Selection/organisation UI for the player's flight.
* Fleet-scale balance pass (4–8 ships per side) and a performance check.

**Exit:** two people on one machine, each flying a ship, with two AI wingmen,
beat a six-ship hostile flight using at least one order, in a modded scenario.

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
  harness, then co-op/PvP over the network. Needs the deterministic core to hold
  up; no universe networking before local play is excellent.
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
