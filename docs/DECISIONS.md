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

---

## 0010 — Name stays "Project Alpha", crates stay `alpha-*`, MIT licence

**Context:** a placeholder name is cheap to keep and expensive to change late;
the game now has documentation, mod IDs and crate names built around it.

**Decision:** keep **Project Alpha** and the `alpha-*` crate prefix. Licence is
MIT (see `LICENSE`).

**Consequences:** no rename churn now. If the name changes before release, do it
in one commit (crate names, paths, docs, mod template) and treat mod IDs as
unaffected (they are namespaced by mod, not by the game).

---

## 0011 — Linux-first platform target

**Context:** development and testing happen on Linux; cross-platform support
costs engineering time (windowing, packaging, CI, gamepad quirks) that is better
spent on the game loop.

**Decision:** Linux is the supported platform. Avoid gratuitous
platform-specific code, but do not gate features on Windows/macOS support.

**Consequences:** the native `std::fs` mod loader is acceptable; packaging is
simpler; no WASM/browser build. Revisit only when the fleet/co-op loop is solid
and there is a concrete reason (e.g. Steam Deck is Linux anyway; Windows would
be a separate decision).

---

## 0012 — Product order: loop, outfitting, fleets, then everything else

> Superseded in part by 0034: campaign work starts with a single generated
> system, after the combat and fitting slice.

**Context:** the project has a large long-term vision (universe, factions,
economy, colonisation, war). Building that before the core loop is proven is the
classic way to fail.

**Decision:** milestone order is:

1. combat slice (done),
2. game shell: menu → scenario select → play → result → repeat,
3. outfitting/hangar with mount constraints,
4. fleet combat and organisation (local co-op was later deferred, see 0016),
5. art/content pipeline, then encounter/AI depth, then meta/persistence,
6. the overworld/universe only if still wanted afterwards.

**Consequences:** no campaign, overworld map, economy or colonisation work now.
Fleet features must not assume a single player ship. The roadmap is revised in
this order; the universe design remains a sketch, not a commitment.

---

## 0013 — Fitting: separate mounts constrained by kind, size and tags

**Context:** the desired customisation is "specific weapons in specific mount
points", not a global weapon list. Size alone is too coarse to express missile
racks, spinal mounts or laser-only hardpoints.

**Decision:** every hull declares individual mounts with `kind`, `size`,
position, angle and an optional `accepts` tag list. Modules carry `tags`, mass
and an effect. A module fits iff kind matches, mount size is >= module size, and
(if `accepts` is non-empty) the module shares at least one tag. Tags are
lowercase strings; mods may invent them. Power/heat budgets are deferred.

**Consequences:** asymmetric, memorable hull layouts are data. The hangar UI can
explain rejections precisely. A tag mismatch is a content validation error, not a
runtime surprise. More complex rules (exclusive/required combinations) should be
added as explicit data, not special cases.

---

## 0014 — Hand-drawn art is the target; placeholders and pipeline come first

**Context:** the desired look is hand-drawn sprites, but there is no artist on
the team.

**Decision:** keep vector hulls as the playable placeholder; implement the
mod-relative sprite pipeline before commissioning art; use clearly temporary
CC0/generated placeholders to evaluate composition; commission or buy final art
against the spec and brief in [ART.md](ART.md).

**Consequences:** mechanics are not blocked on art, and art is not blocked on
code. The game must always run with missing/placeholder art (fallback to vector,
warn, never a pink box). Final art expands scope through licensing and review,
which is scheduled as its own milestone (M5).

---

## 0015 — Local co-op before PvP; scripting stays a stretch goal

> Superseded in part by 0016: local co-op is deferred until single-player
> controls and fleet command are satisfying.

**Context:** multiplayer is desirable, but networking multiplies every design
problem. Scripting is powerful, but premature scripting freezes APIs and adds
security/performance burdens.

**Decision:** local co-op is part of the fleet milestone (M4) and uses the same
deterministic sim with per-player input/ownership. PvP is a later stretch goal
that first requires a replay/input-stream harness. Scripting is considered only
when a concrete mechanic cannot be expressed with data, and should be a narrow
WASM host API kept out of the deterministic core initially.

**Consequences:** input, ownership and camera get designed for N local players
early. No networking code before the single-machine loop and determinism are
solid. Mod behaviour remains data-driven in the near term.


---

## 0016 — Single-player first; local co-op deferred

**Context:** local co-op was the first multiplayer target, but it multiplies
input, camera, UI and pause design work. The direct controls and the fleet
command interface are not proven yet for one player.

**Decision:** drop local co-op from the critical path. Make a single direct
pilot plus AI wingmen satisfying first, with a paused tactical order overlay.
PvP remains a distant stretch goal; local co-op can be revisited later if the
single-player loop is good and there is demand.

**Consequences:** one input context (`PilotInput`), one directly flown ship
(`PlayerShip`), one camera, one global `FleetCommand`. No split-screen or
device-join work now. The deterministic sim still supports multiple ships and
keeps the door open, but no multiplayer code is written until single-player is
solid.

