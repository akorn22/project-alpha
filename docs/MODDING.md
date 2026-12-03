# Modding

Project Alpha is data-driven: ships, weapons, modules, factions and scenarios
are files in a mod directory. No recompilation is needed, and `F5` reloads all
mods while the game is running. The game currently targets Linux; mod content
itself is platform-independent.

## Quick start

1. Copy `crates/alpha-game/assets/mods/example` to a new directory under
   `crates/alpha-game/assets/mods/`.
2. Change the manifest `id` (e.g. `mymod`) and every definition ID prefix
   (e.g. `mymod.ship.falcon`).
3. Press `F5` in game, or validate without launching:

```sh
cargo run -p alpha-content --bin alpha-validate -- crates/alpha-game/assets/mods
```

Errors are also printed in the boot screen and the log. They always name the
file and the definition they belong to.

Point `ALPHA_MODS` at a different directory to develop a mod outside the
repository:

```sh
ALPHA_MODS=$HOME/my-mods cargo run -p alpha-game
```

## Directory layout

```text
assets/mods/
├── base/                    a mod package
│   ├── mod.ron              manifest (required)
│   ├── ships/*.ron          one definition per file
│   ├── weapons/*.ron
│   ├── modules/*.ron
│   ├── factions/*.ron
│   ├── goods/*.ron          campaign: tradable goods
│   ├── stations/*.ron       campaign: station archetypes
│   ├── systems/*.ron        campaign: system generation parameters
│   ├── fleets/*.ron         campaign: NPC fleet templates
│   ├── hazards/*.ron        campaign: map hazards (a star's corona)
│   └── scenarios/*.ron
└── example/                 another package, depends on base
```

* Every `.ron` below a mod root is parsed, whatever the subdirectory names.
* `mod.ron` is the manifest and is not parsed as content.
* Files and directories starting with `_` are skipped. Use `_wip.ron` to park
  work without deleting it.
* One file contains exactly one definition.

## Manifest

```ron
(
    id: "mymod",
    name: "My Mod",
    description: "What it changes.",
    version: "0.1.0",
    api_version: 4,
    authors: ["you"],
    depends_on: ["base"],     // hard requirement: load before this mod
    load_after: [],           // soft ordering if the mod is present
    enabled: true,
)
```

| Field | Required | Meaning |
|---|---|---|
| `id` | yes | lowercase, dot-separated; becomes the ID prefix for your content |
| `name` | yes | shown in logs and (later) the mod menu |
| `version` | recommended | free-form, shown in logs |
| `api_version` | recommended | content API you wrote against; see below |
| `depends_on` | no | mods that must be installed and enabled |
| `load_after` | no | order after these mods if present |
| `enabled` | no | default `true`; disabled mods are skipped |

Load order is a deterministic topological sort over `depends_on` and
`load_after`, then by mod ID. The later mod wins when two define the same ID,
which is reported as an override warning. Use that for patches:

```ron
// mymod/weapons/better_pulse.ron
(
    kind: "weapon",
    id: "base.weapon.pulse_laser",   // intentionally reusing a base ID
    name: "Pulse Laser Mk2",
    damage: 8.0,
    cooldown: 0.12,
    projectile_speed: 780.0,
)
```

## IDs

* Format: lowercase ASCII letters, digits, `.`, `_`, `-`; dot-separated
  segments; at most 96 characters.
* Prefix every definition with your mod ID: `mymod.ship.falcon`, not
  `falcon`. The loader warns when an ID is not prefixed.
* IDs are stable API: saves, scenarios and other mods refer to them. Renaming
  one is a breaking change.

## Content API version

`CONTENT_API_VERSION` in `alpha-content` is bumped when a data change would
break existing files (removed/renamed fields, changed units). Additive fields
with defaults do not bump it. `MIN_CONTENT_API_VERSION` is raised when an old
data shape is no longer understood; the game rejects both too-new and too-old
mods with an explanation.

Current version: **4** (minimum **4**). Version 4 removes the weapon-level
`mounts` field, makes `turn_rate` required, and keeps mount type as an aiming
property rather than a fitting constraint. All content shipped in this repo is
on API 4.

## Definition reference

All files are RON structs. Unknown fields are errors, so typos do not silently
do nothing. Enums accept bare lowercase identifiers (`kind: weapon`) or quoted
strings.

### Ship

