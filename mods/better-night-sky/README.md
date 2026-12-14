# Better Night Sky

The real night sky over the game's world, and a sun and a moon that keep a calendar.

The game's 1500 scattered squares give way to the five thousand stars a naked eye can see,
each where it is in the sky and in its own colour, with the Milky Way behind them. The
constellations are therefore the real ones, and a key draws their lines. The sun's path
changes with the seasons, the moon goes through its phases, planets wander among the stars,
and on some nights something happens.

This is an original mod, written for Oxide's Lua mod API (0.4, `oxide.sky`). It is no port of
anything.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/better-night-sky/mod.json` exists, and start the client. Or
try it without installing: `oxide-client --mod-dev mods/better-night-sky`.

## What is in the sky

| | |
| --- | --- |
| Stars | The 5044 stars to magnitude 6, from a star catalogue. Each is a plain square turned its own way, as the game's stars are: a brighter star is a larger square, three times the area for each magnitude, and a star too faint for the smallest square is that square dimmed. Each is tinted by its colour index (Betelgeuse is orange, Rigel blue-white). They twinkle, and fade into the haze near the horizon. Planets, their moons and meteors' heads are squares too. |
| Constellations | The 88, since the stars are where they really are. **L** draws their lines and takes them away again (`/mods bind better-night-sky lines <key>` changes the key); the choice is remembered. |
| Milky Way | A band of faint stars and haze along the galaxy's plane, broadest and brightest toward its centre in Sagittarius. The haze is square too: six hundred broad, very faint squares, each turned its own way, overlapping. |
| Sun | It moves along the ecliptic through a year of 96 days. Seen from 30 degrees north, it stands 60 degrees up at noon in spring, 83 at midsummer and 37 at midwinter, and rises north of east in summer and south of it in winter. The glow of sunrise and sunset goes with it. |
| Moon | A month of 8 days, full on the first night. It is lit from the sun's side, so it waxes in the evening sky and wanes in the morning one, shows by day, and its dark side glimmers a little at night. |
| Planets | Mercury, Venus, Mars, Jupiter and Saturn on circular orbits of the real sizes and periods, so Venus and Mercury keep near the sun as evening and morning stars, and Mars brightens when it is opposite the sun. Jupiter has its four moons beside it and Saturn a hint of rings. |
| Asteroids | Ceres, Vesta, Pallas and Juno: faint points that are not on any star chart, moving from night to night. Some nights a small one passes close, and crosses the sky in two minutes. |
| Shooting stars | One every quarter of a minute or so on any night, and the odd fireball. |
| Meteor showers | The Quadrantids, Lyrids, Eta Aquariids, Perseids, Orionids, Leonids and Geminids, each for a night or two when the sun is where it is at the real shower's peak, and each from its real radiant. Once in several years the Leonids come as a storm. |
| Comets | One may come every five weeks or so and stay nine to sixteen days: in the dusk or the dawn, with a broad pale tail of dust and a thin blue one of gas, both blown away from the sun. |
| Eclipses of the sun | In about one month in seven the new moon crosses the sun near noon: a bite out of the sun for eight minutes, and for half a minute in the middle the sky goes dark, the land with it, the stars come out and the corona shows. |
| Eclipses of the moon | In about one month in five the full moon passes through the earth's shadow near midnight and turns copper red. |
| A visitor | Rarely. You will know it when you see it. |

A line of chat says so when a shower, a comet or an eclipse is under way.

## How it keeps time

Everything is worked out from the world's time, and nothing is rolled as the game runs. The
sky is the same every time a world is opened, a server's players all see the same shooting
star at the same moment, and an eclipse that is due on day 13 will be there on day 13.
Which nights have the rare events depends on the world's name, or the server's address, so
each world has a calendar of its own.

The light of day is the game's own, and is not touched. The mod's sun crosses the horizon
exactly when the game's would, whatever the season; it only does so somewhere else along
the horizon, and climbs higher or lower in between. Nights are as long as they ever were.
An eclipse of the sun does darken the sky and the land, as night does, but only to the eye:
mobs spawn by the world's own light.

Rain hides the sky as it hides the game's sun and stars.

## Settings

At the top of `scripts/main.luau`:

| Setting | Default | |
| --- | --- | --- |
| `latitude` | `30` | How far north the sky is seen from: the height of the pole star. At 0 the sun passes overhead as the game's does; below 0 is the southern sky |
| `yearDays` | `96` | The length of the year, in the game's days. The world begins at the spring equinox |
| `seasons` | `true` | The sun rides high in summer and low in winter. Off, it keeps to the equator |
| `monthDays` | `8` | From full moon to full moon |
| `starBrightness` | `1` | The stars' brightness beside the default |
| `twinkle` | `0.35` | How much the stars twinkle, from 0 to 1 |
| `starSize` | `0.28` | How many degrees across the smallest star's square is; the game's own are from 0.3 to 0.6. The bright ones grow with it |
| `milkyWay` | `true` | The Milky Way |
| `planets` | `true` | Planets and asteroids |
| `meteors` | `1` | How many shooting stars beside the default; 0 for none |
| `showers` | `true` | The meteor showers of the year |
| `comets` | `0.55` | The chance of a comet in any five weeks or so |
| `solarEclipses`, `lunarEclipses` | `0.14`, `0.2` | The chance of each in a month |
| `flybys` | `0.12` | The chance on any night of an asteroid passing close |
| `visitors` | `0.03` | The chance on any night of a visitor |
| `announce` | `true` | The lines of chat |
| `sunSize`, `moonSize` | `1` | Their sizes beside the game's own |

With `latitude = 0` and `seasons = false` the sun and the moon keep to the game's own path.

## Texture packs

The visitor is a picture of the mod's own, `assets/textures/ufo.png`, to edit as you like:
four frames of 16 by 16 pixels, one over the other, shown in turn four times a second (the
lights on its rim move from frame to frame). Clear pixels show the sky, and part-clear ones,
as the light beneath it, let the sky through. Keep the sheet 16 wide and 64 tall. A texture
pack that has `better-night-sky/ufo.png` is used in place of the mod's, at the pack's
resolution. `/mods reload better-night-sky` shows an edit without a restart.

The sun and the moon are the game's own pictures (`terrain/sun.png`, `terrain/moon.png`), so
a texture pack's are used. The moon's phase and the eclipses take each body for a square a
quarter as wide as its picture, as Beta's are.

## Where things are, and not

The stars, the constellations' lines, the showers' dates and radiants and the planets'
orbits are the real ones. The rest is fitted to the game: a year of 96 days, a month of 8,
a sun and a moon many times their real size, orbits that are plain circles, and eclipses
far more often than the real sky has them.

## Files

- `scripts/main.luau`: the settings, and the sky for each frame.
- `scripts/astro.luau`: where the sun, the moon and the planets are, and the turns between
  the frames a place may be given in.
- `scripts/events.luau`: the moon's eclipses, meteors, comets and the rest.
- `assets/textures/ufo.png`: the visitor.
- `scripts/data/stars.luau`, `scripts/data/lines.luau`: the stars and the constellations'
  lines, from [d3-celestial](https://github.com/ofrohn/d3-celestial) by Olaf Frohn (BSD
  3-Clause; `LICENSE-d3-celestial.txt`).
