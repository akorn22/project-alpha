# Economy

Status: **draft for review, nothing implemented.** Design reference for
milestones C3 and C4 of `docs/CAMPAIGN_PLAN.md` (DECISIONS 0034). Every number
here is a placeholder. Balancing waits for the full model (several systems,
traders, factions); C3 builds the mechanisms and checks that they are sound, not
that the numbers are fair.

## What the economy is for

1. Give the player something to do between fights: buy low, sell high, supply a
   station, and play as a trader with a hauler if they like.
2. Decide what the player can fit and repair. Items and repairs are built from
   goods, so they depend on what the local shipyard can get.
3. Make the world respond to the player: kill the ships that feed a world and its
   population shrinks; supply it and it grows.
4. Be a balance tool: item costs come from goods, so module stats and costs can
   later be tuned against each other.

Non-goals: realistic macroeconomics, wages, a central bank, a stock market.

## Decisions taken

* **The simulation is physical.** Goods, stock, production, population and fleets
  are the simulation. Prices are a *signal* derived from stock. Nothing in the
  world needs money to act (see "Money").
* **Specialised systems are intended.** Trading will be global in the end; a
  frontier ore system or a refinery system is fine. No per-system balancing, no
  rebalancer. Starved and saturated stations are legitimate state.
* **Market sizes differ widely** (orders of magnitude), up to **core worlds** at
  the end of the production chain: huge sinks for raw materials and food, and the
  suppliers of top-level goods.
* **Goods come in quality grades.** The best grades are made only by advanced
  foundries in the core; outer worlds coast on lesser variants. Grades gate which
  ships and modules a yard can build and, later, which repairs it can do.
* **Prices are dynamic**, including item prices.
* **Money is one currency, an instant unit of account for the player.** Factions
  and stations hold no money.
* **Cargo is part of the module system.** A small hull base plus cargo-hold
  modules; specialised, lightly armed haulers make sense.
* **Population responds to supply.** Starving a world shrinks it; feeding it lets
  it grow.
* **Stations are assigned a faction at generation**; later they can be destroyed,
  conquered or built. Hostile factions' holdings send patrols and guards, and
  docking at a hostile station is impossible (smuggling and black markets later).
* **Nothing stops a big enough fleet from draining an outpost.** That freedom is
  intended; there are no purchase caps.
* **Balance is pending the full model.** No thresholds on efficiency or price
  stability are asserted yet.

## Constraints from the rest of the design

* Deterministic and Bevy-free, in `alpha-campaign`. The same seed and clock always
  give the same markets.
* The campaign clock is real time with pause and x1/x10/x100. The economy ticks
  once per **game hour** from that clock, never from frames. At x100 that is about
  100 ticks a second for a handful of stations.
* Content is data: goods, archetypes, recipes and tuning are RON.
* Combat balance stays deferred.

## Where we are today

Base content has five goods and six station archetypes (rates per game day for a
station of size 1):

| Archetype | Makes | Uses |
|---|---|---|
| Mining outpost | ore 60 | food 4, fuel 3 |
| Refinery | metal 40 | ore 50, food 4, fuel 4 |
| Component works | components 20 | metal 30, food 4 |
| Agri dome | food 50 | fuel 2 |
| Fuel skimmer | fuel 50 | food 3 |
| Trade hub (shipyard) | nothing | components 8, food 10, fuel 8 |

Base values: ore 12, metal 30, components 90, food 18, fuel 25.

Generated systems are lopsided (32 of 40 seeds have a net shortfall of some good,
ore in 26). That is acceptable under the decisions above. What must change: every
station is the same size, nothing sits at the end of the chain, and goods have no
grades.

## Market model

### Size and population

Every station has a **capacity** `size` multiplier on all its flows. Archetypes
give a `size` range in content; generation draws log-uniformly inside it, so
sizes differ widely. Placeholder ranges: outposts and skimmers 0.5 to 3,
refineries and works 1 to 6, hubs 2 to 10, core worlds 30 to 100.

Stations with people on them also have a **population fraction** `p` in `[0, 1]`
of that capacity. Effective scale is `size * p`: production, consumption and the
stock target all use it. `p` starts at 1 and moves slowly each game day by how
well fed the station is, using its food stock ratio `s_food`:

* `s_food >= 1`: grows, `p += g * p * (1 - p)` (logistic, placeholder `g = 0.5%`
  per day);
* `s_food < 0.2`: shrinks, `p -= d * p` (placeholder `d = 3%` per day);
* otherwise it holds.

