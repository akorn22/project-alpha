# Campaign plan

Status: **accepted in DECISIONS 0034, 0035 and 0036. C0 to C7 are built; Stage 2 (C8 to C11, see the end of this file) is planned.**

This plan covers the campaign layer, starting from the smallest playable point:
**one generated star system** the player's fleet can fly around in, in real time
with pause, with stations and planets at persistent locations, NPC fleets, markets
and an economy. Travel between systems comes later and is only kept possible
here. It pulls the M7 meta layer and a first slice of M8 (universe) forward.

## Decisions taken

* One player fleet that moves together.
* Real time with pause. No turn or day steps for the player.
* A `System` is a region of space around a regional gravity well (mostly a star;
  binaries and other wells are allowed by the model). It is the unit of
  generation, simulation and saving.
* Bodies and stations have persistent locations: a body's position is a pure
  function of the system seed and the campaign clock.
* Credits and per-faction reputation both exist. Reputation gates shipyard stock
  and prices; credits pay for everything.
* Two scales (confirmed): the player flies a fleet marker on the system map;
  contact loads the existing combat arena. Distances are compressed so crossing
  a system takes minutes, not hours.
* The base clock is one game hour per real second at x1 (a starting value, easy
  to change).
* The system has a natural outer barrier (an Oort-cloud-like shell), but flying
  past it is allowed. Beyond it there is nothing to reach.
* Inter-system travel is out of scope now. Anything that names a system uses
  `SystemId`, so a second system and a jump later are additive.

## Goals and non-goals

Goal: generate a system from a seed, fly in it, dock at stations, trade and
refit from what you own or the local market, meet NPC fleets that trade, patrol
or raid, and fight them in the existing combat state. Leaving the game and
coming back finds the same system, the same clock and the same economy state.

Non-goals: combat balancing (numbers stay placeholders until the economy
exists), more than one system, colonisation and station building, faction war,
multiplayer, gravity acting on ships.

## Principles

* **Sim crate, no Bevy.** New `alpha-campaign` crate, deterministic and
  headless, like `alpha-sim`. System state, generation, orbits, economy and
  fleet behaviour live there with unit tests. `alpha-game` renders it and feeds
  it input.
* **Seeded, closed-form positions.** Everything derives from one `u64` seed via
  `alpha_sim::Rng`. Orbits are analytic, not integrated, so positions at any
  time are exact, never drift, and a save needs only the clock.
* **Fixed-step clock.** The campaign sim advances at a fixed step scaled by a
  time-speed setting (pause = 0, then x1, x10, ...). The same seed and the same
  steps always give the same state. Wall-clock time never enters the model.
* **Data-driven.** Goods, recipes, body and station archetypes, fleet templates
  and name tables are RON definitions in mods, loaded and validated by
  `alpha-content` (errors name file and definition, per DECISIONS 0002).
* **Abstract at a distance, concrete up close.** NPC fleets far from the player
  are a position, a velocity and a plan. They become `ShipSpawn`s in a combat
  scenario only when an encounter starts.
* **Typestate where it removes flags.** Player phases (`Flying`, `Docked`,
  `InEncounter`) are types, so "buy while flying" does not compile.
* **Economy is a balance tool.** Item prices come from goods and recipes, not
  hand-set numbers, so module stats and prices can be tuned against each other
  later.

## Two scales

A realistic system is mostly empty space, and combat is arena-scale. The system
map therefore uses an **abstract compressed scale**: bodies are small dots on
orbits a few thousand game units across, and the player's fleet is one marker
with a high cruise speed. Contact with a hostile fleet (or a deliberate
"engage") loads the existing combat arena with both fleets and returns to the
map afterwards. Docking happens inside a station's dock radius. The combat
state stays untouched.

Compression is a content-level tuning: orbit radii come from a per-star-class
range and the fleet cruise speed is set so the longest in-system trip takes a
few real minutes at x1. Moons and stations stay far enough from their parent to
be selectable, even where that is unrealistic.

## The system edge

Flying into empty space is legal and always stays legal; it is just pointless.

