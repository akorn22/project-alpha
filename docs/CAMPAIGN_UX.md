# Campaign UX pass

Status: **accepted in DECISIONS 0040; U1 to U9 are built (see "As built" at the end).** The UI of the campaign is still the C2 prototype. This is the design for the pass over everything Stage 2 (C8 to C11) added, in nine milestones (U1 to U9), built and handed over one at a time.

## Why

The model grew (fights with reserves and fleeing, contracts, a galaxy with jumps, traders) and the UI did not:

* Interaction is radius-gated keys (E dock, G engage, J jump) with invisible radii.
* All news shares one warning line; a static hint string tells the player the keys.
* The station and pre-battle screens are keyboard-only rows of text with no icons.
* A battle ends with one line of text, with no report.
* Esc on the map drops the campaign unsaved.
* Nothing shows what the player knows (jobs, targets).

## Rules (decisions taken with the user)

**Interaction**

* Every fleet, player and NPC, has a physical size, drawn at its real size at normal zoom. There is no invisible interaction radius.
* **Touching alone does nothing.** A touch interacts only when a party wants it: the thing touched is the player's selected target, or the other fleet wants to interact with the player (today a hostile fleet that is intercepting; later traders that want to talk or beg). A station orbiting over a waiting fleet, or a trader flying by, does nothing.
* **Holding the left button on empty space steers**: the fleet accelerates towards the cursor and coasts on release.
* **Manual input never cancels the target.** Any steering (mouse hold or WASD) only switches auto-flight off. The selected target or waypoint stays selected, with a guide arrow around the fleet, and clicking the auto-flight button again resumes it (the same button turns it off).
* A short click on an interactible selects it as the target; a short click on empty space sets a waypoint. With auto-flight on the fleet flies to the target and interacts on touching it: it docks at a station, opens an encounter with a fleet, enters a system when the target is a system marker on the interstellar map. A press that starts on an interactible never steers. Right-click clears the target.
* **Leaving a system stays J**: beyond the shell a HUD "Jump out" button appears, and J works. Nothing jumps by itself.
* Every interactible is mouse-selectable; hovering one shows an info card next to it.

**Camera**

* Free pan (middle-mouse drag, a toggle button, a middle double click to recentre) off the player.
* Zooming out far enough enters a strategic mode (think the original Supreme Commander): interactibles drawn as screen-constant icons, labels decluttered.
* An open/closable sidebar lists the system's stations, fleets and bodies, for quick finding and selecting.

**HUD**

* No tutorial text or key hints. Global state (day, time, timescale) is clearly separate from player state (credits, hold, with reserved room for fuel, crew, ship status such as repairing or damaged, fatigue).
* A persistent log of news and happenings, not one line; it will later carry world events. Entries can name a station, fleet or system and be clicked through.
* A region line ("In orbit of Marrow II", "In Marrow asteroid belt", "Deep space").

**Encounters and stations**

* Meeting a fleet opens a **hail** first, with flavour text and options (attack, leave; later asking for fuel or parts, trading, story events). The standing penalty for attacking applies only when the player chooses to attack.
* The pre-battle screen shows ship icons (as the refit screen does) and flavour text.
* A battle always ends in a report: ships lost, enemies destroyed, damage, salvage, loot, standing changes, bounties.
* The station screen is a your-inventory / their-inventory view with icons and drag and drop, separate tabs for goods, modules and ships (modules and ships show their stats right in the list), and markers for goods that are comparatively cheap or dear.
* The player can sell modules and ships, but a yard only buys what it wants: a station that sells modules buys modules, and keeps what it bought until its inventory is rerolled.
* The stations of one faction in a system post the same jobs.

**Menus and intel**

* Esc in open space opens a menu: resume, save, load, options, quit. Saving uses named slots with a header (system, day, credits), plus an autosave.
* An intel screen holds everything the player knows (jobs for now). Entries can be pinned to a section of the main UI; the stations and raiders they name are clickable there and from the pin, to select them.

## Milestones

Order: U1, U2, U3 (the map), U4 (HUD and log), U8 (menu and slots), U5 (hail and pre-battle), U7 (report), U6 (station), U9 (intel and pins). The save version bumps once, with U8 (version 4, older saves refused as before).

### U1 Map interaction model

