-- The Oxide mod API, version 0.2. Written by the client from its API list
-- (crates/oxide-client/src/modding/mod_api/registry.rs); do not edit it by hand.

export type MapOptions = {
	-- The block at the picture's centre.
	x: number,
	-- The height the depth shading and the cave view are taken from.
	y: number,
	z: number,
	-- How many chunks out from the centre's are drawn, up to 16; 8 if left out. The rest of the picture stays clear.
	radius: number?,
	-- `surface` (the default) or `cave`: open space around `y`, in green.
	mode: string?,
	-- `dynamic` (the default: the sky as it is), `day`, `night` or `none`.
	lighting: string?,
	-- Slopes are lit from one side and shaded on the other. On if left out.
	undulate: boolean?,
	-- The side slopes are lit from, in degrees; -45 if left out.
	light_angle: number?,
	-- Ground higher than `y` is lighter and lower ground darker. On if left out.
	depth: boolean?,
	-- Water, glass and the like show what is under them. On if left out.
	transparency: boolean?,
	-- Grass and leaves take the biome's colour. On if left out.
	environment: boolean?,
	-- Each column is read from its highest block that stops light, not from the top of the world: faster, and blind to glass roofs. On if left out.
	omit_height: boolean?,
	-- Snow cover is looked through. Off if left out.
	hide_snow: boolean?,
	-- Chunks slimes spawn in are tinted red, in the overworld. Off if left out.
	slime: boolean?,
}

export type Image = {
	-- The image's width in pixels.
	width: number,
	-- The image's height in pixels.
	height: number,
	-- `nearest` or `linear`: how the image is drawn from now on.
	set_filter: (self: Image, filter: string) -> (),
}

export type Map = {
	-- The image's width in pixels.
	width: number,
	-- The image's height in pixels.
	height: number,
	-- `nearest` or `linear`: how the image is drawn from now on.
	set_filter: (self: Image, filter: string) -> (),
	-- Maps only. Asks for a picture of the terrain, centred on the block `x`, `z`; it is drawn on a worker and takes the texture's place when done. False while the last one is still being drawn, or outside a world. The options are listed below.
	render: (self: Map, options: MapOptions) -> boolean,
	-- Maps only. Whether a picture is still being drawn.
	busy: (self: Map) -> boolean,
	-- Maps only. The `x` and `z` at the centre of the picture the texture holds, and how many pictures it has held; nothing before the first.
	drawn: (self: Map) -> (number?, number?, number?),
}

export type Canvas = {
	-- Draws text in the game's font with its shadow, in `0xRRGGBB` (white if left out). `§` colour codes work.
	text: (self: Canvas, x: number, y: number, text: string, color: number?, options: { shadow: boolean?, alpha: number? }?) -> (),
	-- Fills a rectangle; `alpha` from 0 to 1.
	rect: (self: Canvas, x: number, y: number, width: number, height: number, color: number?, alpha: number?) -> (),
	-- Draws an image or a map over a rectangle. `u0`, `v0`, `u1`, `v1` choose the part shown, from 0 to 1 across the image; `color` tints it.
	image: (self: Canvas, image: Image, x: number, y: number, width: number, height: number, options: { u0: number?, v0: number?, u1: number?, v1: number?, color: number?, alpha: number?, filter: string? }?) -> (),
	-- Draws a four-cornered shape. `corners` holds 16 numbers: `x`, `y`, `u`, `v` for each corner in order round the shape. With nil for the image the shape is filled with the colour.
	quad: (self: Canvas, image: Image?, corners: { number }, color: number?, alpha: number?) -> (),
	-- Remembers the transform, for `pop` to bring back. At most 32 deep.
	push: (self: Canvas) -> (),
	-- Brings back the transform the matching `push` remembered.
	pop: (self: Canvas) -> (),
	-- Moves what is drawn next. Transforms apply as OpenGL's do: the last one given is applied to the shape first.
	translate: (self: Canvas, x: number, y: number) -> (),
	-- Turns what is drawn next about the origin, clockwise on the screen.
	rotate: (self: Canvas, degrees: number) -> (),
	-- Scales what is drawn next from the origin; `y` is `x` if left out.
	scale: (self: Canvas, x: number, y: number?) -> (),
	-- Hides what is drawn next by an image placed over a rectangle: with `clear` (the default) it shows only where the image is clear, with `solid` only where it is solid. Outside the rectangle counts as clear. One mask at a time.
	mask: (self: Canvas, image: Image, x: number, y: number, width: number, height: number, keep: string?) -> (),
	-- Ends the mask.
	unmask: (self: Canvas) -> (),
	-- The width `text` would be drawn at.
	measure: (self: Canvas, text: string) -> number,
	-- The window's width in GUI units.
	width: number,
	-- The window's height in GUI units.
	height: number,
}

