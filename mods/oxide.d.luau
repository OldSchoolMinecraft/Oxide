-- The Oxide mod API, version 0.6. Written by the client from its API list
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

export type BlockModel = {
	-- The tile every face is drawn from: one of the terrain atlas's, or one from `oxide.assets.tile`. The block's own if left out.
	tile: number?,
	-- Tiles by the block's metadata, from 0 to 15, over `tile`: `{ [1] = spruce }`.
	tiles: { [number]: number }?,
	-- The block's six faces are drawn. On if left out; without them only the cross is. An opaque block keeps its faces: only leaves, glass, ice and the spawner can go without.
	cube: boolean?,
	-- Each block's faces are turned by a number of quarter turns its position chooses, so that a wall of them does not repeat. Off if left out.
	rotate: boolean?,
	-- Two upright planes crossing on the block's diagonals, drawn from the same tile and tinted as the block is. `size` is how far they reach from their centre (0.5 is the block's side, and the default; 1.5 at most), `jitter` how far the centre may be from the block's along x, y and z, chosen by the block's position, and `shade` their brightness beside the block's light, from 0 to 1.
	cross: { size: number?, jitter: { number }?, shade: number? }?,
	-- A block with one of its own kind or an opaque cube on all six sides is not drawn at all. Off if left out.
	hide_enclosed: boolean?,
}

export type Particle = {
	-- Where it starts: its centre.
	x: number,
	y: number,
	z: number,
	-- The tile it is drawn from: one of the terrain atlas's, or one from `oxide.assets.tile`.
	tile: number,
	-- Its speed in blocks a tick, 4 at most; 0 if left out.
	vx: number?,
	vy: number?,
	vz: number?,
	-- 1 is a fifth of a block across, and the default; from 0.05 to 8.
	size: number?,
	-- How many ticks it lasts: 20 if left out, 1200 at most.
	lifetime: number?,
	-- Taken from its upward speed every tick: 0.04 falls as a broken block's bits do. 0 if left out.
	gravity: number?,
	-- What is left of its speed after each tick, from 0 to 1; 0.98 if left out. On the ground it slows further.
	drag: number?,
	-- Over this many of its last ticks it shrinks to nothing. 0 if left out.
	fade: number?,
	-- A tint in `0xRRGGBB`; white if left out.
	color: number?,
	-- Drawn mirrored. Off if left out.
	flip: boolean?,
	-- Blocks stop it, as they stop Beta's particles. On if left out.
	collide: boolean?,
}

export type Weather = {
	-- The map the clouds' outline is read from: a square PNG under `assets/`, as every map here. Only its blue channel is read, and it repeats in every direction.
	main_shape: string,
	-- The map that roughens the outline.
	large_details: string,
	-- The map that varies a cloud with height.
	variation: string,
	-- The map of rain fronts: where it is bright, clouds thicken and darken, and above a fifth it rains under them.
	fronts: string,
	-- A second map the fronts are multiplied by, so that most of the sky is fair.
	rain_density: string,
	-- The tile a cloud's cell is drawn from, from `oxide.assets.tile`: its alpha is the cell's shape.
	cloud: number,
	-- Six tiles, the frames of the ring a raindrop makes on still water. Without them no rings are drawn.
	circles: { number }?,
	-- With this map the clouds are flat and shaped by it, as the game's own are, in place of the three maps above.
	vanilla_clouds: string?,
	-- How fast the clouds drift south, in 32-block chunks a tick; 0.001 if left out, 0.1 at most.
	clouds_speed: number?,
	-- A rain front covers the whole world. Off if left out.
	eternal_rain: boolean?,
	-- The second map is left out, so fronts are larger and more common. Off if left out.
	frequent_rain: boolean?,
	-- The height of the clouds' floor, from 0 to 512; they reach 64 blocks up from it, and rain falls from a little above it. If left out it is the player's own Cloud Height setting, which is 108 unless they change it.
	cloud_height: number?,
	-- How strong a front the world's own rain lays over everything, from 0 to 1; 0.25 if left out. At 1 the sky is one blanket of cloud and it rains under three quarters of the land; at 0.25 a third of the sky stays open and it rains under a third; below 0.2 the world's rain brings cloud and no rain; at 0 the world's weather is not heeded at all.
	storm_front: number?,
	-- How much of its reach the fog loses in the thick of the rain, from 0 to 1; 0.75 if left out, which is BetterWeather's.
	rain_fog: number?,
	-- How much of their light the sky and the fog lose in the thick of the rain, from 0 to 1; 0.75 if left out, which is BetterWeather's.
	rain_darkness: number?,
	-- How much of the low sun's colour the clouds take at sunrise and sunset, from 0 to 1: a warm pink toward the sun and a cooler, fainter one across the sky from it, on the far clouds as on the near. 0 if left out, which is BetterWeather's. Set again with only this changed, the clouds stay as they are built.
	sunset_glow: number?,
}

