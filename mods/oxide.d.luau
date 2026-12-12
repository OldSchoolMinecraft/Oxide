-- The Oxide mod API, version 0.1. Written by the client from its API list
-- (crates/oxide-client/src/modding/mod_api/registry.rs); do not edit it by hand.

export type Canvas = {
	-- Draws text in the game's font with its shadow, in `0xRRGGBB` (white if left out). `§` colour codes work.
	text: (self: Canvas, x: number, y: number, text: string, color: number?, options: { shadow: boolean? }?) -> (),
	-- Fills a rectangle; `alpha` from 0 to 1.
	rect: (self: Canvas, x: number, y: number, width: number, height: number, color: number?, alpha: number?) -> (),
	-- The width `text` would be drawn at.
	measure: (self: Canvas, text: string) -> number,
	-- The window's width in GUI units.
	width: number,
	-- The window's height in GUI units.
	height: number,
}

declare oxide: {
	api: { major: number, minor: number, version: string },
	mod: { id: string, name: string, version: string },
	-- Whether this client has a feature (`"ui"`) or a function (`"player.set_sneaking"`). Lets a mod do without what an older client lacks.
	has: (name: string) -> boolean,
	-- The server's reason for blocking a feature, or nil when it is not blocked. Nothing is blocked yet: servers cannot send blocks until the mod protocol exists.
	blocked: (feature: string) -> string?,
	events: {
		-- Calls `handler` at each `event`. Returns a handle for `events.off`. The events are listed below.
		on: (event: string, handler: (...any) -> ()) -> number,
		-- Stops a handler. True if it was listening.
		off: (handle: number) -> boolean,
	},
	timer: {
		-- Calls `callback` once, `seconds` from now. Returns a handle for `timer.cancel`.
		after: (seconds: number, callback: () -> ()) -> number,
		-- Calls `callback` every `seconds`, at most twenty times a second. Returns a handle for `timer.cancel`.
		every: (seconds: number, callback: () -> ()) -> number,
		-- Stops a timer. True if it was waiting.
		cancel: (handle: number) -> boolean,
		-- Seconds since the client's mods started. It only goes forward.
		now: () -> number,
	},
	log: {
		-- Writes a line to the mod's log (`/mods log`). `print` does the same.
		info: (...any) -> (),
		-- Writes a warning to the mod's log.
		warn: (...any) -> (),
		-- Writes an error to the mod's log. It does not stop the mod.
		error: (...any) -> (),
	},
	storage: {
		-- The value saved under `key`, or nil.
		get: (key: string) -> any,
		-- Saves a plain value (numbers, text, booleans, tables of those) under `key`; nil deletes it. A mod holds 256 keys and 1 MiB. Raises an error past either.
		set: (key: string, value: any) -> (),
		-- Forgets `key`.
		delete: (key: string) -> (),
		-- Every key the mod has saved.
		keys: () -> { string },
	},
	client: {
		-- The client's version, such as `1.1.2`.
		version: () -> string,
		-- `windows`, `linux` or `macos`.
		platform: () -> string,
		-- The player's name.
		username: () -> string,
		-- The window's width and height in pixels.
		window_size: () -> (number, number),
		-- The window's width and height in GUI units, which HUD layers draw in.
		gui_size: () -> (number, number),
		-- The name of the screen that is open (`chat`, `pause`, `inventory`, `menu`, ...), or nil while the player has control of the game.
		screen: () -> string?,
		-- Whether the player is in a world.
		in_world: () -> boolean,
		-- Whether that world is a singleplayer one.
		singleplayer: () -> boolean,
		-- The address of the server joined, or nil.
		server: () -> string?,
	},
	input: {
		-- Gives the mod a key the player can change. `pressed` is called when the key goes down while the player has control of the game. `default` is a key by Beta's name (`R`, `LCONTROL`, `F6`); if something else already has that key the binding starts without one.
		bind: (binding: { id: string, name: string?, default: string? }, pressed: () -> ()) -> (),
		-- Whether one of the mod's bindings is held, or one of the game's controls: `forward`, `back`, `left`, `right`, `jump`, `sneak`. A control reads as the player holds it, before any mod's override, and as released while a screen is open.
		is_down: (name: string) -> boolean,
		-- The name of the key a binding has now, or nil if it has none.
		key: (id: string) -> string?,
	},
	player: {
		-- The player's feet: x, y, z. Nothing outside a world, as with every `player` read.
		position: () -> (number?, number?, number?),
		-- Yaw and pitch in degrees.
		look: () -> (number?, number?),
		-- Blocks a tick: x, y, z.
		velocity: () -> (number?, number?, number?),
		-- Whether the player stands on something.
		on_ground: () -> boolean?,
		-- Half hearts, 20 when full.
		health: () -> number?,
		-- 0 in the overworld, -1 in the Nether.
		dimension: () -> number?,
		-- Whether the player is sneaking, a mod's override included.
		sneaking: () -> boolean?,
		-- Holds the sneak control down (true) or up (false) whatever the player's key does, until it is called again; nil gives the control back. It stays held while a screen is open. If several mods hold it, the one that said so last wins.
		set_sneaking: (sneaking: boolean?) -> (),
	},
	chat: {
		-- Adds a line to the player's own chat. Nothing is sent. `§` colour codes work.
		print: (text: string) -> (),
		-- Sends a line of chat as the player: at most 100 characters, 5 lines in 10 seconds. The player sees which mod sent it. False if it was not sent.
		send: (text: string) -> boolean,
	},
	ui: {
		-- Adds a HUD layer, or replaces the mod's layer of that name. `draw` is called every frame the HUD is shown.
		hud: (name: string, draw: (d: Canvas) -> ()) -> (),
		-- Removes a HUD layer. True if there was one.
		remove_hud: (name: string) -> boolean,
	},
}
