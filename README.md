# Project Alpha

A 2D top-down fleet combat simulator in Rust + [Bevy](https://bevy.org), built
around moddable, data-driven ships and encounters. The long-term idea is a
universe with factions, trade, colonisation and war; the near-term goal is much
more focused: **pick a scenario, outfit a ship, fly it, repeat** — and make that
good enough to build fleets and local co-op on top.

**Current state:** a playable single-ship combat slice (M1). Fly an interceptor,
fit modules into tag-constrained mounts, shoot corsairs, die, press R. All
ships, weapons, modules, factions and scenarios are data files, and mods load
from a directory at start-up.

**Target platform:** Linux (development and current testing). See
[DECISIONS.md](docs/DECISIONS.md#0011--linux-first-platform-target).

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

* [DESIGN.md](docs/DESIGN.md) — vision, pillars, gameplay loop, fleets, art, what comes later.
* [ROADMAP.md](docs/ROADMAP.md) — milestones in the agreed order.
* [ARCHITECTURE.md](docs/ARCHITECTURE.md) — crates, data flow, fixed timestep, where to add code.
* [MODDING.md](docs/MODDING.md) — mod layout, mount tags and the full content reference.
* [ART.md](docs/ART.md) — hand-drawn sprite plan for a team without an artist.
* [DECISIONS.md](docs/DECISIONS.md) — short records of the choices behind all of this.

## Status and expectations

The prototype deliberately contains no main menu, no hangar UI, no sound, no
save games and no universe. Those are sequenced in the roadmap so the combat
loop, then the outfitting loop, then fleets and local co-op get solid before the
project grows outward. Hand-drawn art is the intended final direction; the
current vector hulls are placeholders (see [ART.md](docs/ART.md)).
