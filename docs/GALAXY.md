# Galaxy: belts, hazards and richer systems

Status: **plan; G1 (belt ore and richness), G2a (rocks, ore and weapon efficiency in the arena) and G2b (the `MiningRun` flow in `alpha-campaign`) and G2c (the arena hand-off, ending, allies and rock collisions, the MINE button and pre-run screen, the result report) are built; G3 (hazard content, protection modules, zones and the corona, map drawing) G4 (effects, protection applied, detours for every fleet) and G5 (star classes, hazard spawn rules, anomalies, the seed sweep) are built; the docs step G6 is left.** Step 2 of [NEXT.md](NEXT.md). Every number is a
placeholder until the economy rework gives ore a value.

## Decisions taken (2026-12-01)

* **Mining is a mini-game: an arena mining run.** Entering a belt can launch a
  short arena scene, like an encounter. The player flies through a rock field
  and fires at asteroids to crack them, then collects the ore. Weapons differ in
  how much ore survives (`mining_efficiency`). It is not a waiting activity. NPC mining outfits come with the economy
  rework, and mine abstractly (no arena), but belts and mining efficiency are built so
  they can use them.
* **A run costs game time, and has no artificial limit.** The campaign clock
  advances by the time the run takes, and a run ends when the hold is full or
  the player leaves. Any small fleet can fill its hold in any belt; richness
  and rock density only change how long that takes. What stops the player
  mining forever is meant to be upkeep, crew pay and food, which the economy
  rework brings, and which all charge by game time. Until then the only cost
  is the time itself and the damage.
* **Several hazard types**, not just the star. A hazard is content, with its own
  effect, so mods can add more.
* **Hazard damage is proportional to ship size**: a zone's damage rate is a
  share of each ship's own structure per day, so a big hull loses more points
  than a small one and the same share of its structure.
* **Hazard protection is a module effect, tunable in content**
  (`UtilityEffect::HazardProtection`, below).
* **A run's ships are chosen as in combat**: the same deploy selection as the
  pre-battle screen, so allied ships can take part.
* **Richer systems only.** The orbit-based interstellar map and the launch
  windows stay. No jump lanes, and no region system in this step.

## What exists today

* `BodyKind::Belt { inner, outer }`: a ring plus one marker body. Tagged
  `belt`, `ore_rich`; pirates lurk at the marker; a region reads "In the ...
  Belt". Nothing can be done in one.
* One `Well` per system, one star class table in `SystemGenDef`.
* Combat arenas: `ScenarioDef.arena` is a rectangle, and held beams and
  collisions exist. There are no asteroids or other neutral objects yet.
* The fleet flies a straight line to its target (`Campaign::step`); NPC fleets
  likewise (`fleets.rs`). Nothing can hurt a fleet on the map.
* `UtilityEffect::Cargo { capacity }` is the model for a utility module that
  does something on the campaign map.

## Design

### 1. Belts with ore

* `BodyKind::Belt` gains `ore: GoodId` and `richness: f64` (rock density of the
  run's field, so a richer belt fills a hold faster; 1.0 is average, and every
  belt still fills a small hold in reasonable time).
  Generation picks the ore from a weighted list in `SystemGenDef.belt_ores`,
  and richness from a range. For now the ore is one of
  the existing raw goods; the periodic-table goods come with the economy.
* Belts do not run out. Shortcut: `shortcut: infinite ore, add a stock per belt
  when NPC miners arrive`.
* The map card for a belt shows its ore and richness. The belt stays unpickable
  as a target; the player flies a point into it as now.

### 2. Mining: the arena run

Reuses what combat already has: the arena scene, flight, rendering, weapons and
projectiles, and the campaign's hand-off to a scene and
back (`encounter/`: pre-battle, result, aftermath).

* **Weapons.** `WeaponDef` gets `mining_efficiency: f32`, default 0, the share
  of a rock's ore that survives the weapon (0 to 1). There is no mining-only
  weapon: every weapon damages asteroids, and speed is just its damage, so a
  mining ship keeps its fighting use, with its specialised weapons. A cutter or
  drill-style beam has a high efficiency and a low damage; a cannon cracks
  rocks fast and leaves dust. Additive and defaulted, so no
  `CONTENT_API_VERSION` bump. At least one efficient weapon and module in
  `base`, with a recipe so a yard can sell it.
