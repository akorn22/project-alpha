# Roadmap

Milestones are ordered by dependency, not by excitement. Each has an exit
criterion you can actually check. The current repository is at the end of **M1**.

## M0 — Foundations ✅

Rust workspace, Nix dev shell, Bevy app, CI-able tests, documentation skeleton.

**Exit:** `cargo test` and `cargo run -p alpha-game` work from a fresh checkout
with the flake.

## M1 — Playable combat slice ✅ (this repository)

Goal: prove the flight and shooting loop is worth building on.

* Deterministic fixed-step flight model (thrust, drag, turn, boost, drift).
* Data-driven hulls, weapons, modules, factions and scenarios.
* Mod loader: manifests, dependency order, overrides, validation, reload (F5).
* Registry resolves loadouts into effective stats, with clear errors.
* Player input, chase/hold/drift AI, projectiles with swept collision, hull
  damage, win/lose, pause, restart.
* HUD, parallax starfield, arena ring, debris; vector hulls.
* Content validator binary; unit tests for sim and content.

**Exit:** fly, fit three weapons, kill three corsairs, die, restart — and change
one number in a `.ron` file and see it in game after F5.

Known rough edges: no sound, no menu, `shield`/`reactor` data not simulated, AI
is a placeholder, one default scenario, no sprite support.

## M2 — Fitting and hangar

Goal: make ship customisation a real choice.

* Hangar screen: hull picker, mount grid, module list, live stat panel.
* Fitting rules surfaced in UI (kind/size/mass), save/load a loadout.
* More module effects: shields (capacity/regen), engines (already), maybe
  power draw and heat as optional, data-driven constraints.
* Second and third hulls with clearly different roles (fast interceptor, tanky
  corvette, support/utility).
* Stat preview (effective hull, mass, top speed, DPS) computed from the registry,
  not hand-written.

**Exit:** two players can argue about the best loadout for the same scenario, and
both are viable.

## M3 — Content pipeline and tools

Goal: make adding content cheap and safe.

* `alpha-tools` crate / commands: validate (exists), format RON, package a mod
  (zip/dir), generate a mod template.
* Mod-relative asset loading (sprites, later audio) through Bevy's asset server.
* Multi-definition files or an explicit content index, for larger mods.
* CI recipe: `cargo test` + `alpha-validate` on every PR; a smoke test that
  loads all shipped mods and builds every scenario's ships.
* Simple debug overlays: collider radii, hardpoints, AI target lines, sim tick.

**Exit:** a new ship + scenario can be added in under ten minutes by someone who
has read MODDING.md and never touched Rust.

## M4 — Encounters and AI

Goal: combat with objectives and opponents that feel intentional.

* `alpha-ai` crate with target selection, formations, role behaviour
  (interceptor/escort/gunship), retreat and morale.
* Scenario objectives: survive, escort, intercept, defend, disable. Win/lose
  conditions in data.
* Waves/spawn logic and arena features (obstacles, stations).
* Sound effects and music hooks.
* Contract/encounter flow: pick, fit, fly, result, reward (placeholder economy).

**Exit:** three scenarios feel different without changing the flight model.

## M5 — Meta layer and persistence

Goal: a reason to keep flying between encounters.

* Progression: credits, salvage, reputation, unlocks.
* Hangar ownership, repair/refit costs, loadout presets.
* `alpha-save` crate: versioned schema, migrations, save/load UI.
* A run structure (campaign skeleton) and a first pass at balance.
* Options: rebindable controls, audio/video settings, accessibility basics.

**Exit:** start a new game, earn a ship upgrade, quit, load, continue.

## M6 — Universe layer

Goal: the combat core inside a living strategic map.

* Sector graph, travel/lanes, encounter generation from strategic state.
* Faction layer: budgets, goals, fleets, territory; abstract simulation when
  off-screen.
* Economy: production, demand, prices, trade routes, blockades.
* Colonisation: build/upgrade/defend stations and settlements; ownership and
  supply.
* Strategic AI that reacts to the player without scripting every event.
* Universe save with deterministic time progression and seeded events.

**Exit:** leave a sector, do something else, come back and find that the war
moved without you, in a way you can explain.

## M7 — Multiplayer (optional)

Only after the single-player sim is deterministic, replay-tested and saveable.

* Replay format from seed + input stream (validates determinism continuously).
* Headless server harness.
* Co-op encounters first (shared sim, no PvP balance); lockstep PvP only if the
  determinism budget holds.
* Networked universe state is a much later, separate design problem.

**Exit:** two clients complete the same encounter and agree on the outcome.

## Continuous work (every milestone)

* Balance tuning via data, driven by recorded fights.
* Performance: profile before optimising; keep the sim allocation-light.
* Documentation: update MODDING.md and the content API version with every
  breaking data change.
* Tests: every sim rule gets a unit test; every loader rule gets a fixture test;
  every scenario in shipped mods is validated in CI.