So a world cut off from its food ships declines (after 30 days with none, about
40% of its population remains), and one that is supplied recovers. Shrinking
population lowers demand and targets, so prices follow it down, which is
consistent. A station whose `p` falls below a threshold is **abandoned**
(placeholder 2%): it stops producing and trading until it is resupplied or
resettled. Only food drives population for now; consumer goods can add
"contentment" later.

### Core worlds

A new archetype at the end of the chain. It uses most raw materials and food
(ore, metal, food and fuel in bulk, plus components) and is the **only source of
top-level goods**. It is also a shipyard and an exchange. Generation places one,
with a content chance (`core_chance`), on a large habitable body; a frontier
system simply gets none.

### Goods and grades

A good may belong to a **family** with ordered **grades**:

| Family | Grade 1 (outer worlds) | Grade 2 (core foundries) |
|---|---|---|
| Electronics | `electronics` | `advanced_electronics` |
| Ship parts | `ship_parts` | `pristine_ship_parts` |

`consumer_goods` stays a single good for now. The model: `GoodDef` gains
`family: Option<String>` and `grade: u8`, and grades are just separate goods with
their own price. A recipe ingredient is either a specific good or "family at least
grade N". Outer-world works make grade 1; only **advanced foundries** (an
archetype that exists only in the core, and as part of a core world) make grade 2.

Higher grades can stand in for lower ones in a recipe (a pristine part satisfies a
"grade 1" requirement), but not the other way round, and the cheaper grade is used
when both are on offer.

Where this bites:

* **Items.** A module or hull that needs grade 2 ingredients can only be built at
  a yard that can supply them. A start in the outer worlds is limited to grade 1
  items until the player brings grade 2 goods from the core (or, once ships can be
  built by the player, finds a way to make them). This is a natural progression
  gate and replaces hand-set "unlock" lists.
* **Repairs.** Repairing a part costs ingredients of that part's grade, so a
  pristine part can only be restored where the grade exists. This matters once
  ships carry *permanent damage* (disabled slots, negative hull modifiers), which
  needs a persistent ship-condition model first; until then repair is only the
  armour service below.

Which base modules and hulls need which grade is a content decision for C4.

### State and price

One `Market` per station holds, for each good it deals in, `stock` and `target`
(the stock at which the price equals the base value). A station deals in the goods
it makes or uses. **Exchanges** (hubs and core worlds, `exchange: true`) deal in
every good, so the player always has somewhere to sell and a yard can build from
anything.

`target = target_days * daily_flow * size * p`, where `daily_flow` is the larger of
the archetype's production and consumption of the good, and `target_days` is a
content constant (10). Goods an exchange does not itself move use
`exchange_target * size * p`. Starting stock equals target.

With `s = stock / target`, the price multiplier is

`m(s) = clamp(2^(1 - s), 0.4, 2.0)`

An empty station charges twice base, a balanced one base, a glut sells at 0.4x at
most. The **buy** price is `m * base * (1 + spread / 2)` and the **sell** price is
`m * base * (1 - spread / 2)`, spread 10%. Reputation scales the spread: friendly
0.7x, neutral 1x. A hostile station cannot be docked at, so it cannot trade.

A lot of `q` units is priced one unit at a time as the stock changes, so large
orders move the price against the player. Buying cannot exceed stock; selling
cannot push stock above `3 * target`. A fleet big enough to buy a small outpost
out can do so, and sees prices climb as it does.

### Production

Each tick a line runs at efficiency `e` in `[0, 1]`:

* input factor `i = min over inputs (stock / hourly need)`, clamped to 1;
* output factor `h` falls linearly from 1 at `s = 2` to 0 at `s = 3`, per output.

`e = min(i, h)`. The line uses `rate * size * p / 24 * e` of each input and makes
the same amount of each output. Food and fuel are ordinary inputs, so a station
short of them slows down.

### Moving goods

In C3, goods move only by **production, consumption and the player's trades**.
There is no abstract transfer: a mine full of cheap ore next to a starved refinery
is the player's opportunity. NPC traders arrive in C5 and inter-system trade with
the global model.

### Factions, holdings and fleets

* Stations get an owning faction **at generation**. Ownership is mutable state, so
  a station can later be destroyed, conquered or built.
* Faction holdings spawn **patrols and guards**. Hostile ones engage the player;
  docking is impossible while identified at a hostile station (black markets and
  smuggling later).