* **Pulling ore in.** `UtilityEffect::Salvage` gets a `pull_range` (default 0),
  so any salvage module can also draw free ore chunks towards its ship, and the
  working rigs of one ship add their ranges. Chunks inside the range of a
  player-side ship ease towards it at a speed that rises as they close in; the
  nearest ship that reaches one pulls it. The Salvage Gantry reaches 300
  units and Heavy-Duty Suits 120 (placeholders). A module with a `bonus` of 0
  and a `pull_range` is allowed, for a pure ore magnet.
* **Yield.** Each asteroid tracks the damage it took, split by the efficiency
  of the weapon that dealt it. When it breaks, the ore it drops is its ore
  value times the damage-weighted mean efficiency, so a rock shot half by a
  cutter (0.8) and half by a cannon (0) gives 0.4. Rocks cracked into smaller
  ones pass their damage share on to the pieces. No ore is lost to a weapon
  that never hits a rock.
* **Start.** In a belt ring, not docked, a MINE order opens a short pre-run
  screen (belt, ore, richness, the deploy selection as in combat, the fleet's
  best mining efficiency, free hold) and a START button. It is a separate flow from `Encounter`, since there is no
  enemy side: `MiningRun`, with its own states (`Ready`, `Running`, `Done`).
  Typestate like the encounter, so a run cannot be resolved twice.
