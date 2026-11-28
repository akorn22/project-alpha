# Campaign UX pass

Status: **accepted in DECISIONS 0040; nothing built yet.** The UI of the campaign is still the C2 prototype. This is the design for the pass over everything Stage 2 (C8 to C11) added, in nine milestones (U1 to U9), built and handed over one at a time.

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

* Free pan (middle-mouse drag, a toggle button, a recentre key) off the player.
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
