# Design

Project Alpha is a 2D top-down **fleet combat simulator**. The near-term game is
a loop, not a world:

```text
main menu → select scenario → (optional) outfit ship(s) → fly the scenario → results → repeat
```

The universe with factions, trade, colonisation and war is a *possible later
layer*, not the current destination. Fleet combat and fleet organisation come
before any overworld map. Multiplayer is deferred: single-player controls and
fleet command must be satisfying on their own first. PvP remains a distant
stretch goal.

## Pillars

1. **Flight feel first.** A responsive, readable arcade-Newtonian model beats a
   physically accurate one. Momentum, drift, boost and turn rate are the verbs.
2. **Data-driven from day one.** Ships, mounts, weapons, modules, factions and
   scenarios are data, not code. Every new hard-coded ship is a design failure.
3. **Direct control first.** One ship is flown directly with mouse aim and
   WASD translation. The interface for commanding more ships grows on top of a
   control scheme that already feels good alone.
4. **Mount-specific fitting.** Ships have distinct hardpoints with real
   constraints (kind, size, accepted tags). A loadout is a set of choices with
   trade-offs, not a single "best weapon" pick.
5. **Deterministic simulation core.** Fixed timestep, seeded RNG, no ECS in the
   rules. This enables tests, replays, a headless server and eventually
   lockstep PvP.
6. **Mods are first-class.** Stable string IDs, load order, overrides,
   validation errors with file paths, a reload key, and a data format flexible
   enough that scripting is a stretch goal rather than a prerequisite.
7. **Fleets before worlds.** Multiple ships, formations and orders before
   sectors, economies or colonisation.
7. **Small, staged scope.** Each milestone must be playable or testable alone.

## The combat core (current slice)

### Flight model

A 2D "arcade Newtonian" ship in `alpha-sim::flight`:

* Thrust accelerates along the heading; `S` accelerates backwards.
* Drag decays velocity asymptotically (`1 / (1 + drag·dt)`, so it never flips).
* `max_speed` caps the **forward** component; lateral drift keeps momentum.
  Turning at top speed bleeds speed instead of snapping the vector.
* Torque accelerates angular velocity; angular drag limits turn rate.
* Boost raises thrust and the speed cap.
* The arena is a circle; hitting the wall pushes the ship in and reflects part
  of the velocity.

All of it runs at a fixed 60 Hz and is a pure function of
`(state, control, params, dt)`. Tuning lives in data (`handling` in a ship
definition), not in constants.

The current tuning is deliberately **heavy**: hulls are roughly 50–80 world
units long, top speeds are 200–280 u/s, linear drag is 0.20–0.25 (long
coasting), and torque is low relative to angular drag (about 1–2 seconds to
swing through a radian). Mouse aiming uses a PD controller in `alpha-sim` so
turn rate still comes from hull torque. The goal is capital-ship-inertia rather
than Asteroids twitch. Numbers are starting points; tune `handling` first,
camera scale second, controller gains last.

### Weapons and damage

* A weapon profile (`WeaponDef`) owns damage, cadence, projectile speed, spread,
  lifetime and projectile radius.
* A module (`ModuleDef`) carries a weapon profile or modifies stats (armour,
  engine, future shield/reactor). Modules also carry **fitting tags**.
* A hull (`ShipDef`) declares **separate mounts**: position, angle, size, kind
  and an optional list of accepted tags.
* A spawn (`ShipSpawn`) fits modules into mounts; the registry resolves this to
  a `ShipBuild` with effective hull, mass, handling and weapons, rejecting wrong
  kinds, oversized modules and tag mismatches with a file-specific error.
* Projectiles use **swept** segment-circle collision, so fast shots cannot
  tunnel through hulls. Damage is team-based; friendly fire is off for now.
* Hull points are simple and visible on the HUD. Shields are parsed and shown
  in data but not simulated yet.

### AI

One placeholder pilot in `alpha-sim::ai`: lead the target, turn towards it,
close to engagement range, back off when too close, fire inside a cone. Orders
are `chase`, `hold` and `drift` (target drone), set per hostile in a scenario.
Fleet roles and real target selection come with the fleet milestone.

### Presentation

Vector hulls (triangles scaled by hull length), tinted by faction, with a
parallax starfield, a drawn arena boundary, hit/death debris and a text HUD.
Hand-drawn sprites are the intended art direction; the vector hulls are
placeholders until the art pipeline lands (see [ART.md](ART.md)).

## Ship customisation

The data model supports the important parts today:

* **Hulls** have mass, hull points, handling and a list of **mounts**.
* **Mounts** have a kind (weapon/armor/shield/engine/reactor/utility), a size
  (small/medium/large), a position, a facing, and optional `accepts` tags.
* **Modules** have a size, mass, tags and an effect. A module fits a mount when
  kind matches, the mount is equal-or-larger, and — if the mount lists accepted
  tags — the module carries at least one of them.
* A **loadout** assigns modules to mounts. The registry validates every
  assignment and reports unknown mounts/modules, wrong kinds, oversized modules
  and tag conflicts with file paths.
* **Mass** accumulates; armour changes hull, engine modules change
  thrust/torque, shields are resolved but not simulated.

The hangar milestone adds UI on top of this: browse hulls, drag modules between
mounts, see mass/hull/speed/weapon stats update live, save a loadout. Fleet
outfitting extends the same model to several ships.

