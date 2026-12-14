# Distant Lands

Draws the land far beyond the render distance: 1024 blocks out by default, where the
game's own Far stops at 256. Past the chunks the game draws, the land goes on as simplified
terrain, coarser the farther off it is, and the fog moves out to its edge.

**Singleplayer only.** The idea is that of **Distant Horizons** for modern Minecraft; this
is not a port of it and shares none of its code or files. The land is built and drawn by
Oxide itself, through `oxide.lod.set`; the mod is a few lines of Luau that say how far and
how finely.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/distant-lands/mod.json` exists, and start the client. Or try
it without installing: `oxide-client --mod-dev mods/distant-lands`.

To have the game's own view back, switch the mod off: `/mods disable distant-lands`, or the
Mods screen.

## What it draws

As Distant Horizons does, in three steps:

1. **At once, an estimate.** Within a few seconds the whole distance is filled with the
   land's shape as the world's seed gives it: heights, sea, ice, beaches, deserts, snow
   and each biome's colours, with forests as tree-coloured cells.
2. **Then the real thing, nearest first.** In the background the game generates and
   decorates the far chunks exactly as it will when you walk there, and the estimate is
   replaced by them: every hill, lake, cliff and tree where it will really be. Tree crowns
   and overhangs have the air under them; hillsides show their dirt and stone; water
   shows its bed. A kilometre
   around you takes about half a minute on a recent computer.
3. **Where you have been**, the land as it was when its chunks were last loaded, with
   whatever is built on it. That includes what you built before the mod was installed:
   chunks the world has saved are read from its save, not generated.

What is generated and seen is kept in `lod/<world>/` in Oxide's data folder, so the next
time you play the world it is there at once. Deleting that folder loses nothing but the
time to make it again.

Detail falls only with distance. A cell of the far land is one block out to 512 blocks, two
blocks out to 1024, four out to 2048 and eight beyond, which on a 1080p screen is about as
fine as the eye can tell. The far land is never drawn over a chunk the game draws itself.

It is textured as the chunks are: from the same terrain atlas, so with your texture pack,
your Fancy or Fast leaves and each biome's grass and leaf colours. Only where a block is
smaller than a pixel or so does a face fade to its texture's average colour, which is what
the eye makes of it anyway and does not shimmer.

## Render distance and fog

With the mod on, the game's Render Distance setting (the **F** key) moves only the fog:

| Setting | The fog is whole at |
| --- | --- |
| Far | the far land's edge (1024 blocks by default) |
| Normal | half of that |
| Short | a quarter |
| Tiny | an eighth |

It changes nothing else: the chunks around you are loaded and drawn as at Far, and the far
land keeps all its detail. As in Beta, Short and Tiny have no sky, only the fog's colour.

While the land is being drawn and generated, a line in the top right corner says how far
along it is. Set `SHOW_PROGRESS` to `false` in `scripts/main.luau` to leave it out.

## Settings

Two numbers at the top of `scripts/main.luau`:

| | Default | Range | |
| --- | --- | --- | --- |
| `DISTANCE` | 1024 | 128 to 4096 | How far the land is drawn, in blocks. |
| `DETAIL` | 1 | 0.25 to 2 | How far each level of detail reaches. 0.5 halves each reach for a quarter of the faces; 2 doubles it. |

## Limits

- Singleplayer and the Overworld only. On a server, and in the Nether, it does nothing.
- Past 2048 blocks (times `DETAIL`) the land stays the estimate: chunks that far off are
  not generated.
- It costs frame time: at the default settings, about a millisecond and a half a frame on
  a fast graphics card (Radeon RX 6900 XT). On a slower one, lower `DETAIL` or `DISTANCE`.
- A column of the far land has one gap at most: a crown over the ground, a ledge over a
  beach. What is more intricate than that (a bridge over a bridge) is simplified.
- The far land is lit by the sky alone: it darkens at night, but torches and lava far off
  do not glow, and it has no smooth lighting.
- Only whole blocks are drawn far off (slabs and stairs as whole blocks): fences, glass,
  plants, torches and the like are left out. Ice is not see-through.
- With a shader pack on (debug builds), the far land is not drawn through the pack.
- With `no-fog` on as well, the far land has no fog either and ends at a hard edge.
- It uses memory and a few background threads: about 100 MB for a kilometre around you.