---

## 0017 — Control scheme: mouse aim + WASD, Tab tactical orders

**Context:** the game needs a control scheme that feels direct and modern for
one player, and a way to command more than one ship without an RTS layer.

**Decision:**

* The player flies one ship directly: mouse aims, `W/S` thrust/reverse, `A/D`
  strafe, `Shift` boosts, left mouse/`Space` fires. Aiming uses a PD controller
  through hull torque, so turn rate remains a hull stat.
* `Tab` opens a **paused**, zoomed-out tactical view of the whole arena. Orders:
  left-click an enemy (attack), right-click ground (rally), `H` hold, `G` engage
  nearest, `Y` retreat.
* One global fleet order applies to all AI wingmen for now. Scenarios can list
  `allies`; they pick the nearest hostile by default and otherwise obey the
  order. Per-ship/per-flight selection and formations are the next increment.

**Consequences:** direct control and fleet command can be evaluated together
immediately. The tactical view pauses the sim (via virtual time), so camera
animation uses real time. The order model is intentionally small (`FleetOrder`)
to extend later. Co-op/network input is unaffected and deferred; no per-player
input routing is needed now.

---

## 0018 — Flight feel: heavy, momentum-first tuning

**Context:** the first controllable build felt like *Asteroids*: tiny ships,
near-instant acceleration and turning, high drag, a wide camera. The desired
feel is slower, bigger and more sluggish, with pronounced inertia.

**Decision:**

* Increase hull sizes roughly 3–4× (interceptors ~56 world units long,
  corvettes ~78) and zoom the camera in (`BASE_SCALE = 0.72` world units per
  pixel, speed-based zoom-out).
* Lower top speeds to 200–280 u/s and acceleration to 70–85 u/s².
* Lower linear drag to 0.20–0.25 for long coasting, and lower torque to
  0.55–1.0 with angular drag 0.75–0.9 so turns spool up over a second or two.
* Aiming uses a PD controller (`alpha-sim::flight::aim_turn`, gain 5.0,
  damping 2.5), so mouse input respects hull torque instead of rotating the
  ship directly.
* Slow projectiles and enlarge them (450–650 u/s, radius 4–6) so they read at
  the new scale; scale scenarios and AI ranges to match.
* Give the directly flown ship a ring and draw larger contact/order markers in
  the tactical view.

**Consequences:** combat reads as heavy and deliberate rather than twitchy.
Momentum means overshoot and drift are normal, and the AI needs real braking
(implemented in `pursue`/`goto`). All of this is data-driven: `handling` and
weapon files are the first tuning surface, `camera.rs` scale second, controller
gains last. If it overshoots the target feel, adjust drag/torque in small steps
and keep the aim convergence test green.

---

## 0019 — Thrusters, damageable modules, rectangular arena (content API v2)

**Context:** the abstract "thrust/torque" model could not express different
engine layouts, asymmetric damage or a non-arcade playfield. The user wants
engines to occupy mounts like weapons, be destroyable, and movement to emerge
from where thrust is applied.

**Decision:**

* Every engine module is a thruster with a mount offset, a local direction, a
  maximum force and a control channel (`main`, `retro`, `strafe_left/right`,
  `turn_left/right`). The fixed step sums forces and moments:
  `a = ΣF/m`, `α = Σ(r×F)/I`. No hard speed cap; drag sets terminal speed.
* Hull mass and moment of inertia are derived from `ShipDef` size/mass, module
  masses at their mounts, and `handling.inertia_multiplier`. `HandlingDef` keeps
  only drag/boost/inertia; thrust is equipment.
* Modules have `health`; projectile hits damage the module nearest the impact.
  At zero health a module is disabled: weapons stop firing, engines stop
  thrusting. Other module effects are tracked but not yet removed.
* The arena is a rectangle (`ScenarioDef.arena = (width, height)`); a soft border
  applies a gradual inward acceleration near the edges, with a hard clamp only as
  a safety net. Circular arenas and the `arena_radius` field are removed.
* Content API version bumps to **2**; base and example mods are updated.

**Consequences:** ship feel is now a layout problem (where are the engines, how
much mass, where is the inertia), and combat can take away capabilities instead
of only hull points. Mods must provide engine modules/fittings for a ship to
move. Tuning order: engine thrust/placement → mass/inertia → drag/angular drag →
controller gains. Damage may need health/damage-fraction tuning if fights become
too disabling-heavy.

---

## 0020 — Linear stabilization toggle and primitive engine effects

**Context:** the thruster model made drift and inertia physical, but stopping
precisely requires counter-thrust. The user wants an assist that zeroes velocity
when no translation input is pressed, while keeping angular/mouse control
manual. Thrusters also needed a readable visual.

**Decision:**

* Add `alpha-sim::flight::stabilize_linear`: projects the force needed to cancel
  velocity onto the main/retro/strafe channels. It never fires turn thrusters.