* **The barrier.** Each generated system has a cloud shell at `edge_radius`
  (seeded from the star class, a few times the outermost body's orbit),
  rendered as a faint band of debris. It marks where the system ends in the
  sense that nothing exists beyond it: no bodies, stations or fleets spawn or
  travel there, and no encounter is generated for the player there.
* **Beyond it.** The map keeps going with no wall and no teleport. The
  background darkens gradually with distance from the well, from the barrier
  outward to full black, so the player sees they are leaving. There are no
  destinations: flying forever reaches nothing.
* **No free fuel cost yet.** In the first version leaving has no penalty. When
  supply and maintenance are added they apply by distance from the nearest
  station (and so make deep space steeply expensive); that mechanism is part of
  the later supply system, not this plan.
* **Technical limit.** Positions are f64 in the sim. The render and camera
  position are recentred on the player to keep f32 precision. A hard cap on
  distance (far beyond anyone's patience) clamps the position instead of
  letting values grow without bound; the player never sees it.
* **Multi-system later.** The same shell is where a jump drive spools or a lane
  begins once travel exists; the edge is a natural place for it.

## Parts

### 1. System model (`alpha-campaign`)

* `System { id, seed, name, wells, bodies, stations, factions }`.
* `Well`: the gravity centre (star: class, luminosity band). Usually one;
  binaries orbit a shared barycentre.
* `Body`: id, kind (`Planet`, `Moon`, `Belt`, `Anomaly`), parent (a well or
  another body), orbit, radius, and tags that drive economy (ore-rich,
  habitable, gas giant, ...).
* `Orbit { radius, eccentricity, phase, period, direction }`: position at time
  `t` is closed form from Kepler's equation
  (<https://en.wikipedia.org/wiki/Kepler%27s_equation>), with the circular case
  as a fast path. A moon's position is its parent's plus its own orbit.
* `Station`: archetype (content), anchor (orbits a body, or sits at a Lagrange
  point, or is free), `Market`, `Shipyard`, owning faction.
* `edge_radius` and a `darkening` falloff (distance over which the background
  fades to black) are part of `System`, generated from the seed.
* Belts are a ring (inner and outer radius) rather than bodies; fields inside
  them are an encounter and mining concern, not individual entities.
* IDs are small newtypes. No Bevy entity references in the model.

### 2. System generation

Input: seed, `SystemParams` (body count range, star class weights, faction
count). Steps:

1. Pick the well(s) from content weights.
2. Lay out orbits outward with roughly geometric spacing and jitter
   (Titius-Bode style, <https://en.wikipedia.org/wiki/Titius%E2%80%93Bode_law>),
   leaving belt gaps; classify each body by orbit zone (hot rock, temperate,
   cold giant).
3. Add moons within a fraction of the parent's Hill sphere
   (<https://en.wikipedia.org/wiki/Hill_sphere>) so orbits never cross.
4. Pick station sites by body tags and weights from content (mining outpost
   near ore, agri on habitable, refinery, shipyard, hub), then production lines.
5. Assign factions to stations, ensure at least one shipyard and one market
   that buys and sells basic goods so the start is never a dead end.
6. Set `edge_radius` from the outermost orbit times a seeded factor, and add
   the cloud shell as a band of seeded debris points for rendering.
7. Names from content tables, deduplicated.

Tests: same seed gives the same system; no two orbits of one parent overlap;
moons stay inside the Hill fraction; every station has an anchor and a market;
`edge_radius` is larger than every body's apoapsis and station anchor;
generation of 1000 seeds never panics and always passes the "not a dead end"
check.

### 3. Goods and markets

* `GoodDef`: id, name, base value, volume, tags. Modules and hulls are *items*
  with a derived cost (part 6), not goods.
* `Market` per station: per good `stock`, `target_stock`, `production`,
  `consumption`, current `price`.
* Price rule: `price = base * f(stock / target_stock)`, a clamped curve, same for
  buying and selling except a station spread. One function, unit tested at the
  edges (empty, full, zero target). Reputation adjusts the spread.
* Each economy tick: stock += production - consumption, clamp at zero, update
  prices. Economy ticks run on the campaign clock (for example once per game
  hour at the base speed), not per render frame.
* Player trades move stock and so move price; that feedback is the whole
  anti-exploit story for now.

### 4. Economy planning

The design lives in `docs/ECONOMY.md` (draft, decisions pending). Summary of
the open points it answers:

* Production consumes inputs from the first version, with a short chain (raw,
  refined, component). Free production makes every route equally good.
* Money supply: where credits enter (bounties, contract rewards, mining) and
  leave (refit fees, repairs, upkeep). Without sinks, prices only inflate.
* A headless test that runs a long stretch of campaign time on many seeds and
  asserts no market sits at zero or full stock beyond a limit. It is the
  economy's regression guard and the main tool for the later balance work.

### 5. NPC fleets

* `Fleet { faction, ships: Vec<ShipSpawn>, role, position, velocity, plan }`,
  roles `Trader`, `Patrol`, `Miner`, `Pirate`.
* Movement is steering toward a target in system space (station, body, patrol
  point) at the fleet's cruise speed, advanced on the fixed step. Docked fleets
  trade at the station market.
* Traders pick the best profit between stations in this system and carry stock
  between markets; that couples the markets to each other. Patrols loop between
  faction stations. Pirates wait at a belt or Lagrange point.
* Fleets are built from goods at faction yards (see `docs/ECONOMY.md`), so a
  faction cannot grow without limit and losses cost real stock.
* Encounters: when the player and an NPC fleet come within contact range and
  relations allow it, build a combat scenario from both `ShipSpawn` sets and
  enter the combat state. Results (losses, loot, survivors) write back into the
  system.

### 6. Items, inventory, reputation and the refit hook

* `Inventory`: counts per module id plus owned hulls with their loadouts. Money
  and per-faction reputation live in `Player`.
* Item cost: sum of recipe goods at base value times a margin. `ModuleDef` and
  `ShipDef` get an optional `recipe`; items without one need an explicit `cost`.
  Validation requires one of the two for campaign mods only.
* Reputation: an integer standing per faction, moved by trade, kills and
  contracts. It gates which shipyard stock is offered and adjusts the spread.
  Start with three bands (hostile, neutral, friendly); anything finer is later.
* **Refit picker source.** `hangar::refit::visible_modules` iterates
  `db.modules()` today. Give it an `ItemSource`: scenarios pass `AllContent`;
  the campaign passes `OwnedAndLocal { inventory, market }`. Fitting check,
  sorting and grouping stay as they are; the picker also shows count and price
  and greys out what cannot be afforded. `show_all` stays in scenarios and is
  off in the campaign.
* Fitting moves a module from inventory to the hull; unfitting returns it.

### 7. Persistence (`alpha-save`)

* Versioned schema with explicit migrations (as listed in ARCHITECTURE).
* A save is `{ version, content_fingerprint, seed, clock, delta, player }`.
  The system itself is regenerated from the seed, since orbits are closed form
  and need only the clock. `delta` holds what differs from a fresh generation
  (market state, fleets, owned items, reputation). A worldgen change is caught
  by the content fingerprint instead of corrupting a save.
* Load refuses on a fingerprint mismatch and lists the missing mods.

### 8. Game integration (`alpha-game`)

* Background: a shader or clear-colour factor driven by distance from the well,
  1.0 inside the barrier and fading to black beyond it (see "The system edge").
* New `AppState` branch `Campaign`. The existing `Playing` state is reused for
  encounters and returns to `Campaign`. A `CampaignPhase` typestate covers
  `Flying`, `Docked` and `InEncounter`.
* System view: well, bodies on their orbits, stations, fleets, the player marker
  with a move-to / follow order and the time-speed control (pause, x1, x10).
  Reuses the existing camera, glyph and FX plumbing; no new art for the first
  version (dots and rings).
* Station screen: market table, shipyard, refit (the existing hangar with the
  campaign item source).
* `CampaignPlugin` owns a `Resource` for the campaign state and advances the
  fixed step; all logic stays in `alpha-campaign`.

## Milestones

Each is testable alone and keeps scenarios working.

| | Scope | Exit check |
|---|---|---|
| C0 (done) | DECISIONS 0034; empty `alpha-campaign` crate; content defs and validation for goods and station archetypes. Star, body and name tables arrive with C1 and fleet templates with C5, when their fields are known | `alpha-validate` loads good campaign content and rejects bad |
| C1 (done) | System model, orbits, generation (parts 1 and 2), `alpha-campaign` only; see "As built" | determinism, no-overlap, dead-end and 1000-seed tests pass; a debug bin prints a system |
| C2 (done) | `Campaign` state in `alpha-game`: render the system, clock with pause and speeds, fly the player marker | open a seed, watch bodies orbit, fly to a station and back, pause freezes everything, fly past the barrier and see the background darken with no wall |
| C3 (built) | Per `docs/ECONOMY.md`: station size, population and faction ownership, markets with dynamic prices, goods grades, production, docking and trade UI (no balancing yet) | soundness, conservation and determinism tests pass; dock, buy, sell, watch prices move; starve a station and its population falls |
| C4a (built) | Recipes, tiers, cargo hulls and holds, campaign start, shipyard purchases (modules and hulls) with market-derived prices | buying uses up yard stock and raises the next price; hold capacity follows the fleet |
| C4b (built) | The refit screen takes the campaign: spare modules as the picker's source, fitting moves modules between hold and hull, Done returns to the station | refit in a campaign shows only owned items; capacity and money stay consistent |
| C5 (built) | NPC fleets: traders, patrols, pirates from content; traders move stock by price signals | markets couple; same seed and time give the same fleets. Fleets built from goods and miners are not built |
| C6 (built) | Encounters into the combat state, results and loot written back | fight a pirate, lose a ship, come back and see it gone |
| C7 (built) | `alpha-save`: save, load, migrations hook, fingerprint check | start, earn a ship upgrade, quit, load, same system and clock (the M7 exit) |

Later (not planned in detail): a second system and jumps, which means a `Galaxy`
holding several `System`s and a travel phase; contracts and missions; faction
conflict.

C1, the pure parts of C3, and C5 are `alpha-campaign` only and can be handed off
as mechanical tasks once their interfaces are fixed (see the agent-delegation
notes). C2, C4 and C6 touch Bevy state and the refit code, so those stay
hands-on.

## As built (C0, C1)

Where the code differs from the parts above:

* One `Well` (a star), not a list; binaries are later.
* `BodyKind` is `Rocky`, `Giant` or `Belt`; a moon is a body with a `parent`.
  A belt is one body on a circular orbit plus an `inner`/`outer` radius.
* Stations anchor to a host body (orbiting it). Lagrange and free-floating
  anchors are not built.
* Faction ownership of stations is not assigned yet; it arrives with the economy
  and NPC fleets.
* The system stores `edge_radius` and `darkening_span`. The debris band of the
  shell is drawn by the renderer from the system seed, not stored.
* Generation parameters are one `system_gen` content definition (lowest id wins,
  like `combat`), with star classes and name table inside it. Orbit spacing is
  validated so slots and belts can never overlap.
* Station placement: a shipyard first, a random fill that only uses archetypes
  whose `site_tags` fit the host, then a supply-closure pass that adds a producer
  for every consumed good. If no body fits a needed archetype, its tags are
  granted to a random planet (marked as a shortcut in the code).
* The fill is not balanced yet: untagged archetypes fit any body and so
  dominate (several refineries per system). Left as is: specialised and
  lopsided systems are intended, and balancing waits for the global model
  (`docs/ECONOMY.md`).
* `cargo run -p alpha-campaign --bin alpha-system -- <mods dir> [seed]` prints
  a system.

C2 as built: main menu "Campaign (prototype)" starts a system (seed from
`ALPHA_CAMPAIGN_SEED`, otherwise the clock). The campaign simulation steps at a
fixed 60 Hz from real time, independent of Bevy's fixed schedule. Controls: WASD
or arrows fly (cancels a move order), right-click moves to a point, wheel zooms (the controls changed in the UX pass: `docs/CAMPAIGN_UX.md`),
Tab shows the whole system, Space pauses, 1/2/3 or `[` `]` set the speed
(x1 = one game hour per second, x10, x100), Esc leaves. Markers keep a minimum
pixel size at any zoom; orbit lines and moon/station labels fade in as you zoom
closer. Beyond the shell the sky dims to a floor of 6 % and the HUD warns.
Starts paused beside the first shipyard. Docking and stations' contents are C3.

## Risks

* **Scale mismatch** between system flight and combat. Mitigated by the
  abstract-scale decision above; revisit only if the abstraction feels wrong in
  play.
* **Economy degeneracy** (one route wins forever, or everything collapses).
  The headless stability test is written before the first trader exists.
* **Real-time economy vs pause.** Everything advances only on the campaign
  clock, so pause is exact and tests can run faster than real time.
* **Save compatibility** with changing generation. Content fingerprint plus
  delta saves; expect to break saves freely until C7.
* **Refit picker regression** when it gets a second source. Keep the existing
  `visible_modules` tests and add owned/local variants beside them.
* **Scope creep into M8** (war, territory, colonisation, multi-system). Out of
  scope here.

## Open questions

1. Exact cruise speed and orbit compression: tune by feel in C2; nothing to
   decide now.
2. Should NPC fleets ever be generated beyond the barrier (a lone derelict as a
   rare easter egg)? The plan says no for now.
3. Do you want DECISIONS 0034 written now (scope, two scales, edge rule), or
   after C0 starts?

## Stage 2 (C8 to C11)

The UI pass over all of it is designed in `docs/CAMPAIGN_UX.md` (DECISIONS 0040). Accepted in DECISIONS 0036 (C8) and 0037 (C10). C8 and C9 are built (see the notes below). After C11: visibility (sensors, signature, running dark, smuggling) on the interstellar map; supply and fuel by distance. Order chosen: consequences, contracts, a second
system, then the economy balance pass. Combat balance stays deferred.

| | Scope | Exit check |
|---|---|---|
| C8a | Persistent ship condition (structure, armour regions, destroyed modules) for player and NPC ships; repairs at a yard that use up recipe goods plus the build fee | take damage, see it at the next fight, repair, credits fall and yard stock drops |
| C8b | Encounter flow: engage order, pre-battle screen with ship selection, reserves deployed mid-fight, retreat at your own edge, flee with breakaway rounds, fatigue | deploy only the warship and bring the Tender in later; retreat and re-engage with fatigue; flee (one breakaway, one escape); engage a trader that tries to flee |
| C8c | Per-faction standing replacing static relations in every campaign check | attack a neutral trader, become hostile, get refused at its station and chased by its patrols |
| C9 | Contracts generated from state: deliveries from short stations, bounties on nearby hostile fleets; a job board tab | complete a delivery and a bounty; let one expire and lose standing |
| C10 | DECISIONS 0037: a galaxy of 15 to 30 systems; C10a galaxy model and every system simulated; C10b J at the shell, the interstellar map, launch windows readout; C10c save version 2 (older saves refused); C10d traders between systems (built) | leave, fly to another system in a good window, trade there, come back to prices that moved for a reason |
| C11 (built, see ECONOMY.md) | Generator sizes producers against demand (including imports over lanes); credits created and destroyed per day | at least 90% of stations alive at day 600 over 40 seeds, as a test |

### C8 design notes

* **Order.** Damage comes first because ships carry their condition between the
  rounds of one encounter.
* **Condition.** Campaign ships become a hull spawn plus a condition, in the
  campaign, the snapshot and the refit hand-off. The game reads the combat health
  of every player ship at the end of a round and applies the condition at the
  next spawn. A destroyed module stays fitted but cannot fire until repaired or
  swapped.
* **Encounter model.** Pure, in `alpha-campaign`. Two sides (attacker, defender);
  each ship is in reserve, deployed, retreated or destroyed; each side has a
  fatigue level. Phases are typestates (pre-battle, round, resolved). The round
  result reports every ship's outcome and condition; salvage and loot are applied
  once, when the encounter resolves.
* **Pre-battle screen.** Both fleets with each ship's condition. The player picks
  who takes part and chooses engage, re-engage (after a full retreat) or flee. The
  AI deploys its combat ships and keeps cargo-only hulls back; traders try to
  flee, patrols and pirates fight.
* **Reserves.** Listed in the tactical overlay, deployed with a click at the
  side's own starting edge. The AI deploys one when its deployed hull value falls
  below the other side's.
* **Retreat.** The edge behind each side's start. A ship is eligible while its
  main engine gives forward thrust. The flown ship gets a prompt at the edge; the
  fleet retreat order flies AI ships there and they leave on arrival. When the
  flown ship is out, control moves to another deployed ship, or the tactical view
  if none is left. The enemy choosing to retreat by itself is deferred.
* **Flee.** Odds from the slowest fleeing ship against the fastest pursuer, minus
  fatigue. Success: no fight, the pursuer is stunned on the map for a few seconds
  and the leave-alone cooldown applies. Failure: a breakaway round, the fleeing
  ships deploy by the pursuer's edge with the retreat order set. An NPC the
  player engaged flees by the same rule.
* **Fatigue.** Plus one per re-engage and per breakaway round, for every side.
  Each level cuts thrust, weapon recharge and shield regeneration by a few
  percent; it decays over game days and is stored per fleet.
* **Standing.** An integer per faction, seeded from the faction's relation and
  banded hostile, neutral, friendly. Trade raises it (capped per day); engaging a
  non-hostile fleet lowers it at once; destroying a fleet lowers it more with its
  faction and raises it a little with the factions hostile to it.
* **Saves.** Each milestone adds its fields with defaults and bumps the save
  version with an upgrade step. Saving is refused during an encounter.

### As built (C8a)

* The condition is an optional field on `ShipSpawn` (`ShipCondition`: structure
  share, armour share per region, damaged modules by mount and module id), not a
  separate campaign ship type. Player ships, NPC fleets, saves and the refit
  hand-off all carry it without changes, and a scenario could author a damaged
  ship. An undamaged ship writes no `condition` in a save, so older saves load
  as they are and the save version stays 1.
* The game reads every surviving ship's condition at the end of each frame of a
  campaign fight and writes it back with the result; a ship spawns from its
  condition (modules first, so offline plating has dropped its bonus before the
  region's share is applied). Shields are not part of it.
* Repairs are a third station tab at yards (Goods, Shipyard, Repair): one
  ship at a time, fully. The price is the damaged share of each part's recipe
  (hull share for structure and armour together, module share for each damaged
  module) bought as one order at the yard, plus the build fee. The tier gate
  does not apply to repairs.
* The refit refuses to unfit or replace a damaged module (spare modules have no
  condition, so that would repair it for free).
* NPC fleets are repaired for free while docked at a station of their own
  faction (marked as a shortcut). Pirates never dock, so they stay damaged.
* Measured: with seed 4 a Tender at 55% hull damage plus one heavy thruster
  down costs about 71,700 to repair, against a new Tender hull at 114,000 and a
  starting purse of 2,000. Item prices against the purse are still open: C11
  sized supply against demand but did not touch prices or the purse.

### As built (C8b, steps 1 and 2: encounter model and pre-battle screen)

* `alpha-campaign::encounter::flow` holds the encounter: `Encounter<PreBattle>`
  and `Encounter<Round>` share per-ship statuses (reserve, deployed, destroyed)
  for both sides and a round count; `EncounterState` is the phase the campaign
  is in. The clock does not advance during an encounter, and a save is refused.
* A hostile fleet that catches the player, or the player pressing **G** near
  any fleet (within 120 units), opens the pre-battle screen. The player toggles
  who takes part (Space) and fights (Enter); an attack the player started can
  be called off (Esc) before the first round, which gives the usual respite.
* A round fights only the deployed ships. Damage is written back after every
  round. While both sides have ships left the encounter returns to the
  pre-battle screen; when one side has none it ends with the usual salvage,
  loot and losses. A lost flagship with ships left in reserve or alive no
  longer ends the encounter.
* The NPC side deploys everything for now (marked as a shortcut). Reserves
  during a round, retreat, flee and fatigue are the next steps.

### As built (C8b, step 3: reserves)

* `Campaign::reinforce(side, index)` moves a reserve ship into the round being
  fought: it gets the next arena slot and starts 250 units inside its side's
  own edge of the arena, in the next lane.
* The player's reserves are listed as buttons in the tactical view (Tab); a
  click sends that ship in as an AI wingman.
* Once a second, the enemy sends its first reserve in while the structure left
  on its ships in the round is below the player's. With the NPC side deploying
  everything (the step 1 shortcut) it has no reserves yet, so the rule only
  acts once NPC fleets hold ships back.
* A side whose deployed ships are all gone ends the round even with reserves
  left; the encounter then returns to the pre-battle screen.

### As built (C8b, step 4: retreat)

* Each side's retreat band is the 200 units along the arena edge behind where
  it started (`Arena::at_retreat_edge`). A ship can leave there while a working,
  undisrupted engine pushes it forward (`campaign::retreat::can_retreat`).
* The flown ship gets a prompt in the band ("Y: retreat from the fight", or
  that its main engines are down). Wingmen under the fleet's retreat order fly
  to the band and leave on arrival. `FleetOrder::Retreat` now means "fall back
  to our edge" in every fight; the old "turn away from the threat" steering is
  gone.
* When the flown ship is destroyed or leaves, the first ship of the fleet still
  in the arena is flown instead.
* A campaign round now ends when one side has no ship left in the arena
  (destroyed or retreated), read straight from the tally; campaign fights no
  longer go through the Dead and Victory states. A retreated ship keeps its
  damage and is available in the next pre-battle phase.
* The combat feed reports a ship that left as "… left the fight", not
  destroyed (`ShipLeft` message).
* Hostile ships never decide to retreat yet (deferred, as planned).

### As built (C8b, step 5: flee, breakaway, stun, fatigue)

* The numbers live in an optional `encounter` block of the `combat`
  definition (`EncounterRulesDef`, documented in `docs/MODDING.md`).
* **Flee** (F on the pre-battle screen) is for the whole fleet: every ship
  still alive has to get away, chosen for the next round or not. The chance is
  `flee_base` times the fleeing side's slowest top speed over the pursuer's
  fastest (forward thrust of working engines over mass and drag, as the refit
  screen computes it), less the fleer's fatigue, clamped to `flee_range`. The
  roll is seeded from the system seed, day, fleet and round, so it is
  reproducible.
* **Success** ends the encounter; the pursuer cannot move on the map for
  `stun_days` and the usual respite applies. If the player got away from it,
  the player cannot engage anyone while stunned either.
* **Failure** is a breakaway round: every ship of the fleeing side starts on
  the pursuer's half facing its own edge (changed in step 6; it first started
  behind the pursuer, which let it shoot the pursuer in the back), the pursuer
  deploys its chosen ships (all of them if it chose none) at its own edge. Fleeing wingmen start under the fleet's retreat
  order; fleeing hostiles get the new `AiOrder::Retreat`, fly to their edge and
  leave there.
* **Traders** the player attacks always try to flee when the player chooses to
  fight; patrols and pirates fight.
* **Fatigue** is a level on the player (`Player.fatigue`) and on each NPC fleet.
  Every side gains one when a fight is taken up again after a round and on a
  breakaway round; it wears off by `fatigue_decay_per_day`. In the arena each
  level costs `fatigue_malus` of thrust, weapon recharge (cooldown, burst
  interval, reload) and shield regeneration, down to `fatigue_floor`. It is
  applied to every ship as it enters a round, reinforcements included. The
  pre-battle screen shows both sides' fatigue and the chance to flee.
* New save fields (fatigue, stun) default to zero, so older saves still load.

### As built (C8b, step 6: fly-in, fly-out and the breakaway layout)

Added after playing step 5.

* A breakaway round places the fleeing side ahead, on the pursuer's half,
  facing its own edge; the pursuer starts at its own edge behind it.
* Every ship entering a round, at its start or as a reinforcement, appears
  2,000 units beyond its side's edge and flies to its place at 700 u/s with
  engines on full; a round's ships keep their formation because they all start
  the same distance out. The fleeing side of a breakaway round starts in place.
* A retreating ship flies out past its edge the same way and is gone once
  there; control passes on at once, and the round ends only after the last one
  is out.
* Ships in transit are `Shrouded`: projectiles and beams, collisions, target
  selection, firing and player input all skip them, and a pulsing ring marks
  them. The motion is scripted (`campaign::transit`) and applied after the
  flight step, so the arena border cannot push them about.

### As built (C8c: standing)

* `Player.standing` holds a number per faction, seeded on a new game (and on
  loading an older save) from the faction's relation: `start` in the
  economy definition's `standing` block (-50 hostile, 0 neutral, 30
  friendly). Below `hostile_below` (-20) a faction is hostile, from
  `friendly_from` (25) friendly.
* The bands feed the economy's hostile and friendly sets, so every existing
  check follows standing with no change of its own: docking refusal, NPC
  interception, the friendly spread and the item tier gate. Map colours of
  stations and fleets follow the band too.
* What moves it (`alpha_campaign::standing`, numbers in the `standing` block):
  buying or selling goods at a station raises standing with its owner by
  `per_credit_traded` per credit, up to `trade_cap_per_day` a day; attacking a
  fleet that is not hostile costs `attack_penalty` at once; each of its ships
  destroyed costs `kill_penalty`; each destroyed ship of a hostile faction
  earns `kill_reward` with every faction that is not hostile.
* The station screen, the pre-battle screen and the engage prompt show the
  standing ("standing 12 (neutral)"); the engage prompt warns when the target
  is not hostile.
* Item purchases, repairs and contracts do not move standing yet.
* Follow-up: relations between factions. Destroying a faction's ships should
  raise standing with that faction's enemies, which replaces the `kill_reward`
  stand-in and gives a player everyone hates a way back (fighting one side
  earns favour with its enemies) without a special case for pirates.

### As built (C9: contracts)

* `alpha_campaign::contracts`. Contracts are generated from the system's
  state and refreshed once a game day (and when an older save without any is
  loaded): offers and taken contracts past their deadline go, then every open
  station fills its board up to `offers_per_station`.
* **Deliveries:** a station whose stock ratio of a good it consumes is below
  `short_ratio` asks for the missing amount (clamped to `delivery_qty`), once
  per good, and only if another open station has that much. The reward is the
  goods' base value times `1 + delivery_premium + premium_per_1000 × distance /
  1000` to the nearest such station. Handing the goods over at the issuer puts
  them into its stock, so deliveries feed starving stations.
* **Bounties:** a station posts one on a fleet within `bounty_radius` whose
  faction is hostile to the player and not its own (one bounty per fleet in the
  system; the same stand-in for relations between factions as the kill
  reward). It pays `bounty_share` of the fleet's hull value, the moment an
  encounter ends with that fleet destroyed.
* Completing pays the reward and `standing_reward` with the issuer's faction;
  running out costs `fail_penalty`. The player holds at most `max_active`.
* The numbers are a `contracts` block on the economy definition, like
  `standing`, rather than a separate definition.
* The station screen has a **Jobs** tab at every station (Tab cycles Goods,
  Shipyard, Repair, Jobs at a yard; Goods, Jobs elsewhere): the board's offers
  and the contracts held; B takes an offer or hands over a delivery here.
  Completed and failed contracts show as a notice on the map.
* Not built: escort contracts, a map marker for a bounty's target, contracts
  between stations of different factions moving standing with both.

### As built (C10a: the galaxy, and save version 2)

* `generate_galaxy(db, seed)` (`alpha_campaign::galaxy`) makes 15 to 30 star
  systems with the existing `generate`, each from a seed derived from the
  galaxy's, and interstellar space as one more `System`: its well is the
  galactic core, its bodies (`BodyKind::StarSystem`) are the systems on
  circular galactic orbits spread over the radius range, with periods from
  Kepler's third law (`galaxy` block of `system_gen`). Repeated names get a
  Greek-letter suffix, since the name table is shorter than a galaxy.
* `SystemState` holds what was per system in `Campaign` (system, economy,
  fleets, rebuilds, contract offers) plus its `Location`. `Campaign` keeps the
  place the fleet is in as `here` and every other one in `away`; the old field
  accesses became `here.…`. Every place runs its economy and its fleets each
  step, and rebuilds its fleets; distant systems see the player as absent.
  Simulating a whole galaxy is cheap (a galaxy plus 600 steps at x100 run in
  about 0.01 s in release), so there is no coarser off-screen rate.
* Fleet ids are unique in the galaxy; contracts record the system they were
  posted in, and only that system's station takes the delivery. Standing bands
  apply to every economy.
* `Campaign::new(db, system, shipyard)` still makes a one-system galaxy (tests);
  the game starts with `Campaign::new_galaxy`.
* Save format 2: one snapshot per place, every system regenerated from its seed
  on load. Version 1 saves are refused with a clear message, with no upgrade
  (DECISIONS 0037).
* Not yet at C10a: jumping between systems and the interstellar map (C10b,
  below).

### As built (C10b: jumps, the interstellar map, launch windows)

* `Campaign::jump` (`alpha_campaign::jump`) takes the fleet out of a system
  when it is beyond the shell (`JumpTarget::Out`), or into a system when it is
  within `entry_radius` of that system's marker on the interstellar map
  (`JumpTarget::In`). The fleet stops and keeps its speed setting. It leaves
  beside the marker, or arrives just inside the shell, on the side it was
  heading. Docked, fighting or stunned, the jump is refused (`JumpError`). The
  contract board of the system entered is refreshed on arrival.
* Interstellar space is flown like a system at `interstellar_speed` times the
  cruise speed (`Campaign::cruise_speed`). J in the game (`campaign/mod.rs`)
  re-enters the campaign state so the map is rebuilt for the new place; the
  map's systems run only while `MapView::built_for` matches the fleet's place.
* The map shows every system of the galaxy on its orbit,
  each marker coloured by the standing of the faction holding most of its
  stations. The HUD shows `J: enter <system>` or `J: jump to interstellar
  space` as a prompt.
* Launch windows: the trip between two systems grows and shrinks as they
  orbit. `Campaign::trip_days(system)` returns the trip length if the fleet
  leaves now; hovering a system on the interstellar map reads out e.g.
  `Ostara: 6.6 days`. (A first version also searched 180 days ahead for the
  best departure; waiting that long is not play, so it was dropped.)
* Checked in play: jumping out and back in. A right-click move order that
  seemed not to work was the starscape moving under the fleet, not a bug.
* Known gaps:
  * A Raider can wait beside the starting shipyard (seeds 11 and 12) and
    attacks right after undocking; this is generator behaviour from C5/C6.

### As built (C10d: traders and deliveries across the galaxy)

* `alpha_campaign::trade`. Traders are told their next job by `Campaign::
  plan_traders`, which sees every system; `fleets` flies the plans. A job is
  (pickup, good, destination, destination system): local jobs as before, and
  jobs to any other system scored by profit over days with
  `jump::crossing_days` (out to the shell, across the map at the fleet's speed
  times `interstellar_speed` to where the target will be, in). The first unit's
  margin bounds a job's profit, so most candidates are dropped before pricing.
* New plans `Pickup { abroad }`, `Leave` (flying out to 1.05 shells) and
  `Transit` (on the interstellar map). `Campaign::transfer_fleets` moves a
  trader beyond its shell onto the map beside its system's marker, and a
  trader near its target's marker into that system on the side it came from.
  Fleet ids stay unique; restoring checks that bound traders name a station
  that exists. Save format 3.
* A galaxy of 15 to 30 systems with traders crossing costs about ten times the
  simulation time of one without, still well under a frame at x100.
* Deliveries (C9) take their source from the whole galaxy. The reward's
  distance is the flight at cruise speed; the time allowed counts from taking
  the job and is `delivery_days` (now 5) plus `delivery_slack` (1.5) times the
  flight from where it was taken to the nearest station with the goods and on to
  the asking station (the offer itself leaves the board after the posted time),
  so a delivery can be fetched after accepting it. A station asks only if some open station
  has the goods.
* Known gaps: traders know every market at once; a trader destroyed in transit
  is not rebuilt; the pirate beside the start yard stands.

