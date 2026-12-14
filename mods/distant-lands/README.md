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

- **Where you have been** in this session: the land as it was when its chunks were last
  loaded, with what is built on it, read block by block.
- **Everywhere else**: the land as the world's seed makes it. Heights, sea, ice, beaches,
  deserts, snow and the biome's grass colour are the generator's own; forests are drawn as
  tree-coloured cells where the biome grows them, not tree by tree.

Near the edge of the loaded chunks a cell of the far land is one block; each doubling of
the distance doubles the cells, so at a kilometre they are eight blocks across. The far
land is never drawn over a chunk the game draws itself.

## Settings

Two numbers at the top of `scripts/main.luau`:

| | Default | Range | |
| --- | --- | --- | --- |
| `DISTANCE` | 1024 | 128 to 4096 | How far the land is drawn, in blocks. |
| `DETAIL` | 1 | 0.5 to 2 | How far each level of detail reaches. 2 is sharper land for four times the faces. |

## Limits

- Singleplayer and the Overworld only. On a server, and in the Nether, it does nothing.
- Land you have not visited has no caves, ores, lakes above sea level, or anything built
  on it, and its trees are approximate. It is replaced by the real thing as you go there.
- What was built in chunks visited in an earlier session shows only once those chunks have
  been loaded again: nothing is saved to disk yet.
- The far land is lit by the sky alone: it darkens at night, but torches and lava far off
  do not glow.
- With a shader pack on (debug builds), the far land is not drawn through the pack.
- With `no-fog` on as well, the far land has no fog either and ends at a hard edge.