* Fleets are **built from goods**: a faction's yards consume the same recipe goods
  as the player's purchases. War, blockades and piracy therefore cost real stock
  and show up in prices, and "kill the ships that bring food" has teeth through the
  population rule above. This replaces the plan's abstract fleet-point budget.

## Money

Money is how the player takes part in the market without bartering. It is not a
simulated quantity.

* **One currency, one balance: the player's.** Transfers settle instantly. The
  owning faction of a station only decides reputation, spread and hostility; it
  does not receive or hold money.
* **Stations and factions hold goods only.** They are counterparties with
  unlimited credit. What limits them is **market depth**: a station stops buying
  when it is full and cannot sell what it has not got.
* **No inflation or deflation by construction.** Prices come from stock and base
  values, never from how much money exists, so there is no mint, no circulation
  and nothing to control. NPCs and factions act on goods and on prices as signals,
  not on cash.
* **Where credits come from and go.** They are created when the player sells to a
  station or collects a bounty or salvage, and destroyed when the player buys,
  repairs or pays fees. This is the one place the economy has a faucet and a drain,
  and it is where later balancing happens: base values, the build fee, repair
  costs and fees are the levers. A diagnostic reports credits created and
  destroyed per game day by the player.
* **"Wealth" of a faction**, if the AI or UI ever wants one, is derived (the value
  of its holdings and stock), not a stored balance.

If a separate currency per faction or a real banking layer is ever wanted, it can
be added at the player's boundary without touching the physical model.

## Items: modules and hulls

Items are not goods. Each `ModuleDef` and `ShipDef` gets a **recipe**: a list of
ingredients (a good or a family at a minimum grade) with quantities. Campaign
validation requires one for anything a yard can offer; scenario-only content may
omit it.

**Price** is the cost of buying the recipe goods on the local market (with price
impact) plus a 25% build fee. Buying an item **consumes those goods from the
yard's stock**, so a run on components makes the next module dearer and a yard
without the ingredients builds nothing.

**Availability**: the market can supply every ingredient at the required grade,
and the item's `tier` is allowed by reputation (neutral gets tiers 0 and 1,
friendly all). `tier` is a new optional field, default 0.

Recipe sizing: quantities scale 1 : 3 : 9 for small, medium and large. Placeholders
(prices from the table above, fee included):

| Item | Recipe | Cost at base prices |
|---|---|---|
| Small module | 4 components, 6 metal | about 675 |
| Medium module | 12 components, 18 metal | about 2,000 |
| Large module | 36 components, 54 metal | about 6,100 |
| Fighter hull | 30 components, 120 metal | about 7,900 |
| Corvette hull | about 4x fighter | about 31,000 |

Advanced items replace some components with grade 2 goods.

**Armour repair** is a service priced in metal until permanent damage exists.

### Cargo

* `ShipDef.cargo`: a small **base capacity** every hull has (volume units; goods
  already have a `volume`). Placeholder: fighter 5, corvette 15, a dedicated hauler
  hull 40.
* A **cargo hold** is a module, a new `UtilityEffect::Cargo { capacity }` fitting
  system slots, with capacity and recipe following the 1 : 3 : 9 rule
  (placeholder capacities: small 20, medium 60, large 180).
* A ship's capacity is the base plus its holds and appears with the other stats in
  the refit screen.
* A hauler is a hull with many system slots and few weapon slots; it earns far more
  per trip and fights badly. A warship carries almost nothing. A trader playstyle
  falls out of the existing fitting rules.
* Later, loaded cargo can add mass and change handling. Not built now.

### Worked income example (placeholders)

A hauler with 200 volume carries 400 components (volume 0.5). A producer at
`s = 1.5` (0.7x) and a core world at `s = 0.5` (1.4x) differ by 0.7 x 90 = 63 a
unit, so a full hold is worth about 25,000 before spread. Four hundred units move
a small market's price a lot, so real margins shrink as the lot grows. A fighter
with base cargo earns a few hundred a trip. Income comes from specialising; exact
pacing waits for the balance pass.

## Tests

Headless and Bevy-free:

* Price curve edges (empty, balanced, full, zero target); lot pricing rising
  monotonically with size.
* Production throttling for each input and output case.
* **Population**: grows when fed, shrinks when starved, stays within `[0, 1]`,
  abandonment threshold.
* **Conservation of goods**: stock changes only through production, consumption,
  the player's trades and item builds.
