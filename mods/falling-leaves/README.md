# Falling Leaves

Leaves drift down from the trees, and the trees are bushier: every leaf block that can be
seen grows two crossed planes of leaves past its edges, and its faces are turned so that a
canopy does not repeat.

This is a port to Oxide's Lua mod API of **Falling Leaves u1 for Minecraft Beta 1.7.3 by
skidcode** (`mod_FallingLeaves`, package `net.skidcode.gh.fallingleaves`), a ModLoader mod
that includes Better Leaves. The numbers are the original's. Its code is not here: the
original was Java against Minecraft's classes, and this is a hundred lines of Luau against
`oxide`. Its three textures are, under `assets/`.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/falling-leaves/mod.json` exists, and start the client. Or
try it without installing: `oxide-client --mod-dev mods/falling-leaves`.

## What it does

- **Falling leaves.** Beta gives 1000 blocks near you a display tick every tick. A leaf
  block that gets one, with air under it, drops a leaf once in 128 (once in 120 in the
  rain). The leaf takes its tree's colour, drifts sideways, sinks at a block a second,
  lies where it lands and is gone after fifteen seconds.
- **Better leaves.** Leaf blocks use the mod's own oak and spruce textures (birch uses the
  oak one, tinted as birch is), each block's faces are turned by a quarter turn its place
  chooses, and two crossed planes 1.54 blocks wide are drawn through it, a little off
  centre. A leaf block shut in on all sides by leaves or solid blocks is not drawn at all.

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
change packs. A pack without them gets the mod's own textures over its leaves, as it did
in the original.

## Differences from the original

- The original's support for other mods (Aether, Seasons, More Dungeons, Rainbow Trees,
  Xie's Farming) is left out, with their four textures: Oxide has none of those mods.
  Without Seasons the original's grass and tall grass classes change nothing, so they are
  left out too.
- Thunder makes no difference on a server: Beta servers do not tell clients of it. In the
  original it could not either, since rain is checked first.
- A face's quarter turns are the original's count (0 to 3), but which way each count turns
  a face is Oxide's, not RenderBlocks'. The look is the same: a scatter of turned faces.
- The textures are 32 pixels a side and the terrain atlas's tiles 16, so without a texture
  pack they are halved, as ModLoader halved them. With a 32x pack they are drawn whole, as
  they were with MCPatcher's HD textures.
- Leaves in your hand and in the inventory keep the game's own texture.

## Credit and licence

The original mod and its three textures are skidcode's (Better Leaves' textures may be
older still). This port shares no code with it, but if you publish it, credit the original
and check with its author about the textures first.
