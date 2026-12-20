# BetterWeather

Clouds with depth that drift across the sky, and weather that has a place: it rains only
under the clouds of a rain front, you can see a front coming, walk out from under it, and
stand in the dry watching it rain a hundred blocks away.

This is a port to Oxide's Lua mod API of **BetterWeather 0.1.0-mlport-1 for Minecraft Beta
1.7.3**, the ModLoader port of **paulevs' BetterWeather** for StationAPI. Its maps, its
cloud picture, its water rings and its rain sound are the original's files, under
`assets/`. Its code is not here. The weather is read from the maps by the original's
arithmetic, checked against the original's own numbers, but that reading and all of the
drawing are done by the game (`oxide.weather.set`): a script could not fill thousands of
cloud cells a frame. The script is the original's config and its rain sound.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/better-weather/mod.json` exists, and start the client. Or
try it without installing: `oxide-client --mod-dev mods/better-weather`.

## What it does

- **Clouds.** The game's flat clouds give way to clouds up to 64 blocks thick, from
  height 108 up, in cells of two blocks, out to nine 32-block chunks from you. They are
  lighter on top, darker underneath and where a rain front thickens them, and take the
  colour of the hour. They drift south at a block every second and a half.
- **Sunrise and sunset on the clouds.** While the sky glows, the clouds turn pink: a
  warm pink toward the sun, deeper once it is down, and a cooler, fainter one across the
  sky from it. The clouds far off turn with the near ones. **G** switches the colour off
  and on again (`/mods bind better-weather glow <key>` changes the key); the choice is
  remembered.
- **Rain and snow where the clouds bring it.** When the game's weather turns to rain (a
  server's, or your singleplayer world's), more and thicker clouds come over, with gaps
  between them: about two thirds of the sky. It rains under the thicker of them, about a
  third of the land, in patches that drift with the clouds, and snows in snowy biomes.
  When the game's rain stops, the sky clears again. A map of the mod's own rain fronts drifts with the clouds as well, so
  now and then a shower passes in fair weather too.
- **Splashes only where it rains.** The drops that splash on the ground fall only where
  rain is falling, not everywhere the game's weather says it is raining.
- **Rings on water**, where rain falls on still water near you. A texture pack made for
  the original brings its own: `assets/better_weather/textures/water_circles.png` in the
  pack, six square frames one under another, of any size.
- **Fog and sky.** Rain does not darken the sky or bring the fog in: under a rain cloud
  you see as far and as bright as in the open (the original did both; `rainFog` and
  `rainDarkness` bring them back). Fly into a cloud and you are in fog.
- **The sound of rain**, as loud as there is rain about you, dull and low under a roof.
  It takes the place of the game's own rain sound, which is not played while the mod is
  on.

The clouds follow **Options > Video Settings > Clouds**: with clouds off there are none,
though the rain still falls from where they would be.

## Config

The original's four options are at the top of `scripts/main.luau`:

| Option | Default | |
| --- | --- | --- |
| `useVanillaClouds` | `false` | Flat clouds shaped by the game's own cloud map |
| `cloudsSpeed` | `0.001` | How fast the clouds drift, in 32-block chunks a tick |
| `eternalRain` | `false` | Rain over the whole world |
| `frequentRain` | `false` | Larger and more common rain fronts |

Six more are this port's own:

| Option | Default | |
| --- | --- | --- |
| `stormFront` | `0.25` | How strong a front the game's rain brings, from 0 to 1. At 1 the sky is one blanket and it rains under three quarters of the land; below 0.2 it brings cloud and no rain; at 0 the game's weather is not heeded, as in the original |
| `rainFog` | `0` | How much of its reach the fog loses in the thick of the rain, from 0 to 1. The original has 0.75 |
| `rainDarkness` | `0` | How much of their light the sky and the fog lose there, from 0 to 1. The original has 0.75 |
| `sunsetGlow` | `1` | How much of the low sun's colour the clouds take at sunrise and sunset, from 0 to 1. The original has none |
| `glowKey` | `"G"` | The key that switches that colour off and on in the game; `nil` for none |
| `cloudHeight` | `nil` | The height of the clouds' floor. With `nil` it follows **Options > Video Settings > Cloud Height** (108 to 256), and moves as you move the slider; a number fixes it, from 0 to 512. The original has 108 |

## Differences from the original

- **The game's rain brings the mod's rain.** The original paid no heed to a server's
  weather: its rain fell by its own maps alone, which rain on a twenty-fifth of the world
  at a time, so on a server that was raining there was usually none to see. Here the
  game's rain lays a front over everything, a weak one by default so that the clouds
  keep their gaps (`stormFront`).
- **No fog and no dark in the rain**, by default (`rainFog`, `rainDarkness`). In the
  original the sky and the fog lost three quarters of their light under a front and the
  fog three quarters of its reach.
- **The clouds take the colour of sunrise and sunset** (`sunsetGlow`), with a key to
  switch it off (`glowKey`). The original's only darken and lighten with the hour.
- **Splashes.** The original left Minecraft's own splashes on the ground wherever the
  server's rain fell, also where the mod showed none. Here they follow the mod's rain.
- **Snow is drawn.** The original has the code for snow; here it is checked to fall, as
  sheets of the game's own snow, wherever the biome is cold and a front is overhead.

- **The game's own weather goes on underneath.** The original switched Minecraft's weather
  off in singleplayer and made its own rain the world's: only where the mod rained did
  fire go out, farmland get wet and lightning strike. Here the mod is what you see and
  hear. In singleplayer the world's own rain still comes and goes unseen and does those
  things everywhere at once; on a server the server's weather is the server's. While the
  mod is on, the game's own sheets of rain, its darker sky and its thunder's flash on the
  clouds are not drawn. Lightning bolts still are.
- The original drew its rain only with Fancy graphics. Here it is drawn with Fast too,
  out to half as far, as the original's code would have.
- A cloud cell that is at once in the thick of a front and in full light is not drawn, as
  in the original, where that was an accident of how it stored the two numbers. It shows
  only with `eternalRain`.
- The clouds are built on another thread, one chunk at a time, nearest first: after
  joining a world the sky fills in over a second or two.
- Of the mod's pictures a texture pack can replace the rings on water, and not the clouds'
  picture or the maps. The config is in the script, not in `config/better_weather.cfg`.

## Credit and licence

BetterWeather is paulevs', and so are its maps, pictures and sound here. This port shares
no code with it, but if you publish it, credit paulevs and check with them about the
files first.