* `alpha-campaign`: `Fleet.order` becomes `Fleet.target: Option<Target>` plus `Fleet.auto_flight`. `Target` is `Point`, `Station`, `Fleet` or `System`. `Campaign::select(Target)` sets the target and turns auto-flight on; `set_auto_flight` and `clear_target`. A non-zero steer in `step` turns auto-flight off and leaves the target. While auto-flight is on, `step` re-reads the target's position each tick (stations orbit, fleets move), flies there and fires the matching action on touch; reaching a waypoint turns auto-flight off but keeps it selected; a target on a vanished fleet is dropped.
* Radii: a player fleet radius, an NPC fleet radius, a station radius, a `touching` helper. `DOCK_RADIUS`, `ENGAGE_RADIUS`, `CONTACT_RADIUS` and the dock, engage and jump prompts go. A hostile fleet intercepting the player opens an encounter by touching.
* `alpha-game`: left-hold steering and click-versus-hold by what was pressed, hit-testing in world space (`cursor_world`) with a generous pixel tolerance, a selection resource, the arrow in `draw_orbits`, real-size sprites, the auto-flight button.
* The small widget kit (hover card from `SocketTooltip`, button, list, scroll) starts here and grows as needed.

### U2 Camera modes and strategic map

`MapView.focus` for free pan; the zoom clamp reaches the overview scale; beyond a strategic threshold the map draws screen-constant icons and declutters labels. `Tab` becomes "zoom to strategic".

### U3 System sidebar

Stations grouped by owner (standing colour, hostile marker), notable fleets and bodies; hover card, click to select and fly. On the interstellar map it lists systems with their trip days.

### U4 HUD and log

The global and player panels, the region line, hover cards on every interactible, and the log: `Campaign.news` becomes a saved `log` of entries with a kind, a day, text and an optional subject. A bottom-right collapsible panel with filters. F6 and fight messages go to it too.

### U5 Hail and pre-battle

A `Hail` state in the encounter before the pre-battle screen, with hail text from content (`FleetTemplateDef.hail`, by role and standing band, with defaults) and an enum of options built by the model so new ones are additive. The attack standing penalty moves from `engage` to the attack option. The pre-battle screen is rebuilt on nodes with `hull_icon` icons, damage bars and the flee chance.

### U6 Station screen

The two-pane inventory view with drag and drop and click fallbacks. Tabs: Goods, Modules, Ships, Repair, Jobs. `Dock::sell_item`: a yard buys only items it wants (it sells them, tier and grades allowed, below a stock cap), pays a share (`economy.item_resale`) of the quote and keeps the item in a used-items stock that appears in its buy list, until it is rerolled (the yard dismantles it back into goods). The exact reroll rule is to be confirmed when U6 starts. Faction-shared job boards: offers counted per faction, not per issuer.

### U7 After-battle report

`Aftermath` carries a `BattleReport` (ships lost, enemies destroyed, damage taken, salvage, loot, standing changes, bounties). A modal panel at the end of a round and after withdrawing or fleeing, written to the log; losing the whole fleet shows a game-over report before the menu.

### U8 Escape menu and save slots

An overlay menu on Esc that pauses time; options through the settings screen with a return state; named slots (`alpha-save` gets a header in the file, `slots`, `save_slot`, `delete_slot`) and an autosave on quitting and on a timer; loading from inside a campaign; Continue loads the newest slot.

### U9 Intel and pins

`Player.pins` of `Subject` (station, fleet, system). The intel screen lists contracts held and offers seen, with clickable subjects and a pin toggle. A "tracked" section of the HUD shows pins with an arrow, distance and click to select; `Campaign::find_fleet` finds a fleet in any place.

## Risks

* Real fleet sizes are tiny at today's default zoom; the default scale needs tuning by eye in U1.
* A fast-orbiting station has to be catchable: fleet speed against orbital speed.
* Drag and drop through Bevy picking has only been used for hangar panning; the ghost-icon layer is new in U6.

## As built

### U1 Map interaction model