* `alpha-game::flight::AutoStabilize` defaults to on and is toggled with `Z`.
  It only runs when throttle and strafe are both zero; turn input is untouched.
  Default on because precision stopping is useful; `Z` restores pure drift.
* Draw per-thruster engine blocks/plumes with gizmos and spawn exhaust particles
  scaled by thrust, using a separate visual RNG (`FxRng`) so effects cannot
  affect simulation determinism. Destroyed engines disappear from the effect.
* HUD shows `STAB ON/OFF`; controls and architecture docs updated.

**Consequences:** the player can choose between assisted stopping and pure
momentum without changing angular handling. The assist is weaker if retro/strafe
engines are destroyed (physical and intentional). Engine effects are primitive
placeholders until sprites land. Emission rates and assist gains are tuning
knobs, not data-driven yet.

---

## 0021 — Violent ship collisions, AI avoidance, and outward-facing thrusters

**Context:** ships had no collision response at all, so ramming was free and AI
could stack on top of each other. The primitive thruster visuals also revealed
that lateral/turn thrusters were mounted so their exhaust pointed through the
hull.

**Decision:**

* Add `alpha-sim::collision::collide_circles` (position correction, restitution
  impulse, closing-speed impact) and `collisions::ship_collisions`, which damages
  hulls and the nearest module above a closing-speed threshold. Collisions are
  mass-aware, have no team filter, and are intentionally dangerous.
* Give AI an avoidance nudge: `select_ai_targets` records the nearest ship in
  `AiAvoid`; `alpha-sim::ai::avoid` adds strafe-away and braking to the AI's
  control without touching turn/aim.
* Mirror the turn/strafe thruster mounts on all base hulls so thrust force points
  inward while exhaust exits outward. Document the rule for modders.

**Consequences:** ramming is a real tactic/risk and AI has a basic self-
preservation response; collisions can still happen because avoidance is local
and reactive. Collision damage may need tuning if it proves too lethal. Thruster
placement is now a visual/physical constraint, not just a stat choice.
Losing one of a symmetric pair of off-centre main drives creates asymmetric
thrust and can spin a ship out; this is accepted emergent damage, not
auto-corrected. Add explicit recovery FCS/assist later if it becomes
frustrating rather than interesting.

---

## 0022 — Text keyboard loop shell before hangar/art

**Context:** the combat prototype was a single hard-coded encounter; there was
no way to choose a scenario, retry cleanly or return to a menu without editing
data or restarting. Art/UI infrastructure does not exist yet.

**Decision:**

* Add `MainMenu`, `ScenarioSelect`, `Settings` and `ModsInfo` states plus
  result screens in `menu.rs`. They use a single centered text panel and
  keyboard navigation (up/down/W/S, Enter, Esc), so no mouse-picking or art
  dependency is introduced.
* `SelectedScenario` chooses the arena; the result screen can retry, advance to
  the next sorted scenario, return to the picker or the main menu.
* Add `RunStats` (time, hull, lost systems, starting hostiles) for the result
  screen, and `ScenarioDef.difficulty` as picker metadata.
* Settings are a stub: fullscreen is applied, master volume is stored but has no
  audio consumer, and input rebinding is explicitly marked as later work.
* Keep F5 reloading content from any screen; it returns to the main menu.

**Consequences:** the game now has a repeatable shell for testing combat and
future hangar work. Keyboard-only menus are intentionally temporary; mouse/UI
widgets can replace them without changing the state flow. Scenario difficulty is
descriptive until enemy tuning/encounter design uses it.

---

## 0023 — Fleet refit screen first, module effects later

**Context:** M3 was planned as a hangar with a hull picker, named loadout
presets, shields and utility effects, and a fourth support hull. Before any of
that, the mount/fitting model had no usable interface: the only way to try a
fit was to edit a scenario `.ron` file. Module effects (especially shields,
utility and weapon/engine balance) need extensive playtesting, and playtesting
needs the refit UI first.

**Decision:**

* The M3 interface is a **fleet refit screen** between scenario select and
  combat. It builds a `FleetRefit` from the selected scenario: one ship entry
  for the player and one per AI ally.
* **Hulls are fixed by the scenario.** The screen edits only modules
  (engines, weapons, armour, shields, reactors, utility) and never swaps hulls.
  This keeps scenario intent and later fleet composition meaningful.
* The screen is **mouse-driven**: fleet rows and mount sockets are picked with
  the mouse, and the selected hull is a world-space display that can be panned
  and zoomed. The fleet list, statistics and socket picker are floating UI
  panels above it.
* Every player-side ship is refittable, not just the directly flown one.
* The refit is a **runtime resource applied at spawn**, not a change to scenario
  data. Retry keeps it; choosing another scenario rebuilds it from that
  scenario's defaults; a content reload repairs loadouts that no longer build.
