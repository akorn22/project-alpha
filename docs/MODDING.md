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
    hull: 120.0,                 // hull points before armour modules
    mass: 24.0,                  // tons; modules add to it
    radius: 16.0,                // collision circle
    length: 56.0,                // visual triangle length
    handling: (
        thrust: 85.0,            // forward acceleration (slow, heavy)
        reverse_thrust: 40.0,
        strafe_thrust: 60.0,
        torque: 1.0,             // angular acceleration (rad/s²)
        linear_drag: 0.20,       // 1/s; low = long coasting
        angular_drag: 0.9,       // 1/s
        max_speed: 280.0,        // caps the forward velocity component
        boost_multiplier: 1.55,  // thrust and speed cap while boosting
    ),
    mounts: [
        (id: "nose", offset: (28.0, 0.0), size: small, kind: weapon, accepts: ["laser"]),
        (id: "left_wing", offset: (4.0, 16.0), angle: 0.0, size: small, kind: weapon),
        (id: "plating", offset: (0.0, 0.0), size: medium, kind: armor),
    ],
    sprite: "sprites/falcon.png", // optional, reserved: not rendered yet
)
```

Coordinates: +X is forward, +Y is up (Bevy 2D convention). `offset` is relative
to the hull centre, in world units. `angle` is added to the hull heading when a
weapon fires.

**Scale conventions (current heavy tuning).** Hulls are about 50–80 units long;
choose `radius` around 0.3 × `length` and place mount offsets inside the hull
silhouette (nose near `length/2`, wings near the visual half-width). Speeds are
200–280 u/s and drag is 0.20–0.25, so ships coast for several seconds; low
torque (0.5–1.0) with angular drag around 0.75–0.9 makes turns take a second or
two. Heavy hulls (corvettes) should sit at the low end of thrust/torque and the
high end of mass and hull. Weapons in this scale use projectile speeds around
450–650 u/s, lifetimes 2–3 s and projectile radii 4–6. These are starting
points, not rules: copy a base hull and adjust from there.

`mounts` fields:

| Field | Default | Meaning |
|---|---|---|
| `id` | — | unique within the hull; loadouts refer to it |
| `offset` | `(0,0)` | mounting position |
| `angle` | `0.0` | extra firing angle |
| `size` | `small` | `small` < `medium` < `large` |
| `kind` | `weapon` | `weapon`, `engine`, `armor`, `shield`, `reactor`, `utility` |
| `accepts` | `[]` | fitting tags the mount accepts; empty means any module of the right kind/size |

### Weapon

```ron
(
    kind: "weapon",
    id: "mymod.weapon.repeater",
    name: "Repeater",
    damage: 8.0,
    cooldown: 0.22,              // seconds between shots
    projectile_speed: 600.0,
    spread: 0.012,               // random cone half-angle, radians
    projectile_lifetime: 2.4,    // seconds
    projectile_radius: 4.0,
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
    mass: 1.2,
    tags: ["laser", "energy"],   // matched against a mount's accepts list
    effect: ( type: "weapon", weapon: "mymod.weapon.repeater" ),
)
```

`tags` are short lowercase tokens (`laser`, `kinetic`, `missile`, `support`, …).
Mods may invent tags; an unknown tag simply never matches. A mount with
`accepts: ["laser", "missile"]` fits modules tagged `laser` **or** `missile`
(OR semantics), as long as kind and size also match. A mount with no `accepts`
accepts any module of the right kind and size. Tags are validated for format
and duplicates.

`effect` variants:

| Effect | Fields | Applied today |
|---|---|---|
| `weapon` | `weapon` | yes, adds a firing mount |
| `armor` | `hull_bonus` | yes, adds hull |
| `engine` | `thrust_bonus`, `torque_bonus` | yes, adds handling |
| `shield` | `capacity`, `regen` | parsed, validated, not simulated yet |
| `reactor` | `power` | parsed, reserved |
| `utility` | — | parsed, reserved |

A module fits a mount when **all** of these hold:

1. the mount's `kind` matches the module's effect kind,
2. the mount is the same size or larger than the module,
3. either the mount has no `accepts` list, or the module has at least one
   accepted tag.

Example: the base Mauler's nose mount is `kind: weapon, size: medium,
accepts: ["kinetic"]`, so it takes the autocannon but not the pulse laser. The
Kestrel's wing mounts accept only `laser`, so kinetic modules are rejected with
an error naming the mount, the module and both tag lists.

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
    // Friendly AI wingmen: same shape as `player`, but they obey fleet orders.
    allies: [
        (
            ship: "base.ship.vulture",
            faction: "base.faction.freeholds",
            position: (-250.0, 200.0),
            heading: 0.0,
            ai: chase,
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
            ai: chase,           // chase | hold | drift
            loadout: [
                (mount: "nose", module: "base.module.pulse_laser"),
            ],
        ),
    ],
)
```

The player flies the `player` ship directly. `allies` are AI ships on the
player's team; they engage the nearest hostile by default and obey the global
fleet order issued from the tactical view (`Tab`). Hostiles (`hostiles`) target
the nearest ship on the player's team. Fleet scenarios with several
player-controlled ships are planned; the `player`/`allies` pair is the current
compatibility surface.

The game starts the **first scenario by ID**. Since content is sorted by ID,
`base.scenario.*` sorts before `example.*` and `mymod.*`; prefix a new base
scenario with `base.` only if you intend to replace the default. A future
scenario picker will remove this rule.

## Validation rules

The loader checks, among others:

* IDs parse and are prefixed with the mod ID (warning).
* Numbers are finite and in range (`hull > 0`, `cooldown > 0`, `spread >= 0`, …).
* Every module's weapon exists.
* Every scenario resolves: ship exists, mounts exist, modules exist, kinds,
  sizes and fitting tags fit, factions exist, arena radius is positive.
* Fitting tags are lowercase, 1–32 characters, and not duplicated.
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
* **No co-op or network play.** Multiplayer is deferred until single-player
  control and command are satisfying.
* **No mod settings/UI.** `enabled` and load order come from manifests; there is
  no in-game mod menu yet.
