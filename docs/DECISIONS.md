# Decisions

Short records of choices that are expensive to reverse. Format: context,
decision, consequences. Add a record when a choice will outlive the current
milestone.

---

## 0001 — Rust + Bevy, single workspace

**Context:** 2D game, long-lived project, heavy ECS use for ships/projectiles,
likely many entities later (factions, fleets, sectors).

**Decision:** Rust with Bevy, one Cargo workspace with `alpha-sim`,
`alpha-content`, `alpha-game`.

**Consequences:** fast, safe core; Bevy's API churn is confined to
`alpha-game`; compile times are the main cost (dev profile uses opt-level 1 for
the workspace and 3 for dependencies; `dynamic_linking` in dev).
Re-evaluate only if Bevy's 2D/UI stack blocks a core feature.

---

## 0002 — Data in RON files, loaded with `std::fs`

**Context:** mods must be editable without recompiling, must be discoverable and
ordered, and errors must point at files.

**Decision:** RON for data, one definition per file, mods as directories with a
manifest. A dedicated loader in `alpha-content` scans the filesystem; Bevy's
asset server is reserved for render/audio assets.

**Consequences:** easy modding, good error messages, testable loader, works in
CLI and headless contexts. Native-only discovery for now; web builds need an
index/packed mods. RON is Rust-native and supports comments and typed errors;
JSON would be more familiar to some modders but weaker for enums and comments.

---

## 0003 — Separate deterministic simulation crate, fixed 60 Hz

**Context:** the game should support replays, balance simulations and possibly
multiplayer; gameplay must not depend on frame rate.

**Decision:** all rules live in `alpha-sim` as pure functions over plain data.
Bevy runs them in `FixedUpdate` at 60 Hz with `alpha_sim::FIXED_DT`; rendering
interpolates between the last two ticks. RNG is an explicit seeded SplitMix64.

**Consequences:** unit-testable rules, smooth rendering, replay path. Gameplay
systems must avoid `Time::delta_secs()`, `rand`, and unordered iteration. Bevy
entities are the integration layer, not the source of truth for the rules.

---

## 0004 — No physics engine; custom arcade flight model

**Context:** ship combat needs momentum and drift, not rigid-body realism;
collision is circle-based at this scale.

**Decision:** a hand-written flight model (thrust, drag, torque, forward speed
cap, boost) and circle/swept-segment collision in `alpha-sim`.

**Consequences:** full control over feel and determinism, no heavy dependency,
easy to tune from data. No stacking contacts, joints or soft bodies; if those
become necessary, isolate a physics crate behind the sim boundary.

---

## 0005 — Typed string IDs with mod prefixes, BTreeMap registry

**Context:** content must be referable from scenarios, saves and other mods;
duplicates must be detectable; iteration order must be stable for UI/tests.

**Decision:** newtypes (`ShipId`, `WeaponId`, …) around validated lowercase
dot-separated strings; convention is `<mod_id>.<kind>.<name>`. The registry is a
set of `BTreeMap`s keyed by these IDs. IDs not prefixed by their mod are
warnings. Duplicate IDs are deliberate overrides: later load order wins, with a
warning.

**Consequences:** readable data and logs, deterministic iteration, patch-style
mods. Renaming IDs is a breaking change; saves and mods must be migrated. UUIDs
were rejected because they are unreadable in data files and diffs.

---

## 0006 — Whole-set content reload (F5), no partial hot swap

**Context:** mod iteration speed matters; correctness of cross-file references
matters more.

**Decision:** F5 re-parses every mod, rebuilds the registry, re-enters the
scenario. No per-file patching of live state.

**Consequences:** simple, predictable reload; references are always consistent.
A reload restarts the encounter. If live editing becomes common, add a
file-watcher that debounces into the same full reload.

---

## 0007 — Vector placeholder art, no art pipeline yet

**Context:** the project needs to evaluate motion and readability before
investing in sprites, atlases, animation and lighting.

**Decision:** hulls are triangles scaled by `length`, tinted by faction; stars,
bullets, debris are coloured sprites; the arena is a gizmo circle.

**Consequences:** zero asset dependencies; fast iteration; the game looks like a
prototype. `ShipDef::sprite` is reserved so data does not need to change when
textured hulls arrive. Art direction is an open question (see DESIGN.md).

---

## 0008 — Data-only content first; scripting decision deferred

**Context:** mods will eventually want custom behaviour (missions, faction
logic, weird weapons), but a scripting layer adds security, API stability and
performance burdens.

**Decision:** today, behaviour is composed from data (stats, AI orders,
objectives later) plus Rust systems. Do not add a scripting language until a
concrete mechanic cannot be expressed in data.

**Consequences:** smaller API surface, safer mods, faster iteration. Some mod
ideas will be impossible in the near term. When the time comes, prefer WASM with
a narrow, versioned host API over an embedded general-purpose language; keep it
out of the deterministic core until determinism is proven.

---

## 0009 — Pause is a resource, game phases are states

**Context:** pausing must not despawn the arena or respawn the player; death and
victory must tear down gameplay UI and input.

**Decision:** `Paused(bool)` resource gates gameplay systems; `AppState`
(`Boot`, `Reload`, `Combat`, `Dead`, `Victory`, `Restart`) drives screen-level
lifecycle with `DespawnOnExit`.

**Consequences:** no accidental arena rebuild on pause; state transitions stay
legible. A future menu stack will need sub-states or a dedicated UI state
machine, but the current split is the right primitive.
