# Project Alpha

A 2D top-down fleet combat simulator in Rust + [Bevy](https://bevy.org), built
around moddable, data-driven ships and encounters. The long-term idea is a
universe with factions, trade, colonisation and war; the near-term goal is much
more focused: **pick a scenario, outfit a ship, fly it, command a flight, repeat**
— and make that good enough before adding anything bigger. Multiplayer is
deferred for now: single-player control and fleet command come first.

**Current state:** a playable combat slice with a game shell around it. Launch
into a main menu, pick a scenario from any loaded mod, refit every player-side
ship in the fleet, fly the fight, read the result screen, retry/refit/next/back.
Aim with the mouse, strafe with WASD, fit engines/weapons into tag-constrained
mounts, shoot corsairs, and open the Tab tactical view to order AI wingmen. Engines are individual thrusters mounted on
the hull, drawn as primitive engine blocks with exhaust particles; modules take
damage and can be disabled, and the arena is a soft-edged rectangle. All ships, weapons, modules, factions and scenarios are data files,
and mods load from a directory at start-up.

**Target platform:** Linux (development and current testing). See
[DECISIONS.md](docs/DECISIONS.md#0011--linux-first-platform-target).

## Quick start

The toolchain and Bevy's native libraries come from the Nix flake:

```sh
direnv allow          # or: nix develop
cargo run -p alpha-game
```

`cargo dev` does the same with Bevy linked as a shared library, which makes
rebuilds much faster (a binary built that way only starts next to
`libbevy_dylib`, so releases leave it out). `cargo dev-bridge` adds the dev
bridge, and `cargo dev-test` runs the workspace tests the same way.

Without Nix you need Rust 1.99.1 (see `rust-toolchain.toml`) and Bevy's
[Linux dependencies](https://github.com/bevyengine/bevy/blob/main/docs/linux_dependencies.md).

| Input | Action |
|---|---|
| mouse | aim the ship |
| `W` / `S` (or ↑ / ↓) | thrust forward / reverse |
| `A` / `D` (or ← / →) | strafe left / right |
| `Q` / `E` | optional keyboard turn override |
| `Z` | toggle linear stabilization (auto-brake when not thrusting) |
| `Shift` | boost |
| left mouse / `Space` | fire |
| `T` | target the hostile under the cursor |
| mouse wheel | zoom the combat camera in / out |
| `Tab` | tactical view: pause, zoom out, command allies |
| `Esc` | pause (or close tactical view) |
| `R` | restart scenario |
| `F5` | reload all mods |
| `F9` | effects quality high / low (low turns bloom off and thins sparks); also in Settings, with camera shake on / off |
| `F1` | show / hide the controls |
| menus | `Up`/`Down` (or `W`/`S`) select, `Enter` confirm, `Esc` back |

In the **fleet refit** screen (between scenario select and combat), the scenario
fixes each hull; you change the modules fitted to the player ship and every AI
wingman. The selected ship is shown in the background and can be panned by
dragging and zoomed with the mouse wheel; the whole screen scales with the
window. Click a ship in the fleet list, click a mount socket on the ship (or, in
the ARMOUR layer, an armour region), then pick a component in the drawer that
opens on the right. The statistics cards show how each value changed against
the scenario default. The bottom bar holds BACK, the layer filter, the resets,
FIRE GROUPS and FINISH.

| Refit input | Action |
|---|---|
| drag the background | pan the ship display |
| mouse wheel | zoom the ship display |
| `Home` | frame the selected ship again |
| hover mount socket | show the mount and what is fitted (empty mounts are dashed); a weapon's firing arc and range show too |
| click fleet row | select that ship |
| click mount socket | open its component drawer |
| click armour region (ARMOUR layer) | open the plating drawer for that region |
| drawer list | choose a component to compare with the equipped one |
| double-click, `Enter` or `EQUIP` | equip the chosen component |
| `REMOVE` | empty the socket |
| `ALL DETAILS` | show the full comparison table |
| `FIRE GROUPS` | open the fire groups panel: click a weapon socket to move it to the next group (1-5), right-click for the previous, or select a group card and click weapons to add them to it; `AUTO` regroups by weapon type, arc and range; set each group's autofire and priority |
| `Esc` | close the dialog or drawer, or return to scenario select |
| `L` or `FINISH` | finish refit |

In the tactical view: **left-click** an enemy to focus it, **right-click** to
set a rally point, `H` hold, `G` engage nearest, `Y` retreat, `Tab`/`Esc` close.

`Z` toggles linear stabilization (default on): when you are not pressing a
translation control, the thrusters cancel your drift, and when you are not
steering they also cancel spin. Mouse aiming and `Q/E` turning are never
overridden.

Ships collide violently: overlapping hulls are separated, bounce with
restitution and take damage (plus damage to a nearby module) above a closing
speed threshold. AI pilots add a steering/braking avoidance nudge around other
ships; it is primitive and still lets some hits through.

Mods live in `crates/alpha-game/assets/mods`. Point `ALPHA_MODS` at another
directory to load from there. See [MODDING.md](docs/MODDING.md).

### Dev bridge (optional)

For AI-assisted playtesting there is a loopback-only control bridge built on
Bevy Remote Protocol. It is compiled out of normal builds:

```sh
cargo dev-bridge
python3 tools/alpha_bridge.py state
python3 tools/alpha_bridge.py shot /tmp/alpha.png
```

It can inspect state, find UI labels and click them, inject keyboard/mouse input
without moving the desktop cursor or stealing focus, and capture the game window
natively. See [DEV_BRIDGE.md](docs/DEV_BRIDGE.md) for the API.

## Workspace

| Crate | Role |
|---|---|
| `crates/alpha-sim` | Deterministic flight/combat/AI math. **No Bevy.** |
| `crates/alpha-content` | RON data model, mod loader, registry, validation. **No Bevy.** |
| `crates/alpha-game` | Bevy app: fixed-step schedule, input, rendering, HUD, fleet refit screen. |
| `crates/alpha-content/src/bin/alpha-validate.rs` | CI-friendly content validator. |

```sh
cargo test                     # sim + content tests
cargo run -p alpha-content --bin alpha-validate   # check all mods
cargo clippy --workspace
```

## Documentation

* [DESIGN.md](docs/DESIGN.md) — vision, pillars, gameplay loop, fleets, art, what comes later.
* [ROADMAP.md](docs/ROADMAP.md) — milestones in the agreed order.
* [ARCHITECTURE.md](docs/ARCHITECTURE.md) — crates, data flow, fixed timestep, where to add code.
* [MODDING.md](docs/MODDING.md) — mod layout, mount tags and the full content reference.
* [ART.md](docs/ART.md) — hand-drawn sprite plan for a team without an artist.
* [DECISIONS.md](docs/DECISIONS.md) — short records of the choices behind all of this.

## Status and expectations

The prototype deliberately contains no sound, no save games, no multiplayer and
no universe. Those are sequenced in the roadmap so the combat loop, then the
outfitting loop, then fleet command gets solid before the project grows outward.
The menu/settings/result loop and the fleet refit screen are in place; settings
are currently stubs (fullscreen and a volume value with no audio consumer).
Shields, a reactor/battery energy budget, point defence and the full weapon
family roster now simulate in combat. Named loadout presets, utility effects and
scenario balance playtesting are the next outfitting work (see
[ROADMAP.md](docs/ROADMAP.md)). Hand-drawn art is
the intended final direction; the current vector hulls are placeholders (see
[ART.md](docs/ART.md)).