export type Screen = {
	-- Called every frame the screen is open, after the HUD layers. It draws over everything.
	draw: ((d: Canvas, mouse_x: number, mouse_y: number) -> ())?,
	-- A mouse button went down: 0 the left, 1 the right, 2 the middle.
	mouse_pressed: ((x: number, y: number, button: number) -> ())?,
	-- A mouse button came up.
	mouse_released: ((x: number, y: number, button: number) -> ())?,
	-- The wheel turned: positive away from the player.
	mouse_scrolled: ((x: number, y: number, notches: number) -> ())?,
	-- A key went down or repeated, by Beta's name (`ESCAPE`, `RETURN`, `BACK`, `A`), with the text it typed and whether Shift is held. Returning true for `ESCAPE` keeps the screen open; pressing Escape twice in a row always closes it.
	key_pressed: ((key: string, text: string?, shift: boolean) -> boolean?)?,
	-- The game closed the screen: `escape`, `game` (another screen took its place, or the world was left) or `replaced` (another mod opened one). Not called when the mod closes or replaces it itself. It may open another screen.
	closed: ((reason: string) -> ())?,
}

export type Entity = { id: number, kind: string, species: number?, name: string?, x: number, y: number, z: number, yaw: number }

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
		-- The name of the screen that is open (`chat`, `pause`, `inventory`, `death`, `menu`, `mod` for a mod's screen, ...), or nil while the player has control of the game.
		screen: () -> string?,
		-- Whether the player is in a world.
		in_world: () -> boolean,
		-- Whether that world is a singleplayer one.
		singleplayer: () -> boolean,
		-- The address of the server joined, or nil.
		server: () -> string?,
		-- The name of the singleplayer world's folder, or nil on a server.
		world: () -> string?,
		-- How many pixels a GUI unit is: 1, 2, 3 or more.
		gui_scale: () -> number,
		-- Whether the F3 debug screen is showing. A HUD layer that would cover its text can leave itself out.
		debug_shown: () -> boolean,
	},
	input: {
		-- Gives the mod a key the player can change. `pressed` is called when the key goes down while the player has control of the game. `default` is a key by Beta's name (`R`, `LCONTROL`, `F6`); if something else already has that key the binding starts without one.
		bind: (binding: { id: string, name: string?, default: string? }, pressed: () -> ()) -> (),
		-- Whether one of the mod's bindings is held, or one of the game's controls: `forward`, `back`, `left`, `right`, `jump`, `sneak`. A control reads as the player holds it, before any mod's override, and as released while a screen is open.
		is_down: (name: string) -> boolean,
		-- The name of the key a binding has now, or nil if it has none.
		key: (id: string) -> string?,
		-- Gives one of the mod's own bindings a key by Beta's name, or none with nil. The player's choice is kept. False, with the reason, if the game, another mod or another of the mod's bindings has the key.
		set_key: (id: string, key: string?) -> (boolean, string?),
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
		-- Shows a screen of the mod's over the game and gives it the pointer and the keys; the mod's open screen, if it has one, is replaced. `screen` is a table of the functions listed below, each optional. False if a menu of the game's is open or the player is in no world.
		open: (screen: Screen) -> boolean,
		-- Closes the mod's screen and gives the player control again. True if one was open.
		close: () -> boolean,
		-- Whether the mod has a screen open.
		is_open: () -> boolean,
	},
	assets: {
		-- An image from the mod's pack: a PNG under `assets/`, named by its path from there. `filter` is `nearest` (the default) or `linear`. A mod holds 64 images and maps, 16 MiB decoded, none over 1024 pixels a side.
		image: (path: string, options: { filter: string? }?) -> Image,
	},
	world: {
		-- A map of the terrain: a texture `side` texels square (64, 128, 256 or 512; 256 if left out), one texel a block, which the game draws on request (`map:render`). It draws as an image does. A mod has at most 4.
		map: (side: number?) -> Map,
	},
	camera: {
		-- Where a point of the world is on the screen, in GUI units, as the frame being drawn sees it, and how far it is from the camera. The place may be off the screen's edge. Nothing if the point is behind the camera, or outside a world.
		project: (x: number, y: number, z: number) -> (number?, number?, number?),
	},
	entities: {
		-- The other entities the client knows of, each with `id`, `kind` (`player`, `animal`, `mob`, `slime`, `squid`, `item`, `object` or `painting`), `x`, `y`, `z`, `yaw` in degrees, for a player `name`, and for a mob `species`, its number in Beta's entity list (50 a creeper, 56 a ghast). The first call may give none: the game fills the list while a mod reads it.
		list: () -> { Entity },
	},
}
