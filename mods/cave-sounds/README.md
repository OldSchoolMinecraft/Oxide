# Cave Sounds

Beta's cave sounds on servers.

In Beta 1.7.3 the eerie noises of dark places are played by the world that runs the game,
so a multiplayer client never plays them: servers are silent underground. This mod plays
them on servers as singleplayer does. In singleplayer it does nothing, because the game
already plays them there.

This is a port to Oxide's Lua mod API of the Beta 1.7.3 jar mod **MP Cave Ambience + Smooth
Weather Fix**, which replaced two of Minecraft's classes, `fd` (World) and `mm`
(WorldClient), to run the sound's half of `World.updateBlocksAndPlayCaveSounds` on the
client. Its files do not name its author. None of its code or files is here: the original
was Java inside Minecraft's own classes, and this is a hundred lines of Luau against
`oxide`.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/cave-sounds/mod.json` exists, and start the client. Or try
it without installing: `oxide-client --mod-dev mods/cave-sounds`.

## What it does

Every tick, for each chunk within 9 of a player the client knows of, one block is picked.
If it is air, dark (block light no more than a number from 0 to 7), out of the sky's reach,
within 8 blocks of a player and more than 2 blocks from them, `ambient.cave.cave` plays
there at volume 0.7 and a pitch from 0.8 to 1.0, and no other for five to fifteen minutes.
The first one after joining is up to ten minutes off. These are Beta's own numbers.

## Differences from the original

- The "smooth weather fix" half is not ported: in the jar it is the same rain and thunder
  fade a multiplayer client already does, written with floats, and Oxide fades them itself.
- The original also added `isBlockSolidOnSide` to World, a Forge hook other mods of its
  time needed. It changes nothing by itself and is left out.
- The client reads blocks up to 10 chunks from you, so chunks around other players farther
  away than that are not tried. A sound there would be out of earshot anyway.
- The game's sounds must be installed, as for every other sound.
