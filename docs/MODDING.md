# Lua mods

Oxide runs mods written in [Luau](https://luau.org), each in its own sandboxed VM. A mod is
a folder (or a zip of one) with a `mod.json` and scripts; it is not compiled into the
client, and the client runs the same with or without it.

This is the first part of the mod API: **version 0.1, not frozen**. It covers what a small
mod needs: events, timers, key bindings, storage, the player and client, chat, and text and
rectangles on the HUD. What is still to come is listed at the end. Native builds only: the
browser build has no mods.

## Installing a mod

Put the mod's folder, or its `.oxmod` file, in `mods/local/` in Oxide's data folder:

| System | Data folder |
| --- | --- |
| Windows | `%LOCALAPPDATA%\OxideClient` |
| Linux | `~/.local/share/oxide-client` |
| macOS | `~/Library/Application Support/OxideClient` |

The title screen's **Mods** button, beside Texture Packs, opens the Mods screen: the mods
installed, each with a tick box, its name, version and what it says of itself, and ON or OFF.
Click a mod to tick it, tick as many as you like (or **Select all**), and press **Disable** or
**Enable** to switch all the ticked ones at once; the choices are kept.
**Open mods folder** shows the folder above, and a mod put there while the screen is open
joins the list and starts without a restart. A mod that could not be loaded is listed in red
with the reason.

In a world, `/mods` in chat does the same and more:

| Command | What it does |
| --- | --- |
| `/mods` | Lists the mods, whether each is on, and the folder they are read from |
| `/mods disable <id>`, `/mods enable <id>` | Switches a mod off or on. Remembered |
| `/mods reload [id]` | Reads a mod's files again and restarts it; all of them without an id |
| `/mods keys` | Lists every mod's key bindings |
| `/mods bind <id> <binding> <key>` | Gives a binding a key by Beta's name (`R`, `LCONTROL`, `F6`); `none` for no key |
| `/mods log [id]` | The last lines mods logged, and their errors |

`/mods` lines are answered by the client and sent to no server. `--no-mods` starts the
client without any.

## A mod's files

```
sneak-toggle/
  mod.json
  scripts/
    main.luau          the entry script
    lib/helper.luau    require("lib/helper")
  README.md
```

An `.oxmod` is a zip of the same, with `mod.json` at its top.

### mod.json

```json
{
  "format": 1,
  "id": "sneak-toggle",
  "name": "Sneak Toggle",
  "version": "1.0.0",
  "authors": ["..."],
  "description": "A key that turns sneaking on and off.",
  "api": "0.1",
  "entry": "scripts/main.luau",
  "uses": ["input", "player.move"]
}
```

| Key | |
| --- | --- |
| `format` | Must be `1` |
| `id` | Required. Lowercase words of `a-z`, `0-9`, `-`, `_`, joined by dots; at most 64 bytes. It names the mod in commands, storage and bindings |
| `name` | What players see. The id if left out |
| `version` | Required. `major.minor.patch` |
| `api` | Required. The API the mod was written for, as `major.minor`. The client must have the same major and at least that minor |
| `entry` | The script that starts the mod. `scripts/main.luau` if left out |
| `uses` | Optional. The features the mod cannot work without. It grants nothing: every mod has the whole API |
| `depends` | Optional. Other mods this one needs, by id, each with a version range: `{ "some.lib": ">=1.2 <2.0" }`. They start first |
| `conflicts` | Optional. Ids this mod cannot run beside |
| `memory_mib` | Optional. The VM's memory limit, 1 to 128; 32 if left out |
| `authors`, `description`, `scope` | Optional |

Keys the client does not know are ignored.

## Writing one

The entry script runs once when the mod loads. It may return a table with `init` and
`shutdown`:

```lua
--!strict
local toggled = false
local mod = {}

function mod.init()
	oxide.input.bind({ id = "toggle", name = "Toggle Sneak", default = "G" }, function()
		toggled = not toggled
	end)
	oxide.events.on("tick", function()
		local key = oxide.input.is_down("sneak")
		oxide.player.set_sneaking(if toggled then not key else nil)
	end)
	oxide.ui.hud("sneak-toggle", function(d)
		if toggled then d:text(2, d.height - 10, "Sneak on", 0xFFFF55) end
	end)
end

function mod.shutdown(reason) -- "disable", "reload" or "exit"
end

return mod
```

- Everything goes through one global, `oxide`. `print` writes to the mod's log.
- `require("lib/helper")` loads `scripts/lib/helper.luau` from the same pack, once. A mod
  cannot require anything outside its own `scripts/` folder.
- Whatever a mod registers (handlers, timers, bindings, HUD layers, a held sneak control)
  belongs to it and is taken back when it stops. There is nothing to clean up by hand.
- Only `oxide.storage` survives a reload or a restart.

### Working on a mod

```
oxide-client --mod-dev path/to/my-mod
```

loads the unpacked mod from where it is and loads it again whenever one of its files is
saved, with a line in chat saying so. Errors show once in chat and in full, with file and
line, under `/mods log`.

`mods/oxide.d.luau` in this repository holds the API's types for
[luau-lsp](https://github.com/JohnnyMorganz/luau-lsp): completion and type checking in an
editor.

## The API

Version 0.1. A function's feature is the name a server will be able to block it by; today
nothing is ever blocked. `oxide.api` holds the version (`major`, `minor`, `version`) and
`oxide.mod` the mod's own `id`, `name` and `version`.

<!-- api:begin -->
| Function | Feature | What it does |
| --- | --- | --- |
| `oxide.has(name: string) -> boolean` | none | Whether this client has a feature (`"ui"`) or a function (`"player.set_sneaking"`). Lets a mod do without what an older client lacks. |
| `oxide.blocked(feature: string) -> string?` | none | The server's reason for blocking a feature, or nil when it is not blocked. Nothing is blocked yet: servers cannot send blocks until the mod protocol exists. |
| `oxide.events.on(event: string, handler: (...any) -> ()) -> number` | none | Calls `handler` at each `event`. Returns a handle for `events.off`. The events are listed below. |
| `oxide.events.off(handle: number) -> boolean` | none | Stops a handler. True if it was listening. |
| `oxide.timer.after(seconds: number, callback: () -> ()) -> number` | none | Calls `callback` once, `seconds` from now. Returns a handle for `timer.cancel`. |
| `oxide.timer.every(seconds: number, callback: () -> ()) -> number` | none | Calls `callback` every `seconds`, at most twenty times a second. Returns a handle for `timer.cancel`. |
| `oxide.timer.cancel(handle: number) -> boolean` | none | Stops a timer. True if it was waiting. |
| `oxide.timer.now() -> number` | none | Seconds since the client's mods started. It only goes forward. |
| `oxide.log.info(...any) -> ()` | none | Writes a line to the mod's log (`/mods log`). `print` does the same. |
| `oxide.log.warn(...any) -> ()` | none | Writes a warning to the mod's log. |
| `oxide.log.error(...any) -> ()` | none | Writes an error to the mod's log. It does not stop the mod. |
| `oxide.storage.get(key: string) -> any` | `storage` | The value saved under `key`, or nil. |
| `oxide.storage.set(key: string, value: any) -> ()` | `storage` | Saves a plain value (numbers, text, booleans, tables of those) under `key`; nil deletes it. A mod holds 256 keys and 1 MiB. Raises an error past either. |
| `oxide.storage.delete(key: string) -> ()` | `storage` | Forgets `key`. |
| `oxide.storage.keys() -> { string }` | `storage` | Every key the mod has saved. |
| `oxide.client.version() -> string` | `client.read` | The client's version, such as `1.1.2`. |
| `oxide.client.platform() -> string` | `client.read` | `windows`, `linux` or `macos`. |
| `oxide.client.username() -> string` | `client.read` | The player's name. |
| `oxide.client.window_size() -> (number, number)` | `client.read` | The window's width and height in pixels. |
| `oxide.client.gui_size() -> (number, number)` | `client.read` | The window's width and height in GUI units, which HUD layers draw in. |
| `oxide.client.screen() -> string?` | `client.read` | The name of the screen that is open (`chat`, `pause`, `inventory`, `menu`, ...), or nil while the player has control of the game. |
| `oxide.client.in_world() -> boolean` | `client.read` | Whether the player is in a world. |
| `oxide.client.singleplayer() -> boolean` | `client.read` | Whether that world is a singleplayer one. |
| `oxide.client.server() -> string?` | `client.read` | The address of the server joined, or nil. |
| `oxide.input.bind(binding: { id: string, name: string?, default: string? }, pressed: () -> ()) -> ()` | `input` | Gives the mod a key the player can change. `pressed` is called when the key goes down while the player has control of the game. `default` is a key by Beta's name (`R`, `LCONTROL`, `F6`); if something else already has that key the binding starts without one. |
| `oxide.input.is_down(name: string) -> boolean` | `input` | Whether one of the mod's bindings is held, or one of the game's controls: `forward`, `back`, `left`, `right`, `jump`, `sneak`. A control reads as the player holds it, before any mod's override, and as released while a screen is open. |
| `oxide.input.key(id: string) -> string?` | `input` | The name of the key a binding has now, or nil if it has none. |
| `oxide.player.position() -> (number?, number?, number?)` | `player.read` | The player's feet: x, y, z. Nothing outside a world, as with every `player` read. |
| `oxide.player.look() -> (number?, number?)` | `player.read` | Yaw and pitch in degrees. |
| `oxide.player.velocity() -> (number?, number?, number?)` | `player.read` | Blocks a tick: x, y, z. |
| `oxide.player.on_ground() -> boolean?` | `player.read` | Whether the player stands on something. |
| `oxide.player.health() -> number?` | `player.read` | Half hearts, 20 when full. |
| `oxide.player.dimension() -> number?` | `player.read` | 0 in the overworld, -1 in the Nether. |
| `oxide.player.sneaking() -> boolean?` | `player.read` | Whether the player is sneaking, a mod's override included. |
| `oxide.player.set_sneaking(sneaking: boolean?) -> ()` | `player.move` | Holds the sneak control down (true) or up (false) whatever the player's key does, until it is called again; nil gives the control back. It stays held while a screen is open. If several mods hold it, the one that said so last wins. |
| `oxide.chat.print(text: string) -> ()` | none | Adds a line to the player's own chat. Nothing is sent. `§` colour codes work. |
| `oxide.chat.send(text: string) -> boolean` | `chat.send` | Sends a line of chat as the player: at most 100 characters, 5 lines in 10 seconds. The player sees which mod sent it. False if it was not sent. |
| `oxide.ui.hud(name: string, draw: (d: Canvas) -> ()) -> ()` | `ui` | Adds a HUD layer, or replaces the mod's layer of that name. `draw` is called every frame the HUD is shown. |
| `oxide.ui.remove_hud(name: string) -> boolean` | `ui` | Removes a HUD layer. True if there was one. |

| Event | Handler | When |
| --- | --- | --- |
| `tick` | `()` | A twentieth of a second of play. Not sent outside a world or while singleplayer is paused. |
| `frame` | `(seconds: number)` | A frame is about to be drawn, `seconds` after the last. |
| `join` | `(world: { singleplayer: boolean, server: string? })` | The player entered a world. |
| `leave` | `()` | The player left the world. |
| `chat` | `(text: string)` | A line of chat arrived from the server (feature `chat.read`). Passwords in it are blanked. |

| Canvas | Type | What it does |
| --- | --- | --- |
| `d:text` | `(self: Canvas, x: number, y: number, text: string, color: number?, options: { shadow: boolean? }?) -> ()` | Draws text in the game's font with its shadow, in `0xRRGGBB` (white if left out). `§` colour codes work. |
| `d:rect` | `(self: Canvas, x: number, y: number, width: number, height: number, color: number?, alpha: number?) -> ()` | Fills a rectangle; `alpha` from 0 to 1. |
| `d:measure` | `(self: Canvas, text: string) -> number` | The width `text` would be drawn at. |
| `d.width` | `number` | The window's width in GUI units. |
| `d.height` | `number` | The window's height in GUI units. |
<!-- api:end -->

## Limits

A mod that passes a limit is not trusted less; it is stopped sooner.

| | Limit | Past it |
| --- | --- | --- |
| Time in one callback | 2 ms; 250 ms to load and for `init`; 50 ms for `shutdown` | The call ends with an error |
| Time for all mods together | 4 ms in one update, and 4 ms in one frame | The callbacks left over are skipped that time, a different mod first each time |
| Errors | 5 failed callbacks in 10 seconds | The mod is stopped, with a line in chat. `/mods reload <id>` starts it again |
| Memory | 32 MiB, or the manifest's `memory_mib` up to 128 | The allocation fails as an error |
| Drawing | 20,000 vertices a frame; 256 characters a call | The rest is left out |
| Storage | 1 MiB and 256 keys | `storage.set` raises an error |
| Handlers, timers | 256 each | Adding one raises an error |
| Bindings, HUD layers | 32 each | Adding one raises an error |
| Log | 20 lines a second | Dropped, with one warning |
| Chat sent | 5 lines in 10 seconds, 100 characters each | `chat.send` returns false |
| Pack | 1 MiB a script, 64 MiB in all, 4096 files | The pack is not loaded |

## What a mod cannot do

There is no file, network, process or clipboard access in the API, for any mod; no way to
send game packets or to click for the player; and no access to other mods' values or
storage. The VM has no `io`, `package` or `debug` library, no `loadstring`, `getfenv` or
`setfenv`, and only source text is ever compiled. Luau's own libraries and the `oxide`
tables are read-only.

A mod can make the player sneak and can send chat as the player (which the player is shown,
with the mod's name). A server that minds either has to check on its own side: nothing in
the client restricts a local mod yet.

## Not yet

The design this follows (DocOps `docs/LUA_MODDING.md`) goes much further. Still to come:

- Mod keys on the Controls screen. Until then: `/mods bind`.
- The mod 2D pipeline: images, fonts, clipping, widgets and custom screens. Today a HUD
  layer draws text and rectangles only.
- World, entity and inventory reads; camera, sounds, animations; a movement profile.
- Mods sent by servers, signed and downloaded over the Hydra channel; feature blocks;
  messages between a mod and a server's plugins.
- Mods talking to each other. `depends` only orders them for now.
- `oxide-modkit` to check and pack mods.