* No named loadout presets yet. Per-hull refits belong to the meta/overworld
  layer, where they can be saved with an explicit schema (M7).
* No power/heat model. Fitting constraints stay kind + size + tags + mass.
* No new hull. The three shipped hulls keep their current identities until the
  effect/balance pass has data.
* Shields, utility effects and the weapon/engine balance pass are planned
  together **after** the refit UI has been playtested. Parsing them without
  simulating them remains a known limitation.

**Consequences:** the refit loop is usable now and the socket picker lists only
modules that fit while comparing their stats side by side, so the effect pass
can be judged in play. Presets, shields, utility and power/heat remain open work; the
roadmap and docs mark them as deferred rather than forgotten. `FleetRefit` is
the seam for a future saved-loadout format: save it as scenario-independent
`ShipId` + mount/module IDs and validate on load.

---

## 0024 — Combat and fitting plan accepted; regional armour first

**Context:** the refit screen made fitting usable, but combat still had one global
hull pool, no regional armour, no weapon-mount types, no projectile physics, no
groups, no simulated shields and no energy. The detailed proposal lives in
[COMBAT_AND_FITTING_PLAN.md](COMBAT_AND_FITTING_PLAN.md).

**Decision:**

* Accept the combat and fitting plan as the direction for the next combat pass.
  Implement it in its milestones, keeping each step playable and testable.
* The plan supersedes 0023's "no power/heat model" clause: energy is in scope.
  Heat stays out of scope.
* Begin with **A1: structure and regional armour**. A ship has a global
  `structure` pool plus convex, non-overlapping hull regions with their own
  armour value and armour health. Armour plates reinforce a named region;
  `hull_bonus` remains an API-2 alias for a structure brace.
* Damage is resolved region → armour → structure. Only damage that reaches
  structure can damage internal modules; armour absorbed damage never does.
* Region polygons are hull data, validated as convex, counter-clockwise,
  non-overlapping and within the hull's allowed extent.
* Content API 2 remains loadable; new fields default and `CONTENT_API_VERSION`
  becomes 3 for new content. Mods using API-3 fields must declare it.

**Consequences:** armour is now a real fitting choice and damage is location
aware. Old mods and hulls without regions still behave as global-hull ships.
The remaining milestones (damage-type tuning, weapons, projectiles, groups,
energy, shields and the refit layer UI) are still pending and tracked in the
plan.

---

## 0025 — Weapon fitting ignores hardpoint/turret mount type

**Context:** the combat plan made weapon fitting depend on a weapon's `mounts`
list containing the mount's `mount_type`. That meant a hardpoint-only weapon
could not be placed on a turret mount and a turret-only weapon could not be
placed on a hardpoint, even when kind, size and tags matched. In the refit UI
this showed up as disabled entries and prevented otherwise sensible fits.

**Decision:**

* Weapon fitting is limited by mount **kind, size and tags** only.
* `mount_type` remains a mount property and affects behaviour through its arc:
  hardpoints have a small arc, turrets a large one.
* Every weapon has a required `turn_rate > 0` and slews inside its mount's arc.
* The weapon-level `mounts` field is removed entirely. There is no compatibility
  path: all content lives in this repository and is updated with the game.
* The picker no longer lists otherwise-fitting weapons as disabled for mount
  type; `BuildError::WrongMountType` is removed.
* The content API is bumped to 4 and the minimum accepted API becomes 4.
* The old `hull_bonus` armour alias is removed; use `structure_bonus`.

**Consequences:** players can choose a weapon for its role, size, tags, tracking
rate and arc rather than a separate hardpoint/turret compatibility list. The
weapon `mounts` field no longer exists.

## 0026 — Modules are disabled, never destroyed; the crew repairs in combat

**Context:** a module at zero health used to be lost for the rest of the
fight, with its bonuses removed. That made early system hits decisive and gave
a damaged ship no way back.

**Decision:**

* A module at zero health is disabled, never destroyed.
* The crew repairs during combat, one module at a time: offline modules first
  (finishing the one it started), then damaged working ones.
* Repair speed (`module_repair_rate`) and the health share at which a module
  comes back online (`module_online_fraction`) are global combat rules. A
  disabled module's armour, shield, reactor and battery bonuses return when it
  comes back online.
* Scenarios assume a full crew. The overworld layer will add a minimum crew per
  ship; fleets below it repair more slowly.

**Consequences:** focused fire on one ship's systems matters more than spread
damage, since the crew can only fix one thing at a time. The result screen and
HUD report offline systems instead of lost ones.

## 0027 — Hulls are drawn as their armour regions

**Context:** every hull was drawn as the same triangle scaled by `length`
(0007), while the armour regions and mounts described a different shape, so
modules and hit regions did not line up with what the player saw.

**Decision:**

* A hull's drawn shape is the union of its armour regions, filled in the
  faction colour; a hull without regions falls back to the triangle.
