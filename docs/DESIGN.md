# Design

Project Alpha is a 2D top-down **fleet combat simulator**. The near-term game is
a loop, not a world:

```text
main menu → select scenario → refit the fleet → fly the scenario → results → repeat
```

The universe with factions, trade, colonisation and war is a *possible later
layer*, not the current destination. Fleet combat and fleet organisation come
before any overworld map. Multiplayer is deferred: single-player controls and
fleet command must be satisfying on their own first. PvP remains a distant
stretch goal.

The loop shell is now real: main menu → scenario picker → fleet refit → combat
→ result screen → retry/refit/next/back. Scenarios advertise name, description,
difficulty, player flight and counts, and an optional arena size. The refit
screen edits the modules of every player-side ship; the scenario fixes the
hulls. Named loadout presets are deliberately deferred to the meta layer (M7).
Settings are a stub (fullscreen works; volume/rebinding are placeholders).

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

Ships move because thrusters push them, not because a handling number says so.
A hull has engine mounts at specific positions and angles; engine modules fitted
there become thrusters with a maximum force and a control channel (main, retro,
strafe left/right, turn left/right). Each fixed tick:

* every active thruster adds a force at its offset (`F = m·a`),
* the sum of their moments spins the ship (`τ = r × F`, `α = τ / I`),
* mass and moment of inertia come from the hull plus fitted modules.

So two symmetric main drives accelerate straight, losing one yaws and halves
thrust, turn thrusters far from the centre respond faster, and a heavy corvette
with engines near the centreline turns like a barge. An engine-out spin from an
off-centre main drive is an accepted emergent failure state: it is not
auto-corrected (for the player or AI), and a pilot may need to cut throttle and
counter-spin to survive. Mouse aiming is a PD
controller that requests a turn; the thrusters and inertia decide how quickly it
happens. There is no hard speed cap: drag balances thrust and gives a terminal
speed, while low drag means long coasting and overshoot.

Engine modules use the same mount/fitting system as weapons: position, angle,
size, accepted tags, mass. The handling block now only holds drag, boost and an
inertia multiplier; everything propulsive is fitted equipment. Modules also have
health: enemy fire damages the module nearest the impact, and destroyed engines
stop thrusting while destroyed weapons stop firing. This makes placement and
damage matter, not just raw stats.

### Arena

The map is a rectangle, not a circle. Near each edge a soft border applies a
gradual inward push proportional to penetration; there is no bounce and no hard
wall in normal flight. A hard clamp exists only as a safety net against extreme
thrust. The border zone is drawn so the player can see it coming.

### Collisions

Ships collide as their hull shape (the armour regions). When two overlap, they
are separated proportionally to inverse mass, an impulse is applied with
restitution at the contact point (so a glancing hit spins them), and both
take hull damage plus damage to the module nearest the contact point when the
closing speed exceeds a threshold. Collisions are intentionally violent at high
speed; ramming is a real risk, not a free movement trick. There is no team check:
allies can collide with the player and each other.

AI ships carry the nearest neighbour and add a collision-avoidance control:
strafe away from the obstacle, and brake when it is directly ahead. It does not
touch the turn/aim channel, so it is a nudge rather than a planner; some
collisions are expected.

### Weapons and damage

* A weapon profile (`WeaponDef`) owns damage, cadence, projectile speed, spread,
  lifetime and projectile radius.
* A module (`ModuleDef`) carries a weapon profile or modifies stats (armour,
  thruster, shield, reactor, battery, support effect). Modules also carry free
  **tags** (metadata, not used for fitting).
* A hull (`ShipDef`) declares **separate mounts**: position, angle, size, kind
  (weapon, thruster, system, armour) and, for weapons, an optional weapon class.
  Thruster mounts use the same structure as weapon mounts; a thruster's force
  direction and moment arm come from its mount.
* A spawn (`ShipSpawn`) fits modules into mounts; the registry resolves this to
  a `ShipBuild` with effective hull, mass, handling and weapons, rejecting wrong
  kinds, oversized modules and weapon-class mismatches with a file-specific error.
* Projectiles use **swept** collision against the hull shape, so fast shots
  cannot tunnel through hulls and shots past a hull's corner miss. Damage is team-based; friendly fire is off for now.
* Hull points, shields and the energy budget are visible on the HUD, as is the
  state of the ship's systems. Shields absorb by damage type, bleed on collapse,
  overload and disrupt systems; reactors and batteries meter thrust, shields,
  beams and per-shot weapon costs.
* Modules have structural health. A hit damages the system nearest the impact
  (position matters), and destroyed engines or weapons stop functioning.

### AI

