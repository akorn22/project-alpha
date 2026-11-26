# Combat and fitting plan

Status: **implementation in progress.** A1, A2, B, C, C2, D and E are shipped;
F content, weapon families, AI range discipline and the time-to-kill guard are
in, with scenario playtest tuning still open. See
[Implementation status](#implementation-status).

Accepted in DECISIONS 0024; this document remains the design reference for the
remaining milestones.

This is the plan for the next combat/fitting layer: regional armour and
structure, hardpoints and turrets, weapon mechanics, projectile physics, weapon
groups, shields, energy, and the matching refit-screen changes.

The current loop must stay playable while this lands. Each milestone below is
independently testable, loads old content, and is playable before the next one
starts.

## Principles

* `alpha-sim` stays deterministic and Bevy-free. Damage, armour, weapon state,
  energy and shields belong there and get unit tests.
* `alpha-content` owns the authoring model and validation. Runtime state is
  derived from it; the refit screen edits the loadout, not arbitrary runtime
  components.
* Keep the data-driven mount/tag/size system. Add a mount *type* rather than
  hard-coding hull behaviour.
* Add depth in layers. Do not land armour, shields, energy and every weapon
  family in one untestable step.
* The refit screen is a future station/overworld screen. No scenario-specific
  UI should creep back in.
* Breaking content changes bump the content API and update repo content (see
  [section 9](#9-data-and-migration)).

## Relationship to existing decisions

* [0019](DECISIONS.md#0019--thrusters-damageable-modules-rectangular-arena-content-api-v2)
  already gives modules `health`, damages the module nearest the impact, and
  disables weapons/engines at zero health. This plan **extends** that rule
  (section 1) rather than replacing it.
* [0023](DECISIONS.md#0023--fleet-refit-screen-first-module-effects-later)
  deferred shields, utility effects and the weapon/engine balance pass until the
  refit UI had been playtested, and said "no power/heat model". This plan **is**
  that pass. It supersedes the "no power" clause (section 6 adds energy);
  **heat stays out of scope.** Milestone A starts only after the refit UI has
  had a playtest round, and 0024 records that.

## Implementation status

| Area | Status | Notes |
|---|---|---|
| A1 structure + armour regions | ✅ shipped (`28d7322`) | Resolver, regions, reinforcement, HUD |
| A2 damage types + ruleset | ✅ shipped (`75c4957`, `7865018`) | Types, profiles, disabled armour, combat ruleset, retuned health pools and a Kestrel coilgun TTK guard |
| B mounts + projectiles | ✅ shipped (`9e6236a`, `8a040f8`) | Hardpoints/turrets, ballistic/hitscan/rocket/beam, range/drag/falloff/fuel, friendly fire, impulse, blasts, manual benchmark |
| C ammo/modes/groups | ✅ shipped (`eb88320`, `6558085`) | Burst/ammo/reloads, groups, target selection, autofire, clear-line, group matrix UI |
| C2 guidance + PD | ✅ shipped (`dc2cdcd`) | Guided rockets, ballistic and hitscan PD, PD priorities/defaults |
| D energy + shields | ✅ shipped | Reactors/batteries, metered energy, shield pool, overload, bleed, manual disable, disruption, HUD and refit energy stats |
| E refit UI pass | ✅ shipped | Layer filter, armour overlay, weapon arcs, group pips, disabled mount-type reasons, extended comparison and group/energy stats |
| F content + balance | 🚧 mostly shipped | Weapon families, AI range discipline, retuned health, TTK guard and mechanic scenarios; playtest win/loss tuning pending |

## Current state after A1-E

* Ships have global structure plus regional armour, a content-driven damage
  type table and disabled-module effects for armour, shields, reactors and
  batteries.
* Weapon mounts distinguish hardpoints and turrets with arcs and tracking.
* Projectiles support ballistic, hitscan, rocket and beam flight envelopes,
  drag/expiry, laser falloff, fuel/coast, friendly fire, earliest-hit selection,
  impulse and radial blasts.
* Weapons have burst patterns, magazines/reloads, groups, target selection,
  autofire priorities and point defence; guided rockets use blind-fire and
  lead-pursuit steering.
* The refit screen has a separate Fire Groups matrix with group-level autofire
  and priority settings.
* Energy is a metered reactor/battery budget with continuous thruster, shield
  and beam grants, discrete per-shot costs, brownout feedback and refit stats.
  Legacy ships without a reactor or battery stay unmetered and free.
* Shields are a global pool with damage-type efficiency, collapse bleed,
  overload/recharge, manual disable and deterministic system disruption.
* The refit screen has a layer filter, armour-region overlay, weapon-arc wedges,
  group pips, disabled mount-type explanations and extended per-module/ship
  comparison including computed range, damage profiles, energy, ammo and groups.
* All proposed weapon families are in base content, including spinal, plasma,
  ion, torpedo and hitscan point-defence weapons, with two scenarios built
  around them.
* AI range-keeping uses the DPS-weighted mean nominal range of fitted weapons.
* Base hull/armour health was retuned and a Kestrel-vs-coilgun TTK guard locks
  the 25-40 s target. Scenario win/loss playtesting is still open.

## Simulation conventions

These apply to every section.

* **Fixed step.** All of this runs in the fixed step (`dt` fixed). Rendering
  interpolates; it never feeds back into the sim.
* **Deterministic order.** Projectiles and ships carry a monotonically
  increasing spawn id. Within a tick the order is: weapons fire (ship id order)
  → projectiles move and are swept (projectile id order) → hits are applied
  sequentially in that order → energy and shields tick → deaths are processed.
  Any tie (two ships hit at the same parameter `t`) goes to the lower ship id.
* **Randomness.** Spread, shield-collapse disruption and any other random
  choice use `alpha_sim::Rng`, seeded per ship from the scenario seed and the
  ship's spawn id. No other entropy source.
* **Units.** Distances in world units, time in seconds, mass in the same unit as
  `ShipDef.mass` (tons). Projectile `mass` is in those units too (a coilgun slug
  is about 0.02, a torpedo about 2). Real momentum is therefore tiny next to a
  ship, which is why impulse has a global gain (section 2).
* **One body owner.** The flight state owns a ship's velocity, angular
  velocity, mass and inertia. Impacts and blasts write into it through one
  helper, `apply_impulse(point_local, impulse)`. `CircleBody` is a read-only
  view for collision tests. Verify this against `flight.rs` at the start of
  milestone B.

## 1. Structure and armour regions

### Model

```text
ShipHealth
  structure: Structure { current, max }     // the ship dies at 0
  armour: Vec<ArmourRegionState>            // regional, local to the hull
  shields: Option<ShieldState>              // milestone D
```

`structure.max` is the hull's existing `hull` value plus structure bonuses.
Armour regions are an **additional** pool in front of structure, so a ship with
regions is strictly tougher than the same hull without them. Base ships are
retuned in milestone A.

An armour region is hull data, not a module:

```ron
armor_regions: [
    (
        id: "nose",
        // Hull-local convex polygon, counter-clockwise, +X forward, same
        // coordinates as mount offsets.
        polygon: [(28, 0), (6, 14), (6, -14)],
        armor: 18.0,      // mitigation value
        health: 120.0,    // armour hit points
    ),
    // ...
],
```

Rules and validation:

* `ShipDef.armor_regions: Vec<ArmourRegionDef>`; default is empty. A hull with no
  regions behaves exactly like today: all damage goes to structure.
* 3-5 regions per hull is enough (nose, port, starboard, rear/core).
* Region ids are unique and non-empty; `armor >= 0`, `health > 0`.
* Polygons are **convex**, counter-clockwise, 3-8 points, positive area. Convex
  keeps point-in-polygon trivial and overlap checks exact.
* Regions **must not overlap** (pairwise separating-axis test in the loader).
  Gaps are allowed. Every vertex must lie within `1.25 × radius` of the hull
  centre.

Armour modules become region reinforcement. The module effect is:

```ron
effect: (
    type: "armor",
    region: "nose",          // required on API 3; omit only for a structure brace
    armor_bonus: 8.0,
    health_bonus: 80.0,
    structure_bonus: 0.0,
)
```

* The **mount** names the region it protects with a new optional
  `armor_region: "nose"` field. A plate in a mount without `armor_region` may
  only have `region` unset and `structure_bonus > 0` (a structure brace). The
  validator checks the region id exists on the hull (cross-check, section 9).

### Hit resolution

0. **A raised shield is hit first.** While a ship's shield is `Up`, shots, beams
   and blasts meet the shield bubble (a circle of `hull bound x 1.12`, see
   `ship::shield_radius`) instead of the hull; the impact point is where the
   path enters the circle. A shield that is down, charging, breached or switched
   off is not in the way and the hull is hit as below.
1. Swept broad phase against the ship circle (as today). A shot that starts
   inside a ship's circle hits at `t = 0`.
2. The **impact point** is where the swept segment first enters the ship circle
   (ray-circle entry), converted to hull-local space. For beams and blasts the
   point is defined in section 2.
3. The **region** is the one whose polygon contains the point. If the point is
   in a gap, use the region whose polygon boundary is nearest to the point
   (never "no region" while the hull has regions). A hull with no regions uses
   the implicit structure-only path.
4. Resolve the hit with the damage formula below against that region.
5. **Module damage.** What gets through armour is split by the damage type's
   `hull_share` into hull damage (structure) and internal damage. Internal
   damage is multiplied by `module_damage` and by the struck region's exposure
   (`module_min_exposure` while intact, rising to 1 as it wears down, 1 when
   stripped) and spread over the working, non-plating modules around the impact
   with a distance falloff over `module_spread_radius × hull radius × type.spread`;
   the nearest takes the most. Internal damage with no working module to take it
   goes to the hull. Armour absorbed damage never reaches modules.
6. When a region's armour health reaches zero it is **stripped**.
7. When structure reaches zero the ship dies.

A later pass can intersect the segment with the polygon itself for better
visuals and module placement; the first pass uses the circle entry point.

### Damage formula

Each weapon has a damage type. First formula:

```text
effective_armor = region.armor * type.armor_resistance * (stripped ? stripped_armor_floor : 1)
penetration     = damage / max(damage + effective_armor, EPS)     // damage > 0 is validated
size_factor     = clamp((damage / armor_size_ref) ^ armor_size_exponent, armor_size_min, armor_size_max)
armor_damage    = if stripped { 0 } else { damage * type.armor_damage * size_factor }
through         = damage * penetration
hull_damage     = through * type.hull_share * type.structure_damage
internal_damage = through * (1 - type.hull_share) * type.module_damage * exposure
```

A shot with a path crosses up to `armor_max_layers` regions: `through` of one
region, reduced by `armor_depth_loss`, is the damage that meets the next region
along the path (regions the path only grazes are skipped); the last region
reached decides `through` and the exposure, and the internal damage centres on
where the shot entered it. Enclosed regions (the Bastion's `fore` and `core`)
are therefore only struck by shots that get through the outer ones.

Properties:

* Low-damage hits are mostly absorbed by armour; high-damage hits punch through.
* A stripped region has `effective_armor == 0`, so penetration is 1. It still
  exists as a region (for display and module placement) but absorbs nothing.
* Armour value is **fixed** until stripped; it does not degrade with health.
* `armor_damage` is applied to region health first; a hit that strips the region
  still applies its already-computed `structure_damage`.
* `EPS` is a small constant that makes the formula total; validation guarantees
  `damage > 0` for all weapons, but runtime code must not divide by zero.

`DamageType` fields (all tunable):

| Field | Meaning |
|---|---|
| `armor_resistance` | Higher makes armour harder to penetrate. |
| `armor_damage` | Efficiency against armour health. |
| `structure_damage` | Efficiency against structure. |
| `shield_damage` | Efficiency against shields. |
| `impulse` | Momentum multiplier for physical impacts. |
| `module_damage` | Internal-system damage multiplier. |
| `projectile_damage` | Efficiency against rocket/torpedo health (point defence). |

Initial matrix:

| Type | Armour resist | Armour dmg | Structure | Shield | Impulse | Module | Projectile |
|---|---:|---:|---:|---:|---:|---:|---:|
| Kinetic | 1.0 | 0.8 | 1.15 | 0.5 | 1.0 | 1.0 | 1.0 |
| Thermal | 0.7 | 1.1 | 0.8 | 1.0 | 0.1 | 1.2 | 1.2 |
| Explosive | 1.1 | 1.5 | 1.1 | 0.7 | 1.6 | 1.4 | 1.5 |
| Ion | 0.4 | 0.2 | 0.25 | 1.6 | 0.2 | 1.8 | 0.3 |

The numbers are placeholders. Tuning target for the vertical slice: a Kestrel
focus-fired by one coilgun hardpoint from full health dies in roughly 25-40 s
of sustained hits, and stripping one armour region takes roughly a third of
that. Adjust the matrix until that holds, then lock the targets in a test that
asserts time-to-kill within a band.

### Module effects when disabled

A module at zero health is disabled (0019); it is never destroyed. Per kind:

| Kind | Disabled effect | Back online |
|---|---|---|
| Weapon, engine | Stops firing / thrusting. | Fires / thrusts again. |
| Armour plate | Its `armor_bonus` and `health_bonus` are removed; current values are clamped to the new maxima. | Never: plating is not repaired in combat (0029). |
| Shield | Its capacity, regen and costs are removed; with no capacity left the shield is down. | Bonuses return; a shield that had no capacity left comes back overloaded and recharges to full first. |
| Reactor | Its output is removed. | Output returns. |
| Battery | Its capacity is removed; stored energy is clamped. | Capacity returns, empty. |
| Utility | No effect yet. | — |

The crew repairs during combat (0026), one module at a time, every module
except armour plating (0029): offline modules
first, in fitting order, finishing the one it started; then damaged working
modules. Repair adds `module_repair_rate` × max health per second (combat
rules, default 0.05, i.e. 20 s from zero to full). A disabled module comes back
online at `module_online_fraction` of max health (default 0.5) and the crew then
moves on; it returns to finish the module once nothing is offline. Disabled
modules do not take hits, so repair cannot be interrupted until the module is
back online. A full crew is assumed; a crew factor from the overworld layer
will scale the rate later.

Damage does not persist between scenarios: every scenario start (and retry)
resets structure, regions, shields, modules and energy. Persistent damage and
repair between fights belong to the overworld layer (M7).

### Collisions

Ramming uses the same resolver. For each ship, a collision produces one kinetic
hit at the contact point on that ship:

```text
damage = collision_damage_scale * max(0, impulse_magnitude - collision_min_impulse)
```

where `impulse_magnitude` is the existing collision impulse. Below the minimum
impulse, nothing is damaged. There is **no armour bypass**: the hit goes through
the normal region → armour → structure path, so a stripped region is the only
way a ram hurts structure more. `collision_damage_scale` and
`collision_min_impulse` are global tuning values (section 9, `combat` ruleset).

## 2. Projectiles, hitscan and impacts

### Projectile data

`WeaponDef` gains a projectile block rather than overloading the current flat
fields:

```ron
projectile: (
    kind: ballistic,       // ballistic | hitscan | rocket | beam
    speed: 280.0,          // muzzle speed relative to the shooter (not for hitscan/beam)
    mass: 0.02,
    radius: 4.0,
    lifetime: 8.0,         // hard expiry if nothing is hit
    drag: 0.05,            // 1/s; 0 = constant speed
    thrust: none,          // rockets: (accel: 60.0, fuel_time: 3.0)
    damage_distance: none, // hitscan/beam: full damage out to this distance
    falloff_fraction: 0.05,// hitscan/beam: linear falloff to zero over this fraction
    blast: none,           // explosive: (radius: 60.0)
    health: none,          // rockets/torpedoes only: hit points; makes it point-defence targetable
    anti_projectile: false,// point-defence shots only: also collide with hostile rockets
    guidance: none,        // rockets only: see "Guided projectiles"
),
```

Rules:

* Muzzle position is the mount offset rotated by the ship heading (turrets: the
  turret's current angle); muzzle velocity is `ship.velocity + direction * speed`.
  The first swept segment starts at the muzzle, so a muzzle inside another
  ship's circle hits immediately.
* Ballistic shots are swept along the segment for the tick. Drag slows them
  over time; the lifetime is a hard expiry.
* Hitscan (`hitscan`, one-shot lasers) tests a segment immediately, up to its
  computed max range, spawns a short visual beam and resolves the first valid
  hit.
* Self-propelled projectiles (rockets/torpedoes) thrust for `fuel_time`, then
  coast on their momentum with drag still applied. They expire at `lifetime`.
* An explosive projectile that expires without a hit **fizzles**: no blast.
* Projectiles collide with **every ship except their owner**, including
  allies. Friendly fire is always on in the first pass; a scenario option can
  disable it later. Owners are included in blast damage.
* Pick the earliest valid hit along the swept segment (smallest `t`, ties to
  the lower ship id), so a projectile cannot pass through a nearer ship.

### Beams

A beam weapon (`kind: beam`) is a held hitscan:

* While triggered (or autofiring), it casts a segment every fixed tick from the
  muzzle along the weapon's current direction, to its max range, and stops at the
  first ship hit (no pierce).
* Damage is applied in **pulses**: every `pulse_interval` (default 0.1 s) one
  hit with `dps * pulse_interval * damage_factor(d)` is resolved through the
  normal resolver. Per-tick damage would be absorbed by armour; pulses keep hit
  size meaningful. Beams apply no impulse.
* A beam ends when the trigger is released, the target leaves the arc, energy is
  insufficient, or the weapon is disabled. A turret beam sweeps at its
  `turn_rate`; a hardpoint beam does not sweep.
* Energy is `per_second` (section 4); the beam's `dps` scales by the energy
  grant factor (section 6).

### Range and flight envelope

Every weapon has a **computed** maximum range. The authored inputs are physical
(`speed`, `lifetime`, `drag`, `thrust`, `damage_distance`); a bare maximum-range
number is never accepted. The refit comparison and HUD show the nominal range,
and the simulation uses the same calculation.

Nominal range assumes the firing ship is stationary relative to the target.
Actual world-space range shifts with the shooter's velocity because projectiles
inherit it.

* **Ballistic**:

  ```text
  range = v0 * lifetime                               if drag == 0
  range = (v0 / drag) * (1 - exp(-drag * lifetime))   if drag > 0
  ```

* **Rocket/torpedo**: integrate the boost phase (`thrust.accel` for
  `fuel_time`, with drag) and then the coast phase (momentum, still subject to
  drag) until `lifetime`. The result is the nominal range. Fuel exhaustion
  changes acceleration, not existence.

* **Hitscan / beam**:

  ```text
  max_range = damage_distance * (1 + falloff_fraction)
  damage_factor(d) =
      1.0                                            d <= damage_distance
      1 - (d - damage_distance) /
          (damage_distance * falloff_fraction)        damage_distance < d < max_range
      0.0                                            d >= max_range
  ```

  Here `damage_distance` is the authored input and `max_range` is derived from
  it. A laser does full damage out to `damage_distance`, then falls linearly to
  zero over the next `falloff_fraction` (5% by default). This models
  dispersion as damage falloff; accuracy spread can be a separate field later.

Closed-form helpers and unit tests live on the resolved projectile/weapon spec
in `alpha-sim`. The content loader validates the inputs only.

### Impact and blast physics

Each projectile has mass. On a direct hit:

```text
relative = projectile.velocity - target.velocity
impulse  = projectile.mass * relative * type.impulse * impulse_gain
```

`impulse_gain` is a global tuning constant that makes tiny real momenta
noticeable. Two caps apply per hit so heavy torpedoes shove small ships without
launching them: `max_hit_delta_v` (limits linear velocity change) and
`max_hit_spin` (limits angular velocity change). The impulse is applied through
`apply_impulse(impact_local, impulse)` (see conventions), which updates linear
and angular velocity using the ship's mass and inertia. It is a real part of
the hit result, not a visual effect.

Blasts (`blast: (radius)`): on a hit, every ship whose circle intersects the
blast circle (centre = impact point) takes one hit at its circle point nearest
the centre, resolved through the normal resolver, with damage scaled linearly
from full at the centre to zero at `radius`, and with a radial impulse. The
directly hit ship takes the direct hit plus a blast hit. Blasts do not pass
through the "owner excluded" rule: the owner can be hurt.

Armour, shields, module damage and impulse all read from the same resolved hit
record.

### Guided projectiles

Only `kind: rocket` projectiles (rockets and torpedoes) can be guided. Guidance
is authored as two stages:

```ron
guidance: (
    blind_fire: (time: 0.6),          // stage 1: no seeker; flies straight. Omit for none.
    aiming: (                         // stage 2: steers toward the target
        turn_rate: 2.5,               // rad/s heading change
        seek_range: 600.0,            // max distance to acquire/keep a target
        seek_cone: 0.6,               // half-angle around the heading for acquiring
    ),
),
```

Stages:

1. **Blind fire.** For `blind_fire.time` seconds the projectile flies like an
   unguided rocket (thrust along its launch heading, no steering). If
   `blind_fire` is omitted this stage is skipped.
2. **Aiming.** At the stage transition the projectile **resolves its target**
   (below). With a target, it turns its heading toward the target's lead point
   (pure pursuit with lead; proportional navigation can replace it later,
   [Proportional navigation](https://en.wikipedia.org/wiki/Proportional_navigation))
   at no more than `aiming.turn_rate`. With no target it keeps flying
   unguided for the rest of its life and never acquires later.

Rules:

* **Target resolution.** In order: (a) the shooter's **selected target**
  (section 3) if it is a living hostile ship within `seek_range` of the
  projectile; otherwise (b) the nearest living hostile ship within `seek_range`
  and inside `seek_cone` of the projectile's heading; otherwise (c) none. A
  missile fired into empty space therefore resolves to none and behaves as an
  unguided projectile. The rocket aims the way autofire does: selected target
  first, nearest applicable enemy otherwise.
* Guidance steers the **heading**; the velocity direction changes only through
  thrust and drag. A guided rocket therefore can only turn while it has fuel,
  and a rocket in its coast phase cannot steer. Authors tune `turn_rate`,
  `thrust` and `drag` together.
* If the target dies or leaves `seek_range` during stage 2, the projectile does
  **not** re-acquire; it continues on its current heading as an unguided
  projectile.
* The projectile steers toward whatever ship it resolved, friendly or not, but
  only hostile ships are eligible to be resolved.
* Guided projectiles use the same hit, blast and impulse rules as unguided ones.
* Range for guided weapons: the computed nominal range is the unguided flight
  envelope (a straight line). The refit table shows it, plus `seek_range` and
  `turn_rate`.

### Point defence

Point defence (PD) weapons are the only weapons that can shoot down projectiles,
and the only projectiles they can shoot down are hostile projectiles of
`kind: rocket` (rockets and torpedoes). Ballistic shots, hitscan shots and beams
cannot be targeted.

Rockets that PD can hit carry `health` in their projectile block (a rocket may
have a small value, a torpedo a larger one). A rocket without `health` cannot be
shot down. Ordinary weapons never collide with projectiles.

* A PD weapon has `anti_projectile: true` and a short range. A turret mount is
  the natural choice because it can track, but hardpoints accept it too. It is a normal weapon in every
  other respect: it is **grouped**, can be fired **manually** with the trigger,
  can **autofire**, and pays ammo and energy like any weapon. Manual fire aims
  at the aim point (section 3) like any turret.
* **PD autofire** follows the group's autofire priority (section 3,
  "Autofire priority"): with the `point_defence` step it engages the hostile
  rocket inside the weapon's range that is closest to the PD's own ship (ties to
  the lower projectile id), if the turret can reach it within its mount arc.
* A PD hit damages the rocket's `health` by `damage * type.projectile_damage`,
  using the same damage types as every other weapon. At 0 health the rocket is
  destroyed **without detonating**: no blast, no impulse. A PD shot that hits a
  ship first (nearer along its segment) hits that ship normally, so friendly
  fire still applies.
* `anti_projectile` shots (hitscan or ballistic, not beams) are swept against
  hostile rocket circles (the rocket's `radius`) as well as ships; the earliest
  hit wins under the same tie rules as section 2.
* PD is limited by magazine, reload, energy and turret `turn_rate` like any
  weapon; saturating it with a salvo (e.g. a six-rocket pod) is the intended
  counter.

### Visuals

* Ballistic: bright tracer/short streak, size from projectile radius.
* Hitscan/beam: brief beam from muzzle to hit point with a flash at impact.
* Rocket/torpedo: larger dot with exhaust particles; guided rockets show a
  distinct seeker flash when they acquire a target, and a small burst when shot
  down by PD.
* Impact debris/spall scaled by damage type and impulse.
* Optional camera shake only after the mechanics are stable.

## 3. Weapon mounts: hardpoints and turrets

### Mount data

Weapon mounts get a `mount_type` and an arc. Keep the existing kind/size/tag
fitting rules and add:

```ron
(
    id: "nose",
    offset: (28, 0),
    angle: 0.0,
    size: medium,
    kind: weapon,
    mount_type: hardpoint,   // hardpoint | turret
    arc: 0.10,               // half-angle in radians, centred on `angle`, hull-relative
    accepts: ["kinetic"],
)
```

Every weapon declares a tracking rate:

```ron
turn_rate: 1.8,                // rad/s; required and > 0
```

Rules:

* A weapon fits a mount when kind, size and tags match. `mount_type` does **not**
  limit fitting: any weapon that fits may use a hardpoint or a turret.
* `arc` is a **mount property**, authored per hull and centred on the mount's
  `angle`. `turn_rate` is a **weapon property**. Hulls author arcs explicitly in
  base content; defaults remain conservative for omitted explicit arcs.
* Defaults: `mount_type: hardpoint`, `arc: 0.10` (about 6° half-angle) for
  hardpoints and `arc: 2.1` (about 120° half-angle) for turrets.
* Every weapon slews inside its mount's arc at `turn_rate`. Hardpoints have a
  small arc, turrets a large one; mount type does not gate fitting.
* `turn_rate` is required and must be positive. There is no weapon-level
  `mounts` field.

### Aiming

The player still aims by pointing the ship at the mouse. Each weapon then
resolves its own aim from an **aim point** (the mouse point for the player; the
AI's target point for the AI):

* **Hardpoint:** direction is the mount axis (plus spread). Manual trigger fires
  regardless of the aim point. Autofire and AI fire only when the aim point is
  within the mount arc.
* **Turret:** has a current world angle that slews toward the aim point at
  `turn_rate`, clamped to the mount arc. It fires when its angle is within a
  small tolerance (0.05 rad) of the aim direction. If the player holds the
  trigger and the turret is not yet on target, it waits rather than firing off
  target.
* Turrets aim at the aim point without lead for the player; AI turrets use the
  existing pursuit lead calculation. Per-turret target selection is a later
  enhancement; the first pass uses the AI's current target for every weapon.
* The ship turn controller is unchanged. Turrets let a ship hold a target in
  arc while the hull manoeuvres; hardpoints reward nose-on attacks.

Weapon runtime state:

```text
current_angle, arc_ok, cooldown, burst_remaining, burst_timer,
rounds, reloads_left, reload_timer, disrupted_timer
```

### Combat input

Replace `FireRequest(bool)` with a group-aware command:

```text
trigger: bool
selected_groups: bitmask
autofire_groups: bitmask
alpha_strike: bool       // the F key, one-frame
```

Precedence per weapon, each tick:

1. `alpha_strike` fires every ready weapon in every group.
2. Otherwise a weapon fires if its group is in `selected_groups` and `trigger`
   is set.
3. Otherwise a weapon fires if its group is in `autofire_groups` **and** it has
   a valid autofire target (below).

If `selected_groups` is empty, `trigger` fires nothing. A ship spawns with group 1
selected and no autofire (AI: group 1, autofire on).

**Autofire priority.** Each weapon group has an **autofire priority** that
decides what its autofiring weapons shoot at. The priority is an ordered list of
steps; the weapon uses the first step that yields a target it can engage:

| Priority | Steps (in order) |
|---|---|
| `target` (default) | selected target, else nearest hostile ship in range |
| `nearest` | nearest hostile ship in range (ignores the selection) |
| `point_defence` | hostile rockets in range, closest to own ship; nothing else |
| `point_defence_then_target` | hostile rockets in range, else as `target` |

* A weapon can only use a step whose targets it can engage. An ordinary weapon
  cannot engage rockets, so for it the `point_defence` step yields no target
  (it holds fire under `point_defence`, and skips straight to the ship steps
  under `point_defence_then_target`). A PD weapon can engage both rockets and
  ships.
* Under `target`, a **selected target** that is out of range or arc makes the
  weapon hold fire; it does **not** fall back to the nearest ship.
* A hardpoint additionally requires the target inside the mount arc; a turret
  aims at it. No target means no fire.
* **Default priority.** A group has an *auto* priority unless the player sets
  one. Auto resolves to `point_defence` when **more than half** of the group's
  weapons are PD weapons, otherwise `target`. Auto re-resolves whenever the
  group's weapons change. An explicit choice is stored in the loadout (section
  5) and never re-resolves.
* Priorities apply to the autofire path only. Manual trigger and alpha strike
  aim at the aim point.
* Autofire, for both AI and player, also requires a **clear line**: it does not
  fire if a friendly ship's circle intersects the segment before the target.
  Manual triggers and alpha strike do not check, so friendly fire stays possible
  on purpose.

### Target selection

Each ship has at most one **selected target**, a hostile ship.

* **Player:** hover the cursor over a hostile ship and press `T` to select it.
  The hovered ship is the living hostile ship whose circle contains the cursor's
  world point (nearest centre if several). `T` over empty space, or over the
  already selected ship, clears the selection. (`R` is already the restart
  key.)
* The selection is cleared automatically when the target dies.
* **AI:** its current target is its selected target.
* The selected target is used by:
  * autofire weapons whose group priority has a `target` step (above), and
  * guided projectiles when they resolve their target (section 2).
* It is **not** used by hardpoints or turrets on manual trigger (those use the
  aim point, section 3), and not by groups on `nearest` or `point_defence`.
* With no selection, autofire weapons use the nearest hostile ship in range and
  guided projectiles use the nearest hostile ship in their seek cone; if there
  is none they behave unguided (section 2).
* HUD: a ring around the selected ship, with its structure, armour and shield
  state. The player can only select a ship currently visible on screen.

## 4. Weapon mechanics

### Firing modes

One burst mechanism covers every repeating pattern:

```ron
firing: (burst: 1, interval: 0.0, cooldown: 0.5)     // single shot
firing: (burst: 3, interval: 0.08, cooldown: 0.4)    // coilgun burst
firing: (burst: 6, interval: 0.15, cooldown: 4.0)    // rocket pod salvo
firing: (burst: 6, interval: 0.0, cooldown: 4.0)     // simultaneous salvo (spread)
```

* A burst of `burst` shots is fired `interval` apart. `interval: 0` fires them in
  the same tick with spread.
* `cooldown` starts when the **last shot of the burst** fires and must elapse
  before the next burst can begin.
* Each shot consumes one round (section 4, ammo) and one `energy.per_shot`
  payment if the weapon has one. If a shot cannot be paid, the **remaining
  burst is forfeited** and the cooldown starts.
* "Salvo" is just a burst with a larger count. There is no separate salvo mode
  and no "rapid" mode; a fast pulse laser is `burst: 1` with a short cooldown.
* Beam weapons ignore `firing` and use `kind: beam` (section 2).
* The existing flat `cooldown` field maps to `firing: (burst: 1, cooldown: X)`.

### Ammo and reload

One ammo block, no `kind`:

```ron
ammo: (
    capacity: 30,
    reload_time: 3.0,
    reload_amount: 30,    // rounds restored per reload; default = capacity
    max_reloads: 10,      // omit for unlimited
)
```

* A torpedo is `capacity: 1, reload_amount: 1, max_reloads: 3`.
* A reload starts automatically when `rounds == 0` and (`max_reloads` omitted or
  `reloads_left > 0`). It takes `reload_time`, then restores
  `min(reload_amount, capacity - rounds)` rounds and consumes one reload.
* A weapon cannot fire while reloading. An emptying magazine ends the burst
  immediately.
* Total rounds = `capacity + max_reloads * reload_amount` (unlimited when
  `max_reloads` is omitted). The refit comparison shows capacity, reload time,
  reload amount and total rounds.
* Omitted ammo block means unlimited rounds (lasers, beams).
* Validation: `capacity >= 1`, `reload_time > 0`,
  `1 <= reload_amount <= capacity`, and `burst <= capacity` (a burst that can
  never complete is rejected).

### Energy cost

```ron
energy: (
    per_shot: 4.0,       // projectile/pulse
    per_second: 0.0,     // beam
)
```

* Per-shot energy is paid in full before the shot; a weapon that cannot pay does
  not fire and shows "no charge". There is no partial charge.
* Beams draw `per_second`; their `dps` scales by the energy grant (section 6).

### Proposed weapon families

This is a starting set for a hard-ish science-fiction feel, not final balance.
All values are placeholders to establish roles and interactions.

| Weapon | Suggested mount | Firing | Ammo | Projectile | Type | Role |
|---|---|---|---|---|---|---|
| Spinal Mass Driver | hardpoint | single | capacity 1, reloads | fast heavy slug | kinetic | Nose-on armour killer; huge impulse, slow reload. |
| Coilgun Autocannon | hardpoint, turret | burst 3 | magazine | fast slug | kinetic | General-purpose sustained damage, low impulse per shot. |
| Pulse Laser | turret | single, short cooldown | none (energy) | hitscan | thermal | Shield pressure, good tracking, drains energy. |
| Beam Lance | hardpoint | beam | none (energy) | beam | thermal | Short-range armour cutter; high energy, narrow arc. |
| Plasma Projector | turret | burst | none (energy) | slow plasma bolt | thermal | Heavy close-range hit, slow projectile. |
| Rocket Pod | hardpoint | burst 6 | magazine, limited reloads | slow unguided rocket, small blast, low health | explosive | High impulse, armour breaker, limited ammo; saturates point defence. |
| Seeker Missile Rack | hardpoint, turret | burst 2 | magazine, limited reloads | guided rocket (short blind fire, fast turn), small blast | explosive | Tracks selected or nearest target; PD-vulnerable. |
| Torpedo Tube | hardpoint | single | capacity 1, few reloads | very slow guided torpedo (long blind fire, slow turn), large blast, high health | explosive | Anti-large-ship finisher; huge impulse, very limited rounds. |
| Point-Defence Turret | turret | rapid burst | magazine | fast small slug or short hitscan, `anti_projectile` | kinetic | Shoots down hostile rockets and torpedoes; groupable, manual or autofire. |
| Ion Disruptor | turret | burst | none (energy) | fast ion bolt | ion | Shield breaker; system disruption on shield collapse. |

Laser entries use the full-damage distance plus 5% falloff tail. Rocket and
torpedo entries use a fuel phase followed by a coasting phase. Ballistic entries
slow with drag and expire at their lifetime. All derive their nominal range from
those parameters.

Suggested progression:

* First combat slice: Coilgun, Pulse Laser, Rocket Pod, Torpedo (unguided).
* Then add Spinal Mass Driver, Beam Lance and Ion Disruptor.
* Then guidance (Seeker Missile Rack, guided Torpedo) and the Point-Defence
  Turret (milestone C2).

## 5. Weapon groups

Groups are loadout/runtime data, not content definitions.

Per fitting:

```ron
(mount: "nose", module: "base.module.coilgun", group: 1)
```

Per ship loadout, optional per-group settings:

```ron
group_settings: [
    // `autofire` and `priority` are group-level; omit either for the default.
    (group: 2, priority: point_defence, autofire: true),
]
```

`priority` is one of the autofire priorities in section 3 (`target`, `nearest`,
`point_defence`, `point_defence_then_target`). Omitted means **auto**: resolved
from the group's weapons (PD majority → `point_defence`, else `target`).

Defaults when a fitting omits `group`:

* Ordinary weapons: group 1.
* PD weapons: group 2. Group 2 is then PD-majority and resolves to
  `point_defence` automatically, so a ship with a coilgun and a PD turret needs
  no configuration.
* A fitting saved without a group takes this default when the fleet refit is
  built.

Autofire is a **group setting**, not a per-weapon setting:

* Player groups default to off; AI groups default to on.
* A group setting with `autofire` omitted uses the fitting's legacy
  `autofire` value when present, otherwise the player/AI default.
* The group setting is what the refit Fire Groups editor writes.

Rules:

* Up to 5 groups (1-5). Weapons only; other module kinds have no group.
* A group can contain any mix of weapons, including PD and ordinary weapons.
* Group assignment affects firing, not fitting.
* The AI uses the autofire path (section 3) for every weapon with its groups'
  priorities; richer group discipline is a later enhancement.
* PD weapons can be fired manually like any turret (aim point), and alpha strike
  fires every ready weapon **except** PD weapons.

Player controls (verified free: no `Digit*`, `KeyF`, `KeyX` or `KeyT` binding
exists in `alpha-game` today, and `KeyR` is the restart key; re-check at
implementation time):

| Input | Action |
|---|---|
| `1`-`5` | select only that group |
| `Shift`+`1`-`5` | add/remove that group from the selection |
| `Alt`+`1`-`5` | toggle autofire for that group |
| LMB / Space | trigger selected groups |
| `F` | alpha strike: fire all ready weapons in all groups |
| `X` | toggle shields on/off (section 7) |
| `T` | select/clear the hovered hostile ship as the target (section 3) |

Refit UI: **Fire Groups is a separate screen**, opened from the fleet panel. It
is a matrix, not a control inside the component picker:

* Rows are fitted weapon sockets/weapons; columns are groups 1-5. A checked cell
  at the intersection assigns that weapon to that group. Moving the check moves
  the weapon; it cannot be in two groups at once.
* Below the weapon rows, a group row contains one control cell per group:
  an `AUTOFIRE` toggle and a target-priority selector (`TARGET`, `NEAREST`,
  `POINT DEFENCE`, `PD THEN TARGET`). The selector cycles in place; the current
  value is shown in the cell.
* The component picker no longer contains group/autofire controls. Replacing a
  weapon keeps its existing group.
* Group assignment and group settings are loadout data. They survive module
  replacement and will be saved with presets.

**Presets (later):** a preset includes fittings, groups and group settings.
Every ship must have at least one valid preset; the loadout builder must reject
an empty preset set and fall back to the scenario/default preset only when no
preset exists. Presets belong to M7 and are listed here so group data is designed
as preset payload, not transient UI state.

## 6. Energy

Energy ties reactors, batteries, weapons, thrusters and shields together.

### Model

```text
EnergyState
  stored: f32
  capacity: f32        // sum of enabled battery capacity
  output: f32          // sum of enabled reactor output per second
  metered: bool        // false => all consumers are free
```

Content:

* `Reactor { output }`: continuous generation.
* `Battery { capacity }`: storage. A max charge/discharge rate can come later.
* Weapons use `energy.per_shot` or `energy.per_second`.
* Engines draw `energy_per_thrust` (default **0**) per unit of actual thrust, so
  existing engines are free until a mod opts in.
* Shields consume upkeep while active and extra while regenerating.

**Metered switch.** Energy is metered only if the ship has at least one enabled
reactor or battery. Legacy ships (none) are unmetered: every consumer is free
and nothing browns out. This keeps old content flying.

### Tick

1. `stored = min(capacity, stored + output * dt)`.
2. Collect **continuous** demand per class: thrusters, shields (upkeep +
   regen), beams.
3. `available = stored`. In priority order thrusters → shields → beams, each
   class is granted `min(demand, remaining)`; its **grant factor** is
   `granted / demand` (1 when demand is 0). Thrust, shield regen/upkeep and beam
   `dps` are scaled by the class's factor.
4. **Discrete** per-shot costs are paid from whatever remains, in ship weapon
   order. A shot that cannot be paid in full does not fire (no partial charge).
5. Subtract the total spent from `stored`; set `brownout` for the HUD if any
   class received a factor below 1.

A ship with reactor output 0 and an empty battery gets factor 0 for every class
that has a non-zero cost: engines with `energy_per_thrust > 0` stop, shields
lose upkeep, weapons cannot fire. That is intended and visible in the HUD.

The priority order is fixed in the first pass. Data-tunable priorities and a
power-allocation panel are out of scope.

Refit stats show:

* reactor output,
* battery capacity,
* sustained draw (continuous consumers at full use),
* burst/alpha draw (all per-shot costs at once),
* time to empty at sustained load.

## 7. Shields

Shields remain a single global pool per ship for now.

```text
ShieldState
  current, max
  regen
  recharge_delay
  state: Up | Overloaded | ManuallyDisabled | ChargingUp { timer }
  since_last_damage: f32
```

Damage flow, per hit:

1. If the shield is `Up`, damage is multiplied by the weapon type's
   `shield_damage` and subtracted from `current`.
2. If `current` reaches 0, the shield **breaches**. The breaking hit is
   **absorbed whole**: nothing bleeds into armour or structure. What it had left
   over, `overflow = (effective - current) × type.overflow_factor`, decides the
   lockout and the severity. Impulse is applied regardless of shields (physical
   impacts still shove).
3. On breach the state becomes `Overloaded` for `shield_overload_base +
   overflow × shield_overload_per_damage` seconds (at most `shield_overload_max`).
   No damage goes to modules. Instead every working module is knocked out for
   `severity × grid_dependence × shield_disruption_time` seconds (never more than
   `shield_disruption_time`), where `severity = overflow / shield capacity` and
   `grid_dependence` (0 to 1) says how much the module relies on the energy
   grid. A knocked-out module behaves as disabled for the duration but keeps its
   health, and the crew has nothing to repair.
4. While `Overloaded` the shield absorbs nothing, cannot be switched on and does
   not regenerate. When the lockout ends it is `Recharging`: still absorbing
   nothing, it refills at its `regen` rate (paying `regen_cost` under the
   brownout grants, with no `recharge_delay`) and comes back `Up` only once the
   pool holds `shield_restart_fraction` of its capacity (full by default). The
   next hit therefore never meets an empty shield and breaches it again at once.

Manual disable (`X`):

* While `ManuallyDisabled`, shields absorb nothing, stop upkeep, and regenerate
  at double rate with no `recharge_delay` and no energy cost for regen.
* The shield can be switched back on (`X`) at any charge. It then spends a
  short charge-up (`shield_chargeup_time` in the combat rules, default 0.5 s)
  in `ChargingUp`, absorbing nothing, before it is `Up`. There is no automatic
  re-enable. Timing the switch is the skill: off to dodge a collapse, back on
  before the next volley.
* Disabling before an overload is the intended defence against disruption
  (disruption only triggers on collapse while `Up`).
* The AI keeps shields on.

Shield energy: active shields draw upkeep, regeneration draws extra; both
follow the brownout grants in section 6. If energy is unavailable, regen stops
and `current` does not grow.

Shield HUD: second bar with current/max, overload refill, charge-up timer,
disabled state and
energy draw. A shield module at zero health sets shield max to 0 (section 1).

## 8. Refit screen changes

The general refit screen remains station-friendly and scenario-independent.

### Layer filter

Add a layer selector over the ship display:

* `ALL`
* `ARMOUR`
* `WEAPONS`
* `ENGINES`
* `SYSTEMS` (shield/reactor/battery/utility)

Effects:

* The active layer's sockets are bright and clickable; other layers are dimmed
  or hidden.
* Armour layer draws hull region polygons and armour health/value; armour mounts
  highlight their region.
* Weapons layer draws weapon arcs and mount type; turret arcs show the full
  tracking sector.
* Engines layer shows thrusters and their control channels.
* Systems layer shows reactors, batteries, shields and utility mounts.

The layer choice is refit UI state, not loadout data.

### Weapon arcs and groups

* When a weapon socket is selected, draw its arc as a wedge from the mount.
* Hardpoints show a narrow fixed arc; turrets show a wide tracking arc and
  `turn_rate`.
* Show group badges on sockets and a group assignment bar in the picker.
* Show `AUTOFIRE` state for the selected weapon.
* The right-hand panel lists group composition and aggregate ammo/energy draw.
* Weapons are never rejected for hardpoint/turret mount type; the picker only
  enforces mount kind, size and tags.

### Armour regions

* Select an armour region on the hull to see armour value, armour health and
  structure behind it.
* Armour modules show which region they reinforce and the before/after values.
* Region outlines are colour-coded by armour value.

### Stats and comparison

Extend the comparison table with:

* damage type,
* mount type and arc,
* tracking rate,
* firing pattern (burst, interval, cooldown),
* magazine/reload/total rounds,
* energy per shot/second,
* impulse,
* computed nominal range,
* shield/armour/structure multipliers,
* weapon group and autofire.

The top information section stays hull/ship lore plus general data, not scenario
data.

## 9. Data and migration

### Content additions

`DamageType`, `ArmourRegionDef`, `MountType`, `ProjectileDef`, `GuidanceDef`
(blind-fire and aiming stages), `FiringDef`,
`AmmoDef`, `EnergyDef`, `Reactor`/`Battery` module effects, shield fields,
`ModuleKind::Armor` region fields, and a global `combat` ruleset holding the
tuning constants: `impulse_gain`, `max_hit_delta_v`, `max_hit_spin`,
`collision_damage_scale`, `collision_min_impulse`, `beam_pulse_interval`, and
the damage-type table. The ruleset has defaults in code and can be overridden by
a mod file.

### Compatibility

* Everything new is additive with serde defaults:
  * absent armour regions: structure-only hull (identical to today),
  * absent `mount_type`: hardpoint with a conservative arc,
  * absent `firing`: single shot using the old `cooldown`,
  * absent `ammo`: unlimited,
  * absent energy block: free,
  * no reactor or battery: unmetered energy,
  * absent groups: group 1, autofire AI-only.
* `CONTENT_API_VERSION` and `MIN_CONTENT_API_VERSION` are **4**. API 4 removes
  the weapon-level `mounts` field and requires `turn_rate`; all repo content is
  updated to it.
* Document the new fields in `docs/MODDING.md`.
* Update base ships with explicit armour regions, arcs and mount types; update
  base weapons/loadouts with at least one example of every mechanic.

### Validator

Per field:

* unique region ids; convex, CCW, non-overlapping polygons; vertices within
  `1.25 × radius`,
* armour values non-negative, region health positive, `damage > 0` on weapons,
* `mount_type`/`arc` valid (`0 < arc <= π`),
* `turn_rate` present for turret-capable weapons and absent otherwise,
* ammo: `capacity >= 1`, `reload_time > 0`, `1 <= reload_amount <= capacity`,
* `firing`: `burst >= 1`, `interval >= 0`, `cooldown >= 0`, `burst <= ammo.capacity`
  when ammo is set,
* group in 1..=5,
* reactor/battery/energy values non-negative,
* shield values valid,
* projectile inputs valid (`speed`, `lifetime`, `drag`, `thrust`, laser distance),
* guidance: `blind_fire.time >= 0`, `turn_rate > 0`, `seek_range > 0`,
  `0 < seek_cone <= π`; `health > 0` when set.

Cross-checks:

* an armour module's mount `armor_region` exists on the hull,
* a weapon's projectile block is coherent: `thrust` only on rockets,
  `damage_distance` only on hitscan/beam, `blast` only meaningful with an
  explosive damage type, beams have `dps > 0`,
* a fitted weapon's module kind, size and tags match the mount; `mount_type` is not a fitting constraint,
* `guidance` and `health` only on `kind: rocket` projectiles; guidance requires
  `thrust` (steering needs fuel),
* `anti_projectile` only on ballistic or hitscan projectiles (not beam or
  rocket); it does not restrict which mount type the weapon can use,
* `group_settings` entries: group in 1..=5, unique per ship, `priority` one of
  the four values, and optional `autofire`.

### Performance budget

Per tick, every live projectile is swept against every ship circle:
`O(projectiles × ships)`. Design target: 40 ships and 500 live projectiles
(20 000 segment-circle tests per tick, trivial). Hit resolution adds one
point-in-polygon per hit. Milestone B adds a benchmark at that scale; if it
fails, add a uniform grid broad phase. No optimisation before the benchmark.

## 10. Suggested milestones

Each milestone has an exit criterion that can be checked in play or in tests.

### A1. Structure and armour regions ✅

* `Structure`, `ArmourRegionDef`, the resolver with a single kinetic damage
  type, impact point and region selection, stripping, death.
* Armour module region reinforcement.
* Migrate base ships to regions; HUD shows structure.
* Tests: region selection (inside, gap, none), penetration, stripping,
  death, reinforcement, collisions through the resolver.
* **Exit:** a player ship's nose can be stripped by focused fire and the ship
  then takes full penetration through that region.

### A2. Damage types and module damage ✅

* `DamageType` table in the `combat` ruleset; per-weapon type.
* Module damage from structure damage (extending 0019), disabled effects
  table, scenario reset of damage.
* Tests: matrix lookups, disabled-module effects, time-to-kill band.
* **Status:** shipped. Base hull and regional-armour health were retuned so one
  coilgun hardpoint kills the Kestrel in the target 25-40 s band, guarded by
  `kestrel_coilgun_time_to_kill_stays_in_band`.
* **Exit:** the tuning target in section 1 is met for the Kestrel and a test
  guards it. ✅

### B. Weapon mounts and projectiles ✅

* `mount_type`, arcs, turret tracking and optional weapon `turn_rate`.
* Hitscan, beams, ballistic and rocket projectiles; friendly fire, earliest
  hit, deterministic ordering.
* Computed nominal range, drag/expiry, laser falloff, rocket fuel/coast.
* Impulse transfer through `apply_impulse`, blasts, hit visuals.
* Performance benchmark (section 9).
* Tests: tracking/arc, hitscan, beam pulses, friendly fire, tie ordering,
  range computation, laser falloff, rocket fuel cutoff, impulse caps.
* **Exit:** a hardpoint coilgun and a turret pulse laser are fitted to a
  base ship and both hit a moving target in play; friendly fire verified in a
  test scenario; benchmark within budget.

### C. Ammo, modes and groups ✅

* Burst (single/burst/salvo), magazines, reloads, the autofire target and
  clear-line rule.
* Target selection (`T`, hover pick, HUD ring) feeding autofire.
* Autofire priorities `target` and `nearest`, `group_settings` in the loadout,
  the refit priority selector (the PD options appear in C2).
* Group-aware fire requests, player selection/autofire, HUD group strip.
* Refit group assignment.
* Tests: burst accounting and forfeiture, reload timing, group masks, input
  precedence, clear-line rule, target pick and clear (including target death),
  autofire holding fire on an out-of-arc selected target.
* **Exit:** a player fires groups independently, autofire works without a mouse
  target, `T` retargets autofire onto a chosen ship, and an empty magazine
  reloads on schedule.

### C2. Guided projectiles and point defence ✅

* Rocket `health`, blind-fire and aiming stages, target resolution (selected,
  then nearest in cone, then none), heading steering limited by fuel.
* Point-defence targeting (closest hostile rocket to own ship), `anti_projectile`
  shots swept against rockets, destruction without detonation.
* Autofire priorities `point_defence` and `point_defence_then_target`, the
  PD-majority auto rule, PD default group (2) and autofire-on default.
* `projectile_damage` in the damage-type table.
* Refit and comparison rows for `seek_range`, `turn_rate`, blind time, health,
  and the PD priority options.
* Tests: stage timing, target resolution order, no re-acquire after target
  death, unguided fallback in empty space, no steering without fuel, PD target
  choice and tie order, `projectile_damage` by type, PD kill without blast, PD
  shot blocked by a nearer ship, auto priority resolves to PD at 2 of 3 weapons
  but not 1 of 2, explicit priority survives a weapon change, ordinary weapon
  holds fire under `point_defence`, alpha strike skips PD weapons.
* **Status:** shipped. Both ballistic and hitscan anti-projectile shots sweep
  hostile rockets; hitscan PD damages rocket health through
  `projectile_damage`.
* **Exit:** a Seeker Missile launched at the selected ship curves onto it, the
  same missile fired into empty space flies straight, a PD turret in an
  auto-priority group kills a torpedo but not a coilgun slug, and the player can
  change that group's priority in refit.

### D. Energy and shields ✅

* Reactor/battery modules, energy pool, metered switch, brownout grants.
* Shield pool, overload/cooldown, bleed, manual disable, system disruption.
* Energy/shield HUD and refit stats.
* Tests: energy budget and priority, unmetered legacy ship, overload,
  bleed-through, disruption determinism, manual-disable regen.
* **Exit:** a ship with an empty battery cannot fire energy weapons; a shield
  collapse disrupts modules, and disabling first avoids it. ✅ Covered by the
  `energy`/`shield` unit tests, the weapon energy-gating test and the disruption
  determinism test.

### E. Refit UI pass ✅

* Layer filter, armour region overlay, weapon arcs, and the separate Fire
  Groups matrix.
* Extended comparison and stats (including computed range).
* No scenario-specific text.
* **Exit:** every new field in sections 1-7 is visible in the refit screen. ✅
  Layer buttons, armour overlays, weapon arcs, group pips, mount-type reasons,
  damage profiles, projectile/guidance/ammo/energy fields and group summaries
  are all shown.

### F. Content and balance 🚧

* Ship the remaining weapon families; update AI fire discipline.
* Tune armour/damage matrices against real fights.
* Add scenarios that exercise armour regions, hardpoints, turrets, shields,
  energy and friendly fire.
* **Status:** base content now ships the Spinal Mass Driver, Plasma Projector,
  Ion Disruptor, Torpedo Tube and Point Defence Laser alongside the existing
  families. AI range-keeping uses fitted weapons, hull/armour health was
  retuned, and `storm_duel`/`torpedo_run` exercise shields, ion, torpedoes and
  PD. Remaining: playtest each scenario for win/loss viability and do the final
  matrix pass.
* **Exit:** each scenario is winnable and loseable and each mechanic changes
  the outcome of at least one scenario.

## 11. AI behaviour

* AI ships use the same weapon resolution as the player (section 3) with
  their current target as the aim point. All weapons autofire (clear-line rule
  included), so AI never shoots through its own wingman on purpose.
* AI range-keeping uses the **DPS-weighted mean** of the nominal ranges of its
  fitted weapons instead of a hand-set range.
* AI turrets can engage targets outside the hull's firing direction; the AI
  hull still aims at the target.
* AI does not toggle shields and does not use alpha strike.
* The AI's selected target is its current target, so its autofire weapons and
  guided missiles follow it. AI groups use their auto priority (PD-majority
  groups engage rockets), which can be overridden in the AI ship's loadout.
* Per-weapon target selection, weapon-class priorities and group discipline are
  later work.
* **Implementation status:** AI uses the same autofire, clear-line, selected-target
  and group-priority path as the player. At spawn, its `AiParams` engagement
  range and standoff are derived from the DPS-weighted mean nominal range of its
  fitted weapons.

## 12. Open questions

These remain genuinely open and should be settled during implementation:

* Proportional navigation instead of lead pursuit for guided projectiles
  (proposed: lead pursuit first).
* Whether PD should also be able to engage mines or fighters later (out of
  scope: PD targets rockets and torpedoes only).
* Changing a group's autofire priority during combat (proposed: refit only for
  now; a cycle key can come later).
* Heat and detailed power allocation (out of scope; keep data fields open).
* Always-on friendly fire versus a scenario/mod setting (proposed: always on,
  toggle later if needed).
* Whether player turrets should lead targets (proposed: no, aim at the mouse
  point).
* Persistent damage and repair (belongs to the overworld layer, M7).

Decided in this plan, with the reason:

* Armour value is fixed until stripped (simplest, testable).
* Shield collapse bleeds overflow (a heavy hit is not erased by a near-empty
  shield).
* Mount type affects aiming only (fixed hardpoint vs tracking turret); it never
  limits which weapon can be fitted.
* Polygon regions, convex and non-overlapping (exact tests, authoring detail).
* Five groups with number keys, `Shift` to multi-select and `Alt` for autofire.
* Autofire and priority are group-level settings; group assignment and settings
  are preset payload.
* The Fire Groups editor is a separate matrix screen, not part of the component
  picker.
* Ballistic and hitscan point defence both intercept rockets; beams and
  ordinary weapons do not.

## 13. Implementation slice status

The first vertical slice has shipped through E, with F content in place:

1. **A1 + part of A2:** Kestrel has three armour regions, structure and the
   regional resolver. ✅
2. **B:** coilgun hardpoint and turret pulse laser, friendly fire, impulse,
   projectile flight models, beams and blasts. ✅
3. **C:** group-aware fire, burst coilgun, magazines/reloads, target selection,
   autofire and the Fire Groups matrix. ✅
4. **C2:** seeker missiles, ballistic and hitscan point defence. ✅
5. **D:** reactor/battery, energy pool, shields, HUD and refit energy stats. ✅
6. **E:** layer filter, arcs, armour overlays and extended refit comparison. ✅
7. **F:** remaining weapon families, AI range discipline, retuned health, TTK
   guard and mechanic scenarios. 🚧 (scenario playtest tuning pending)

Remaining before the slice is considered fully complete: playtest every
scenario for winnable/loseable outcomes and finish the final balance pass.
