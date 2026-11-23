# Design

> Working title: **Project Alpha**. The repository name is a placeholder; the
> crate prefix (`alpha-*`) should be renamed once the game has a name. That is
> a mechanical rename (`git mv`, `Cargo.toml` paths, crate names), so nothing
> below depends on it.

## Vision

A 2D ship combat simulator where the *flying and fighting* are good on their
own, and where the same combat model later runs inside a living universe:
factions that expand, trade routes that matter, colonies that can be built and
lost, and wars that the player can influence but not single-handedly decide.

The intended progression is deliberately bottom-up:

1. **Combat core** — one ship, one arena, a handful of weapons. Make it feel good.
2. **Ship customisation** — hulls, mounts, modules, mass/power trade-offs, a hangar.
3. **Encounters** — scenarios, AI, objectives, rewards.
4. **Meta layer** — progression, ownership, persistence.
5. **Universe** — sectors, factions, economy, colonisation, strategic AI.
6. **Multiplayer** (optional, only if the deterministic core makes it cheap).

## Pillars

1. **Flight feel first.** A responsive, readable arcade-Newtonian model beats a
   physically accurate one. Momentum, drift, boost and turn rate are the verbs.
2. **Data-driven from day one.** Ships, weapons, modules, factions and scenarios
   are data, not code. Every new hard-coded ship is a design failure.
3. **Deterministic simulation core.** Fixed timestep, seeded RNG, no ECS in the
   rules. This enables tests, replays, a headless server, and eventually lockstep.
4. **Mods are first-class, not a plugin afterthought.** Stable string IDs,
   load order, overrides, validation errors with file paths, a reload key.
5. **Small, staged scope.** The universe is the destination, not the next task.
   Each milestone must be playable or testable on its own.

## The combat core (current milestone)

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

### Weapons and damage

* A weapon profile (`WeaponDef`) owns damage, cadence, projectile speed, spread,
  lifetime and projectile radius.
* A module (`ModuleDef`) carries a weapon profile or modifies stats (armour,
  engine, future shield/reactor).
* A hull (`ShipDef`) declares mounts: position, angle, size and kind.
* A spawn (`ShipSpawn`) fits modules into mounts; the registry resolves this to
  a `ShipBuild` with effective hull, mass, handling and weapons.
* Projectiles use **swept** segment-circle collision, so fast shots cannot
  tunnel through hulls. Damage is team-based; friendly fire is off for now.
* Hull points are simple and visible on the HUD. Shields are parsed and shown
  in data but not simulated yet.

### AI

One placeholder pilot in `alpha-sim::ai`: lead the target, turn towards it,
close to engagement range, back off when too close, fire inside a cone. Orders
are `chase`, `hold` and `drift` (target drone), set per hostile in a scenario.
This exists so the combat loop can be evaluated before a real AI crate.

### Presentation

Vector hulls (triangles scaled by hull length), tinted by faction, with a
parallax starfield, a drawn arena boundary, hit/death debris and a text HUD.
No art pipeline yet; `ShipDef::sprite` is reserved. The goal is readable motion,
not final looks.

## Ship customisation (next milestone)

The data model already supports the important parts:

* **Hulls** have mass, hull points, handling and a list of **mounts**.
* **Mounts** have a kind (weapon/armor/shield/engine/reactor/utility), a size
  (small/medium/large), a position and a facing.
* **Modules** have a size, mass and an effect; a module fits a mount of the same
  kind and equal-or-larger size.
* A **loadout** assigns modules to mounts. The registry validates every
  assignment and reports unknown mounts/modules, wrong kinds and oversized
  modules with file paths.
* **Mass** already accumulates; armour changes hull, engine modules change
  thrust/torque, shields are resolved but not simulated.

The hangar milestone adds the UI on top of this: browse hulls, drag modules
between mounts, see mass/hull/speed/weapon stats update live, save a loadout.
No new data concepts should be needed; if they are, that is a design smell to
fix in data first.

Deliberate simplifications for now:

* No power/heat budget. `energy_cost` and reactor `power` are parsed so old
  mods keep working when the energy system lands.
* No shield simulation, no subsystem damage, no crew.
* Mount sizes are a single linear hierarchy. If a future mount needs asymmetric
  fitting rules, add an explicit `accepts` list rather than special cases.

## Encounters and progression

After fitting:

* Scenario objectives beyond "kill everything": survive, escort, intercept,
  defend a station, disable rather than destroy.
* Rewards (credits, salvage, reputation) and a reason to refit.
* A run structure: pick a contract, choose a loadout, fly it, return.

This is where the game becomes a *game* rather than a combat toy. It is
intentionally after customisation because loadout choices only matter once
objectives differ.

## The universe (later)

The plan is a layered simulation, not a seamless MMO:

* **Sector layer** — graph of systems/lanes, ownership, patrols, prices.
  Simulated abstractly and cheaply, mostly when the player is elsewhere.
* **Encounter layer** — the current combat core, entered from the sector layer
  (patrol, raid, escort, blockade).
* **Strategic layer** — factions with budgets, goals and fleets; colonies with
  production and needs; trade routes that create targets.
* **Persistence** — save games with a stable data schema and migrations, so
  content API changes do not brick saves.

Architecture hooks that exist already: content IDs are stable strings, the
simulation is separable from Bevy, and all tuning is in data. What does *not*
exist yet, and should not be faked early: an economy model, a strategic AI, a
save format, or a scripting layer.

## Non-goals (for now)

* Realistic orbital mechanics or 3D.
* A seamless galaxy you fly across at 1:1 scale.
* Multiplayer, before the single-player sim is deterministic and replayable.
* A general-purpose scripting language. Data-driven content comes first; scripts
  (probably WASM) only when data cannot express a mechanic.
* Photoreal art, voice acting, cinematics.

## Open questions

These need answers before the milestone that depends on them:

| Question | Needed by | Current default |
|---|---|---|
| Final game name and crate prefix | any time | `Project Alpha` / `alpha-*` |
| Target platforms (Linux only? Windows? Steam Deck?) | M2 | Linux dev, keep cross-platform deps |
| Art direction: vector, pixel art, hand-drawn sprites | M2 | vector placeholders |
| Fitting model: mass-only, power+heat, or slots-as-puzzle | M2 | mass + size/kind |
| Persistence format (RON/JSON/SQLite) and save scope | M5 | undecided |
| Scripting layer: WASM, Rhai, or data-only | M6 | data-only |
| Multiplayer ambitions (none/co-op/lockstep PvP) | M7 | none, but determinism kept |
| Mod distribution (folder, zip, Steam Workshop) | M4 | folder |