One placeholder pilot in `alpha-sim::ai`: lead the target, turn towards it,
close to engagement range, back off when too close, fire inside a cone. Orders
are `chase`, `hold` and `drift` (target drone), set per hostile in a scenario.
Fleet roles and real target selection come with the fleet milestone.

### Presentation

Vector hulls (the ship's armour regions, filled), tinted by faction, with a
parallax starfield, a drawn arena boundary, hit/death debris and a text HUD.
Hand-drawn sprites are the intended art direction; the vector hulls are
placeholders until the art pipeline lands (see [ART.md](ART.md)).

## Ship customisation

The data model supports the important parts today:

* **Hulls** have mass, hull points, handling and a list of **mounts**.
* **Mounts** have a kind (weapon/thruster/system/armor), a size
  (small/medium/large), a position, a facing, and for weapons an optional class
  (ballistic/energy/missile; none takes any). Thruster mounts additionally define where thrust is applied and which way it
  pushes. Exhaust points opposite to thrust, so side/turn thrusters must be
  mirrored to fire their exhaust away from the hull; the base hulls do this.
* **Modules** have a size, mass, tags and an effect. A module fits a mount when
  kind matches, the mount is equal-or-larger, and — if the mount lists accepted
  tags — the module carries at least one of them.
* A **loadout** assigns modules to mounts. The registry validates every
  assignment and reports unknown mounts/modules, wrong kinds, oversized modules
  and tag conflicts with file paths.
* **Mass and inertia** accumulate; armour changes hull, engine modules add
  thrusters, shields form an energy-fed pool, and reactors/batteries define the
  energy budget. Modules have health and can be disabled by fire; disabled
  engines/weapons stop working and disabled power/shield modules lose their
  contribution.

The hangar milestone adds UI on top of this: a fleet list of hull and ship
names, a pannable/zoomable ship display with clickable mount sockets, a socket
picker that lists only what fits and compares it side by side with the equipped
module, a live ship-stat overview compared against the scenario default, and
per-ship reset. The scenario owns the hull choice; the player owns the modules.
The same model covers the player and every AI wingman in the scenario. Named,
per-hull refits (presets) wait for the meta/overworld layer, and the shield/
utility/weapon effect pass comes after this UI has been playtested.

Deliberate simplifications for now:

* No heat budget or detailed power allocation. Power is a fixed-priority pool
  (thrusters → shields → beams, then discrete shots), not a fitting constraint.
* No crew model yet. Modules are never destroyed, only disabled; a full crew is
  assumed and repairs one module at a time during combat (DECISIONS 0026),
  except armour plating, which stays damaged for the fight (0029).
  Subsystem damage is implemented for weapons, engines, armour, shields,
  reactors and batteries; utility effects remain reserved.
* Fitting tags are an OR set of short strings. If a specific hull needs a more
  complex rule ("medium kinetic only, no missiles"), extend the data model
  explicitly rather than piling up special cases in the registry.

## Direct control and fleet command (next major gameplay step)

The first loop is single-ship, but the architecture and the roadmap aim at
fleets *before* an overworld. The intended control scheme:

* **Fly one ship directly.** Mouse aims the ship through a PD request; the
  fitted turn thrusters, their placement and the hull's inertia decide how fast
  it actually rotates. `W/S` thrust and reverse, `A/D` strafe left/right,
  `Shift` boosts, left mouse or `Space` fires. `Q/E` is an optional keyboard
  turn override.
* **Linear stabilization (`Z`, default on).** When no translation control is
  pressed, the ship's main/retro/strafe thrusters automatically cancel its
  velocity, and when you are not steering the turn thrusters cancel any spin.
  A steered turn (mouse aim or `Q/E`) is never overridden. Disabling it
  restores pure drift; losing engines weakens the assist like any other
  thruster, and lopsided surviving thrusters brake less so they cannot add
  more spin than the turn thrusters can counter.
* **Primitive engine readout.** Each fitted thruster draws a small engine block
  and a plume, with exhaust particles scaled by the current thrust input. Idle
  engines stay dim; destroyed engines disappear.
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
| Refit screen | Fleet refit; scenario fixes hulls, player edits modules for player + allies |
| Loadout presets | Deferred to the meta/overworld layer (M7) |
| Power/heat | Not modelled; mass + tags + mount constraints for now |
| First loop | Menu → scenario → fleet refit → play → result → repeat |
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
| Placeholder art source (CC0 pack vs generated) | M5 | generated vector + optional CC0 |
| Scenario schema for fleet missions | M4 | `player` + `allies` now; `players`/flights planned |
| PvP model (lockstep vs server) | M9 | undecided |
