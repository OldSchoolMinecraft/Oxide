# Beta 1.9 pre6 (Release 1.0) world generation, as Java wrote it

What the game's own classes gave when the ports of `worldgen/layered` and
`worldgen/structures` were checked against them, cut down to what the client's tests replay
(`src/worldgen/layered/tests.rs`, `src/worldgen/structures/tests.rs`). Nothing here was
computed by Oxide: every value is from a Java harness run on the decompiled classes.

`cut.py` is the script that cut them from the ports' full golden files (its paths are those
of the machine it ran on). Files are gzipped text. In block dumps a run up a column is
packed as `b x y z id meta n`, standing for `B x y z id meta` at y, y + 1, ... y + n - 1.

| file | Java classes | what it holds |
| --- | --- | --- |
| layers | WorldChunkManager, GenLayer | biomes at block and quarter scale, temperature, rainfall: rectangles, chunks, points; 3 seeds |
| find | WorldChunkManager | func_35556_a (spawn, strongholds) and areBiomesViable |
| terrain | ChunkProviderGenerate | 5 chunks: Java's biome arrays, the noise field, blocks after generateTerrain and after replaceBlocksForBiome |
| carvers | MapGenCaves, MapGenRavine | 48 chunks of the harness's two inputs, run-length |
| minable | WorldGenMinable | 60 streams of 3 veins: every block replaced, the next random long |
| gen_sand, gen_clay, gen_swamp | WorldGenSand, WorldGenClay, WorldGenSwamp | 400 calls in one world: returns, next random long, blocks |
| mineshaft | MapGenMineshaft and its pieces | seed 0, 40 by 40 chunks of the world with pockets |
| stronghold_place | MapGenStronghold | where the three are put, 30 seeds by 3 biome layers |
| stronghold | MapGenStronghold and its pieces | the first stronghold of seed 173 |
| village | MapGenVillage and its pieces | one village of seed 0 on rolling ground |
| fortress | MapGenNetherBridge and its pieces | 32 by 32 chunks, lava flow included |
| end | ChunkProviderEnd, BiomeEndDecorator, WorldGenSpikes | 83 chunks of three worlds after their decoration, run-length (`idxcount`), and the crystals and the dragon it left. World.rand, which Java does not seed, was given `(cx * 341873128712 + cz * 132897987541) ^ seed` before each populate. From release 1.0 itself |
