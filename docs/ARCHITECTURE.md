# Architecture

## Dependency direction

```text
alpha-game (Bevy)
├── alpha-content (data, mods, validation)
└── alpha-sim     (flight, combat, AI, RNG)
```

* `alpha-sim` has no Bevy dependency. It is pure functions over plain structs
  (`glam` types and `serde` for future replays). It knows nothing about ships'
  names, mods or rendering.
* `alpha-content` has no Bevy dependency either. It parses RON, validates it,
  indexes definitions by typed ID and resolves a `ShipSpawn` into a `ShipBuild`.
* `alpha-game` is the only crate that touches Bevy. It owns entities,
  components, assets, input, the fixed-step schedule and all presentation.

This boundary is the main architectural bet: it keeps the rules testable and
reusable by a future server, replay tool or balance simulator, and it keeps
Bevy churn contained to one crate.

## Data flow

```text
assets/mods/<mod>/mod.ron                  manifest: id, version, API, deps, load order
assets/mods/<mod>/**/*.ron                 one Definition per file
        │
        ▼
alpha-content::load_mods(root)
  discover → parse manifests → topological sort → parse files → registry
        │
        ▼
ContentDb   (BTreeMap<ShipId, Sourced<ShipDef>>, …; stable ID order)
        │  build_ship(&ShipSpawn)
        ▼
ShipBuild   (effective hull, mass, radius, handling, resolved weapons)
        │
        ▼
alpha-game::ship::spawn_ship
        │  converts content stats → sim structs
        ▼
ShipBody (ShipState + FlightParams), Health(Hull), Weapons(Vec<MountWeapon>)
```

Two conversions are intentional:

* Content uses its own structs (`HandlingDef`, `WeaponDef`) so data can evolve
  without dragging the simulation along.
* The game converts them to `alpha_sim` types (`FlightParams`, `WeaponSpec`) at
  spawn. If a mod changes a number, the sim never sees a string or a path.

Reloading (`F5`) re-runs the whole pipeline and re-enters `Combat`. There is no
partial hot-swap of one definition yet; the content set is small and the
whole-set reload is easy to reason about.

## The frame

```text
Update
  global keys (Esc/R/F5), HUD text, camera follow, particles, starfield

RunFixedMainLoop
  BeforeFixedMainLoop: read pilot input → PilotInput resource
  FixedUpdate (0..n times, 60 Hz):
      apply player input ─┐
      apply AI input      ├─ chain
      step ships (flight) ┘
      fire weapons
      step bullets + swept collision + damage
      check outcome
  AfterFixedMainLoop: interpolate ship/bullet transforms
```

Rendering never reads the raw simulation position. `ShipBody::prev` and
`ShipBody::state` are interpolated by `Time<Fixed>::overstep_fraction()`, so
motion is smooth at any refresh rate. Input is sampled in the render loop and
stored in a resource so a frame with zero or several fixed ticks behaves
consistently.

Gameplay systems are gated with `state::playing`: `AppState::Combat` **and**
not paused. Pausing is a resource, not a state, so the arena is not rebuilt.

## Determinism rules

Follow these when adding gameplay code:

1. Put rules in `alpha-sim` as pure functions where possible.
2. Use `alpha_sim::FIXED_DT`, never `Time::delta_secs()`, inside `FixedUpdate`
   gameplay. Variable timestep belongs to camera/HUD/particles only.
3. Use `alpha_sim::rng::Rng` (seeded per scenario), never `rand` or thread-local
   state. It lives in the `SimRng` resource and is reseeded on arena spawn.
4. No `HashMap` iteration in gameplay. `ContentDb` uses `BTreeMap` and IDs are
   `Ord`; entity iteration is unordered, so collect and sort when a decision
   depends on the set of ships (targeting, for example).
5. No floating-point trig on platform-dependent paths? `sin`/`cos` are fine for
   now; strict cross-platform lockstep would require a math library pin or
   fixed-point. Revisit if multiplayer is green-lit.

## Content loading

Mod discovery uses `std::fs` instead of Bevy's asset server. Reasons:

* Bevy cannot list directories; mods need discovery. A native scan gives clear
  errors and works identically in tests, the validator CLI and the game.
* Mod data is game data, not render assets: it needs validation across files and
  a load order, which the asset system does not model.
* Reload is one function call, no async bookkeeping.

Asset paths *inside* mods (future sprites/audio) will go through the asset
server; only the data files use the filesystem loader. This also means mods are
native-only today. A future WASM/web build needs an index file or packed mod
archives; that is an M3 concern, documented in MODDING.md.

## Errors and resilience

* Parsing errors, unknown fields, invalid IDs and bad references are collected,
  not fatal. Each error carries the file path and the definition key.
* A mod with a bad file still loads its good files; a bad scenario still lets
  other scenarios load. `Boot` shows the first errors on screen and F5 retries.
* Duplicate IDs are overrides, reported as warnings; later mods win. This is how
  patches work without a separate patch format.
* The validator binary exits non-zero on errors, so CI can gate content PRs.

## Where to add things

| I want to… | Touch |
|---|---|
| tune a ship/weapon | `assets/mods/base/*.ron` |
| add a new stat to hulls | `alpha-content::defs`, `registry::ShipBuild`, validation, MODDING.md |
| add a new gameplay rule | `alpha-sim` (pure), then a system in `alpha-game` |
| add a component/system | the relevant `alpha-game` module, gated by `playing` |
| add a HUD element | `alpha-game::hud` (marker component + spawn in `setup_hud`) |
| add a scenario/enemy | `assets/mods/*/scenarios`, `alpha-sim::ai` for behaviour |
| add a new definition type | `defs::Definition` variant, registry map, validator, loader test |
| add a save format | new crate (`alpha-save`), depends on content/sim, not on Bevy internals |

## Planned extractions

When they earn their keep, not before:

* `alpha-ai` — real AI (target selection, formations, faction goals) once the
  placeholder in `alpha-sim::ai` is the bottleneck.
* `alpha-server` / headless harness — run N sims fast for balance and regression
  tests; enabled by the sim/content split.
* `alpha-save` — explicit schema versioning and migrations for campaigns.
* `alpha-tools` — mod packaging, sprite atlas builder, balance tables.