* Every mount must lie inside an armour region or on its border (validated).
* The base hulls were re-authored so their regions enclose all mounts. The
  existing rule that region vertices stay within `1.25 × radius` raised their
  collision radii (Kestrel 24, Vulture 23, Mauler 33, Bastion 92).

**Consequences:** what is drawn, what armour covers and where modules sit are
the same shape. Hits are still tested against the collision circle, so the
larger radii make small ships easier to hit than before.

## 0028 — Hulls collide as their armour regions; the collision radius is removed

**Context:** after 0027 hulls were drawn as their armour regions, but shots and
ship-vs-ship collisions still used a circle (`radius`), so shots hit empty
space at the circle's edge and passed through visible corners, and collisions
never spun a ship.

**Decision:**

* Shots (projectiles, hitscan and beams) hit where their swept path first
  enters an armour region, grown by the projectile's radius. Rocket blasts fall
  off with the distance to the nearest point of the hull.
* Ships collide where their regions overlap (separating-axis test). The
  response separates them and applies the restitution impulse at the contact
  point, including the angular part, so glancing impacts spin.
* The ship `radius` field is removed with no compatibility path, as in 0025.
  A bounding radius is computed from the regions for cheap rejection, AI
  spacing, target picking and placing UI. The `1.25 × radius` vertex rule goes
  with it.

**Consequences:** what is drawn is what gets hit and what collides, and the
larger radii from 0027 no longer make small ships easier to hit. Collisions
can now leave ships spinning.

## 0029 — Armour is not repaired in combat

**Context:** with crew repair (0026), a knocked-out armour plate came back
online and returned its armour and health to the region, which could even
restore a region that had been shot off. That undoes the main reward for
focusing fire on one side of a ship.

**Decision:** the crew never repairs armour plating during combat, whether
damaged or disabled. A disabled plate's bonus stays removed and the region
keeps its losses for the rest of the fight. Weapons, engines, shields, reactors,
batteries and utilities are still repaired as before.

**Consequences:** armour damage is permanent within a fight, so stripping a
region is a lasting advantage. Restoring armour belongs to between-fight repair
in the overworld layer.

## 0030 — Shield breaches never bleed or damage modules; internal damage is split from hull damage

**Context:** a shield collapse bled the breaking hit into armour and structure
and disrupted two random modules, so a breach was both random and unrelated to
how hard the shield had been overrun. Separately, the structure damage that got
through armour hurt the hull pool and the nearest module in full, so the same
damage was counted twice, one module absorbed every leak, and modules went
offline in a handful of hits.

**Decision:**

* A shield absorbs the hit that breaks it whole. The overflow, the damage
  beyond what the pool still held, scaled by the damage type's `overflow_factor`,
  lengthens the lockout and gives the breach a severity (overflow over shield
  capacity). After the lockout the shield recharges, absorbing nothing, and comes
  back up only once the pool holds `shield_restart_fraction` of its capacity
  (full by default). A first version restarted it empty, which put a shield
  under fire into a loop of breaches; that was changed.
* A breach causes no damage. Each module has a `grid_dependence` (default by
  kind) and is knocked out for `severity × dependence × shield_disruption_time`.
  The random selection and `shield_disruption_count` are removed.
* What gets through armour is split once by `hull_share` into hull damage and
  internal damage. The structure multipliers were raised by `1 / hull_share` so
  hull toughness stays the same. Internal damage is reduced by the struck
  region's exposure (intact armour protects what is under it), spread over the
  working non-plating modules around the impact with a distance falloff, and
  goes to the hull if no module can take it.

