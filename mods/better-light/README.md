# BetterLight

Light in colour, and lamps that glow. A torch lights a cave in warm light that fades as the
game's own does and goes round corners; redstone burns red, a portal violet, lava orange. The
flame, the lava and the mouth of the furnace shine by themselves with a soft halo.

Up to 0.11.0 this mod was a port of **BetterLight for Minecraft Beta 1.7.3**, which painted the
corners of the blocks touching a light in one flat colour. 1.0.0 keeps the name and the idea and
nothing else: the light is now spread through the world and drawn from there.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/better-light/mod.json` exists, and start the client. Or try
it without installing: `oxide-client --mod-dev mods/better-light`.

It needs the mod API 0.8 (`oxide.blocks.halo`).

## What it does

| | Before (0.11.0) | Now |
| --- | --- | --- |
| How far the colour goes | the faces that touch the light | as far as the light: 14 blocks from a torch |
| Which blocks | 6 | all 13 that give light in Beta |
| What takes it | cubes, slabs and stairs | land, the sides of grass, plants, water, creatures, particles and what you hold |
| By day | as strong as at night | it warms what is near and no more |
| The light itself | drawn as ever | glows, with a halo |
| Meshing beside a light | block by block | as without the mod |

- **Light is added, not painted.** What a surface has of the sky and what it has of lamps are
  kept apart and added as light adds up, so a blue wall by a torch is a blue wall in warm light.
- **As bright as Beta's light.** How bright a lamp leaves a block is the game's own block light
  there, which fades with distance and darkens corners as it always has; the mod gives it only
  its colour. Away from a lamp, at night or underground, it is as dark as without the mod, and
  many lamps of different colours together are no brighter than one.
- **Where colours meet they mix.** Near a light it is strong and nearly white; its colour
  deepens as it fades.
- **It never leaks.** Walls stop it, and so do two blocks that touch only along an edge.
- **Only lights bloom.** Lamps do, and so do the sun, the moon, the stars and the glow of
  sunrise and sunset (with Better Night Sky, its own sun, moon, stars and planets), and the
  eyes of spiders. Snow and white wool do not, however bright. What stands in front of a light
  hides its halo, clouds and rain the sky's.
- **Lamps shine wherever they are.** Glowstone, a torch or a jack o'lantern in your hand, lying
  on the ground, or held or worn by you in third person, by another player or by a mob, is lit
  by its own light, as it is where it stands, and its burning part glows.
- **It follows texture packs.** What glows of a tile is worked out from the pack's own picture.

| Block | Colour |
| --- | --- |
| Torch | `#FFB765` |
| Fire | `#FF9A40` |
| Lava | `#FF7B2E` |
| Lit furnace | `#FFA04C` |
| Glowstone | `#FFD68C` |
| Jack o'lantern | `#FFA63E` |
| Portal | `#A45CFF` |
| Redstone torch and repeater, lit | `#FF3B26` |
| Glowing redstone ore | `#FF4030` |
| Locked chest | `#FFE2B8` |
| Brown mushroom | `#E0C8A0` |

The colours and the halo's strength, spread and how much the sky glows (`sky`, 0 for none) are
at the top of `scripts/main.luau`.

## What it costs

The light is worked out on a thread of its own and kept in a texture; no terrain is meshed
again when a light comes or goes, or as the day turns. On a graphics card it is a fraction of a
millisecond a frame. Graphics built into a processor feel it more: if yours do, set the halo's
`strength` to 0, which has lamps glow without one, or lower World Resolution.

## What it does not do

- Game rules see nothing of it: mobs spawn by Beta's own light levels. The light drawn reaches a
  little further across diagonals than those levels do.
- Torches held in the hand shine themselves but light nothing around you.
- The land drawn beyond the chunks has no lamps.
- A shader pack (debug builds) lights the world its own way, and this stands aside.

## Credit

The ModLoader mod is ChessChicken's port with GameHerobrine's changes, of an earlier mod whose
first author its files do not name. The idea of coloured light for Beta is theirs; no code or
file of it is here.
