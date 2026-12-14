# BetterLight

Coloured light. Torches, fire, lava and glowstone glow a warm yellow on the blocks beside
them, and lit redstone torches glow red. The glow is strongest on the faces that touch the
light and fades to nothing a block away.

This is a port to Oxide's Lua mod API of **BetterLight for Minecraft Beta 1.7.3**
(`mod_BetterLight`, version "ChessChickenPort-ModifedByGameHerobrine-0.11": a port to
ModLoader by ChessChicken, changed by GameHerobrine, of a mod whose first author its files
do not name), which replaced Minecraft's block renderer. None of its code or files is here: the mod is ten lines of
Luau that name the colours, and the drawing is the game's own, through
`oxide.blocks.light`.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/better-light/mod.json` exists, and start the client. Or try
it without installing: `oxide-client --mod-dev mods/better-light`.

## What it does

For every corner of a cube's face, the eight blocks that meet at the corner are looked at.
The colours of the lights among them are added up, and the corner is drawn in that colour
instead of its own light and tint: wholly, for these bright colours. A torch on the floor
therefore colours the top of the block it stands on and the near corners of the blocks
around it, whatever the time of day.

| Block | Colour |
| --- | --- |
| Torch, fire, lava, glowstone | `#FFD249` |
| Redstone torch, lit | `#FF0000` |

## Differences from the original

- **Only the coloured glow is ported.** The original also replaced smooth lighting's shading
  with its own (the undersides of blocks at 0.47 instead of 0.5, a different rule for dark
  corners, light-giving blocks at full brightness). Oxide keeps its own smooth lighting,
  which is Beta's.
- **Six blocks, not every light.** The original meant to give every other block that gives
  light (lit furnaces, portals, jack o'lanterns, glowing redstone ore, repeaters) a colour
  worked out from its texture, but read the wrong texture to do it, so what those blocks
  got depended on the order textures were loaded in. They are left without a colour here.
  To give one a colour, add a line to `scripts/main.luau`: `oxide.blocks.light(91, 0xFFA020)`.
- The sides of grass blocks keep their own shade beside a light; their tops take the colour.
- Slabs, stairs and other blocks made of boxes take the colour as cubes do. Plants, torches
  themselves, liquids and entities are not coloured, as in the original.
- Where a coloured light is near, Oxide meshes that 16-block section block by block
  instead of merging faces, which costs a little while the section is built.
- Its support for the Aether mod and for the GLSL shaders mod is left out.

## Credit and licence

The ModLoader mod is ChessChicken's port with GameHerobrine's changes, of an earlier mod.
This port shares no code with it, but if you publish it, credit them.
