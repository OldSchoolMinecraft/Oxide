# Better Leaves

The trees are bushier: every leaf block that can be seen grows two crossed planes of leaves
past its edges, and its faces are turned so that a canopy does not repeat. Leaves drift down
from them.

This is a port to Oxide's Lua mod API of **Falling Leaves u1 for Minecraft Beta 1.7.3 by
skidcode** (`mod_FallingLeaves`, package `net.skidcode.gh.fallingleaves`), a ModLoader mod
that includes Better Leaves. The numbers are the original's. Its code is not here: the
original was Java against Minecraft's classes, and this is a hundred lines of Luau against
`oxide`. Its three textures are, under `assets/`.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/better-leaves/mod.json` exists, and start the client. Or
try it without installing: `oxide-client --mod-dev mods/better-leaves`.

This mod was called Falling Leaves (`falling-leaves`) up to 1.0.1. If you have that one
installed, take its folder out: both would draw the leaves and drop them.

## What it does

- **Falling leaves.** Beta gives 1000 blocks near you a display tick every tick. A leaf
  block that gets one, with air under it, drops a leaf once in 128 (once in 120 in the
  rain). The leaf takes its tree's colour, drifts sideways, sinks at a block a second,
  lies where it lands and is gone after fifteen seconds.
- **Better leaves.** Two crossed planes 1.54 blocks wide are drawn through each leaf block,
  a little off centre, with the mod's own oak and spruce textures (birch uses the oak one,
  tinted as birch is). The block itself keeps its normal texture, the game's or the texture
  pack's, each face turned by quarter turns its place chooses. A leaf block shut in on all sides by leaves or solid blocks is not drawn at all.

No leaves fall while **Particles** is off in the options.

## Texture packs

The original read its textures through the texture pack, so packs made with it in mind
bring their own. This port does the same: if the pack in use has any of

```
betterleaves/blocks/better_leaves_oak.png
betterleaves/blocks/better_leaves_spruce.png
betterleaves/particles/leaves.png
```

that file is used in place of the mod's own, at the pack's resolution, and again when you
change packs. With a pack without them the crossed planes have the mod's own textures; the
blocks have the pack's leaves either way.

## Differences from the original

- The original drew the leaf block's faces with its bushy textures too. Here only the
  crossed planes have them.
- The original's support for other mods (Aether, Seasons, More Dungeons, Rainbow Trees,
  Xie's Farming) is left out, with their four textures: Oxide has none of those mods.
  Without Seasons the original's grass and tall grass classes change nothing, so they are
  left out too.
- Thunder makes no difference on a server: Beta servers do not tell clients of it. In the
  original it could not either, since rain is checked first.
- A face's quarter turns are the original's count (0 to 3), but which way each count turns
  a face is Oxide's, not RenderBlocks'. The look is the same: a scatter of turned faces.
- The textures are 32 pixels a side and Beta's own 16, so ModLoader halved them unless
  MCPatcher's HD textures were in. Here they are always drawn whole: stretched over planes
  1.54 blocks wide, their pixels are then about the size of the blocks' own.
- Leaves in your hand and in the inventory keep the game's own texture.

## Credit and licence

The original mod and its three textures are skidcode's (Better Leaves' textures may be
older still). This port shares no code with it, but if you publish it, credit the original
and check with its author about the textures first.
