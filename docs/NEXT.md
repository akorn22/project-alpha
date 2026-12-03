# What comes next (planned 2026-11-30)

The code audit of 2026-11-29 is finished (all eleven findings fixed, see
[AUDIT.md](AUDIT.md)), and saved ship fits are built. This is the plan for what
follows. Nothing below is started. The order comes from what depends on what.

## Goals

1. **Saved ship fits and prefits.** Done: the player's fits (the FITS panel,
   `alpha_save::fits`) and premade fits shipped by mods (`kind: "prefit"`).
2. **Star systems and the galaxy.** Done (see [GALAXY.md](GALAXY.md)): interactable asteroid belts, and dangerous
   zones (a fleet cannot fly straight over a star). More interesting systems
   and galaxy layout. Goes before the economy because mining stations and
   independent mining outfits need belts the player and NPCs can use. Changes
   generation: bump `alpha_save::VERSION` and the golden hash in
   `snapshot.rs`. This is the creative design work that is still to do. Start
   by writing the design in a doc, or build straight from a rough idea.
3. **Economy and factions, as one piece of work.**
   - Economy: more complex chains. Start from more diverse raw materials (a
     basic periodic table), mined by stations and by independent asteroid
     mining outfits. More diverse stations with more specialised functions (a
     station cannot repair just anywhere). More tiers of intermediate
     products. See [ECONOMY.md](ECONOMY.md) for the current chain.
   - Factions: real factions and lore, and conflict between factions. Which
     faction controls which chain, and which stations can repair or refine,
     is what makes factions differ, so the two should be designed together.
     That also means one batch of generation changes and one save version
     bump, not two.
4. **Combat balance and tuning**, with more feature parity between the
   scenarios and the campaign's combat. Needs the economy first, since costs
   and loot decide what a fit is worth. Balancing was deferred earlier (see
   [DECISIONS.md](DECISIONS.md)).
5. **The UI redo, last.** The current UI reads as a mix of a dev tool and a
   corporate dashboard, not a game. A full redo now would be thrown away by the
   next new screen (the overworld window, inventory and salvage screens are
   only days old). Worth doing early: a short style guide (feel, palette, fonts,
   frames, icons) so each new screen follows it. The full rework comes at the
   end, on stable features, on top of the shared kit in `ui/kit.rs`.

## Things to remember when starting

- Plain `cargo test --workspace` links Bevy statically and is slow to relink;
  use `cargo dev`, `cargo dev-bridge` and `cargo dev-test` (see `.cargo/config.toml`).
- Any change to generation makes the golden test in `snapshot.rs` fail on
  purpose. Bump the save version, put the new hash in, and expect to adjust
  tests that depended on one seed's layout (three had to be changed for finding 9).
- Alpha save policy: old saves and content are refused, no migrations.
- Salvage and hold numbers are untuned placeholders: scrap share (10%), cargo and
  module survival (60%, 40%), the rig cap, the overload slowdown (2.0) and its
  floor (5%). Wreckage scrap amounts are large (a Corsair left 80 refined metal).
- The three recipes in `docs/ECONOMY.md` and the salvage rules there describe the
  current state. Update them with the economy rework.