* Determinism: the same seed and clock give identical markets after a long run.
* Soundness over many seeds and 5 game years: no negative or NaN stock, nothing
  above `3 * target`.
* Grade substitution and recipe availability.

It also **reports**, without asserting: per-system efficiency, price ranges,
saturated and starved stations, and the credits created and destroyed by a
scripted trader. These are the data for the balance work later.

## Content and code changes

`alpha-content` (additive, no API version bump):

* `EconomyDef` (one definition, lowest id wins, like `combat` and `system_gen`):
  `target_days`, `exchange_target`, `spread`, price curve bounds, throttle band,
  `build_fee`, reputation multipliers, population growth, decline and abandonment
  constants.
* `GoodDef`: `family`, `grade`.
* `StationArchetypeDef`: `exchange`, `size` range, `population: bool`.
* `SystemGenDef`: `core_chance`.
* `ModuleDef` and `ShipDef`: `recipe` (good or family-at-grade), `tier`;
  `ShipDef.cargo`; `UtilityEffect::Cargo`.
* New goods (electronics and ship parts at two grades, consumer goods); new
  archetypes `core_world` and `advanced_foundry`; a hauler hull and cargo holds in
  the base content.
* Validation: recipes name known goods or families with positive quantities.

`alpha-campaign`:

* Stations get an owning faction (mutable), a size and a population fraction.
* `economy.rs`: `Market`, `Economy`, `tick(hour)`, price and lot functions, item
  availability and purchase, population step.
* Player credits live in the campaign state, not in a ledger.

`alpha-game` (C3 and C4): dock inside a station's dock radius (refused at hostile
stations); a station screen with a market table and buy/sell; for C4 the yard and
the refit picker's available-items source.

## As built (C3)

Where the code differs from the text above:

* Population applies to any station whose archetype consumes the economy's `food`
  good; there is no `population` flag. `EconomyDef` names the food good.
* There is no separate `advanced_foundry` archetype: the core world makes the
  grade 2 goods. Outer worlds get `electronics_plant` and `parts_yard` for grade 1.
* Archetype `core: true` keeps it out of the random fill; `core_chance` places one
  (and it is then the system's shipyard). `hostile_station_chance` makes a share of
  stations hostile-owned; the first station never is.
* Station owner, size and population live in `alpha-campaign::Economy`
  (`StationState`), not in the generated `System`, so the system stays a pure
  function of the seed.
* The player's hold is a placeholder (60 volume) until hulls and cargo modules
  exist in C4. Docking pauses the clock and restores the speed on undocking.
* Reputation, recipes, grades in recipes, tiers and hulls are C4. Goods already
  carry `family` and `grade`.
* `cargo run -p alpha-campaign --bin alpha-economy -- <mods dir> [seed] [days]`
  runs a system with no player and prints sizes, population, efficiency and stock
  ratios.

**Finding: an isolated system dies.** With no goods moving between stations, food
runs out at about day 10, population then falls 3% a day, and stations begin to be
abandoned around day 130 to 150 (seed 3; the others behave alike). At x10 that is
a few minutes of play. This is what the "no transfers until C5" decision implies;
it needs a decision (see the notes in the C3 hand-over).

## As built (C4a)

* **Decision:** no stand-in logistics. An isolated system starves until NPC
  traders arrive in C5 (nobody plays this build yet).
* Recipes are `Good(good:, qty:)` or `Family(family:, min_grade:, qty:)`
  ingredients on modules and hulls; `tier` is 0, 1 or 2. Base content has recipes
  for every module and hull, generated by a size rule (1 : 3 : 9) and category.
  Tier 1: composite plating, ECM, targeting computer, plasma projector, ion and
  beam lances, railgun, heavy fusion reactor, and all frigates and cruisers. Tier
  2 (friendly owner only, grade 2 ingredients): nanite plating, spinal mass
  driver, gravity bomb, capital reactor and battery, shield projector, and
  battleships.
* An item costs its ingredients bought on the local market (the cheapest grade on
  offer for a family ingredient) plus the build fee (25%); buying it uses those
  goods up from the yard's stock. A yard builds only what its stock covers.
  Tier is gated by the owner faction's relation (friendly: 0 to 2, otherwise 0 to
  1) until reputation standing exists. Friendly owners also get 0.7x the spread.
* Cargo: `ShipDef.cargo` is the hull's own capacity, `UtilityEffect::Cargo` the
  holds (small 20, medium 60, large 180), and `ShipBuild.cargo` their sum. The
  Tender is the hauler: base 40 and six small support bays.