**Consequences:** modules survive far more hits (a fighter's first module goes
at about half the hits that kill it, a cruiser's much later), clusters wear down
together, and shield breakers like ion matter for the systems rather than the
hull. Numbers are first estimates to be balanced with more module and weapon
families. Armour layers, the armour floor and large-hit bias, and enclosed
armour regions that cannot be hit yet are the next steps of the damage rework.

## 0031 — Armour is crossed in layers; armour damage favours large hits; stripped plating keeps a floor

**Context:** a shot only ever met the region it entered, so enclosed regions like
the Bastion's `fore` and `core` could never be hit and plating there was wasted.
Armour damage was `D * A / (D + A)`, which saturates at the armour value, so a
heavy slug stripped plating no better than a light round, and a stripped region
stopped nothing at all, so armour tanking fell off a cliff in a long fight.

**Decision:**

* A shot with a direction crosses the regions along its path (at most
  `armor_max_layers`). The damage that gets through a region, less
  `armor_depth_loss`, meets the next; the last region reached decides what
  reaches hull and internals and where the internal damage is centred. Blasts
  and collisions travel inwards from the border point.
* Armour damage is `damage * armor_damage * size_factor`, with `size_factor =
  clamp((damage / armor_size_ref) ^ armor_size_exponent, min, max)`. Big single
  hits, especially slugs and torpedoes, tear plating open; small ones and beam
  pulses barely scratch it. Beams are penalised on purpose: they are a pressure
  weapon, not an armour breaker.
* A stripped region keeps `stripped_armor_floor` (8%) of its armour value.

**Consequences:** big guns and limited torpedoes become the way to bring down
large ships, heavy armour and layered hulls are durable against small weapons,
and enclosed sections and the plating in them matter. Overall time-to-kill
against small weapons rises (a fighter takes roughly twice as many pulse-laser
hits, the cruiser several times more autocannon hits), and beams are very weak
against armour. Numbers are first estimates for the balance pass.

## 0032 — Shots meet the shield bubble; the shield is a glass dome with ripples and a warp pass

**Context:** shield checks happened only after a shot had entered the hull, so
impacts landed on the hull outline and a shield could not be seen to stop
anything. With the shield staying a single global pool, there was room to make
it look like a thing in the world.

**Decision:**

* While a ship's shield is up, projectiles, hitscan beams and blasts hit the
  shield circle (`hull bound x 1.12`) instead of the hull. The impact point, and
  with it the spark and ripple, is on the bubble. A shield that is down is not
  in the way.
* The shield is drawn by a custom `Material2d` (`shield_dome.wesl`): clear
  glass that gathers opacity at the very edge, a faint energy lattice, a glossy
  highlight, and ripples that spread across the dome from every shield hit,
  stronger for heavier hits.
* A fullscreen pass (`shield_warp.wesl`, `FullscreenMaterial`, combat only)
  bends the picture inside each dome with a slight lens and the same ripples,
  so the ship under the shield shivers when it is hit.

**Consequences:** shots visibly stop at the shield, hits against shielded ships
register further out than before (the bubble is bigger than the hull), and the
look is data-free but shader-driven. The warp pass handles the 12 domes nearest
the middle of the screen.

## 0033 — Four slot kinds, sizes and weapon classes; thrusters are generic and allocated physically

**Context:** playtesting showed that it was unclear why a weapon would not fit
(fit depended on free-form `accepts` tags and the picker hid everything that did
not fit), every direction had its own thruster module and slot, shields were thin
(hulls only had small shield mounts), nearly every function had its own slot
kind, and fitted modules looked alike.

**Decision:**

* Slot kinds are `weapon`, `thruster`, `system` and `armor`. Shields, reactors,
  batteries and support modules are all `system` modules and fit any system slot
  of enough size, so big hulls carry big shields (shield cell, generator,
  projector; reactors and batteries likewise).
* A module fits when the kind matches, the slot is at least the module's size
  (small, medium, large) and, for weapons, the weapon class (`ballistic`,
  `energy`, `missile`) matches the slot's class or the slot has none. Tags stay
  as free metadata. Orientation (`mount_type`, `arc`, `blind`) never limits fitting.
* There is one thruster module kind. Which pilot channel a thruster serves
  follows from its slot: a non-negative least-squares-style fit per channel
  (`alpha-sim::thrust`) finds the thrusters that give pure motion, so any
  position and angle works, couples turn the ship, and losing a thruster is
  compensated where physically possible.
* The refit picker lists only what fits the slot; its header states what the
  slot takes. Modules draw a glyph by category (weapon class, thruster,
  shield, reactor, battery, support); armour trim shows the plating size.

**Consequences:** content files changed everywhere (no compatibility with the old
`accepts` / `control` format); flight feel changes slightly (a lost drive is
compensated; heavy lateral thrusters near the ends help turning); hull slot sizes
and the new module numbers are first guesses for the balance pass.

---

## 0034 — Campaign layer starts as one real-time system

**Context:** the combat and fitting slice is far enough along that balance now
depends on the economy and on what players can own and fit (the refit module
list must come from inventory and the local market, not all content). DECISIONS
0012 deferred any campaign or economy work. The design is in
`docs/CAMPAIGN_PLAN.md`.

**Decision:**

* The first campaign slice is one generated `System`: a region of space around a
  gravity well (usually a star), with planets, moons, belts and stations. Travel
  between systems comes later; ids that name a system use `SystemId` so a second
  system is additive.
* The player flies one fleet marker around the system in real time with pause
  (fixed-step campaign clock, time speed x0/x1/x10). Contact with a hostile fleet
  loads the existing combat arena; the result is written back to the system.
* Two scales: the system map uses compressed distances (crossing it takes
  minutes) and is separate from arena-scale combat. Flying the flagship at combat
  scale through the system is not planned.
* Bodies move on analytic orbits, so a position is a pure function of the seed
  and the campaign clock. Generation, orbits, markets and fleets live in a new
  deterministic, Bevy-free `alpha-campaign` crate. `alpha-game` only renders it
  and feeds it input.
* The system has a generated outer shell (Oort-cloud-like) that marks where
  things exist. Flying past it stays allowed; the background fades to black,
  nothing is reachable, and later supply and maintenance rules discourage it.
* Goods, station archetypes and (later) fleet templates are RON content,
  validated by `alpha-content`. Item prices derive from goods and recipes.
* Credits and per-faction reputation both exist; reputation gates shipyard stock
  and prices.

**Consequences:** `alpha-content` gains campaign definitions (additive, no
content API bump). A save format (`alpha-save`) and its fingerprint rule come
with the persistence milestone. Combat balancing stays deferred; numbers remain
placeholders until the economy exists. M7 and the first slice of M8 in ROADMAP
are pulled forward in this reduced form; war, colonisation and multi-system stay
deferred.

---

## 0035 — Campaign saves are snapshots over a regenerated system

**Context:** a campaign is a generated system plus the changes since it began.
Storing the whole generated system would bloat saves and make every change to
generation a save-format change.

**Decision:**

* A save is a RON text file: a schema version, a fingerprint of the content it
  was made with, and a snapshot of what changed (clock, player, stations'
  stock, people and owners, NPC fleets, fleets waiting to be rebuilt). The system
  is generated again from the seed on load.
* The fingerprint hashes every loaded content file. A save made with other
  content is refused with a clear message instead of being loaded against data it
  does not fit. Restoring also checks the save against the generated system.
* Writes go through a temporary file and a rename, so a crash cannot leave half a
  save.
* Format changes bump the version and add an upgrade step; older saves are
  upgraded one version at a time. There is one version so far.
* The game keeps its saves as named slots in `$ALPHA_SAVES` (default `saves/`),
  see 0040 and `docs/CAMPAIGN_UX.md` (U8). Loading is always paused.

**Consequences:** any edit to a mod makes older saves unloadable until the mod
is restored; during development that is the intended trade for never loading
inconsistent state. Save slots, autosave and a "load anyway" for modders can be
added without changing the format.


## 0036 — Fights are encounters of rounds; damage persists; standing replaces fixed relations

**Context:** campaign fights end only in victory or defeat, survivors come out
fully repaired and every ship joins every fight. Fights have no lasting cost, the
player cannot keep logistics or damaged ships out, and nothing moves a faction's
attitude. Reputation was decided in 0034 but never built.

**Decision:**

* Ships keep a **condition** (structure, armour per region, destroyed modules)
  across fights and saves. Repairs at a shipyard use up the missing share of the
  hull's recipe goods from the yard's stock, plus the build fee. This is the first
  sink for both credits and goods. NPC fleets repair for free at their own
  faction's stations for now.
* A contact starts an **encounter**: a pre-battle screen, then one or more
  rounds. Either side can start one; the player starts one with an engage order.
  The flow is the same in both directions, and the phases are typestates.
* Before each round each side picks the ships that take part; the rest wait in
  reserve and can be deployed during the round at the side's own edge (the AI
  does this by a strength rule).
