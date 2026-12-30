# Oxide Minimap

A map of the land around you in a corner of the screen, in your texture pack's own colours,
with waypoints, a cave view, a radar of players and creatures, and a large map.

This is the minimap that used to be built into Oxide. It looks and works as it did.

## Install

On the title screen, **Mods > Get Mods...**, and install Oxide Minimap. Or copy this folder into
`mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on Windows,
`~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient` on macOS). To
try it without installing: `oxide-client --mod-dev mods/oxide-minimap`.

**Your old map comes with you.** The first time you enter a world the mod takes over the options,
keys and waypoints the built-in minimap left: the options and keys once, and each world's or
server's waypoints when you first go there. It only reads the old files (`options.txt` and
`waypoints.json`), and keeps its own in `mods/data/local/oxide-minimap/`.

If Rei's Minimap is switched on as well, this one stays hidden and leaves it the keys. Switch
Rei's off on the Mods screen and this one is there within a second.

## Keys

| Key | What it does |
| --- | --- |
| **M** | The map's settings; again to close them |
| **Z** | The next zoom, from 0.5x to 8x |
| **X** | The large map |
| **C** | Marks and names the place you are at |

**M > Minimap Controls** changes them, as **Options > Controls > Mod Keys** does.

## On servers

The cave view and the radar are for the server to allow, in the way Rei's Minimap began: a chat
line within ten seconds of joining with `§0§0`, one or more of the codes below, then `§e§f`.

| Code | Allows |
| --- | --- |
| `§1` | The cave view |
| `§2` | Players on the radar |
| `§3` | Animals |
| `§4` | Monsters |
| `§5` | Slimes |
| `§6` | Squid |

A server that sends no such line has not allowed the cave view. The radar is then yours to choose
with **Radar without server flags**, which is on at first and shows players alone until you
switch on more. In singleplayer everything is allowed.

## How it is put together

| | |
| --- | --- |
| `scripts/main.luau` | The events and the keys |
| `scripts/map.luau` | The map on the HUD and the waypoints' marks in the world |
| `scripts/screens.luau` | The settings, the list of waypoints and the one that names a new one |
| `scripts/settings.luau` | The options, how each reads, and taking over the old ones |
| `scripts/access.luau` | What a server allows |
| `scripts/waypoints.luau`, `scripts/keys.luau` | What their names say |
| `assets/` | The frames, drawn by `scripts/make-minimap-frames.py` in Oxide's repository |

The land is drawn by the game (`oxide.world.map`, with `style = "pack"`) on a thread of its own, and
only when you walk off what is drawn or something in it changes.
