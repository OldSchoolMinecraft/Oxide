# NoFog

Takes the fog off the land. Everything inside the render distance is drawn clearly, out to
the edge of the loaded chunks, instead of fading into the fog over its last three quarters.

This is a port to Oxide's Lua mod API of **NoFog for Minecraft Beta 1.7.3**, a jar mod of
one class (`px.class`, Minecraft's `EntityRenderer`) whose author its file does not name.
None of its code or files is here: the mod is one line of Luau that names the original's
two numbers, and the drawing is the game's own, through `oxide.fog.set`.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/no-fog/mod.json` exists, and start the client. Or try it
without installing: `oxide-client --mod-dev mods/no-fog`.

To have the fog back, switch the mod off: `/mods disable no-fog`, or the Mods screen.

## What it does

Beta's fog over the land begins a quarter of the way to the far plane and is whole at the
far plane. The original changed those two numbers in `EntityRenderer.setupFog` to 0 and
1000: the fog begins at the eye and would be whole a thousand render distances away, so
at the edge of what is loaded a thousandth of it is there, which cannot be seen.

| | Beta | NoFog |
| --- | --- | --- |
| Fog begins, in render distances | 0.25 | 0 |
| Fog is whole | 1 | 1000 |

As in the original:

- The land, the clouds, entities, particles and rain lose their fog, in the overworld and
  in the Nether, at every render distance.
- The sky keeps its own: it still fades into the fog's colour toward the horizon, so the
  edge of the loaded land stands against a pale band rather than against blue.
- Under water and in lava the fog is as thick as ever.

## Differences from the original

- With `better-weather` on, its rain and the inside of its clouds no longer close the fog
  in: they shorten the same reach this mod makes a thousand times longer. The sky and the
  fog still darken under the rain.
- With a shader pack on, the pack fogs the terrain itself from the game's own numbers, so
  the land keeps its fog.

To keep a little fog at the very edge, change the numbers in `scripts/main.luau`:
`oxide.fog.set(0.8, 1)` begins it four fifths of the way out.

## Credit and licence

NoFog is its author's, whoever that is: the jar carries no name. This port shares no code
with it, but if you know whose it is and publish this, credit them.
