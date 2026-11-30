# Code Audit

Date: 2026-11-29. Basis: commit `85ebc5a`.

At audit time all tests passed and `cargo clippy --workspace --all-targets`
reported no warnings. Every must-fix finding of the previous audit (2026-11-24)
had been fixed, and its lean findings that were checked again (`comparison_rows`,
the `Health` copy) had been done.

## What this repo does

Project Alpha is a 2D top-down space fleet game in Rust and Bevy. Real-time
fights (`alpha-sim`, `alpha-game`) sit inside a generated galaxy of star
systems with stations, trade, contracts and NPC fleets (`alpha-campaign`).
Mods are RON data files (`alpha-content`); campaigns are saved as RON text
files that hold only what changed since a fresh start (`alpha-save`).

**Load assumed:** one player on one Linux machine, a galaxy of about 20
systems, a handful of saves of about 3.5 MB each.

This audit went deepest on what was added since the last one: saves,
snapshot and restore, trading and deals, contracts, the battle aftermath, the
save menus and the map.

## Must fix

### 1. Buying one unit and selling it back makes money

`crates/alpha-campaign/src/economy.rs:529-558`

- **What this is:** `run_price` prices goods by the station's stock level:
  fewer units on hand means a higher price. The spread (the gap between the buy
  and the sell price) should make every round trip lose money.
- **Problem:** A unit you buy is priced at the stock level before it leaves.
  Selling it back is priced at the lower level after it left, which is more
  expensive. When a station's target stock is small, that difference is bigger
  than the spread: `2^(1/target) > (1+h)/(1-h)`, with `h` half the spread. With
  the shipped content (spread 0.10, friendly spread 0.7) this happens at a
  size-0.5 agri dome buying fuel once its population is below about 70% (below
  100% if the owner is friendly), and at any starving outpost. Each round trip
  in two separate deals earns about 2 to 3 credits. No time passes while
  docked, so it repeats without limit, and every trade also raises standing.
  This was checked with a model of `run_price` against the shipped numbers, not
  yet with a test in the crate.
- **Fix:** In `run_price`, price a bought unit at the stock level it leaves
  behind: `let amount = if buying { amount - 1.0 } else { amount };`. Buying
  and selling back then hit the same stock levels, so selling always pays less.
  Add one test: for several station sizes and populations, buying k units and
  selling them back never earns money.
- **If we skip it:** Players can farm unlimited credits and standing by clicking.
- **Status:** Fixed. `run_price` prices a bought unit at the stock it leaves
  behind, and `buying_and_selling_back_never_earns_money` checks round trips
  over several station sizes, fills and owners.

### 2. Losing a cargo ship keeps its hold, and loot fills the lost space

`crates/alpha-campaign/src/encounter/mod.rs:302-379`,
`crates/alpha-game/src/campaign/battle.rs:183`

- **What this is:** After a fight, `resolve_battle` removes dead ships, then
  `take_loot` loads the enemy's cargo into the player's hold.
- **Problem:** Hold capacity is only recalculated later, in `battle.rs`. Say
  you have a freighter with 200 cargo space and a fighter with 10. The freighter
  dies, and loot is still loaded up to 210. Then capacity drops to 10 while you
  carry 210. Selling a ship (`dock.rs:305`) and the refit screen
  (`refit.rs:225`) both refuse to let the hold shrink below its cargo, but this
  path skips that rule.
- **Fix:** Pass `db` to `resolve_battle` and call `refresh_capacity` right
  after removing the dead ships, before `take_loot`. Then delete the call in
  `battle.rs`. Decide what happens to cargo beyond the new capacity; dropping
  the overflow is the simplest.
- **If we skip it:** Losing a cargo ship costs nothing, and players can carry
  many times their hold.
- **Status:** Fixed. `resolve_battle` takes `db` and recomputes the hold right
  after removing the dead ships. Loot is no longer loaded for free: a won
  fight leaves wreckage (`salvage.rs`) that the player picks through on a
  salvage screen, against the capacity after the losses. Taking more than fits
  is allowed and is penalised by speed (`hold.rs`: cruise speed and trip
  estimates scale down with the overload, to 5%), and cargo can be dropped in
  flight from the overworld window's inventory tab. Tests cover the capacity
  order, the wreckage rules, the rig stacking, the overload speed and jettison.