```ron
(
    kind: "ship",
    id: "mymod.ship.falcon",
    name: "Falcon",
    description: "Optional text.",
    class: interceptor,          // interceptor | fighter | corvette | frigate | cruiser | battleship
    hull: 120.0,                 // hull points before armour modules
    mass: 24.0,                  // hull mass; modules add their own
    length: 56.0,                // hull length (camera framing, inertia)
    width: 40.0,                 // hull width (inertia estimate)
    // The armour regions are the hull: its drawn shape and its collision
    // shape. Every mount must sit inside one or on its border.
    armor_regions: [
        (id: "nose", polygon: [(4.0, -16.0), (22.0, -16.0), (30.0, 0.0),
                               (22.0, 16.0), (4.0, 16.0)],
         armor: 6.0, health: 50.0),
        (id: "core", polygon: [(-12.0, -20.0), (4.0, -20.0),
                               (4.0, 20.0), (-12.0, 20.0)],
         armor: 8.0, health: 70.0),
        (id: "rear", polygon: [(-26.0, -8.0), (-12.0, -14.0),
                               (-12.0, 14.0), (-26.0, 8.0)],
         armor: 5.0, health: 40.0),
    ],
    handling: (
        linear_drag: 0.30,       // 1/s; low = long coasting
        angular_drag: 0.50,      // 1/s; low = lots of rotational inertia
        boost_multiplier: 1.55,  // main-engine thrust while boosting
        inertia_multiplier: 1.0, // > 1 makes the same hull feel heavier
    ),
    mounts: [
        // Thruster slots: position and angle define the force and its torque.
        // Any thruster module fits; the flight model works out what each one
        // is used for from where it sits and which way it points.
        (id: "main_left", offset: (-24.0, 5.0), angle: 0.0,
         size: medium, kind: thruster),
        (id: "main_right", offset: (-24.0, -5.0), angle: 0.0,
         size: medium, kind: thruster),
        (id: "turn_left", offset: (22.0, -15.0), angle: 1.5708,
         size: small, kind: thruster),
        (id: "turn_right", offset: (22.0, 15.0), angle: -1.5708,
         size: small, kind: thruster),
        (id: "strafe_left", offset: (0.0, -19.0), angle: 1.5708,
         size: small, kind: thruster),
        (id: "strafe_right", offset: (0.0, 19.0), angle: -1.5708,
         size: small, kind: thruster),
        (id: "retro_left", offset: (26.0, 6.0), angle: 3.14159,
         size: small, kind: thruster),
        (id: "retro_right", offset: (26.0, -6.0), angle: 3.14159,
         size: small, kind: thruster),
        // Weapons: a size, and a class (omit it for a universal slot).
        (id: "nose", offset: (28.0, 0.0), size: small, kind: weapon),
        (id: "left_wing", offset: (8.0, 16.0), size: small, kind: weapon,
         weapon_class: Some(energy), mount_type: turret, arc: 2.1),
        // Internal systems: shield, reactor, battery and support modules.
        (id: "system_1", offset: (-12.0, 8.0), size: small, kind: system),
        // One armour mount per region, so every region can be plated.
        (id: "plating", offset: (0.0, 0.0), size: small, kind: armor,
         armor_region: "core"),
        (id: "plating_nose", offset: (15.0, 0.0), size: small, kind: armor,
         armor_region: "nose"),
        (id: "plating_rear", offset: (-19.0, 0.0), size: small, kind: armor,
         armor_region: "rear"),
    ],
    sprite: "sprites/falcon.png", // optional, reserved: not rendered yet
)
```

**Hull shape.** The armour regions are the hull: they are drawn as the ship,
shots hit where they enter a region, and ships collide where their regions
overlap. Together they should trace the whole ship. Each region is a convex
polygon listed counter-clockwise (3–8 vertices); regions may touch but not
overlap. Every mount must lie inside a region or on its border; the validator
reports any that does not. A hull with no regions is a triangle of `length` ×
`width` for drawing and collision.

Coordinates: +X is forward, +Y is up (Bevy 2D convention). `offset` is relative
to the hull centre, in world units. For weapons, `angle` is added to the hull
heading when firing. For engines, `angle` is the direction of the thrust force
in hull-local space (`0` = forward, `3.14159` = backwards, `1.5708` = left).

**Exhaust points opposite the thrust force.** A left-strafe thruster therefore
belongs on the *right* side of the hull pushing left (exhaust exits right,
outward); the turn thrusters and strafe pairs in the base hulls are mirrored for
this reason. Putting them on the wrong side works physically but fires the plume
through the hull, which looks wrong.