export type Lod = {
	-- How far the land is drawn, in blocks: from 128 to 4096, and 1024 if left out. The game's own Far is 256.
	distance: number?,
	-- How far each level of detail reaches, beside the default: from 0.25 to 2, and 1 if left out. At 1 the land is drawn block by block out to 512 blocks, in cells of 2 out to 1024, of 4 out to 2048 and of 8 beyond, and chunks are generated for real out to 2048; at 0.5 each reaches half as far, for a quarter of the work.
	detail: number?,
}

export type Sky = {
	-- Stars in the game's place, four numbers each: right ascension and declination in degrees, how many degrees across the star is drawn (the game's own are from 0.3 to 0.6), and its light as `0xRRGGBB`. Each is a plain square turned its own way, as the game's are. 8192 stars at most. Without it the game's own stars stay.
	stars: { number }?,
	-- Patches of faint light among the stars, each a plain square turned its own way as a star is, four numbers each as a star's: right ascension, declination, degrees across (40 at most) and light. Many faint ones overlapping make a Milky Way. 1024 at most. They are as bright as `frame.stars` says, and do not twinkle.
	haze: { number }?,
	-- Lines among the stars, four numbers each: the right ascension and declination of one end, then of the other. 1024 at most. They are drawn only as strongly as `frame.lines` says.
	lines: { number }?,
}

export type Sprite = {
	-- Where it is among the stars: right ascension and declination, in degrees. It turns with them.
	ra: number?,
	dec: number?,
	-- Or where it is by the world's axes, `y` up, from the eye: any length. The game's sun rises at -Z and sets at +Z.
	x: number?,
	y: number?,
	z: number?,
	-- Degrees across and up; 1 if left out. The game's sun is 33 and its moon 23.
	size: number?,
	-- Degrees across, over `size`.
	width: number?,
	-- Degrees up, over `size`.
	height: number?,
	-- What it is drawn from: `dot` (a round point of light with a soft edge, and the default), `square` (a plain square, as the game's stars are), `disc`, `glow` (light fading from the centre), `streak` (a trail whose head is at the sprite's place and which lies `width` degrees behind it), `sun` or `moon` (the game's pictures, a texture pack's included), or a tile of the terrain atlas, such as `oxide.assets.tile` gives.
	texture: (string | number)?,
	-- A tint as `0xRRGGBB`; white if left out.
	color: number?,
	-- How strongly it is drawn, from 0 to 4; 1 if left out.
	alpha: number?,
	-- It covers what is behind it. Left out, its light is added to the sky's, as the game's sun, moon and stars are: black is nothing.
	solid: boolean?,
	-- Degrees it is turned, anticlockwise. Unturned, its top is toward the stars' pole, or for a place by the world's axes toward the zenith.
	rotation: number?,
	-- A place its right-hand side points at, in place of `rotation`: where a streak is going, or the sun for a moon's lit side.
	toward: { ra: number?, dec: number?, x: number?, y: number?, z: number? }?,
	-- How much of the body is lit: from 0 (new) to 1 (full) the right-hand side is lit, and from 1 on to 2 (new again) the left-hand side is, as a moon wanes. The rest is all but dark.
	phase: number?,
	-- How strongly the unlit part of the body is drawn beside the lit, from 0 to 1: the earth's light on a crescent moon. 0 if left out.
	dark: number?,
	-- How much of the sprite the body fills, from its centre: 1 if left out. The moon of the game's own picture fills half.
	body: number?,
	-- The body is a disc; a square if left out, as the game's sun and moon are.
	round: boolean?,
	-- A square (or, with `round`, a disc) `size` degrees across at a place in the sky, inside which the sprite is not drawn: the moon before the sun.
	mask: { ra: number?, dec: number?, x: number?, y: number?, z: number?, size: number?, round: boolean? }?,
}