* `alpha-campaign`: `Fleet.order` is now `Fleet.target: Option<Target>` plus `Fleet.auto_flight` (`Target` is `Point`, `Station`, `Fleet`, `System`). `Campaign::select`, `order_move` (a waypoint), `clear_target`, `set_auto_flight`, `target_position`. Any steering turns auto-flight off and keeps the target; reaching a waypoint turns it off and keeps it too; a target on a fleet that is gone is dropped. Both fields are saved with `#[serde(default)]`, so older saves still load (there is no version bump).
* Auto-flight flies at cruise speed. A station, fleet or system target is flown at flat out (touching it stops the fleet); only a waypoint brakes, on a curve that stops it on the point. (The first version slowed in proportion to the distance for every target and crawled the last stretch.)
* Radii: `fleet_radius(ships)` (`5 + 2·sqrt(ships)` system units, for the player and every NPC fleet, `NpcFleet::radius`) and `STATION_RADIUS` (6). `DOCK_RADIUS`, `ENGAGE_RADIUS`, `CONTACT_RADIUS`, `station_in_range` and `engage_target` are gone.
* Touching only interacts when selected or wanted: `touch_target` after each step docks at a selected station (a closed one clears the target and posts news), engages a selected fleet, enters a selected system marker; `detect_contact` lets only a hostile fleet that is intercepting (`Plan::Intercept`) attack on touching. A hostile patrol that drifts past no longer starts a fight.
* Jumping: `jump()` is only for leaving a system beyond its shell (`can_jump_out`); `JumpTarget` and J-to-enter are gone. Entering a system is touching its marker (`system_marker`), which has the marker's own radius (300 units).
* `alpha-game`: `campaign/pick.rs` (`pick`, a world-space hit test with a 14-pixel tolerance, fleets before stations, tested). Left button: a press that starts on an interactible selects it on release and never steers; a short press in empty space sets a waypoint; holding one in empty space (0.18 s) steers towards the cursor. Right-click clears the target. E and G are gone; J stays and a "Jump out (J)" button shows beyond the shell. The HUD (`HudButton`) has the target line (name, distance, trip time, flying or manual), the "Auto-flight: on/off" button and no key hints; the map ignores presses that start on a button (`HoverMap`). Map: the player and NPC fleets and the stations are drawn at their real size; a ring marks the target and a guide arrow around the fleet points at it, bright while auto-flight is on and dim once it is off. The default zoom is 1 world unit per pixel (was 4).
* Checked in play (dev bridge, seed 3): a click in empty space makes a waypoint with the ring, arrow, target line and button; the button toggles it; holding in empty space steers and leaves the target selected.
* Not done in U1, on purpose: the minimum pixel size of fleets (2 to 2.5 px) and of stations (4 px) stays as a floor until the strategic map of U2; planets and belts are not selectable (they are not targets in the model); selecting a non-hostile fleet attacks it on touching (the hail of U5 replaces that); the hover card and the sidebar are U3 and U4.

### U2 Camera modes and strategic map

* `MapView` holds `scale`, `focus` (`None` follows the fleet, `Some` is the free camera), `center`, `max_scale` and `saved` (the zoom to return to from the overview). The wheel zooms between the closest zoom and `max_scale`, the zoom where the whole shell fits (`edge_radius * 2.3` over the window); the old unbounded zoom-out is gone.
* **Free camera:** middle-mouse drag pans (by how far the cursor moved, so it works with any pointer), the HUD button "Free camera: on/off" toggles it, a middle double click (two clicks within 0.35 s without a drag) recentres on the fleet. Steering does not leave it. Pick and the click rules work as before wherever the camera looks.
* **Overview (Tab):** zooms out to 0.45 of the way to the furthest zoom, centred on the star, with the free camera on; Tab again returns to the zoom and focus from before; the wheel or a pan leaves the overview where it is.
* **Strategic mode:** from 3 to 7 world units per pixel stations and fleets also get screen-constant icons (a diamond for a station, a chevron pointing along the heading for a fleet), faded in; colours as for the markers (hostile red, shipyards cyan, other stations amber; fleets by standing). `draw_icons` in `map.rs`.
* **Labels:** they are placed by priority (star, stations, planets, moons, fleets) and one that would overlap a more important one is hidden, so zooming out leaves a readable map instead of a pile of names.
* Checked in play (dev bridge, seed 3): the overview with icons and decluttered labels, the free camera and a middle-drag pan.
* Not done: a pan with the keyboard or the screen edge, zoom towards the cursor, and system-marker icons on the interstellar map (those markers are large already).

### U3 System sidebar