**How the flight model uses this.** Each fitted thruster module becomes a
thruster at its mount position, pointing along the mount angle, with the thrust
from the module. Main drives are usually a mirrored pair: losing one therefore
halves thrust and creates yaw (sometimes a spin). Place them symmetrically unless
you deliberately want an unstable hull. Every tick the ship sums all forces (`F = m·a`) and all moments
(`τ = r × F`, `α = τ / I`). So:

* two symmetric main drives accelerate without yaw;
* losing one main drive produces yaw and half thrust;
* moving turn thrusters further from the centre turns faster;
* mass and inertia come from the hull plus every fitted module, so a heavily
  armoured ship handles worse.

There is no hard speed cap. Drag balances thrust, giving each ship a terminal
speed; boost raises main thrust temporarily.

**Scale conventions.** Small hulls are 50–80 units long, and `width` defaults
to `0.64 × length` if omitted. Main drives
are in the thousands of force units (base `thruster` is 1800), attitude jets
for turning around 28 to 70, light thrusters 700. Don't tune these in isolation: mass and inertia
scale everything, and `inertia_multiplier` is the per-hull feel knob.

### Weapon

```ron
(
    kind: "weapon",
    id: "mymod.weapon.repeater",
    name: "Repeater",
    damage: 8.0,
    damage_type: thermal,        // kinetic | thermal | explosive | ion
    class: energy,               // required: ballistic | energy | missile
    turn_rate: 2.5,              // required: slew rate inside the mount arc
    cooldown: 0.22,              // seconds between shots
    projectile_speed: 600.0,
    spread: 0.012,               // random cone half-angle, radians
    projectile_lifetime: 2.4,    // seconds
    projectile_radius: 4.0,
    energy: (per_shot: 2.5, per_second: 0.0), // per_second is for beams
    // Optional nested projectile block. If omitted, a ballistic projectile is
    // built from speed/lifetime/radius above.
    projectile: (
        kind: hitscan,            // ballistic | hitscan | rocket | beam
        damage_distance: 600.0,   // full damage out to here
        falloff_fraction: 0.05,   // laser falloff tail
        // rocket fields: thrust: (accel: 80.0, fuel_time: 2.5),
        //                blast_radius: 60.0, health: 8.0,
        //                guidance: (blind_fire: (time: 0.6),
        //                           aiming: (turn_rate: 2.5, seek_range: 600.0, seek_cone: 0.6)),
        //                anti_projectile: true,
    ),
    // beam_dps: 45.0,            // required for kind: beam
    firing: (burst: 3, interval: 0.08, cooldown: 0.40), // optional
    ammo: (capacity: 30, reload_time: 3.0, reload_amount: 30, max_reloads: 10), // optional
)
```
A weapon has a `class: ballistic | energy | missile` (required). Weapon fitting
is limited by the slot's **size and class**, not by whether the mount is a
hardpoint or turret (see "Fitting" below).
`mount_type` is a mount property (`hardpoint`, `turret`, `fixed` or
`broadside`); `arc` is the mount's half-angle in radians. Defaults by type:

| `mount_type` | `arc` | `tracking_mult` | `damage_mult` |
|---|---|---|---|
| `hardpoint` | 0.10 (about 6°) | 1.0 | 1.0 |
| `turret` | 2.1 (about 120°) | 1.0 | 1.0 |
| `fixed` | 0.01 | 1.0 | 1.1 |
| `broadside` | 0.9 (about 52°) | 0.6 | 1.0 |

`tracking_mult` multiplies the weapon's slew rate and `damage_mult` its
damage (beams too); both can be set per mount. `blind: [(from, to), …]` lists
hull-relative sectors (radians, counter-clockwise from `from`) the mount cannot
aim into, such as a dorsal turret's view through its own hull. Every weapon has a required `turn_rate > 0` and slews inside its
mount's arc; a hardpoint simply has a much smaller arc than a turret. It is
required and must be positive. There is no weapon-level `mounts` field. The
projectile `kind` controls range:
ballistic shots slow with drag and expire, rockets thrust for `fuel_time` then
coast, and hitscan/beam weapons use `damage_distance` plus the falloff tail.
Beam weapons use `beam_dps` and apply damage in pulses at the combat ruleset's
`beam_pulse_interval`; their projectile block still supplies the range and
falloff. Rockets can carry `health` (for point defence), `blast_radius` and
optional `guidance`; guided rockets need `thrust` and acquire their target after
`blind_fire.time`. `anti_projectile: true` marks a point-defence projectile that
can intercept hostile rockets. `penetration` (default 1.0) multiplies a direct
hit's damage when it meets armour, so an armour-piercing slug uses more than 1;
`blast_penetration` (default 0.5) does the same for the blast, since fragments
tear plating open but penetrate poorly. Neither changes the damage dealt to the
plating itself.
`firing.burst` shots fire at `interval` spacing; `cooldown` starts after the
last shot. `ammo` adds a magazine and automatic reloads. `reload_amount` defaults
to `capacity`; omit `max_reloads` for unlimited reloads. A weapon with no ammo
block has unlimited rounds.