export type SkyFrame = {
	-- How far the stars' pole stands above the horizon, in degrees, at -X; 0 if left out, which is the game's sky: the pole on the horizon.
	latitude: number?,
	-- The right ascension that is on the meridian, in degrees: what turns the stars. Left out, they turn as the game's do, with right ascension 0 on the equator where the game's sun is.
	sidereal: number?,
	-- How bright the fixed stars are, from 0 to 1. Left out, as bright as the game's own at that hour.
	stars: number?,
	-- How much of its light a star loses and regains as it twinkles, from 0 to 1; 0 if left out.
	twinkle: number?,
	-- How strongly the fixed lines are drawn, from 0 to 1; 0 if left out.
	lines: number?,
	-- The lines' colour as `0xRRGGBB`.
	line_color: number?,
	-- False leaves the game's own sun out, for a sprite to stand in for it. The light of day still follows the game's sun.
	sun: boolean?,
	-- False leaves the game's own moon out.
	moon: boolean?,
	-- How much of their light the sky and the fog lose, from 0 to 1, as in an eclipse; the land under the sky darkens with them as it does at night. 0 if left out.
	darkness: number?,
	-- Degrees the glow of sunrise and sunset is turned about the vertical, for a sun that does not rise at -Z: positive from -Z toward +X in the morning, and from +Z toward -X in the evening.
	glow: number?,
	-- What else is in the sky, drawn in this order over the stars: 256 at most.
	sprites: { Sprite }?,
}