Deliberate simplifications for now:

* No power/heat budget. `energy_cost` and reactor `power` are parsed so old
  mods keep working when/if an energy system lands.
* No shield simulation, no subsystem damage, no crew.
* Fitting tags are an OR set of short strings. If a specific hull needs a more
  complex rule ("medium kinetic only, no missiles"), extend the data model
  explicitly rather than piling up special cases in the registry.

## Direct control and fleet command (next major gameplay step)

The first loop is single-ship, but the architecture and the roadmap aim at
fleets *before* an overworld. The intended control scheme:

* **Fly one ship directly.** Mouse aims the ship (PD steering through the
  hull's torque, so turn rate stays a hull stat); `W/S` thrust and reverse,
  `A/D` strafe left/right, `Shift` boosts, left mouse or `Space` fires. No
  keyboard turning in normal play; the mouse is the stick.
* **`Tab` tactical view.** The game pauses and the camera fits the whole arena.
  From there the player commands AI wingmen: left-click an enemy to focus fire,
  right-click to set a rally point, `H` hold, `G` engage nearest, `Y` retreat.
  Orders are drawn in the world (target ring, rally marker, lines from allies).
* **One global command for now.** All allied ships obey the same order. Per-ship
  or per-flight orders, selection and formations are the next increment; the
  command model is deliberately small so it can grow.
* **AI wingmen today.** Scenarios can list `allies`; they spawn on the player's
  team, pick the nearest hostile by default and obey the fleet command. Hostiles
  target the nearest player-team ship.
* **Scale target.** A handful of ships per side (4–8), not hundreds. If capital
  fleets become a goal, spatial partitioning and LOD are later work.

What this explicitly does **not** include yet: local co-op, split-screen,
networked play, per-ship selection, formations, or a campaign map. Local co-op
was considered and deliberately deferred until single-player controls and the
command overlay feel good.

Current single-player assumptions that still need replacing for full fleet
control: the `PlayerShip` marker (the directly controlled ship), the
`PilotInput` resource (one direct pilot), the single camera target, and the
scenario's single `player` spawn (fleet scenarios will grow player flights).
They are isolated enough to refactor (see ARCHITECTURE.md).

## Art direction

Hand-drawn top-down sprites are the goal, but nobody on the team is an artist.
The plan is therefore placeholder-first and pipeline-first:

1. Vector hulls keep the game playable now.
2. A small, explicitly temporary placeholder set (CC0 or generated) makes the
   composition readable while mechanics are built.
3. The art pipeline (mod-relative sprite paths, tinting by faction, engine
   flames, muzzle flashes) is implemented before commissioning final art.
4. Final sprites can then be commissioned or bought against a written spec
   (silhouette, nose direction, palette, size, layers, licence).

Details, specs and a commission brief live in [ART.md](ART.md).

## Later: the universe

Only after fleets, command and the scenario loop are solid, and only if still
wanted:

* **Sector layer** — graph of systems/lanes, ownership, patrols, prices.
* **Strategic layer** — factions with budgets, goals and fleets; colonies with
  production and needs; trade routes that create targets.
* **Persistence** — save games with a stable schema and migrations.
* **Multiplayer (PvP, maybe co-op later)** — lockstep or server-authoritative,
  on top of the deterministic sim. Deferred until the single-player loop and
  determinism are solid.

None of that needs to be faked early. The hooks that matter (stable IDs,
separable sim, data-driven tuning, per-ship ownership) are being kept honest.

## Non-goals (for now)

* An overworld map, campaign or economy.
* 3D and realistic orbital mechanics.
* A seamless galaxy at 1:1 scale.
* General-purpose scripting. Data-driven content comes first; scripts (probably
  WASM) only when a concrete mechanic cannot be expressed in data.
* Final art before the pipeline and the game loop exist.
* PvP before a replay/determinism harness and a solid single-player loop.

## Decisions and open questions

Resolved (see [DECISIONS.md](DECISIONS.md)):

| Question | Answer |
|---|---|
| Name / prefix | **Project Alpha**, `alpha-*` crates |
| Platforms | Linux first |
| Licence | MIT |
| Art | Hand-drawn sprites eventually; vector placeholders now |
| Fitting | Separate mounts constrained by kind, size and tags |
| First loop | Menu → scenario → optional outfit → play → repeat |
| Multiplayer | Deferred; single-player fleet command first; PvP later |
| Universe | Deferred; fleets and organisation come first |
| Scripting | Stretch goal, after data-driven systems are exhausted |

Still open:

| Question | Needed by | Current default |
|---|---|---|
| Fleet size target (ships per side) | M4 | 4–8 |
| Order scope: global, per-flight, or per-ship with selection? | M4 | global now, per-flight next |
| Tactical view: paused planning, slow motion, or real-time? | M4 | paused |
| Should the tactical view show weapon ranges/arcs and threat cones? | M4 | markers only for now |
| Can the player switch the directly controlled ship? | M4 | no, one direct ship |
| Power/heat as fitting constraints, or keep mass+tags only? | M3/M4 | mass+tags, energy fields reserved |
| Placeholder art source (CC0 pack vs generated) | M5 | generated vector + optional CC0 |
| Scenario schema for fleet missions | M4 | `player` + `allies` now; `players`/flights planned |
| PvP model (lockstep vs server) | M9 | undecided |