### 3. Entering a system from the galaxy map does not rebuild the screen

`crates/alpha-campaign/src/campaign.rs:512-514`,
`crates/alpha-game/src/campaign/mod.rs:466-482`

- **What this is:** The map, HUD, sidebar, log panel and backdrop are built
  only on `OnEnter(AppState::Campaign)` (`map.rs:182`, `hud.rs:83`,
  `sidebar.rs:100`, `logview.rs:73`, `backdrop.rs:122`). After the place
  changes, the state has to be entered again for them to rebuild.
- **Problem:** Jumping out (the J key, `mod.rs:355-360`, and the HUD button,
  `hud.rs:255-259`) calls `next.set(AppState::Campaign)`. Entering a system
  happens inside the simulation: `Campaign::step` -> `touch_target` ->
  `enter(id)`. The game's `step` system never checks whether the place changed,
  so nothing enters the state again. The map is still built for interstellar
  space, so `map_current` (`map.rs:80`) is false and every map system
  (`sync_fleets`, `camera`, `place_markers`, `place_labels`, `draw_orbits`,
  `draw_icons`, `dim_sky`) stops running. The old galaxy markers stay on screen,
  frozen, and the camera stops following the fleet. Panels that read
  `campaign.here` every frame already show the new system, so the screen is half
  old place and half new. Saving and loading, or going to refit and back, hides
  the bug.
- **Fix:** In the game's `step` system, note `campaign.0.location()` before
  the step loop and call `next.set(AppState::Campaign)` when it changed. Any
  future change of place made by the simulation then gets the same rebuild.
- **If we skip it:** Every arrival in a system shows a broken screen.
- **Status:** Fixed. The game's `step` system notes the place before stepping
  and enters `AppState::Campaign` again when a step changed it, so any change
  of place made by the simulation rebuilds the map. A test in
  `campaign/mod.rs` flies a fleet onto a system marker and checks the rebuild
  is asked for, and that a plain step asks for none.

### 4. The Save and Load menus re-read every save file every frame

`crates/alpha-game/src/ui/menu/pause.rs:354`, `crates/alpha-game/src/ui/menu/load.rs:83`,
`crates/alpha-game/src/ui/menu/main_menu.rs:76`

- **What this is:** `alpha_save::slots()` lists the saves. It reads each file
  in full and parses it as RON twice, once for the header and once for the slot
  info.
- **Problem:** Both menu `update` systems call it on every frame. Against a
  real saves folder (6 saves of about 3.5 MB) one call takes **100 ms** in a
  release build. The Save and Load pages therefore run at about 10 fps, and
  they get slower with each save. Opening the main menu calls it twice in its
  row loop, which adds a 0.2 s hitch.
- **Fix:** List the slots once when a page opens and keep the list in the
  menu's state. Refresh it after a save or delete. Also parse each file once,
  by adding `version` to `Listing`.
- **If we skip it:** The menus stutter now and get worse every time the player
  saves.
- **Status:** Fixed. The pause menu reads the list in `PauseMenu::go` when the
  Save or Load page opens (saving, overwriting and deleting come back through
  it), the title Load screen reads it on entering and after a delete, and the
  main menu lists once. `read_info` parses a current save once (75 ms instead
  of 100 ms for the same folder). Opening one of these screens still costs one
  full listing, since every save is read whole; a lighter header would need
  the slot info outside the snapshot. The title Load screen can now also delete
  saves, with the same confirmation as the pause menu.

### 5. Delivery deadlines can be too short, or impossible from the start

`crates/alpha-campaign/src/contracts.rs:140-160`, `contracts.rs:401-423`

- **What this is:** A station short of a good posts a delivery with a fixed
  end date: `posted day + delivery_days + delivery_slack × 2 × trip` (shipped:
  `5 + 3 × trip`). `trip` is the flight time from the asking station to the
  nearest other station holding enough of the good at posting
  (`nearest_source`). It allows a round trip from the asking station.