* A ship **retreats** by reaching the arena edge behind its start while its main
  engine still gives forward thrust (the player confirms a prompt). The fleet
  retreat order flies there. When a side has no ships left in the round and at
  least one retreated, the encounter returns to the pre-battle screen.
* From the pre-battle screen a side can re-engage or try to **flee**. The odds
  come from the fleeing side's slowest ship against the pursuer's fastest, minus
  fatigue. Success leaves the pursuer stunned on the map for a few seconds.
  Failure starts a breakaway round: the fleeing ships start on the pursuer's
  half facing their own edge, with the retreat order set, and the pursuer flies
  in from its own edge behind them.
* Ships enter a round by flying in from beyond their own edge (in formation at
  the start, one by one as reinforcements) and leave by flying out past it.
  While doing so they are shrouded: they cannot be hit, fire, be targeted or be
  steered. Only the fleeing side of a breakaway round starts in place.
* **Fatigue** builds on every side with each re-engage and breakaway round. Each
  level cuts thrust, weapon recharge and shield regeneration by a few percent,
  and it decays over game days.
* Per-faction **standing** replaces the static `relation` in every campaign check
  (tiers, spread, docking, interception), banded hostile, neutral and friendly.
  Trade raises it; attacking or destroying a faction's fleets lowers it.
* Saving is not possible during an encounter.

**Consequences:** the encounter becomes campaign state with its own phases, and
the battle result reports ships individually. The enemy AI does not decide to
retreat by itself yet. All numbers (flee odds, fatigue, stun, standing swings,
repair share) are placeholders in content.

## 0037 — A galaxy of systems with free interstellar flight and launch windows

**Context:** the campaign is one star system. Travel between systems was left
open: a lane graph, or free flight on an interstellar map.

**Decision:**

* **Free flight.** A galaxy holds 15 to 30 generated systems. Between them the
  fleet flies on an interstellar map. Interstellar space is modelled as one more
  `System`: its well is the galactic core, its bodies are the star systems, it
  has no stations, and its fleets are whoever is in transit. Flight, the map,
  interception, encounters, flee and stun all work there unchanged.
* **Launch windows.** The star systems move on slow closed-form galactic orbits
  with different periods, so the distance between two systems rises and falls.
  Routes open and close; the player and NPC traders time their trips.
