# World Rules: progress and notes for developers

World Rules let a singleplayer world mix features of Alpha 1.2.6, Beta 1.7.3, Beta 1.8.1 and
Release 1.0. This page says what is done, what is not, and where things are. State of
2026-12-23, branch `world-rules-late`.

Nobody has played any of this in the live client yet. What is said to work below was checked by
unit tests, and by captured pictures where it says so.

## State

Everything of the catalog that says `"implemented": true` is in, and has a test that fails when it does
nothing (see Testing). That is: hunger, timed eating, the charged bow, sword blocking, sprinting, potion
effects, experience, enchanting, brewing, the golden apple and wear; the 26 newer blocks and 32 newer items
with their recipes; enderman, silverfish, cave spider, mooshroom, snow golem, villager, blaze, magma cube
and the Ender Dragon; breeding; the End from its portal to the way home; structures of their own blocks;
Alpha 1.2.6's, Beta 1.8.1's and Release 1.0's land.

Outside the versions Oxide covers, and shown as not available: the attack cooldown (1.9) and emerald (1.3).

### Known gaps

- Nobody has played any of this in the live client. It was checked by tests, and by looking at the
  captured pictures.
- Release 1.0's wider view under a speed effect is not done.
- Blindness was not looked at with a shader pack on.
- In far land a newer block is drawn with the nearest Beta tile, on purpose: its vertices have 8 bits for
  a tile.
- The browser build does not compile. It did not before this work either (`crate::modding` and the mods'
  block shapes are not in it), and `assets/late_textures.rs` and `visuals/late_blocks.rs` now need the same
  care.
- Against Java, block for block: all but one or two chunks of each world compared are the same once what
  hangs on light and on running water is left out (`worldgen/late_tests.rs`, `settled`). With those counted
  too it is 314 of 396 for Beta 1.8.1, 368 of 470 for Release 1.0, and 36 of 115 for Alpha 1.2.6.

### Things that are so on purpose

- With the End on, a stronghold of any terrain has a portal room. Beta 1.8.1's had none, and those of
  Oxide's older land had one by luck.
- A spawner keeps the name it was made with. Where the rules have none of its mob it makes the one Beta
  1.7.3 has in its place.
- Turning vines off in layered terrain changes which swamp trees grow, as no tree grows where a vine hangs.

## Where things are

- `crates/oxide-client/src/rules/`: the typed rules, the catalog, presets and a world's file.
  Values: `data/rulesets/`.
- `world/late.rs`: ids of the newer blocks (97 to 122) and items (360 to 382, 2258 to 2266), and
  `Group`, one for each rule that gives some. They are a layer of `world/content.rs` under the
  mods' own, in place only while a world that needs them is open.
- `data/late-content.json`: their numbers, names, recipes and drops. It is generated:
  `scripts/DumpLateContent.java` runs in the game's own (remapped) classes, and
  `scripts/late_content.py` cuts its output. Don't edit it by hand.
- `assets/late_textures.rs`: Release 1.0's pictures, read at run time from the player's own jar.
  Nothing of Mojang's is in the repository. It looks at `OXIDE_RELEASE_JAR`, then
  `assets/release-1.0.jar` in the data folder, then a path written in `assets/release-1.0.txt`
  there, then the usual launchers. Without a jar, plain stand-ins are painted.
- The terrain atlas has 64 rows: Beta's 16, the mods' 16, 1.0's `terrain.png` (tile 512 on) and
  1.0's `items.png` (768 on). A tile has 10 bits in a packed vertex.
- `simulation/local_world/`: `status.rs` (effects), `late_blocks.rs`, `late_mobs.rs`,
  `nether_mobs.rs`, `item_use.rs`, `experience.rs`, `enchanting.rs`, `brewing.rs`, `the_end/`. `simulation/world_mobs/`: `late.rs`, `nether.rs`,
  `breeding.rs`. `visuals/late_blocks.rs`, `visuals/item_use.rs`.

## Rules to keep

- A world of Beta 1.7.3's rules plays, generates and draws exactly as it did. Never edit the
  `*_as_they_were` constants or `spawning_is_as_it_was`.
- An id from 97 on is only ours while `late::known()`; otherwise it is a mod's. Use
  `late::is(id, late::X)`. A world that needs an id a mod has taken is not opened, and says why.
- A world's land options are fixed in its file when it is made. One added later is off for it.
- Servers never have any of this.
- An option that says `"implemented": true` needs its line in `rules/evidence.rs`: two values and a small
  run that comes out differently under them. Without one `late_every_option_has_its_evidence` fails.

## Testing

Tests of this work have `late` in their names. `rules/evidence.rs` shows that each option does something, and
`rules/combinations.rs` that every pair of them meets without harm. The capture tests are ignored by
default and need `OXIDE_ASSETS` (Beta's textures) and `OXIDE_RELEASE_JAR` (a 1.0 client jar); they write to
`.local/screenshots/world-rules/`.