- **Problem:** Three things eat into that time.
  - The clock starts when the job is posted, not when it is taken. The offer
    stays on the board until that date passes (`refresh_contracts`,
    `contracts.rs:79`), so a job found three days late has three days less.
  - Boards are shared by faction: `take_contract` only checks that the docked
    station has the issuer's owner. The time allowed still assumes the start is
    the asking station, but the real route is taking station -> source ->
    asking station. With the source half a day from the asking station the
    window is 6.5 days; a player 8 days from the source cannot make it even on
    the day the job is posted.
  - The source is picked once. If its stock is gone by the time the player
    gets there, the next source is further away and the deadline does not
    move.
- **Fix:** Store the time allowed on the offer, not an end date. When the job
  is taken, set `deadline = now + delivery_days + delivery_slack × (trip from
  the taking station to the source + trip from the source to the asking
  station)`, and give board offers their own expiry date. The changing source
  can stay as a known limit with a `shortcut:` comment.
- **If we skip it:** Players take jobs they cannot finish and lose standing
  for it.
- **Status:** Fixed. A `Contract` now has `expires` (when the offer leaves the
  board), `allowed` (days once taken) and `deadline` (set when taken).
  `take_contract` works the time out as `delivery_days + delivery_slack ×
  (taking station -> nearest station with the goods + that station -> asking
  station)`; it falls back to the posted figure if nothing holds the goods. The
  source is still not tracked afterwards (stock that is gone by arrival does not
  extend the time), which is the known limit. Offers show "within N days",
  held jobs "by day N". Save version 7.

Boards are not refreshed on docking. `refresh_contracts` runs once per game
day in `Campaign::step` (`campaign.rs:414-419`), and no time passes while
docked; it also runs on a jump in or out (`jump.rs:169`) and at the start of a
campaign. Only the system the fleet is in is refreshed. This matches the
design; it is noted here because it explains why docking again shows the same
jobs.

## Should fix

### 6. Nothing catches a generator change that breaks old saves

`crates/alpha-campaign/src/snapshot.rs:265-333`

- **What this is:** A save stores only what changed. Loading regenerates
  every system from its seed using the current code.
- **Problem:** The save fingerprint covers content but not code. If
  `generate.rs` changes and nobody bumps `alpha_save::VERSION`, an old save can
  still pass the checks for station count and goods. Its station stock, owners
  and fleet positions are then laid over a different layout without any error.
- **Fix:** One golden test (a test that compares output to a stored value):
  hash `generate(fixture_db, 1)`, compare it to a constant, and fail with
  "generation changed: bump the save VERSION and this hash". The frozen fixture
  mods make that hash stable.
- **If we skip it:** A tuning tweak quietly corrupts loaded campaigns.
- **Status:** Fixed. `generation_has_not_changed_since_the_save_version` in
  `snapshot.rs` hashes (FNV-1a, so it is the same everywhere) the Debug text of
  `generate_galaxy(fixture_db, 1)` and of a fresh campaign's snapshot, and fails
  with "bump alpha_save::VERSION and put this hash in HASH". It was checked to
  be stable over runs and to fail when a generator constant changes. Floating
  point maths (orbits) could differ on another platform's libm; if the test ever
  fails there without a generator change, that is the cause.

### 7. Release builds link Bevy as a shared library

`crates/alpha-game/Cargo.toml:26-28`

- **What this is:** `dynamic_linking` speeds up dev builds. The comment says
  "in dev".
- **Problem:** It sits in normal dependencies, so it applies to every profile.
  If `target/release/alpha` is copied anywhere else, it fails to start because
  `libbevy_dylib` is missing. It also stops thin LTO (link-time optimisation
  across crates) from reaching into Bevy.
- **Fix:** Make it a feature (`fast-compile = ["bevy/dynamic_linking"]`),
  enable it in a cargo alias or `.envrc` for dev, and delete the
  target-specific block.