* **The scene.** An arena of drifting asteroids of a few sizes, built from the
  seed, the belt and the day, so a run is reproducible. The player flies the flagship. The other
  ships come from the same deploy selection as combat's pre-battle screen
  (`set_deployed`); deployed ones fly in the arena under AI. An asteroid has health
  and a mass. Beam damage over time cracks a big rock into smaller ones, and
  the smallest drop ore chunks that the ship collects by flying over them.
  Chunks drift, and are lost at the arena border. Rocks collide with ships and
  hurt (the hull's collision damage, as now), so flying carelessly costs.
* **Allied ships.** Deployed allies follow the player's fleet orders, as in
  combat, so there is no separate mining order: with no hostile to shoot at,
  the player's AI ships take the nearest rock as their target. They do not
  chase chunks; the pull from their salvage rigs and the flagship's does that.
  Their ore goes into the same hold, and their weapons' efficiency counts in
  the yield. A ship that is not deployed does not take part, and takes no
  rock damage.
* **Limits.** None added. A run ends when the hold is full or the player
  leaves. No countdown, no heat meter: weapons keep their own energy and
  ammunition limits. Run time maps to game time at a fixed rate in content
  (`MiningRulesDef`, one number). Later costs (crew, upkeep, food) charge
  against that game time; this step only has to report it faithfully.
* **Result.** The ore collected goes into the hold, capped by free volume, so
  the surplus is left behind. The campaign clock advances by the time spent.
  Damage from the rocks persists as `ShipCondition`, like fight damage. A
  result screen reports ore, time and damage. Richness scales rock density and so
  the time to fill the hold, not the ore per rock or the skill needed.
* **Hazards in a run.** A belt that lies inside a hazard zone adds its effect to
  the scene (a `Slow` zone drags the ship, `Damage` wears the hull). Pirates
  turning up mid-run is a later hook, not part of this step.
* **Not in a run.** Saving, time speed changes and docking, as for encounters.
* **UI.** A MINE button that only shows inside a belt, the pre-run screen, the
  in-run HUD (elapsed time, hold fill, the ore share the weapons keep) and the result screen.
* **Economy accounting.** Ore entering the world from belts is a new source. The
  conservation test in `economy.rs` must count it, or run with mining off.
  Shortcut: `shortcut: no passive mining, the run is the only source until NPC
  miners exist`.

### 3. Hazards

* New content kind `hazard` (`HazardDef`, `HazardId`): `name`, `description`,
  `effect`, `avoid` (whether routing steers around it):
  * `Damage { structure_fraction_per_day }`: wears each ship's structure by that
    share of its maximum per day (through `ShipCondition`), so damage is
    proportional to ship size.
  * `Slow { factor }`: lowers cruise speed.
  Only these two for now. Visibility (pirates hiding in belts, nebulae
  shortening vision) is not a hazard effect: it will be a modifier of the
  region, when that system comes in. The effect type stays an enum, so more
  can be added later without a format change.
* **Protection.** `UtilityEffect::HazardProtection { hazard: Option<HazardId>,
  reduction: f32 }` on a module: it cuts the strength of a hazard's effect by
  `reduction` (0 to 1) for the ship that carries it. `hazard: None` covers every
  hazard (a general shield), a set ID covers that one (a heat shield for the
  corona). Several modules stack on what is left, `(1 - a) * (1 - b)`, so two
  halves never make a full immunity. A reduction of 1 makes a ship immune, and
  validation allows it, since a mod may want that. All numbers are in module
  data, so protection is tuned like any other stat. Both effects scale down
  smoothly with the reduction. Damage uses each ship's own modules; `Slow`
  moves the whole fleet, so it uses the least protected ship, since the fleet
  moves as one. A module makes protection cost a mount, so exploring hazard
  zones is a fitting choice. Shortcut: `shortcut: weakest ship decides for
  slow; upgrade if fleets split into escorts`.
* Zones are generated: `System.zones: Vec<Zone { hazard, name, anchor, shape }>`
  with `anchor` the well or a body (so a zone follows its planet) and `shape` a
  disc or a ring. `SystemGenDef.hazards` lists spawn rules: hazard, chance,
  where (well, giants, belts, free space) and size range.
* The star corona exists in every system: a disc around the well, `Damage`,
  `avoid` on. This is "a fleet cannot fly straight over a star".
* Routing: auto-flight plans a detour (a tangent waypoint around any `avoid`
  disc on the segment) for the player and for NPC fleets. Steering by hand goes
  through, and pays. Shortcut: `shortcut: detour round one zone at a time, no
  path search; upgrade if zones start overlapping`. Generation keeps `avoid`
  zones from overlapping each other, and from covering a station's orbit.
* Effects are applied in `Campaign::step` from the fleet's position. NPC fleets
  take no damage; they only avoid.
* Zones are drawn on the system map, with a tooltip naming the hazard.

### 4. Richer systems

Generation variety, mostly data in `SystemGenDef` and `base`:

* More star classes (dim and giant stars, a remnant with a bigger corona).
* Belt kinds through the ore list, and a gas-giant radiation zone.
* `BodyKind::Anomaly` (already named in `CAMPAIGN_PLAN.md`): derelict fields and
  similar, as plain bodies with tags first. No behaviour yet.
* Binary stars are **not** in this step: `System` has one `Well`, and a second
  well touches orbits, regions, routing and the map. Revisit after this lands.

## Build order

| Step | What | Check |
|------|------|-------|
| G1 | Belt ore and richness in generation, map card | golden hash updated; belts have ore; a seed test |
| G2a | `mining_efficiency` on weapons, asteroid entities (health, split, ore drops weighted by efficiency), a hand-made test arena | a cutter and a cannon crack the same rock, the cutter's drop is larger; the ship picks the ore up |
| G2b | `MiningRun` flow in `alpha-campaign`: start from a belt, result, clock advance, hold and damage write-back | typestate tests; ore capped by the hold; conservation counts ore |
| G2c | Run generation from seed and belt, pre-run with the deploy selection, HUD and result screens, MINE button | a full run from the map and back; same seed, same rocks |
| G3 | `hazard` content, `HazardProtection` module effect (data and validation), zones in `System`, corona, map drawing | `alpha-validate` rejects bad hazards; zones deterministic per seed |
| G4 | Effects and routing: damage (proportional to size), slow, protection applied, detours for all fleets | fleet bends round the star; forced through it, ships lose structure by share; a heat shield cuts it |
| G5 | Variety: star classes, hazard spawn rules, anomalies, base content | many seeds generate playable systems (start is reachable, stations outside `avoid` zones) |
| G6 | Docs: `MODDING.md` (hazard, mining), `DECISIONS.md` entry, `ECONOMY.md` ore source | |

## Save and tests

* Generation changes in G1, G3 and G5, and `System` gains zones: bump
  `alpha_save::VERSION` once (8 to 9) in the first step, and update the golden
  hash in `snapshot.rs` in each. Old saves are refused (alpha policy).
* Three tests are expected to depend on one seed's layout; fix them, do not
  loosen them.
* A seed sweep test for G5: for N seeds, every system generates, the player's
  start is reachable without crossing an `avoid` zone, no station sits in one.

## Open questions

All four first questions are settled (see Decisions): damage is proportional to
ship size, run time maps to game time by one tunable number, a run uses the same
deploy selection as combat, and pirates keep lurking at the belt marker. Still
open:

1. `Slow` uses the least protected ship. Is that right, or
   should a fleet be as protected as its best ship? Start with the least.
2. Does an allied AI ship in a run take collision damage from rocks like the
   flagship? Start yes, as in combat.