* **Jumps are deliberate.** Beyond a system's shell, J jumps out to the
  interstellar map; near a system there, J enters it at its shell.
* **Every system is simulated**, not only the one the fleet is in, at the same
  rules (a coarser rate for distant systems only if measurements demand it).
* **Saves during alpha.** A format change bumps the save version and older
  saves are refused with a clear message; there are no migrations while the
  game is in alpha. This replaces the migration hook of 0035.

**Consequences:** fleet ids become unique across the galaxy and contracts name
their system. Visibility (sensors, signature, running dark, smuggling) is a
later milestone that builds on the interstellar map.

## 0038 — Traders and deliveries across the galaxy

**Context:** with the galaxy simulated and jumps in (0037), a system still
traded only with itself, and a delivery contract gave ten days whatever the
distance, so the player had to hold the goods before accepting it.

**Decision:**

* **Traders cross.** A trader scores a job to another system as it scores a
  local one, profit over days, with the whole trip counted: to the pickup, out
  to the shell, across the interstellar map to where the target will be when it
  gets there, and in. It flies out radially, jumps beyond the shell and appears
  beside its system's marker as the player does, flies as a fleet of the
  interstellar map (so the player can meet and engage it there), and enters the
  target system on the side it came from. Launch windows therefore matter to
  traders too.
* **Traders see every market at once.** A shortcut: price news does not travel.
  It is the first thing visibility should replace.
* **A trader destroyed in transit is not rebuilt**, since interstellar space
  has no yard.
* **Deliveries look at the galaxy.** A station short of a good asks for it if
  any open station in the galaxy has that much. The distance behind the premium
  is the flight at cruise speed. The time allowed is `delivery_days` plus
  `delivery_slack` times the flight there and back, so it can be done after
  accepting. (Since the second audit the clock starts when the job is taken
  and the flight counted is from the taking station to the goods and on to
  the asking station; the offer keeps its own expiry date.)
* **Save format 3:** plans of traders in flight are saved; older saves are
  refused (0037).

## 0039 — Systems are sized against demand and traders are sized to the flow

**Context:** with the galaxy simulated, 16% of stations were alive at day 600
(50% in a lone system): supply met demand in few systems, and a trader could
not carry what a system used.

**Decision:** the generator scales producers until each good is made 20% faster
than the system uses it, then scales the whole system to a flow budget of
volume per day that its traders can move. Haulers are about nine times bigger.
Only `interstellar` trader templates cross between systems. Traders score jobs
by the relative price gap times the volume, per day, and count goods already
under way.

**Consequences:** an archetype's `size` range is the size the station is drawn
with before balancing, and only cores and exchanges keep it in proportion.
Core worlds are smaller (6 to 20). Details and measurements in
`docs/ECONOMY.md` (C11).

## 0040 — A UX pass over the campaign

**Context:** the campaign UI is still the C2 prototype and the Stage 2 features
(fights, contracts, the galaxy, traders) have outgrown it.

**Decision:** nine milestones (U1 to U9), designed in `docs/CAMPAIGN_UX.md`:
click-to-fly interaction without interaction radii (touching only interacts
when selected or wanted by the other party; manual steering only pauses
auto-flight), a free and strategic map, a persistent log and a cleaner HUD, a
hail before every fight and an after-battle report, an inventory-style station
screen where yards also buy the items they want, an escape menu with save
slots, and an intel screen with pins. J stays a button for leaving a system.

**Consequences:** the save format bumps once (version 4, with the slots);
older saves are refused as usual.

## 0041 — Mining is an arena run, and hazards are content

**Context:** belts were scenery, and nothing on the map could hurt a fleet. The
economy rework needs ore the player and, later, NPCs can get from belts, and
systems that are more than a star and some orbits.

**Decision:** mining is a short arena scene (`MiningRun`, typestate like the
encounter): rocks crack under fire, weapons differ in the ore they spare
(`mining_efficiency`), salvage rigs pull ore in, and the ore fills the hold. A run
costs game time at a fixed rate and the damage the rocks do. Belts carry an ore
and a richness. Hazards are a content kind: a zone of a star system with a
`damage` (share of each ship's structure per day) or `slow` effect, protection as a
module effect (`HazardProtection`, stacking as `(1 - a) * (1 - b)`), and an
`avoid` flag that makes auto-flight and NPC fleets detour round the zone. Every
star has a corona zone; rules scatter more round giants, belts and open space;
anomalies are plain bodies with tags.

**Consequences:** `System.zones` and `BodyKind::Anomaly` are generated, so
generation changed (save version 9, golden hash in `snapshot.rs`). Hazard damage
never takes a ship below 5% structure. The detour is one zone at a time with no
path search, and an avoided zone is only placed where it cannot touch a station's
orbit or another avoided zone. Not built: hazards inside a mining run, ring
zones, NPC miners and passive mining (all wait for the economy rework). Design
and build order in `docs/GALAXY.md`.