- **If we skip it:** The first build handed to anyone else won't start.
- **Status:** Fixed. `fast-compile = ["bevy/dynamic_linking"]` is a feature of
  `alpha-game`, off by default, and the target-specific dependency is gone.
  `.cargo/config.toml` has the aliases `cargo dev`, `cargo dev-bridge` and
  `cargo dev-test`. A release build no longer links `libbevy_dylib` (checked
  with `ldd`).

### 8. The same recipe-pricing loop is written twice

`crates/alpha-campaign/src/economy/yard.rs:209-243`,
`crates/alpha-campaign/src/encounter/mod.rs:254-294`

- **What this is:** `item_value` (the price on the shelf) and `hull_value`
  (salvage) each add up a recipe, including the "cheapest good of this family at
  this grade or better" rule.
- **Problem:** The two differ only in the price they use for each good: the
  local price or the base value. A new ingredient kind or a change to the
  family rule has to be made in both.
- **Fix:** One `Economy::recipe_value(item, price_of: impl Fn(&GoodId) -> f64)`
  that both call. About -30 lines.
- **If we skip it:** Salvage and shelf prices drift apart the next time recipes
  change.
- **Status:** Fixed. `Economy::recipe_priced` resolves a recipe to goods and
  unit prices with the cheapest-of-the-family rule once; `recipe_value` (shelf
  price at local prices, hull value at base values) and `recipe_goods` (the
  scrap) are built on it.

### 9. Three `below` random helpers, two of which behave differently

`crates/alpha-campaign/src/generate.rs:588`, `crates/alpha-campaign/src/fleets.rs:187`,
`crates/alpha-campaign/src/economy/yard.rs:281`

- **What this is:** Each picks a random index under `len`.
- **Problem:** Two scale an `f32` and panic on an empty list (`len - 1`). The
  yard version uses a modulo and treats an empty list as 1. Same job, different
  results.
- **Fix:** One `Rng::below(len)` in `alpha-sim/src/rng.rs`, and delete the
  three copies. This changes generated galaxies, so bump the save version (see
  6). About -15 lines.
- **If we skip it:** The next caller picks whichever copy it finds, with its
  own edge cases.

**Status:** Fixed. `Rng::below(len)` (a modulo of `next_u64`, 0 for an empty
list) replaces the three copies. Generated galaxies changed, so the save
version is 8 and the golden hash was updated. Three tests that depended on a
particular seed's layout now search for a suitable one.

## Nice to have

### 10. Continue fails when the newest file can't be loaded

`crates/alpha-game/src/ui/menu/main_menu.rs:120`. It takes the newest `.ron`
by modification time, even if `slot.info` is an error (old format or damaged),
and older loadable saves are ignored. Pick the newest slot whose `info` is
`Ok`, and show "(no save)" when there is none.

**Status:** Fixed. `alpha_save::newest_loadable` picks the newest slot whose
`info` is `Ok`; Continue loads it and its row says "(no save)" when none is
readable (the Load row still shows the broken ones, so they can be deleted).

### 11. Saves are not flushed to disk before the rename

`crates/alpha-save/src/lib.rs:146-157`. A power cut right after saving to a new
slot can leave an empty file. Write through a `File` and call `sync_all()`
before `rename`.

**Status:** Fixed. `write` creates the temporary file, writes it, calls
`sync_all()` and only then renames; the folder is synced afterwards as a best
effort (`shortcut:` comment, since opening a folder is not possible on every
platform).

## Summary

- **Verdict:** Every finding is fixed.
- **Lean:** the two merges (8 and 9) are done; no dependencies to remove.
- **Not checked:** The game was not launched, so the delivery deadlines in 5
  were read from the code, not timed in play. The combat side (`alpha-sim`,
  `combat/`, `render/`, `hangar/`) was only re-checked against the previous
  audit. Not read in depth: `fleets.rs` NPC behaviour, `jump.rs` beyond
  `cross`, `standing.rs`, `intel.rs`, `encounter/flow.rs` beyond
  `finish_round`, `generate.rs` beyond station placement, the map, sidebar and
  HUD code beyond their rebuild guards, `alpha-content` `validate.rs` and
  `defs.rs`, and `tools/alpha_bridge.py`.
