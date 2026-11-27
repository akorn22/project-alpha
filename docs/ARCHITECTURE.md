# Architecture

## Dependency direction

```text
alpha-game (Bevy)
├── alpha-content  (data, mods, validation)
├── alpha-campaign (systems, orbits, economy, NPC fleets; no Bevy; see CAMPAIGN_PLAN.md)
├── alpha-save     (versioned campaign save files; no Bevy)
└── alpha-sim      (flight, combat, AI, RNG)
```

* `alpha-sim` has no Bevy dependency. It is pure functions over plain structs
  (`glam` types and `serde` for future replays). It knows nothing about ships'
  names, mods or rendering. Flight is a list of thrusters producing force and
  torque; the arena border is a soft rectangle.
* `alpha-content` has no Bevy dependency either. It parses RON, validates it,
  indexes definitions by typed ID and resolves a `ShipSpawn` into a `ShipBuild`.
* `alpha-game` is the only crate that touches Bevy. It owns entities,
  components, assets, input, the fixed-step schedule and all presentation.

This boundary is the main architectural bet: it keeps the rules testable and
reusable by a future server, replay tool or balance simulator, and it keeps
Bevy churn contained to one crate. The platform target is Linux first; nothing
deliberately depends on Linux-only APIs, but cross-platform testing is not a
current requirement.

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
        │  SelectedScenario + FleetRefit (player + ally loadouts)
        ▼
ship::arena::spawn_arena
        │  build_ship(&ShipSpawn)
        ▼
ShipBuild   (effective hull, mass, width, inertia, handling, fitted modules)
        │
        ▼
alpha-game::ship::spawn_ship
        │  converts content stats → sim structs
        ▼
ShipBody (ShipState + FlightParams + thrusters), Health(Hull),
ShipSystems (per-module health, weapon cadence, thruster index)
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
  global keys (Z/Tab/Esc/R/F5), tactical orders (only while Tab view is open),
  HUD + overlays, camera follow or tactical framing, engine blocks/plumes and
  exhaust particles, debris, starfield, reticle; the refit screen has its own
  world-space ship display, camera and floating-panel systems in `Hangar`

RunFixedMainLoop
  BeforeFixedMainLoop: mouse/keyboard → PilotInput resource
  FixedUpdate (0..n times, 60 Hz):
      apply player input (optional linear stabilizer fills idle axes)
      select AI targets (FleetCommand for allies, nearest hostile for hostiles)
      apply AI input (flight orders, firing)
      step ships (sync thruster enable flags, flight forces/torque, soft border,
                  weapon cooldowns)
      resolve ship-vs-ship collisions (separation, impulse, hull/module damage)
      fire weapons (only operational weapon modules)
      step bullets + swept collision + hull/module damage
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

## Ship systems and damage

`alpha-content` resolves a spawn into a `ShipBuild`: hull stats, mass, inertia
and a `fitted` list of (mount, module). `alpha-game::ship::build::build_systems` turns
that into:

* `FlightParams` with a `Thruster` for every thruster module (offset, direction,
  thrust, per-channel weights from `alpha-sim::thrust::allocate`, enabled flag),
  plus mass/inertia/drag;
* `ShipSystems` with one `ModuleRuntime` per fitted module (health, operational,
  optional weapon cadence, optional thruster index).

Engines and weapons are therefore stateful equipment, not hull stats. Each
fixed tick `step_ships` copies the operational flag into the corresponding
thruster, so a destroyed engine stops producing force the next tick. Firing only
iterates operational weapon modules. Projectile hits find the module nearest the
hull-local impact point and damage it alongside the hull; future reactor/shield
systems can hang off the same module list.

## Collisions and AI avoidance

Ships collide as their hull shape (`alpha-sim::collision::HullShape`, the armour
regions). `combat::collisions::ship_collisions` snapshots all live ships, finds the
deepest overlap of every pair with `hull_contact` (separating-axis test over the
regions) and resolves it with `resolve_contact` (position correction plus a
restitution impulse at the contact point, so off-centre impacts spin), then
applies the accumulated damage to hulls and the modules nearest each contact
point. Shots use `segment_hull_entry`, a swept test against the same regions. It runs after `ship::flight::step_ships` and before
firing. The pure collision helper is unit-tested in `alpha-sim`.

`ship::flight::select_ai_targets` also stores the nearest other ship in `AiAvoid`.
`ship::flight::apply_ai_input` merges `alpha-sim::ai::avoid` into the AI's strafe and
throttle, but never its turn channel. This keeps aiming/fire decisions
predictable while giving ships a basic escape response.