**Mining.** Every weapon damages asteroids. `mining_efficiency` (0 to 1, default
0) is the share of a rock's ore that survives the weapon: a cutting beam keeps
most of it, a cannon leaves dust. A rock hit by several weapons yields the
damage-weighted mean of their efficiencies. A scenario can also set
`asteroids: Some((count: 30, radius: [22.0, 60.0], flow: [-20.0, 0.0]))` for a
drifting field, and a mining run from the campaign uses the `mining` combat rules
below.

### Combat rules

The global combat tuning lives in one `combat` definition. The lowest ID is
used, so a mod overrides `base.combat.default` by reusing that ID.

```ron
(
    kind: "combat",
    id: "mymod.combat.default",
    name: "My Combat Rules",
    damage_types: (
        kinetic: (
            armor_resistance: 1.0,
            armor_damage: 0.8,
            structure_damage: 1.75,
            shield_damage: 0.5,
            impulse: 1.0,
            module_damage: 1.0,
            projectile_damage: 1.0,
            hull_share: 0.65,       // of what gets through armour: hull vs modules
            spread: 1.0,            // multiplier on the module spread radius
            overflow_factor: 1.0,   // how much a shield breach by this type counts
        ),
        // thermal / explosive / ion have the same shape
    ),
)
```

Omitted fields keep the code defaults. The other fields, with their defaults:

| Field | Default | Effect |
|---|---|---|
| `impulse_gain` | 1.0 | scales the shove projectiles give, and the recoil the firing ship feels |
| `max_hit_delta_v` | 60 | largest change in speed one hit may cause (u/s) |
| `max_hit_spin` | 2.0 | largest change in angular speed one hit, recoil or ship collision may cause (rad/s) |
| `max_hit_spin_share` | 0.3 | largest change in angular speed one hit or recoil may cause, as a share of the ship's own turn rate; the lower of this and `max_hit_spin` applies |
| `beam_pulse_interval` | 0.1 | seconds between beam damage pulses |
| `shield_chargeup_time` | 0.5 | seconds from switching a shield on until it absorbs |
| `shield_overload_base` | 3.0 | seconds a shield stays locked out after a breach, before any overflow is added |
| `shield_overload_per_damage` | 0.05 | extra lockout seconds per point of overflow (damage beyond what the shield still held, times the type's `overflow_factor`) |
| `shield_overload_max` | 12.0 | longest lockout one breach can cause |
| `shield_restart_fraction` | 1.0 | share of its capacity a breached shield must recharge, after the lockout, before it comes back up (full by default, so the next hit never meets an empty shield) |
| `shield_disruption_time` | 6.0 | seconds a breach takes out a module that depends completely on the energy grid; the breach's severity (overflow / shield capacity) and each module's `grid_dependence` scale it down |
| `module_min_exposure` | 0.4 | share of internal damage that reaches modules behind an intact armour region; rises to 1 as the region wears down |
| `stripped_armor_floor` | 0.08 | share of its armour value a stripped region keeps, so heavy plating still turns some damage |
| `armor_size_ref` / `armor_size_exponent` | 15 / 1.5 | armour damage is scaled by `(hit damage / armor_size_ref) ^ armor_size_exponent`, so large single hits tear plating open and small ones, beam pulses included, barely scratch it |
| `armor_size_min` / `armor_size_max` | 0.1 / 4.0 | bounds of that factor |
| `armor_depth_loss` / `armor_max_layers` | 0.15 / 3 | a shot crosses the armour regions along its path; what gets through one loses this share and meets the next, up to this many regions, so enclosed regions are only reached by shots that get through the outer ones |
| `module_spread_radius` | 0.4 | radius over which internal damage spreads over modules, as a share of the hull radius (times the type's `spread`) |
| `module_repair_rate` | 0.05 | share of a module's max health the crew repairs per second |
| `module_online_fraction` | 0.5 | share of max health at which a disabled module comes back online |
| `collision_damage_scale` / `collision_min_impulse` | 0.013 / 1550 | collision damage per unit of impulse above the minimum; both ships take it at the contact point. Two Kestrels meeting head on start taking damage at about 40 u/s closing speed; heavier ships hit harder |
| `mining` | see below | a campaign mining run's setup and its rocks (placeholders), all optional: `days_per_second` 1/24 (game days per second of a run), `arena` [3600, 2400], `rocks` 40 (at richness 1), `rock_radius` [22, 60], `flow` [-20, 0] (the stream rocks drift in), `health_per_area` 0.05, `ore_per_area` 0.01, `chunk_area` 450 (a rock this small drops its ore instead of breaking), `big_area` 6000 (from here up a rock only loses small splinters), `break_share` [0.12, 0.5], `scatter_speed` 25, `rock_density` 0.05 (mass for collisions), `pull_speed` 140 and `pull_ease` 4 (how a salvage rig draws ore in) |
| `encounter` | see below | campaign encounter rules (placeholders), all optional: `flee_base` 0.6 (chance to get away when the fleeing side's slowest ship is as fast as the pursuer's fastest, scaled by that ratio), `flee_range` [0.1, 0.9] (bounds of that chance), `flee_fatigue_penalty` 0.1 (taken off per fatigue level), `fatigue_malus` 0.08 (share of thrust, weapon recharge and shield regeneration lost per fatigue level), `fatigue_floor` 0.5 (the least that is left), `fatigue_decay_per_day` 0.5, `stun_days` 0.15 (game days the pursuer cannot move after the other side got away) |

### Module

```ron
(
    kind: "module",
    id: "mymod.module.repeater",
    name: "Repeater",
    size: small,
    mass: 1.2,
    health: 25.0,                // structural hit points
    tags: ["laser", "energy"],   // free metadata, not used for fitting
    short_name: "Heavy Pulse",    // optional: shown where space is tight (the weapon panel)
    effect: ( type: "weapon", weapon: "mymod.weapon.repeater" ),
)
```

Every fitted module is an independent system with its own health. What gets
through armour is split by the damage type's `hull_share` into hull damage and
internal damage. Internal damage is spread over the working modules around the
impact, the nearest taking the most, and is reduced while the struck armour
region is intact. At zero health a module is **disabled** until the crew
repairs it (armour plating is never repaired in combat, and is never a target
of internal damage). A shield breach adds no damage; it only knocks out modules
for a while, in proportion to the optional `grid_dependence` of each (0 to 1,
default by kind: beams 1.0, other energy weapons 0.8, kinetic weapons and
launchers 0.3, engines 0.5 or 0.2 without an energy cost, utility 0.5, shields
0.2, reactors, batteries and plating 0):

* weapon modules stop firing,
* engine modules stop producing thrust (their thruster is disabled),
* armour modules lose their region bonuses; region health is clamped to the new
  maximum,
* shield modules lose their capacity/regen/upkeep contribution (a ship with no
  shield capacity left has its shield offline),
* reactor modules lose their output and battery modules lose their capacity
  (stored energy is clamped).

A thruster module:

```ron
(
    kind: "module",
    id: "mymod.module.thruster",
    name: "Thruster",
    size: medium,
    mass: 5.0,
    health: 50.0,
    effect: (
        type: "thruster",
        thrust: 1800.0,
        energy_per_thrust: 0.0015, // default 0: free to run
    ),
)
```

Every fitted thruster is also visualized automatically as a nozzle with a
plume scaled by the current input; there is no sprite to author for this yet.

**Thrusters are generic.** A thruster slot has a position and an angle, and
nothing else decides what the thruster is for. The flight model (see
`alpha-sim/src/thrust.rs`) works out, for each pilot input (forward, brake,
strafe left/right, turn left/right), which thrusters should fire and how hard,
so that the ship moves that way and nowhere else where its thrusters allow:
opposing thrusters at the bow and stern form a couple that turns the ship
without pushing it sideways, symmetric main drives cancel each other's yaw,
and a lone thruster at the bow turns the ship crookedly. A thruster takes
part in an input when it pushes mostly that way (a lateral thruster at the
bow counts as a turn thruster; one near the centre line as a strafe thruster).
When a thruster is lost, the remaining ones are reallocated. Place thrusters
where you want the handling you expect, and fit smaller modules in slots that
should be gentle (the base game's RCS jets for turning).

`tags` on modules are free metadata (for example for AI loadouts); they have
no effect on fitting.

`effect` variants:

| Effect | Fields | Applied today |
|---|---|---|
| `weapon` | `weapon` | yes, fires if the module is operational |
| `armor` | `region`, `armor_bonus`, `health_bonus`, `structure_bonus` | yes; reinforces the armour region of the mount it is fitted to (see below), and/or adds structure. |
| `thruster` | `thrust`, `energy_per_thrust` | yes, becomes a thruster and optionally draws energy |
| `shield` | `capacity`, `regen`, `upkeep`, `regen_cost`, `recharge_delay` | yes, a global shield pool with overload and manual disable |
| `reactor` | `power` | yes, continuous energy output |
| `battery` | `capacity` | yes, energy storage |
| `utility` | `effect` (a tagged effect, see below) | yes, while the module works |

**Utility effects.** `effect: (type: "utility", effect: (type: "<name>", …))`.
They count only while the module is operational and not disrupted.

| Effect | Fields | What it does |
|---|---|---|
| `crew_quarters` | `repair_mult` | Multiplies the crew's module repair rate. |
| `nanite_plating` | `armour_per_s` | Regenerates every armour region that is not stripped; a stripped region stays stripped. |
| `surge_protector` | `timeout_mult` | Multiplies shield-breach disruption times (below 1 shortens them). |
| `shield_booster` | `capacity`, `regen` | Adds shield capacity and regeneration; needs a ship with a shield module. |

| `targeting_computer` | `tracking_mult`, `spread_mult` | Multiplies weapon slew speed and shot spread of the ship. |
| `sensor_array` | `seek_range_mult` | Multiplies the seek range of guided missiles the ship launches. |
| `ecm_suite` | `radius`, `turn_penalty`, `lock_break` | Hostile guided missiles within `radius` lose `turn_penalty` of their turn rate and have a `lock_break` chance per second (default 0) of losing their lock for good. The strongest suite counts. |

| `gyro_stabiliser` | `hit_spin_mult`, `turn_mult` | Scales the spin enemy projectiles add, and the thrust of turn thrusters. |
| `afterburner` | `boost_bonus` | Added to the boost multiplier of the drive. |
| `inertial_dampers` | `angular_drag_add` | Added to angular drag: spin stops sooner, top turn rate drops. |
| `cargo` | `capacity` | Adds cargo volume to the ship. |
| `salvage` | `bonus` (0 to under 1), `pull_range` | `bonus` raises what wreckage gives back; rigs across a fleet combine as `1 - product(1 - bonus)`. `pull_range` draws free ore chunks towards the ship in a mining run, and a ship's rigs add their ranges. One of the two must be above 0. |
| `hazard_protection` | `hazard` (optional ID), `reduction` (above 0, up to 1) | Cuts a map hazard's effect on this ship by `reduction`; no `hazard` covers every hazard. Several stack as `(1 - a) * (1 - b)`. A reduction of 1 is immunity. |

Several modules of one kind multiply (or add, for `nanite_plating`).

**Armour plating.** An armour mount names the region it covers with
`armor_region`. A plating module without a `region` reinforces whichever region
its mount covers, so the same plate can go on the nose or the stern. A module
that sets `region` is restricted to mounts on that region. A plate in a mount
without a region (or with only `structure_bonus`) is a structure brace. The base
game ships `light_plating` (small: +3 armour, +135 hp), `composite_plating`
(small: +6 armour, +60 hp, heavier) and `heavy_plating` (medium: +5 armour,
+300 hp, much heavier).

### Hazard

A belt holds one ore, drawn from the `belt_ores` weighted list of `system_gen`
(raw goods only), and a richness from `belt_richness`: the density of the rocks
in a mining run, so a richer belt fills a hold faster. Belts do not run out.

A danger in a region of a star system (`hazards/*.ron`, `kind: "hazard"`):
`name`, `description`, `avoid` (routing steers round it) and an `effect`:
`(type: "damage", structure_fraction_per_day: 0.25)` wears each ship's
structure by that share of its maximum per game day, or `(type: "slow",
factor: 0.5)` multiplies cruise speed. A star class names its corona with
`corona: Some((hazard: "<id>", radius: 80.0))`; the radius must be at least the
star's, and generation moves the innermost orbit out to clear it. The map draws and
labels the zone. `system_gen` also scatters zones with `hazards: [(hazard,
chance, site: giants | belts | free, radius: [low, high])]`: discs that follow a
giant or a belt marker, or sit fixed in open space. A zone with `avoid: true` is
only placed where it can never touch a station's orbit or another avoided zone,
otherwise it is skipped. `anomaly_chance` makes some orbit slots derelict fields
(`BodyKind::Anomaly`, tagged `anomaly` and `derelict`, no behaviour yet). A fleet inside a damage zone loses that share of every ship's
structure per day (never below 5%, so a hazard cripples but does not wreck), cut
by the ship's `hazard_protection` modules. A slow zone multiplies the fleet's
cruise speed, using its least protected ship. Auto-flight, and NPC fleets,
steer round a zone with `avoid: true`; steering by hand goes through.

### Fitting

There are four slot kinds: `weapon`, `thruster`, `system` and `armor`. A
module fits a slot when:

1. the slot's `kind` matches the module's kind (shields, reactors, batteries
   and utility modules are all `system` modules),
2. the slot is the same size or larger than the module (small, medium,
   large), and
3. for a weapon, the slot's `weapon_class` is the weapon's `class`, or the
   slot has no `weapon_class` (a universal slot takes any class).

Examples: a medium `ballistic` slot takes a small or medium autocannon but not
a pulse laser; a large system slot takes a shield projector, a heavy reactor or
a small crew quarters. Armour plating also has to match its slot's region (see
above). The refit picker only lists modules that fit the slot, and its header says
what the slot takes.

### Faction

```ron
(
    kind: "faction",
    id: "mymod.faction.wardens",
    name: "Wardens",
    color: [120, 220, 160],      // RGB, hull tint
    relation: friendly,          // friendly | neutral | hostile
)
```

Relations are data for the future faction system; the current prototype only
uses team (player vs hostile) and colour.

### Scenario

```ron
(
    kind: "scenario",
    id: "mymod.scenario.patrol",
    name: "Patrol",
    description: "Optional.",
    difficulty: normal,          // easy | normal | hard; shown in the picker
    arena: (3200.0, 2000.0),     // full rectangle, centred on the origin
    player: (
        ship: "base.ship.kestrel",
        name: "Wayfarer",         // optional individual ship name
        faction: "base.faction.freeholds",
        position: (0.0, 0.0),
        heading: 0.0,
        loadout: [
            // Engines are fitted like any other module.
            (mount: "main_left", module: "base.module.main_drive"),
            (mount: "main_right", module: "base.module.main_drive"),
            (mount: "turn_left", module: "base.module.turn_thruster_left"),
            (mount: "turn_right", module: "base.module.turn_thruster_right"),
            (mount: "strafe_left", module: "base.module.strafe_thruster_left"),
            (mount: "strafe_right", module: "base.module.strafe_thruster_right"),
            (mount: "retro_left", module: "base.module.retro_thruster"),
            (mount: "retro_right", module: "base.module.retro_thruster"),
            (mount: "nose", module: "base.module.pulse_laser", group: 1),
            (mount: "left_wing", module: "base.module.pulse_laser"),
            (mount: "right_wing", module: "base.module.pulse_laser"),
            (mount: "plating", module: "base.module.light_plating"),
        ],
        group_settings: [
            (group: 2, priority: nearest, autofire: true),
        ],
    ),
    // Friendly AI wingmen: same shape as `player`, but they obey fleet orders.
    allies: [
        (
            ship: "base.ship.vulture",
            faction: "base.faction.freeholds",
            position: (-250.0, 200.0),
            heading: 0.0,
            ai: chase,
            // Full engine fit omitted here for brevity; see base scenario.
            loadout: [
                (mount: "nose", module: "base.module.pulse_laser"),
            ],
        ),
    ],
    hostiles: [
        (
            ship: "base.ship.vulture",
            faction: "base.faction.corsairs",
            position: (470.0, 0.0),
            heading: 3.14159,
            ai: chase,           // chase | hold | drift | retreat (fall back to its own edge)
            loadout: [
                (mount: "nose", module: "base.module.pulse_laser"),
            ],
        ),
    ],
)
```

`difficulty` is picker metadata only for now; it does not change enemy stats or
AI. The picker also derives a player summary from the player hull and loadout,
and shows ally/hostile counts and arena size.

Each fitting can set a weapon `group` (1-5). Autofire and target priority are
per-group settings: `group_settings` accepts `priority` (`target`, `nearest`,
`point_defence`, `point_defence_then_target`) and `autofire`. Player groups
default to autofire off; AI groups default to autofire on. Groups without an
entry use `target`. The refit screen's separate **Fire Groups** matrix edits the
assignment and per-group settings; the component picker only changes modules.

`name` is optional on any spawn. It is the individual ship name shown under the
hull name in the refit fleet list; without it the screen derives `Player` or
`Wingman N`.

The player flies the `player` ship directly. `allies` are AI ships on the
player's team; they engage the nearest hostile by default and obey the global
fleet order issued from the tactical view (`Tab`). Hostiles (`hostiles`) target
the nearest ship on the player's team. Fleet scenarios with several
player-controlled ships are planned; the `player`/`allies` pair is the current
compatibility surface.

Between scenario select and combat, the game shows a **fleet refit** screen. It
lists the player ship and every ally, and lets the player change the modules
fitted to each of them. The hull of each entry is fixed by the scenario; the
screen never changes the hull, position, heading, faction or AI order. Refits
are runtime state, not file edits: retry keeps the current refit, another
scenario builds a fresh one from its defaults, and named loadout presets are not
saved yet.

The scenario picker lists every loaded scenario. The **first scenario by ID** is
the fallback when no scenario has been selected yet. Since content is sorted by
ID, `base.scenario.*` sorts before `example.*` and `mymod.*`; prefix a new base
scenario with `base.` only if you intend to replace the fallback.

## Validation rules

The loader checks, among others:

* IDs parse and are prefixed with the mod ID (warning).
* Numbers are finite and in range (`hull > 0`, `cooldown > 0`, `health > 0`,
  engine `thrust > 0`, `spread >= 0`, ...).
* Every module's weapon exists.
* Every scenario resolves: ship exists, mounts exist, modules exist, kinds,
  sizes and weapon classes fit, factions exist, and the arena size is positive.
* Module tags are lowercase, 1–32 characters, and not duplicated.
* Every ship has unique mount IDs.

Run `alpha-validate` before shipping. Warnings do not fail the command; errors do.

## Current limitations

* **Native only.** Mod discovery uses `std::fs`. This is deliberate while Linux
  is the target; a web/WASM build would need an index or packed mods.
* **One definition per file.** No lists/multi-definition files yet.
* **No scripting.** Behaviour beyond flight, shooting and simple AI needs code.
  A scripting layer is a stretch goal (see `docs/DECISIONS.md`).
* **No sprites yet.** Ship `sprite` is reserved; the prototype draws vectors.
  Mod-relative sprite loading and the hand-drawn pipeline are planned in
  [ART.md](ART.md); until then, leave `sprite` out or expect it to be ignored.
* **No per-mod assets in the asset server yet.** Once sprite loading lands,
  assets will live in the mod folder and load with a mod-relative path.
* **Single player, one directly flown ship.** Scenarios can add AI allies and
  the Tab tactical view issues fleet orders today. Per-ship/per-flight selection,
  formations and multiple player-flown ships are the next fleet milestone.
* **Utility effects are a first set** (damage control, shield support, fire control and flight). Armour, shield, reactor,
  battery and booster effects are removed when their module dies.
* **The refit screen changes modules, not hulls.** Hull choice comes from the
  scenario. Named per-hull refit presets, the utility effect pass and the final
  balance pass are deferred (see `docs/DECISIONS.md`).
* **Module damage numbers are provisional.** A hit damages the nearest module
  and the hull; health and the damage split are data-tunable but not final.
* **No co-op or network play.** Multiplayer is deferred until single-player
  control and command are satisfying.
* **No mod settings/UI.** `enabled` and load order come from manifests; there is
  no in-game mod menu yet.

## Bombs

A bomb is an ordinary `rocket` projectile with a very low muzzle `speed`, no
`thrust` and no `guidance`. Shots inherit the shooter's velocity, so a bomb
leaves the bay almost at rest relative to the ship and travels where the ship
was heading: the bomber's run decides where it lands. Give it a large
`blast_radius` and `health` so point defence can shoot it down. Fit bombs with
the `bomb` tag (`gravity_bomb`, `cluster_bomb`). They detonate on contact only;
a proximity fuze is not implemented.
