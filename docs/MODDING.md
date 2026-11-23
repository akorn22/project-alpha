# Modding

Project Alpha is data-driven: ships, weapons, modules, factions and scenarios
are files in a mod directory. No recompilation is needed, and `F5` reloads all
mods while the game is running.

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
    api_version: 1,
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
with defaults do not bump it. A mod declaring a newer API than the game
supports is rejected with an explanation.

Current version: **1**.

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
    class: interceptor,          // interceptor | fighter | corvette | frigate | cruiser
    hull: 100.0,                 // hull points before armour modules
    mass: 9.0,                   // tons; modules add to it
    radius: 7.0,                 // collision circle
    length: 16.0,                // visual triangle length
    handling: (
        thrust: 260.0,           // forward acceleration
        reverse_thrust: 110.0,
        strafe_thrust: 150.0,
        torque: 9.0,             // angular acceleration (rad/s²)
        linear_drag: 0.55,       // 1/s
        angular_drag: 7.0,       // 1/s
        max_speed: 420.0,        // caps the forward velocity component
        boost_multiplier: 1.6,   // thrust and speed cap while boosting
    ),
    mounts: [
        (id: "nose", offset: (8.0, 0.0), size: small, kind: weapon),
        (id: "left_wing", offset: (1.0, 5.5), angle: 0.0, size: small, kind: weapon),
        (id: "plating", offset: (0.0, 0.0), size: medium, kind: armor),
    ],
    sprite: "sprites/falcon.png", // optional, reserved: not rendered yet
)
```

Coordinates: +X is forward, +Y is up (Bevy 2D convention). `offset` is relative
to the hull centre, in world units. `angle` is added to the hull heading when a
weapon fires.

`mounts` fields:

| Field | Default | Meaning |
|---|---|---|
| `id` | — | unique within the hull; loadouts refer to it |
| `offset` | `(0,0)` | mounting position |
| `angle` | `0.0` | extra firing angle |
| `size` | `small` | `small` < `medium` < `large` |
| `kind` | `weapon` | `weapon`, `engine`, `armor`, `shield`, `reactor`, `utility` |

### Weapon

```ron
(
    kind: "weapon",
    id: "mymod.weapon.repeater",
    name: "Repeater",
    damage: 6.0,
    cooldown: 0.14,              // seconds between shots
    projectile_speed: 720.0,
    spread: 0.012,               // random cone half-angle, radians
    projectile_lifetime: 1.6,    // seconds
    projectile_radius: 2.5,
    energy_cost: 0.0,            // reserved for the energy system
)
```

### Module

```ron
(
    kind: "module",
    id: "mymod.module.repeater",
    name: "Repeater",
    size: small,
    mass: 0.8,
    effect: ( type: "weapon", weapon: "mymod.weapon.repeater" ),
)
```

`effect` variants:

| Effect | Fields | Applied today |
|---|---|---|
| `weapon` | `weapon` | yes, adds a firing mount |
| `armor` | `hull_bonus` | yes, adds hull |
| `engine` | `thrust_bonus`, `torque_bonus` | yes, adds handling |
| `shield` | `capacity`, `regen` | parsed, validated, not simulated yet |
| `reactor` | `power` | parsed, reserved |
| `utility` | — | parsed, reserved |

A module fits a mount when the mount's `kind` matches the module's effect kind
and the mount is the same size or larger.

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
    arena_radius: 1400.0,
    player: (
        ship: "base.ship.kestrel",
        faction: "base.faction.freeholds",
        position: (0.0, 0.0),
        heading: 0.0,
        loadout: [
            (mount: "nose", module: "base.module.pulse_laser"),
            (mount: "engine", module: "base.module.vector_thrusters"),
        ],
    ),
    hostiles: [
        (
            ship: "base.ship.vulture",
            faction: "base.faction.corsairs",
            position: (500.0, 0.0),
            heading: 3.14159,
            ai: chase,           // chase | hold | drift
            loadout: [
                (mount: "nose", module: "base.module.pulse_laser"),
            ],
        ),
    ],
)
```

The game starts the **first scenario by ID**. Since content is sorted by ID,
`base.scenario.*` sorts before `example.*` and `mymod.*`; prefix a new base
scenario with `base.` only if you intend to replace the default. A future
scenario picker will remove this rule.

## Validation rules

The loader checks, among others:

* IDs parse and are prefixed with the mod ID (warning).
* Numbers are finite and in range (`hull > 0`, `cooldown > 0`, `spread >= 0`, …).
* Every module's weapon exists.
* Every scenario resolves: ship exists, mounts exist, modules exist, kinds and
  sizes fit, factions exist, arena radius is positive.
* Every ship has unique mount IDs.

Run `alpha-validate` before shipping. Warnings do not fail the command; errors do.

## Current limitations

* **Native only.** Mod discovery uses `std::fs`. A web/WASM build will need an
  index or packed mods.
* **One definition per file.** No lists/multi-definition files yet.
* **No scripting.** Behaviour beyond flight, shooting and simple AI needs code.
  A scripting layer is a later decision (see `docs/DECISIONS.md`).
* **No sprites yet.** Ship `sprite` is reserved; the prototype draws vectors.
* **No per-mod assets in the asset server.** Future sprites should live in the
  mod folder and be loaded with the mod-relative path; the plumbing is planned.
* **No mod settings/UI.** `enabled` and load order come from manifests; there is
  no in-game mod menu yet.