* `campaign/sidebar.rs`: a scrollable list under the HUD panel, opened and closed by the "List (L)" button or L (open by default). In a system it shows the stations grouped by owner (a header with the standing, each name in the colour of the standing: red hostile, blue friendly; `[yard]` and `[abandoned]` tags), the fleets (hostile first; `[trader]`, `[patrol]`, `[pirate]`) and the bodies, each with its distance. On the interstellar map it lists the star systems with the trip in days.
* A click on a station, fleet or system selects it as the target (auto-flight on), exactly like clicking it on the map. A click on a body puts the free camera on it (`MapView::focus_on`), since bodies are not targets. The row of the selected target is lit, and so is the row under the pointer.
* The rows are rebuilt only when what the list shows changes (`entries` compared with what is on screen); distances update in place.
* The wheel scrolls the list (`PointerScroll`, clamped to the content) and does not zoom the map while the pointer is over it. `BlocksMap` marks everything on the HUD that takes the pointer (buttons and the list); the map ignores presses and the wheel over those.
* `Campaign::position_of(Target)` was split out of `target_position`, for the distances.
* Checked in play (dev bridge, seed 3): the list in a system, a click on a station row sets the target and flies, a click on a body turns the free camera on, L closes the list.
* Not done: the hover cards (the widget comes with U4), a search or filter box, and icons in the rows.

### U4 HUD and log

* **Panels** (`campaign/hud.rs`): one column down the left, 240 px wide (`hud::COLUMN`), everything in it the same width and aligned: a status panel, then the system list. The status panel has, top to bottom, the system with the date and time; the time buttons (`||`, x1, x10, x100) sharing the row equally; the player's lines as label left, value right (credits, hold, ships with how many are damaged, fatigue when there is some; there is room for fuel and crew, which are not modelled yet), with a rule above and below; then where the fleet is, the selected target, the buttons (free camera, auto-flight, jump out, sharing a row) and the notice line. The key-hint line is gone. The campaign HUD uses its own, smaller text sizes (11, 9.5 and 12 px, `hud::TEXT`, `SMALL` and `TITLE`) and a compact panel (`hud::panel`), since it sits over the map all the time. One `Slot` component names every line of text the HUD keeps up to date, so one query serves them all; an empty line (or player row) takes no room. Panels take the pointer (`BlocksMap`), so a click on one no longer reaches the map.
* **Region** (`alpha_campaign::region`): `Campaign::region()` says where the fleet is: "Docked at X", "In orbit of X" (within 8 radii of a planet or moon), "In the X Belt", "Close to the star", "Deep space between X and Y", "The dark beyond X", "Beyond the edge of X"; on the interstellar map "Interstellar space, near X" or just "Interstellar space". The words are the `Display` of `Region`, so a mod could not change them yet.
* **Log** (`alpha_campaign::log`): `Campaign.news` is gone. `Campaign::log(kind, text, subject)` writes a `LogEntry { day, kind, text, subject }` (kinds: Jobs, Combat, Trade, World; subjects: a station, a fleet or a star system), the last 400 are kept and **saved** (`#[serde(default)]`, no version bump). `take_unseen()` hands out entries once, for the notice line, which now shows whatever was just logged for 10 s; the old per-source notices (fight results, F6) go through the log too. Contract completions and failures, a closed station, fight results, saves, and what the player buys, sells and repairs are logged.
* **Log panel** (`campaign/logview.rs`): bottom right, the last 80 entries, then a footer (right-aligned) with a button "Log" that collapses the panel to just the footer and one filter button per kind (at the bottom, so the controls stay put while the list grows upwards), the entries with the date, coloured by kind, newest at the bottom and followed until the player scrolls up (the wheel scrolls it, not the map). An entry marked `>` clicks through: it selects its station, fleet or system when that is in this place.
* **Hover cards** (`ui/hover.rs`, `campaign/cards.rs`): `HoverCard::show(Card)` asks for a card next to the pointer for one frame; it flips to the other side near the window edges. The map asks for one for a station (type, owner, standing, size and population, shipyard, closed or abandoned, goods it is short of, distance and trip), a fleet (role, owner, ships, hostile or standing, distance), a body (kind, moon of, stations in orbit, distance) and, on the interstellar map, a star system (stations, trip days). Nothing shows over the HUD, the list or the log.
* Checked in play (dev bridge, seed 3): the panels, the region line, a card over a fleet, the F6 notice and its log entry.
* Not done: a menu button (U8), card hovering on the list's rows and on the log, and trade entries beyond what the station screen reports (that screen is rebuilt in U6).
* The system list opens and closes with a small `<` / `>` tab on the list itself (and L), not with a button in the context panel. Both scrolling areas (the list and the log) keep their content at full height (`flex_shrink: 0`), so they scroll instead of squeezing their rows or running off the screen.
* Toggles that sit on screen all the time are quiet (`kit::toggle_background`, `toggle_outline`, `toggle_text`): an "on" toggle has a brighter outline and bright text on a barely lighter fill, instead of the menus' solid blue button. The HUD buttons, the log filters and the selected row of the list use them.
* The system list is capped at 76% of the window height (`vh(76)`): the HUD column has no height of its own to shrink it to, so without the cap a long list ran off the screen.
* **The list's chrome:** the tab that opens and closes the list is a small `<` inside the list's top-right corner, with no box of its own, and it only shows while the pointer is over the list; closed, the list shrinks to a slim bar with a `>` so it can be opened again (L works either way). A thin scroll bar runs down the list's right edge when there is more than fits (`chrome` in `sidebar.rs`). The list is capped at 60% of the window height.
* The log counts repeats: an identical entry (same kind, text and subject) on the same game day is not written again, the last entry's `count` goes up and the panel shows `x3`. The notice line shows only what was just logged, in place of the notice before it (it used to pile up every message of the last ten seconds).

