# Art

## The constraint

The intended final look is **hand-drawn 2D top-down sprites**. Nobody on the
team is an artist. That is a planning problem, not a blocker: the game is
designed so mechanics and the art pipeline can be finished before final art
exists, and so art can be commissioned against a precise, boring spec instead of
vague conversations.

## Strategy

Four layers, in order:

1. **Vector placeholders (now).** Triangle hulls scaled by `length`, faction
   tint, coloured projectiles, starfield, debris. Ugly but readable.
2. **Pipeline before art (M5).** Mod-relative sprite loading, tinting, engine
   flames, muzzle flashes, animation, asset validation. Art direction becomes a
   data problem, not a code problem.
3. **Temporary external placeholders.** CC0 packs (e.g. Kenney's space shooter
   sets, OpenGameArt) or generated shapes, clearly marked as temporary, used to
   evaluate composition and readability. Never ship them as final art unless the
   licence and the look both fit.
4. **Commissioned/owned final art.** Written brief, per-hull specs, consistent
   palette, layered files, explicit licence. Replace placeholders one hull at a
   time; the game must remain playable with a mix.

## Why not 3D or procedural ships?

Top-down 2D sprites are the cheapest path to a distinctive look, the flight model
is 2D, and hand-drawn silhouettes read better at combat zoom than low-poly
models. Procedural hulls were considered for customisation but make it hard to
give each hull a memorable identity; modular kits (hull + wings + engines) are
the fallback if commissioning a hull per ship is too expensive.

## Sprite specification (target)

| Property | Value |
|---|---|
| View | top-down, orthographic |
| Nose direction | +X (right), pivot at the hull's visual centre |
| Format | PNG, RGBA, transparent background |
| Size | 128×128 or 256×256 canvas; content roughly 80% of the canvas |
| Scale | 1 sprite pixel ≈ 0.25 world units at scale 1; hull `length` sets final scale |
| Palette | dark, low-saturation hulls with one bright faction-accent colour |
| Tinting | sprites are drawn mostly greyscale/neutral so faction tint reads clearly |
| Layers | `hull`, optional `accent` (tinted), `engine_glow`, `muzzle`; final art delivered layered (PSD/Krita) if possible |
| Animation | frame strip or atlas: idle, engine burn, damage, destruction |
| Readability | silhouette must read at 40–60 px on screen; no thin 1 px details |

Faction colour should come from data (`FactionDef.color`) and be applied as a
tint/mask, not baked into every hull sprite. That keeps one sprite usable by
multiple factions and keeps mods cheap.

## Planned pipeline (M5)

* `ShipDef.sprite: Option<String>` becomes a mod-relative asset path
  (`sprites/falcon.png`), resolved through Bevy's asset server.
* One asset source rooted at the mods directory so `ALPHA_MODS` works the same
  as the shipped `assets/mods` tree.
* Fallback chain: sprite → vector placeholder, with a warning (never a pink
  error box in normal play).
* Texture atlas/animation support for engines and muzzle flashes.
* `alpha-tools` checks: file exists, size, pivot metadata, alpha channel, naming,
  no unreferenced sprites.
* Hot reload (F5 today; asset watcher for sprites) so an artist can iterate in
  game.

## Commission brief template

Give this to an artist (or use it to compare asset packs):

> **Deliverable:** one top-down spaceship sprite, transparent PNG, 256×256,
> nose pointing right, centred pivot, plus layered source file.
> **Role:** [interceptor / corvette / gunship], silhouette should read at 48 px.
> **Palette:** neutral grey-gunmetal hull, one accent stripe in the faction
> colour (delivered as a separate tintable layer if possible).
> **References:** [3–5 images], [game name] combat screenshots.
> **Style:** hand-drawn, slightly painterly, no photorealism, no 3D render.
> **Rights:** work for hire / CC-BY-4.0 (choose one), source files included.
> **Iterations:** sketch → line/colour → final; 2 revision rounds.
> **Out of scope:** animation, engine glow, UI icons (separate brief later).

## Art direction notes

* **Silhouettes first.** Ships are small on screen; shape and motion matter more
  than detail. Different hull classes must be distinguishable in one glance.
* **Team colour is information.** Player/ally/hostile must read instantly; use
  tint, engine glow and tracers, not just hull paint.
* **Telegraphing.** Projectiles and charge-up effects need to be visible against
  a dark background; avoid thin, low-contrast shots.
* **Background serves the fight.** Muted starfield, sparse stations/debris,
  strong arena boundary. Effects should not compete with ships.
* **Modular future.** If customisation grows visual parts (wings, engines),
  design sprites in layers with consistent anchor points from the start.

## Open art questions

* Commission per hull vs buy packs vs hybrid? (Cost/identity trade-off.)
* Pixel art vs painted sprites? (Pipeline and scaling differ.)
* Do we want damage states per hull, or a shared damage overlay?
* Do factions get distinct hull silhouettes, or shared hulls with colour/livery?
* UI style: diegetic ship HUD vs clean tactical overlay?