export type Loop = {
	-- How loud it is beside the player's volume for such sounds, from 0 (silent, and paused) to 4, and how fast it plays, from 0.25 to 2; 1 if left out.
	set: (self: Loop, volume: number, pitch: number?) -> (),
	-- Ends the sound. The handle does nothing afterwards.
	stop: (self: Loop) -> (),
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
		-- Puts a picture from the mod's pack into one of the terrain atlas's unused tiles and returns the tile's number, for a block's model or a particle. `part` chooses a rectangle of the image in pixels; the whole image if left out. `pack` names a PNG by its path in a texture pack: while the player's pack has that file, the same part of it is shown in place of the mod's own, so a pack can restyle a mod. The picture is fitted to the atlas's tile size, 256 pixels a side at most. A mod fills at most 32 tiles and all the mods together 70; the tiles are free again when the mod stops.
		tile: (path: string, part: { x: number?, y: number?, width: number?, height: number?, pack: string? }?) -> number,
	},
	world: {
		-- The block at a place and its metadata: 0 for air. Nothing where no chunk is loaded or outside a world. The first call may give nothing: the game fills the blocks in while a mod reads them, as it does for `light` and `weather`. They are a tick old at most, and reach 10 chunks from the player.
		block: (x: number, y: number, z: number) -> (number?, number?),
		-- The light the blocks give a place and the light the sky gives it, each from 0 to 15, as the chunk holds them: the sky's is not dimmed by night or rain.
		light: (x: number, y: number, z: number) -> (number?, number?),
		-- How hard it is raining and thundering, each from 0 to 1. Beta counts it as raining above 0.2 and as thundering above 0.9. A Beta server tells its players of rain and never of thunder.
		weather: () -> (number?, number?),
		-- The world's time in ticks, with the part of a tick: 24000 a day, and it goes on counting from day to day. A day begins at sunrise; 6000 into it is noon and 18000 midnight. Nothing outside a world.
		time: () -> number?,
		-- A map of the terrain: a texture `side` texels square (64, 128, 256 or 512; 256 if left out), one texel a block, which the game draws on request (`map:render`). It draws as an image does. A mod has at most 4.
		map: (side: number?) -> Map,
	},
	blocks: {
		-- Draws every block of this id the way `model` says, in place of the game's own way; nil gives the block back. Only whole cubes can be given a model (the opaque ones, and leaves, glass, ice and the spawner), 32 blocks a mod. The terrain in view is drawn again, so set models once as the mod starts, not as the game runs. If two mods give a block a model, the one that started last wins. The model's fields are listed below.
		model: (id: number, model: BlockModel?) -> (),
		-- Colours the light of a block that gives light, in `0xRRGGBB`: the corners of the cube faces that touch such a block take its colour in place of their own light, fading to nothing a block away, as BetterLight draws a torch's glow. With `metadata`, only for that kind of the block; nil for the colour takes it away. 64 a mod. The terrain in view is drawn again, so set colours once as the mod starts.
		light: (id: number, color: number?, metadata: number?) -> (),
		-- Calls `handler` for the display ticks of the blocks with these ids. Every tick Beta picks 1000 blocks at random within 16 of the player and lets each show something (a torch its flame); `handler` hears of the ones picked that are listed here, 256 a tick at most. None are picked while particles are off in the options.
		on_display_tick: (ids: { number }, handler: (x: number, y: number, z: number, id: number, metadata: number) -> ()) -> (),
	},
	particles: {
		-- Adds a particle to the world: a tile of the terrain atlas that faces the camera, lit by where it is, and moves as Beta's particles do. False outside a world or when the mod has asked for 256 since the game's last turn; all the mods together have at most 1000 in the air, and none while particles are off in the options. The particle's fields are listed below.
		spawn: (particle: Particle) -> boolean,
	},
	audio: {
		-- Plays one of the game's sounds by Beta's name (`random.click`, `ambient.cave.cave`), at a place in the world or, without one, at the player's ears. `volume` is 1 and `pitch` is 1 if left out. At most 20 a second; false past that or outside a world. A name the game has no sound for plays nothing.
		play: (sound: string, options: { x: number?, y: number?, z: number?, volume: number?, pitch: number? }?) -> boolean,
		-- A sound from the mod's pack that plays over and over: an Ogg Vorbis file under `assets/`, 4 MiB at most, named by its path from there. It is silent until its volume is set (`loop:set`), follows the player's volume for the weather if it is rain and for ambient sounds if not, and ends when the mod stops. A mod has at most 4. A file whose name begins with `rain` is rain: with Raytraced Audio on, it plays at its own speed, as loud as the rain drawn around the player, and is heard through the roofs and walls there are.
		loop: (path: string) -> Loop,
	},
	weather: {
		-- Puts weather of the mod's own in the game's place, as BetterWeather has it: clouds with depth that drift across the sky, and rain and snow that fall only under the clouds of a rain front. The world's own rain brings such a front over everything (`storm_front` says how strong), and the ground is splashed only where rain falls. The game builds and draws it from the maps the mod names; nil gives the game's own weather back. While it is set, the game's own clouds and rain are not drawn. The table's fields are listed below.
		set: (weather: Weather?) -> (),
		-- The weather of the mod's making where the camera is: how much of the ground within six blocks is rained on, from 0 to 1 (snow is not rain); whether something overhead keeps the rain off; and how far inside a cloud the camera is, from 0 to 1. Nothing while no mod's weather is set, or outside a world.
		here: () -> (number?, boolean?, number?),
	},
	sky: {
		-- Fixes stars of the mod's own in the sky, in the game's place, and lines among them: the game builds them once and turns them with the sky, by its own celestial angle or as `sky.draw` says. nil gives the game's stars back. Where two mods fix a sky, the one loaded last wins. The table's fields are listed below.
		set: (sky: Sky?) -> (),
		-- What the mod has in the sky from now until it says otherwise: how the stars are turned and how bright they are, sprites placed among the stars or by the world's axes (a sun, a moon with its phase, planets, meteors), and whether the game's own sun and moon are drawn. Call it each frame for what moves. Everything is drawn behind the land and the clouds, nothing below the horizon, and rain hides it as it hides the game's sun. nil draws nothing. The table's fields are listed below.
		draw: (frame: SkyFrame?) -> (),
	},
	fog: {
		-- Where the fog over the land begins and where it is whole, as shares of the render distance: the game's own are 0.25 and 1, and `oxide.fog.set(0, 1000)` leaves none in sight, as NoFog does. One left out is the game's; with neither, the fog is the game's again. Each is 0 or more, 1000 at most, and `far` is past `near`. It is the fog on the land, the clouds and what moves among them: the sky's fade into the horizon, the fog under water and in lava, and the Nether's beginning at the eye stay the game's. Where two mods set it, the one loaded last wins.
		set: (near: number?, far: number?) -> (),
	},
	lod: {
		-- Has the land drawn beyond the chunks, out to a distance of the mod's choosing, at less detail only where it is too far off to tell. What the game has had loaded is drawn as it was. The rest is first an estimate from the world's seed, and then, nearest first, the real thing: the game generates and decorates those chunks itself in the background, so hills, lakes and trees are where they will be when the player gets there. It is textured from the terrain atlas as the chunks are, with the texture pack in use and Fancy or Fast leaves; tree crowns and overhangs have the air under them, hillsides their dirt and stone, and water its bed showing through. What is generated is kept in the game's data folder (`lod/`) for the next time the world is played. The fog over the land moves out with it, and the player's Render Distance then moves only the fog: at Far it is whole at the land's edge, at Normal at half that distance, at Short a quarter and at Tiny an eighth, while the chunks are loaded and drawn as at Far and the far land is as detailed as ever. nil draws no further than the game does. Singleplayer only, and only in the Overworld: on a server and in the Nether it does nothing. Where two mods set it, the one loaded last wins. The table's fields are listed below.
		set: (options: Lod?) -> (),
		-- How much of the far land is ready: how many of its tiles are built, how many are wanted for where the camera is, and how many squares of 8 by 8 chunks are still to be generated for real. The land is all drawn once the first two are equal, and all exact once the third is 0. Three zeros while none is asked for.
		progress: () -> (number, number, number),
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