### U8 Escape menu and save slots

* **Save format 4** (`alpha-save`): the file carries a `SlotInfo` (system, day, credits) next to the version and fingerprint, so a list of slots reads only the top of each file. Slots are files `<name>.ron` in one folder (`$ALPHA_SAVES`, default `saves/`): `slots(dir)` (newest first; files that this build cannot read are listed with the reason), `save_slot`, `load_slot`, `delete_slot`. A name is 1 to 40 letters, digits, spaces, `-` or `_` (`BadName` otherwise, so a name cannot leave the folder). Older saves are refused as before; the old `campaign.ron` is not read.
* **Escape menu** (`ui/menu/pause.rs`, `PauseMenu`): Esc in open space (not docked, not in an encounter) opens it and stops the clock; Resume or Esc gives the speed back. Pages: Main (Resume, Save, Load, Options, Quit to main menu), Save ("New save" names the slot "<system> day <n>", made unique; picking a slot overwrites it) and Load (the autosave is listed here only). Delete removes the highlighted slot on both pages. Load puts the player in the loaded campaign, paused. Options opens the settings screen with `SettingsReturn(Campaign)`, so Esc or Back comes back to the map and the menu. The menu is built from the title screen's row helpers; the map's `input` returns early while it is open (`CampaignInput` is the set the menu's own system runs after, so the Esc that opened it does not also close it).
* **Autosave**: to the slot `autosave` on quitting to the main menu and every 5 minutes of real time (not during a fight, which a save cannot hold). F6 still quicksaves, to the slot `quicksave`. "Continue campaign" loads the newest slot, whichever it is.
* Fixed on the way: the system list stayed empty after the map was rebuilt for the same system (`Sidebar::shown` is cleared on entering the campaign).
* Checked in play (dev bridge, seed 3): the menu and its pages, saving twice, Options and back, Load, quitting (autosave written) and Continue.
* **Added after review:** "New save" opens a name page (prefilled with the default name; letters, digits, spaces, `-` and `_`, up to 40, read from keyboard messages). Saving over a slot, by name or by picking it, and deleting one (the Delete key or the small Delete button on each slot row) ask first on a Yes/No page; Esc cancels. Esc while docked now opens the menu too (E still undocks); the station screen hides while the menu is up and its keys are off. The dev bridge sends key messages for letters, digits, space and backspace so text fields can be driven.
* Not done: nothing from this milestone.

### U5 Hail and pre-battle

* **Model** (`alpha-campaign`): an encounter now opens in a third phase, `Encounter<Hail>` (`EncounterState::Hail`), before pre-battle. It knows who `initiator()` closed in on whom and offers `options()` as `HailOption`s: for a fleet the player closed in on, `Attack` or `Leave`; for one that came for the player (an intercepting hostile), `Fight` or `Flee`. `Campaign::answer_hail(db, option)` moves on: `Attack` costs standing (`standing_from_attack`, now only here; `engage` and `detect_contact` just open the hail) and opens pre-battle with `player_attacked`; `Fight` opens it without; `Leave` ends the encounter with nothing lost; `Flee` opens it and rolls the flee at once (the `FightStart` it returns). An option not on offer is ignored. `flee_chance` also answers in the hail, so the screen can show it.
* **Words** (`alpha-content`): the words belong to the faction, not to a fleet: `FactionDef.hail` (`HailDef`) has `weaker`, `even` and `stronger` (how the hailing fleet measures up against the player's), each a `HailText` with a `hostile`, `neutral` and `friendly` line (the attitude, from the player's standing with the faction). An empty line falls back to a default for that strength and attitude (`default_hail`). Strength compares the summed hull values of the two fleets: one worth more than 1.5 times the other is the stronger (`Strength::compare`). `Campaign::hail_text(db)` picks the line. Both shipped factions have all nine lines; a mod's faction without `hail` still loads.
* **Hail screen** (`campaign/hail.rs`): title, faction and standing, the fleet's words, its ships as icon rows, then the options as buttons (Up/Down and Enter, a click, or Esc for Leave). Attack names the standing it costs unless the faction is already hostile; Flee shows the chance.
* **Pre-battle screen** (`campaign/prebattle.rs`) rebuilt on nodes: both fleets side by side as ship rows with a `hull_icon`, name, hull, damage text, damage bar (green, orange, red) and a tag (takes part, reserve, lost); the other fleet's words on the first round; Fight, Flee (with its chance) and Call off buttons next to Enter, F and Esc. Clicking a row, or Space on the highlighted one, takes a ship part or sits it out. The screen is rebuilt only when what it shows changes. Rows and buttons are shared with the hail screen (`ship_row`, `action_button`).
* Checked in play (dev bridge, seed 3): a raider's hail, Fight into pre-battle, a row click toggling reserve, Fight by click into the arena. Tested in the model: both option sets, the standing cost on Attack only, Leave, Flee from the hail, and the words.
* Not done: the player-initiated hail (clicking a fleet) is covered by tests but was not played; hail text for stations is not part of this.

### U7 After-battle report

* **Model** (`alpha-campaign`): `Aftermath` is the report. Besides the counts, salvage and loot it now carries `lost` (the player's ships that were lost), `destroyed` (the enemy ships), `survivors` (the player's ships still afloat, with the damage they carry), `bounties` (what each paid for, and the credits) and `standing` (the change with each faction, from the kills and the bounties). `close()` fills them, so every way an encounter ends (a round that leaves a side empty, calling off an attack, a successful flight, breaking away) produces the same report. `complete_bounties` returns what it paid.
* **Report screen** (`campaign/report.rs`): a modal panel with three columns (your fleet, lost, enemy destroyed) as ship rows with icons and damage bars, then a line each for salvage, bounties, loot and standing (with the new value), and a button to go back to the map (Enter, Esc, Space or a click). The map ignores input while it is up. The one-line version still goes to the log. Losing the whole fleet keeps the campaign alive for one more screen ("Your fleet was lost"), and closing it ends the campaign and returns to the title screen; before, it dropped straight to the title.
* Checked in play (dev bridge, seed 3): a successful flight, a won fight (salvage and standing lines), a fleet lost, and Continue after the loss. Loot and bounty lines are covered by the model tests only. The dev bridge got `alpha/combat` (`win` and `lose` in `tools/alpha_bridge.py`) to end a fight in the arena at once, since a tender against a Corsair takes minutes.
* Not done: damage dealt and taken in numbers (the survivors' bars show the state, not the change), and a report for the moment a ship is lost during a round.

### U6 Station screen

* **Yard shelves** (this replaces "built to order" and the used-items stock of the plan): a shipyard holds a real stock of modules and hulls, `StationState.items`, and sells only what is on it; new and used items are the same thing. Once a game day every yard rolls (`economy/yard.rs`, seeded by the system seed, the hour and the station, so nothing extra is saved): each item may be taken apart (`dismantle_chance`; half its recipe's goods go back into stock, up to the stock cap), and for each item the shelf is short of its target (`stock_per_size` times size times population) one may arrive (`arrival_chance`): mostly built from the yard's own goods (using them up, favouring what it holds fewer of), sometimes a stray part from anywhere that uses no goods (`stray_share`). A fresh campaign starts with full shelves. Tuning is `EconomyDef.yards` (`YardsDef`, all defaulted: 3 items per size, arrival 0.2, strays 0.1, dismantle 1/60, half back, resale 0.5, at most 3 of one item). With 8 per size and 1/30 the shelves starved their suppliers (stations alive at day 600 fell from 98% to 94% over 20 seeds); at these values it is 98% as before.
* **Prices:** an item on the shelf costs its recipe at the yard's current unit prices plus the build fee (`Economy::shelf_price`; it needs no stock, so a held item always has a price). The tier gate stays. The yard buys an item (`resale_offer`) for `resale` of that price if it could build it itself (every ingredient dealt there), the tier is allowed and it holds fewer than `max_each`.
* **Dock:** `items()` lists the shelf with counts; `buy_item` takes one off the shelf; `sell_module`; `sell_ship(db, index)` sells only the hull (its fitted modules go into the spares) and refuses the last ship, a damaged one, and one whose hold the rest of the fleet cannot take over. NPC fleets still rebuild their hulls straight from a yard's goods.
* **Faction boards:** offers are counted per faction in a system (`ContractsDef.offers_per_board`, 6, was `offers_per_station`); every station of the faction shows the whole board and the player can take from it there. A delivery is still handed over at the station that asked for it.
* **Save format 5:** the shelves are saved; older saves are refused.
* **Screen** (`campaign/station.rs`, rebuilt): tabs Goods, Modules, Ships, Repair, Jobs (the middle three at a yard only), as buttons or Tab. Goods, Modules, Ships and Jobs are two panes, the player's side on the left (hold, spare modules, fleet, contracts held) and the station's on the right (market, shelf, hulls for sale, the board); Repair is one. Rows have glyph or hull icons, the stats on a second line (`hangar::module_summary` for modules; class, hull, cargo and mounts for hulls), the price on the right and a marker under it: a good priced 15% under or over the average at the system's other stations is "cheap" or "dear" ("pays well" or "pays poorly" when selling), and refusals say why ("not wanted here", "needs better standing", "your last ship", "repair it first"). Dragging a row onto the other pane moves it across (its title follows the pointer). Refit and Undock are buttons too (R and E still work). The screen is rebuilt only when what it shows changes and keeps each pane's scroll; it draws above the HUD.
* Fixed on the way: any click outside a campaign (on the title screen) crashed the game in the pre-battle screen's row observer.
* Checked in play (dev bridge, seed 3): buying food by dragging it to the hold, selling a spare cargo hold by dragging it to the shelf, the ships tab with the last-ship note, taking a bounty posted by another station of the faction with a click and Enter, each written to the log. Tested in the model: full shelves at the start, turnover, dismantling, buying, selling a module, selling a ship and its refusals, the shared board.
* **Added after review — deals** (`alpha_campaign::deal`): goods, modules, hulls and ships are no longer traded on the spot, since buying and selling the same thing loses the spread. Moving one across puts it into a `Deal`, which keeps each good and module as one net amount (positive to buy, negative to sell), hulls to buy and ships to sell, so moving something back cancels it for free. `Dock::quote` prices the whole deal on a copy of the campaign; `Dock::settle` carries it out all or nothing, sales first so they pay for the purchases (ships sold from the last index down). The screen shows the deal as a strip under the panes, each line with its credits, the total and the credits after it, or the first line that fails and why; Confirm settles it and logs each line, Clear empties it. The panes show what is left outside the deal (a ship in the deal leaves the fleet list). A deal line dragged back onto a pane comes out of the deal. Contracts and deliveries still happen at once. A deal not confirmed is dropped on undocking or refitting.
* **Added after review — multipliers:** a move takes 1, 10 with Shift, 100 with Ctrl and everything there is with Shift and Ctrl (for buying goods, as much as the purse and the hold take); the same keys apply to drags and clicks. The 1/10/100/Max buttons are gone.
* **Added after review — hover cards and goods icons:** every row has a hover card (a good's description, base value, volume, prices here and the system's average; a module's or hull's description, stats, mass and tier; a ship's hull, damage and fitted modules; a contract's pay and due day). Goods have a tile with their initials on the colour of their kind (raw, refined, manufactured, consumable), with a gold edge for advanced goods.
* Checked in play (dev bridge, seed 3): Shift and Shift+Ctrl drags into the deal, a deal the purse cannot cover showing the failing line, Shift-dragging a line back out, Confirm (logged), and the cards for goods and modules.
* **Added after the second review:** deal lines show their credits green for income and red for a cost, the total likewise, and goods lines are marked against the system's average per unit ("cheap", "dear", "pays well", "pays poorly"). The module and hull shelves have a bar with a sort (Price, Name, Type: modules by kind then category, hulls by class), a filter by module kind (All, Weapons, Defence for shields and plating, Power for reactors and batteries, Engines, Support) and an "Affordable" toggle; a shelf narrowed to nothing says so. The settings last while docked. The panes have 1 px of padding inside the scroll area, as the refit screen has, so the scroll clip no longer cuts the top row's outline.
* **Added after the third review — clicks instead of a selection:** there is no selected row, no action button and no Up/Down/Enter any more. A left click on a row puts it into the deal (on a deal line: more of the same), a right click takes it back out (on either pane or the deal), with the same multipliers. On the Jobs tab, which has no deal, a left click takes the contract or hands over the delivery at once.
* **Added after the fourth review — repairs in the deal:** a deal also holds full repairs of the player's ships (`Deal.repairs`, `Line::Repair`). They are settled after the goods and modules sold and before any ship is sold, so the fleet's indices still hold and a ship repaired in the deal can be sold in it (the fleet pane lets it be put in once its repair is). The Repair tab shows the deal strip; a ship whose repair is in the deal leaves the repair list. Only contracts and deliveries still happen at once.
* Not done: moving several ships at once (one per move), and a deal that survives a refit.

### U9 Intel and pins

* **Model** (`alpha-campaign`, `intel.rs`): what is pinned is a whole job: `Player.pinned` holds contract ids (at most `MAX_PINS` = 8) and `Player.seen` the offers on the boards of the stations the player docked at. `Campaign::toggle_pin`, `is_pinned`, `job` (a held contract or an offer seen), `pinned_jobs` (the pinned jobs that still exist, in the order pinned) and `prune_pins` (daily, and when pinning): a pin goes with its job when it is done, runs out or is gone, and stays when an offer is taken. `find_fleet` finds a fleet in any place; `subject_name`, `subject_place` and `subject_position` describe a station or fleet. Docking records the faction board in `seen`, in place of what was remembered of that board; `offers_seen` leaves out what ran out, what the player took, what is no longer on the live board of this place and bounties on fleets that are gone. `Campaign::describe_parts` gives a job's sentence as pieces (`Part::Text`, `Part::Link` of a station or fleet); `describe` is those pieces joined.
* **Links** (`campaign/links.rs`): a job is drawn as its sentence, a wrapping row of words, with the stations and fleets it names as underlined links, like in a web page. Hovering one shows its card (the map's card when it is in this place; otherwise its name and the system it is in); clicking one selects it as the target when it is here, and closes the intel screen if that is where the click was. A link to something in another system is dim and only shows its card.
* **Intel screen** (`campaign/intel.rs`): the Intel button on the HUD or I (Esc or I closes) opens a panel with the jobs held and the offers seen (ten at most, the rest counted), each with its reward and a Pin or Unpin toggle. The clock stops while it is open and the map ignores input; it does not open while docked or in an encounter.
* **Tracked list** (`campaign/tracked.rs`): a panel in the HUD column, between the status panel and the system list, that takes no room until a job is pinned. Each pinned job is its sentence with the same links, its reward (green when held, dim when it is only an offer) and an `x` that unpins it.
* Checked in play (dev bridge, seed 3): the screen with two bounty offers seen from the start dock, links with their underline and the hover card over a fleet link, pinning a job and the tracked row showing it. Clicking a link in the tracked row and the `x` were not played.
* Not done: pins on star systems from the interstellar map, offers seen only remember the boards of stations the player docked at, and the intel screen holds jobs only (as planned).
* **Overworld window** (`campaign/overworld.rs`): every screen opened with a key while flying is a tab of one window of one size (800 by 600), with a tab strip: Intel (`I`) and Inventory (`C`); Tab cycles the tabs, Esc or the tab's own key closes it, the HUD has a button for each. The clock stops while it is open, and it does not open while docked, in an encounter or with wreckage waiting. A new screen is one more `Tab` with a `view_of` and a `content` function.
* **Inventory tab** (`campaign/inventory.rs`): the hold (used against capacity, a bar, and what overload does to the speed), the goods in it with Drop 1, Drop 10 and Drop all (`Campaign::jettison`, a note on goods a held job still needs, `Campaign::contract_need`, but no refusal), the spare modules, and the salvage rigs' factor. Its hold widgets are shared with the salvage screen.
* **Salvage screen** (`campaign/salvage.rs`): after the report of a won fight, a modal with the wreckage (modules in green, goods in white) and for each lot -10, -1, +1, +10, All and None, next to "Your hold" as it would be after taking the picks (the capacity already follows the losses), with the existing cargo droppable. It starts with every module and as much of the goods by value per volume as fits. "Take selected" (Enter) or "Leave everything". Taking more than fits is allowed and shows the speed loss.
* Checked in play (dev bridge, seed 3): both tabs and the same window size, the C key refused while docked, a won fight into the report and then the salvage screen, taking the default picks, and dropping cargo from the inventory. An overloaded hold was not seen on screen, since no start reaches it; it is covered by the model tests.
