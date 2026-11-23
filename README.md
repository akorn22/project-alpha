# Project Alpha

A 2D top-down ship combat simulator in Rust + [Bevy](https://bevy.org), built to
grow into a universe with ship customisation, factions, trade, colonisation and
war. This repository is the working prototype and the plan for that growth.

**Current state:** a playable combat slice (M1). Fly a ship, fit modules, shoot
corsairs, die, press R. All ships, weapons, modules and scenarios are data
files, and mods load from a directory at start-up.

## Quick start

The toolchain and Bevy's native libraries come from the Nix flake:

```sh
direnv allow          # or: nix develop
cargo run -p alpha-game
```

Without Nix you need Rust 1.99.1 (see `rust-toolchain.toml`) and Bevy's
[Linux dependencies](https://github.com/bevyengine/bevy/blob/main/docs/linux_dependencies.md).

| Key | Action |
|---|---|
| `W` / `S` (or ↑ / ↓) | throttle forward / reverse |
| `A` / `D` (or ← / →) | turn left / right |
| `Q` / `E` | strafe left / right |
| `Shift` | boost |
| `Space` | fire |
| `Esc` | pause |
| `R` | restart scenario |
| `F5` | reload all mods |

Mods live in `crates/alpha-game/assets/mods`. Point `ALPHA_MODS` at another
directory to load from there. See [MODDING.md](docs/MODDING.md).

## Workspace

| Crate | Role |
|---|---|
| `crates/alpha-sim` | Deterministic flight/combat/AI math. **No Bevy.** |
| `crates/alpha-content` | RON data model, mod loader, registry, validation. **No Bevy.** |
| `crates/alpha-game` | Bevy app: fixed-step schedule, input, rendering, HUD. |
| `crates/alpha-content/src/bin/alpha-validate.rs` | CI-friendly content validator. |

```sh
cargo test                     # sim + content tests
cargo run -p alpha-content --bin alpha-validate   # check all mods
cargo clippy --workspace
```

## Documentation

* [DESIGN.md](docs/DESIGN.md) — vision, pillars, the combat core, what comes later.
* [ROADMAP.md](docs/ROADMAP.md) — milestones from this slice to a universe.
* [ARCHITECTURE.md](docs/ARCHITECTURE.md) — crates, data flow, fixed timestep, where to add code.
* [MODDING.md](docs/MODDING.md) — mod layout and the full content reference.
* [DECISIONS.md](docs/DECISIONS.md) — short records of the choices behind all of this.

## Status and expectations

The prototype deliberately contains no art pipeline, no sound, no menus beyond
the HUD, no save games and no economy. Those are sequenced in the roadmap so
that the flight and combat loop gets fun before the universe gets big.
