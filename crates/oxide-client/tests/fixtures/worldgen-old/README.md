# Decorated chunks as three versions of the game made them

`chunks.txt.gz` (gzipped text) is what `scripts/TraceOldLand.java` got from the game's own World,
cut down to hashes by `pack.py`; nothing in it was computed by Oxide. The tests are
`src/worldgen/late_tests.rs`.

| line | what it holds |
| --- | --- |
| `world V N S X Z K` | preset V, a name, the seed, and the K by K chunks from (X, Z), loaded X outer, Z inner |
| `chunk X Z R S` | a populated chunk: FNV-1a (64 bits) of its 32768 blocks, an id and a metadata byte each, and the same with what does not follow from the seed alone left out (`settled` in the tests and in `pack.py`) |
| `tile ...` | a chest (slot=item:count:damage) or a spawner in such a chunk |

Two things of Java's hang on chance and are seeded in the harness as Oxide seeds them: World.rand
is set before each populate, and in Beta 1.8.1 and Release 1.0 each big oak draws its own height.
