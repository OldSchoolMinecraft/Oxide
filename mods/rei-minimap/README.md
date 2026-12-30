# Rei's Minimap

A map of the land around you in a corner of the screen, with waypoints, a cave view, an
entities radar and a large map.

This is a port to Oxide's Lua mod API of **Rei's Minimap v1.8 for Minecraft Beta 1.7.3 by
ReiFNSK**. It is meant to be the original, one for one: the same frames and markers, the
same map colours and shading, the same five option pages with the same names, values,
colours and defaults, the same key config, waypoint list and waypoint editor, and the same
rule on servers.

Oxide's own minimap is a mod too, `oxide-minimap`. While this one is switched on, that one stays
hidden and leaves it the keys. (Clients from before that have it built in, and `"replaces"` in
`mod.json` hides it there.)

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/rei-minimap/mod.json` exists, and start the client. Or try
it without installing: `oxide-client --mod-dev mods/rei-minimap`.

## Keys

| Key | What it does |
| --- | --- |
| **M** | The menu: options, waypoints, key config |
| **Z** | Zoom: 0.5x, 1x, 1.5x, 2x, 4x, 8x, and back down with the sneak key held. On the large map, holding it names the waypoints |
| **X** | The large map |
| **C** | A waypoint where you stand |

Toggle Enable, Toggle Waypoints, Toggle Cave Map, Toggle Entities Radar, Zoom In and Zoom
Out have no key until you give them one: **M**, **Keyconfig**, click a key's box and press
the key. Escape there means no key. A key the game itself uses is refused.

## On servers

As the original did, the mod shows the cave map and the entities radar on a server only if
the server allows them, in a chat line sent within ten seconds of joining: `§0§0`, then one
or more of the codes below, then `§e§f`. In singleplayer everything is allowed.

| Code | Allows |
| --- | --- |
| `§1` | The cave map |
| `§2` | Players on the radar |
| `§3` | Animals |
| `§4` | Mobs |
| `§5` | Slimes |
| `§6` | Squid |

## How it is put together

| Original | Here |
| --- | --- |
| `ReiMinimap.onTickInGame` | `scripts/main.luau`: the `frame` event, and `scripts/render.luau`: a HUD layer |
| `surfaceCalc`, `caveCalc`, `BlockColor`, `Environment` | `oxide.world.map`: the game draws the same picture natively, on a worker (`modding/mod_map.rs`) |
| `GuiOptionScreen`, `GuiKeyConfigScreen`, `GuiWaypointScreen`, `GuiWaypointEditorScreen` | `scripts/screens.luau`, through `oxide.ui.open` |
| `GuiSimpleButton`, `GuiScrollbar`, `GuiTextField` | `scripts/gui.luau` |
| `EnumOption`, `EnumOptionValue`, `option.txt` | `scripts/options.luau`, in the mod's storage |
| `KeyInput`, `keyconfig.txt` | `scripts/keys.luau`, through `oxide.input` |
| `Waypoint`, `<world>.DIM<n>.points` | `scripts/waypoints.luau`, in the mod's storage |
| The images in `reifnsk/minimap/` | `assets/`, unchanged |

## Added to the original

- **Waypoints are marked in the world.** Each waypoint of the dimension you are in is named
  where it stands, through walls, with its distance: `Home (120m)`. This is from Oxide's
  own minimap, not from Rei's, and looks as it did there. It follows the waypoints on the
  map: the Toggle Waypoints key hides both, a waypoint switched OFF in the list has
  neither, and nothing is marked while a screen is open or the minimap is disabled.

## Differences from the original

- **F1 hides it, and so does F3.** The original drew through a ModLoader hook that ignored
  F1, and drew over the debug screen; here the map is part of the HUD, and while F3 is
  showing the map, the large map and the waypoints' marks in the world are left out so
  that its text and the performance panel can be read. The keys go on working.
- **Keys are kept as soon as they are set.** The original kept them when **Save** was
  pressed. The button is there and says the same.
- **Update Frequency, Threading and Thread Priority** are in the menu, and the map is
  redrawn about as often as each setting made the original redraw it, but the drawing is
  always on a worker thread of the game's. Thread Priority changes nothing.
- **Chunks that are not loaded are clear** on the map. The original left whatever it had
  last drawn in that part of its picture.
- **The forum buttons** on the About page put the address in chat instead of opening a
  browser.
- **`blockcolor.txt`**, the file the original wrote for changing a block's colour, is not
  read or written, and the Aether's blocks are not in the table.
- **Waypoints and options** are in the mod's storage (`mods/data/local/rei-minimap/` in the
  data folder), not in `mods/rei_minimap/`. The original's files are not read.
- **Clicks make no sound.**

## Credit and licence

Rei's Minimap is ReiFNSK's. The images in `assets/` are the original's own files, and the
Luau here follows the original's code closely. Neither is Oxide's to give away: before
this folder is published or shipped with Oxide, ask the author.