## Visual effects and the assist

`ship::flight::AutoStabilize` (default on, toggled with `Z`) only fills throttle/strafe
when the player is not translating. It calls `alpha-sim::flight::stabilize_linear`,
which projects the needed force onto the main/retro/strafe channels; it never
emits a turn command, so mouse aiming and angular momentum remain manual.

`render::visuals::draw_engine_fx` draws one primitive block per operational thruster and
spawns exhaust particles proportional to the current input; destroyed engines
vanish. This uses a **separate** `FxRng`, so visual randomness can never alter
weapon spread/AI decisions in the deterministic simulation.

## Menus, refit and the selected scenario

`ui/menu/` owns the title screen, scenario picker, mods list, settings and result
screens, one file each. They are glass panels over the combat starfield
(`render/backdrop.rs`), built from the shared UI kit (`ui/kit.rs`: tokens, panels,
labels, buttons, cards, rows), which the hangar's widgets use too. Rows are
picking targets: hover moves the `MenuCursor`, a click confirms (`MenuClick`), and
the keyboard (up/down/W/S, Enter, Esc) works the same way. `SelectedScenario` is the bridge between
the picker/result screens and `ship::arena::spawn_arena`; without it the arena falls
back to the lowest-ID scenario.

`hangar/mod.rs` owns the `Hangar` state between the picker and combat. It builds a
`FleetRefit` from the selected scenario: one `RefitShip` per player-side spawn
(the player plus every ally), each holding a copy of the scenario spawn and its
default loadout. The scenario fixes the hull; the screen edits only modules.
`FleetRefit::covers` decides whether an existing refit still belongs to the
scenario, so choosing another scenario rebuilds it from that scenario's data.
`ship::arena::spawn_arena` filters the refit by `covers` and replaces the loadout of
the matching slot, leaving position, heading, faction and AI order to the
scenario. Retry keeps the refit; changing scenario discards it.

All UI is laid out for a 900 px tall window; `ui_scale.rs` sets Bevy's
`UiScale` from the window height (never below 1) times the UI size setting (small, medium, large), so menus, refit and the combat
HUD keep their proportions at larger sizes. Code that converts between UI and
window or world coordinates must account for `UiScale`.

The refit screen is mouse-driven. `hangar::scene` draws the selected hull and
its mount sockets in world space, with the regular 2D camera repurposed for
zoom and pan, and frames the ship to 60% of the window height; `hangar::ui`
draws the fleet list, statistics cards, the component drawer docked on the
right, the bottom action bar and the fire groups panel as UI nodes above it.
While the fire groups panel is open, `HangarUi::shown_layer` limits the ship
display to weapons and a socket click cycles that weapon's group instead of
opening the drawer.
The statistics compare against the scenario default loadout and show a change
only where a value differs. Sockets are picked with `bevy_picking`
(`PointerClick`/`PointerOver` observers, the latter driving the hover tooltip),
keep a minimum on-screen size so large hulls stay clickable, and the drawer
lists only modules that fit the clicked socket, the equipped one first. Armour mounts have no socket: in the armour layer each
armour region is an invisible mesh carrying the `Slot` of the mount that plates
it, picked through `MeshPickingPlugin` (restricted to entities with `Pickable`
and the camera marked `MeshPickingCamera`). A click that ends a pan drag is
ignored. Every interaction goes through `FleetRefit`, and the
drawing systems redraw from that single resource.

`RunStats` is reset by the arena and snapshotted while the player exists
(time, hull, offline systems); the result screen reads the last snapshot even after
the player entity is despawned. Settings hold fullscreen and a volume value; only
fullscreen is applied until audio and input rebinding exist.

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

## Fleet command flow and readiness

The game currently has one directly flown ship plus AI wingmen. Fleets are the
next major gameplay milestone, so the seams matter:

| Current assumption | Target |
|---|---|
| `PlayerShip` marker: the one directly flown ship | keep one direct ship; add ship switching later if wanted |
| `PilotInput`: one direct pilot (mouse/WASD) | unchanged for single player; multiplayer deferred |
| `FleetCommand`: one global order for all allies | per-flight/per-ship orders with selection |
| scenario has `player` + `allies: Vec<ShipSpawn>` | player flights (`players: Vec<FlightDef>`), compatibility path |
| `AiPilot` + `AiTarget` on every AI ship | same for wingmen and hostiles; orders add formation behaviour |
| camera follows `PlayerShip`; Tab fits the arena | tactical selection UI, order feedback, optional ship switching |

Concretely:

* `ship::flight::read_pilot_input` turns mouse position into a heading request and
  WASD into thrust/strafe. It runs before the fixed loop.
* `ship::flight::select_ai_targets` resolves an `AiTarget` per AI ship each tick.
  Allies prefer `FleetCommand::Attack(entity)` if valid, else the nearest
  hostile; hostiles always take the nearest player-team ship. Positions are
  copied into the target component, so no stale entity references are read.
* `ship::flight::apply_ai_input` turns `AiPilot`, `AiTarget` and `FleetCommand` into a
  `ControlInput` and a fire decision. `alpha-sim::ai` provides `pursue`, `hold`,
  `goto` and `retreat`; the Bevy layer only wires data together.
* `ship::fleet` owns `FleetCommand`, `Tactical`, the paused overview, mouse/keyboard
  order input, and order gizmos. `state` owns the Tab/Esc transitions and the
  virtual-time pause, to keep input handling in one place.
* The tactical view runs in `Update` while the sim is paused; gizmos still draw,
  so orders remain visible.

Deferred: local co-op, split-screen, network play, ship switching, selection of
individual ships, formations. Keep control decisions per entity and avoid
reading the player singleton from `alpha-sim`; the goal is 4–8 ships per side,
not hundreds. Spatial partitioning and LOD are only needed if that changes.

## Content loading

Mod discovery uses `std::fs` instead of Bevy's asset server. Reasons:

* Bevy cannot list directories; mods need discovery. A native scan gives clear
  errors and works identically in tests, the validator CLI and the game.
* Mod data is game data, not render assets: it needs validation across files and
  a load order, which the asset system does not model.
* Reload is one function call, no async bookkeeping.

Asset paths *inside* mods (sprites, audio) will go through the asset server;
only the data files use the filesystem loader. The planned approach is one
asset source rooted at the mods directory, so shipped mods and `ALPHA_MODS`
behave the same. Sprite fallback is vector hulls, never a missing-texture box.
Mods are native-only today, which is acceptable now that Linux is the target;
web/WASM would need an index or packed mods, a later concern (see ART.md and
MODDING.md).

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
| add a fitting constraint | `ContentDb::check_fit` (kind, size, weapon class), `BuildError`, validation |
| change how thrusters are used | `alpha-sim::thrust` (allocation), `alpha-sim::flight::ThrusterControl` (pilot channels) |
| add a module glyph | `render::glyphs` (shared by the hangar and combat) |
| damage a new system type | content `ModuleKind`, `ship::ModuleRuntime`, `combat::projectiles::step_bullets` |
| change collision response | `alpha-sim::collision::resolve_contact`, `combat::collisions::ship_collisions` |
| improve AI avoidance | `alpha-sim::ai::avoid`, `ship::flight::apply_ai_input` |
| add sprites | `ShipDef.sprite`, the planned mod asset source, `alpha-game::ship` |
| add a flight assist | `alpha-sim::flight::stabilize_linear`, `alpha-game::ship::flight::AutoStabilize` |
| add engine effects | `alpha-game::render::visuals::draw_engine_fx` |
| add a new gameplay rule | `alpha-sim` (pure), then a system in `alpha-game` |
| add a component/system | the relevant `alpha-game` module, gated by `playing` |
| add a HUD element | `alpha-game::ui::hud` (marker component + spawn in `setup_hud`) |
| change the refit screen | `alpha-game::hangar::refit` (data), `hangar::scene` (ship/camera) or `hangar::ui` (panels/input) |
| change how a refit reaches combat | `FleetRefit::covers` and `ship::arena::effective_spawn` |
| add a scenario/enemy | `assets/mods/*/scenarios`, `alpha-sim::ai` for behaviour |
| add a new definition type | `defs::Definition` variant, registry map, validator, loader test |
| add a save format | new crate (`alpha-save`), depends on content/sim, not on Bevy internals |

## Planned extractions

When they earn their keep, not before:

* `alpha-ai` — real AI (target selection, formations, fleet orders) once the
  placeholder in `alpha-sim::ai` is the bottleneck.
* `alpha-server` / headless harness — run N sims fast for balance and regression
  tests; enabled by the sim/content split.
* `alpha-save` — explicit schema versioning and migrations for campaigns.
* `alpha-tools` — mod packaging, art validation, sprite atlas builder, balance
  tables.
* Fleet order/selection module — if per-ship selection and formations outgrow
  `ship/fleet.rs`, split it into its own module (or `alpha-fleet`) before considering
  a crate. Co-op/network input is deferred with multiplayer.
