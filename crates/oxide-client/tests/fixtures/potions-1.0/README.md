# Release 1.0's potions, as Java works them out

What the game's own classes (PotionHelper, ItemPotion, TileEntityBrewingStand) gave for every
damage value from 0 to 32767, run by `scripts/DumpPotions.java`. Nothing here was computed by
Oxide. Only hashes are kept: 64-bit FNV-1a over 32-bit little-endian numbers, and over each
text's UTF-8 with a line feed after it. `src/gameplay/potions/tests.rs` hashes the same things.

| hash | what it is of, for each damage value in turn |
| --- | --- |
| effects | how many effects (-1 for none), then each one's number, ticks and amplifier |
| colours | the liquid's colour |
| prefixes | which prefix, the bottle's icon, and whether an effect is instant |
| names | the name, how many lines the note has, and the lines |
| brewing | by ingredient: what PotionHelper makes of the damage value, whether a stand brews the two, the bottle's damage value after it has, and how many of 2 ingredients are left |