* New games start from a `campaign_start` definition (credits, ships, spare
  modules). The base start is the Tender "Wayfarer" with four small holds (120
  volume), 2,000 credits and two spare small holds.
* The player's money, hold, spare modules and ships live in `Campaign`
  (`Player`, `ships`). The shipyard is a tab on the station screen (Tab).
* Not yet: hull sale or scrapping. (Refitting came with C4b, repairs with C8a
  and standing with C8c.)

## As built (C4b)

* At a shipyard station, **R** opens the refit screen on the campaign fleet
  (`RefitMode::Campaign`). Its module picker lists only modules the player owns
  that fit the mount, with the spare count (x2). **Done** applies the loadouts,
  spare modules and hold capacity to the campaign and returns to the same dock;
  **Back** (Esc) discards the changes.
* A refit holds an inventory (spares in the hold plus everything fitted). A
  module's spare count is that minus what is fitted across the whole fleet, so
  fit, clear and reset cannot disagree. Reset restores a ship's loadout at the
  start of the refit but skips any module another ship has since taken.
* The refit refuses a change that would leave the hold smaller than the cargo in
  it. The screen shows nothing for a refusal yet (it is logged), which is a known
  rough edge.
* The campaign now outlives the refit screen; it is dropped on returning to the
  main menu.
* Not yet: buying from inside the refit picker (buy at the shipyard tab, then
  fit), selling or scrapping modules and hulls, refitting away from a shipyard.

## As built (C5)

* NPC fleets come from `fleet_template` definitions (role `trader`, `patrol` or
  `pirate`, ships, speed) and `system_gen` count ranges (`traders`, `patrols`,
  `pirates`). Base content: a Freight hauler (Tender with six holds, 160 volume,
  1,200 units/day), a Picket (Warden) and a Raider (Corsair).
* A **trader** docked at a station looks at every (source, destination, good)
  and scores `profit / (travel days + 1)`, where profit uses the same
  price-impact rules the player gets (`buy_cost_as` and `sell_income_as` with
  `Buyer::Npc`). It flies empty to the source, buys what the destination will
  still take, flies there and sells. Money plays no part: it moves stock. NPCs
  are let into stations the player is barred from, but never abandoned ones.
* A **patrol** loops between stations of its own faction; a **pirate** lurks near
  an asteroid belt. Neither affects the economy yet; they are for encounters (C6).
* Fleets are placed at the start. A destroyed fleet is built again from goods at
  a yard of its faction (C6, below).
* Moving goods never creates or destroys any (tested), fleets stay inside the
  system, and runs are reproducible.
* **What traders do to the starving system** (`alpha-economy <mods> <seed> 600`,
  40 seeds, day 600): with no fleets 11% of stations are still alive and no system
  keeps half of its stations; with the base fleets 48% are alive and 17 of 40
  systems keep at least half. The systems that still die have a production
  imbalance no trader can fix in one system, for example a size-37 core world fed
  by a size-0.5 agri dome. That is the balance work (or inter-system trade) still
  to come. (Done in C11, below.)

## As built (C11: sizing against demand)

* **The generator sizes producers against demand** (`balance_sizes` in
  `generate`). A station drawn at a size from its archetype's range keeps it if
  it is a core or an exchange (the sinks); every other station is scaled, with
  the others that make the same good, until its good is made 1.2 times as fast
  as the system uses it. Resizing changes what a producer uses, so it repeats up
  the chain (60 rounds at most). Before this, supply met demand in only 5 to 15
  of 60 systems for each good, with a median supply of 0.2 times demand.
* **A flow budget** (`system_gen.flow`, now 1000): every size is then scaled
  alike so the system uses that much volume of goods a day, because what the
  traders can carry bounds what a system can live on. A shipyard keeps at least
  its archetype's smallest size, or it could not build from its own stock; core
  worlds are now 6 to 20 (they were 30 to 100), or that floor shrank every
  other station of a core system to nothing.
* **Hauler capacity went up by about nine times** with a Freighter hull (the
  Tender's frame with six large bays instead of small ones) under both trader
  templates. With the Tender's 120 volume the flow budget would have had to be
  about 120, too small for a yard to stock a hull.
* **Only some traders cross between systems**: the `long_haul` template
  (`interstellar: true`). Letting every trader chase the best score drained
  most systems of their traders (16 in one, none in five) and the empty ones
  died. Ordinary traders stay home.
* **Traders score a job by the relative price gap times the volume moved, per
  day**, and count goods already on their way to a station against its room
  and its source's stock, so a whole fleet does not read one price gap and go
  for it. The first version, absolute profit, sent every trader after the
  dearest goods and food and fuel never moved.
* Measured at day 600 (`examples/survey`, player far away): 99% of stations
  alive over 40 single systems; 98% over 40 galaxies (8,817 of 9,016). Before
  C11: 50% and 16%. A test (`nine_in_ten_stations_are_alive_after_600_days`)
  holds the single-system figure to 90%.
* Pricing a hold is a closed-form sum (`Rules::multiplier_run`) instead of a
  price per unit; with 1,000-unit lots the per-unit loop was most of a step.
* Not done: "credits created and destroyed per day" (the player's faucets and
  drains) is untouched, and the numbers are still placeholders.

## As built (C6)

* A fleet of a hostile faction that sees the player within 600 units leaves its
  post and closes in; it gives up beyond 1,200 or when the player docks. Within 40
  units a fight starts and the clock stops. After a fight the survivors leave the
  player alone for three days.
* The fight is the existing combat arena. The scenario is built from the player's
  ships (the first is the flagship, the rest are wingmen) and the enemy fleet. The
  game tallies which ships are alive at the end of every frame and applies the
  result: dead ships leave the fleet (their fitted modules go with them), spare
  modules stay, and the hold is recomputed.
* A destroyed enemy fleet leaves **wreckage** instead of paying credits: 60% of
  its cargo units survive, 40% of the fitted modules of every ship that died on
  either side survive (they become spare modules), and each dead hull and module
  gives back 10% of its recipe goods as scrap (placeholders to tune). The clock
  stands still until the player takes what they want and leaves the rest. A
  fight the player breaks away from leaves nothing. The hold is recomputed for
  the lost ships before the wreckage is made, and taking more than fits is
  allowed.
* **Salvage rigs** (`UtilityEffect::Salvage { bonus, pull_range }`: the Salvage Gantry,
  +30%, and Heavy-Duty Suits, +15%) raise the survival chances and the scrap amount.
  Rigs across the whole fleet combine as `1 - product(1 - bonus)`, so each one
  adds less than the last, and the result is multiplied by a cap of 1 (the
  wreckage rates at most double). A rig goes down with its ship, and the bonus
  is recomputed with the hold. A rig's `pull_range` is separate from the
  bonus: in an arena it draws free ore chunks (mining) towards its own ship,
  and the working rigs of one ship add their ranges (see GALAXY.md).
* **Ore from belts.** The only way ore enters the world besides the stations'
  own mines is a player mining run: an arena scene in a belt where weapons crack
  rocks and ore chunks are collected, capped by the free hold. The ore comes
  from nowhere (belts do not run out) and the run costs game time and the damage
  rocks do; the conservation test counts it. There is no passive or NPC mining
  yet. `shortcut: no passive mining, the run is the only source until NPC miners
  exist`. The weapons' ore share (`mining_efficiency`), the rock numbers and the
  run's time rate are placeholders, since ore has no tuned value yet.
* A destroyed fleet is **rebuilt from goods**: after 12 days a shipyard of its own
  faction builds every hull again, using up the stock its recipes name; with too
  little stock it retries every 4 days. A faction with no yard cannot replace its
  losses, so in most systems a killed pirate stays killed.
* Losing every ship ends the campaign and returns to the main menu. The retry key
  does nothing in a campaign fight.
* Not yet at C6, built since: fleeing a fight (C8b), damage that survivors keep
  (C8a), fleets stored in saves (C7). Still not built: repairing a wounded enemy
  fleet beyond the free repair at its own yards.

## Still open

1. **Recipe ingredient format.** "A good or a family at minimum grade" in RON needs
   a concrete shape; I would use an enum with two variants.
2. **Which base items need grade 2**, and how many grade 2 goods the core exports
   to the outer worlds in the global model.
3. **Permanent ship damage** (disabled slots, negative hull modifiers). Ship
   condition (structure, armour, destroyed modules) persists and is repaired
   since C8a; damage that lasts beyond a repair is not designed.
4. **Abandoned stations**: dead for good, or recolonisable by the player or an NPC
   faction later.
5. **Hostile docking and identification**: what makes a ship "identified" (a
   transponder, visual range, reputation), and what smuggling changes.
6. **Ammunition** as the next good once weapons consume it.
