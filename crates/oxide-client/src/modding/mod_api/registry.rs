//! The API's one list: every function a mod can call, the feature it belongs to, and what it
//! does. `oxide.has` answers from it, the type definitions and the reference page are
//! written from it, and a test fails when the list and the installed API disagree.

#[cfg(test)]
use crate::modding::mod_pack::API_VERSION;

// The types and the descriptions are read by the test that writes the API's files.
#[cfg_attr(not(test), allow(dead_code))]
pub struct Entry {
    /// The function's name under `oxide`, such as `player.set_sneaking`.
    pub name: &'static str,
    /// Its Luau type.
    pub signature: &'static str,
    /// The feature it belongs to; empty for what no server can block.
    pub feature: &'static str,
    pub doc: &'static str,
}

const fn entry(
    name: &'static str,
    signature: &'static str,
    feature: &'static str,
    doc: &'static str,
) -> Entry {
    Entry {
        name,
        signature,
        feature,
        doc,
    }
}

pub const API: &[Entry] = &[
    entry(
        "has",
        "(name: string) -> boolean",
        "",
        "Whether this client has a feature (`\"ui\"`) or a function (`\"player.set_sneaking\"`). Lets a mod do without what an older client lacks.",
    ),
    entry(
        "blocked",
        "(feature: string) -> string?",
        "",
        "The server's reason for blocking a feature, or nil when it is not blocked. Nothing is blocked yet: servers cannot send blocks until the mod protocol exists.",
    ),
    entry(
        "events.on",
        "(event: string, handler: (...any) -> ()) -> number",
        "",
        "Calls `handler` at each `event`. Returns a handle for `events.off`. The events are listed below.",
    ),
    entry(
        "events.off",
        "(handle: number) -> boolean",
        "",
        "Stops a handler. True if it was listening.",
    ),
    entry(
        "events.emit",
        "(name: string, data: any) -> boolean",
        "",
        "Tells the other mods something: whoever listens for `\"your.id:name\"` with `events.on` is called with a copy of `data`, which is plain data as in `storage.set`. The mod itself can listen too. False if it said too much at once and this was not told.",
    ),
    entry(
        "timer.after",
        "(seconds: number, callback: () -> ()) -> number",
        "",
        "Calls `callback` once, `seconds` from now. Returns a handle for `timer.cancel`.",
    ),
    entry(
        "timer.every",
        "(seconds: number, callback: () -> ()) -> number",
        "",
        "Calls `callback` every `seconds`, at most twenty times a second. Returns a handle for `timer.cancel`.",
    ),
    entry(
        "timer.cancel",
        "(handle: number) -> boolean",
        "",
        "Stops a timer. True if it was waiting.",
    ),
    entry(
        "timer.now",
        "() -> number",
        "",
        "Seconds since the client's mods started. It only goes forward.",
    ),
    entry(
        "log.info",
        "(...any) -> ()",
        "",
        "Writes a line to the mod's log (`/mods log`). `print` does the same.",
    ),
    entry(
        "log.warn",
        "(...any) -> ()",
        "",
        "Writes a warning to the mod's log.",
    ),
    entry(
        "log.error",
        "(...any) -> ()",
        "",
        "Writes an error to the mod's log. It does not stop the mod.",
    ),
    entry(
        "storage.get",
        "(key: string) -> any",
        "storage",
        "The value saved under `key`, or nil.",
    ),
    entry(
        "storage.set",
        "(key: string, value: any) -> ()",
        "storage",
        "Saves a plain value (numbers, text, booleans, tables of those) under `key`; nil deletes it. A mod holds 256 keys and 1 MiB. Raises an error past either.",
    ),
    entry(
        "storage.delete",
        "(key: string) -> ()",
        "storage",
        "Forgets `key`.",
    ),
    entry(
        "storage.keys",
        "() -> { string }",
        "storage",
        "Every key the mod has saved.",
    ),
    entry(
        "client.version",
        "() -> string",
        "client.read",
        "The client's version, such as `1.1.2`.",
    ),
    entry(
        "client.platform",
        "() -> string",
        "client.read",
        "`windows`, `linux` or `macos`.",
    ),
    entry(
        "client.username",
        "() -> string",
        "client.read",
        "The player's name.",
    ),
    entry(
        "client.window_size",
        "() -> (number, number)",
        "client.read",
        "The window's width and height in pixels.",
    ),
    entry(
        "client.gui_size",
        "() -> (number, number)",
        "client.read",
        "The window's width and height in GUI units, which HUD layers draw in.",
    ),
    entry(
        "client.screen",
        "() -> string?",
        "client.read",
        "The name of the screen that is open (`chat`, `pause`, `inventory`, `death`, `menu`, `mod` for a mod's screen, ...), or nil while the player has control of the game.",
    ),
    entry(
        "client.in_world",
        "() -> boolean",
        "client.read",
        "Whether the player is in a world.",
    ),
    entry(
        "client.singleplayer",
        "() -> boolean",
        "client.read",
        "Whether that world is a singleplayer one.",
    ),
    entry(
        "client.server",
        "() -> string?",
        "client.read",
        "The address of the server joined, or nil.",
    ),
    entry(
        "client.friend",
        "() -> string?",
        "client.read",
        "In a friend's world, a word of 32 letters and digits for its host, the same on every visit, to keep things by; `client.server` says the same of every friend's. It is not the invite and does not say who they are. Nil anywhere else.",
    ),
    entry(
        "client.world",
        "() -> string?",
        "client.read",
        "The name of the singleplayer world's folder, or nil on a server.",
    ),
    entry(
        "client.gui_scale",
        "() -> number",
        "client.read",
        "How many pixels a GUI unit is: 1, 2, 3 or more.",
    ),
    entry(
        "client.old_minimap",
        "() -> { options: { [string]: string }, keys: { [string]: string }, waypoints: { { name: string, x: number, y: number, z: number, dimension: number } } }?",
        "client.read",
        "What the minimap that was built into the game before it became a mod left on this computer, for a map mod to go on from: its options as `options.txt` has them (`map_zoom` is `\"1\"`), its keys by Beta's names (`menu`, `zoom`, `large` and `waypoint`), and its waypoints in the world being played. Nil if it left nothing, or outside a world. Nothing can be written there: keep what you take in `oxide.storage`.",
    ),
    entry(
        "client.debug_shown",
        "() -> boolean",
        "client.read",
        "Whether the F3 debug screen is showing. A HUD layer that would cover its text can leave itself out.",
    ),
    entry(
        "input.bind",
        "(binding: { id: string, name: string?, default: string? }, pressed: () -> ()) -> ()",
        "input",
        "Gives the mod a key the player can change. `pressed` is called when the key goes down while the player has control of the game. `default` is a key by Beta's name (`R`, `LCONTROL`, `F6`); if something else already has that key the binding starts without one.",
    ),
    entry(
        "input.is_down",
        "(name: string) -> boolean",
        "input",
        "Whether one of the mod's bindings is held, or one of the game's controls: `forward`, `back`, `left`, `right`, `jump`, `sneak`. A control reads as the player holds it, before any mod's override, and as released while a screen is open.",
    ),
    entry(
        "input.key",
        "(id: string) -> string?",
        "input",
        "The name of the key a binding has now, or nil if it has none.",
    ),
    entry(
        "input.set_key",
        "(id: string, key: string?) -> (boolean, string?)",
        "input",
        "Gives one of the mod's own bindings a key by Beta's name, or none with nil. The player's choice is kept. False, with the reason, if the game, another mod or another of the mod's bindings has the key.",
    ),
    entry(
        "commands.add",
        "(name: string, run: (arguments: { string }, line: string) -> (), help: string?) -> ()",
        "input",
        "Adds a chat command, `/name`: when the player types a line that begins with it, `run` is called with the words after it and the whole line, and the line is sent nowhere. Names are 1 to 32 of `a-z`, `0-9`, `_` and `-`, and not `mods`; added again, the new function answers. Where two mods add the same name, the one that started first answers it, and one that shares a server's or singleplayer's command keeps that command from them. `help` is what `/mods commands` shows. A mod has at most 32.",
    ),
    entry(
        "commands.remove",
        "(name: string) -> boolean",
        "input",
        "Takes one of the mod's commands away. True if it had it.",
    ),
    entry(
        "player.position",
        "() -> (number?, number?, number?)",
        "player.read",
        "The player's feet: x, y, z. Nothing outside a world, as with every `player` read.",
    ),
    entry(
        "player.look",
        "() -> (number?, number?)",
        "player.read",
        "Yaw and pitch in degrees.",
    ),
    entry(
        "player.velocity",
        "() -> (number?, number?, number?)",
        "player.read",
        "Blocks a tick: x, y, z.",
    ),
    entry(
        "player.on_ground",
        "() -> boolean?",
        "player.read",
        "Whether the player stands on something.",
    ),
    entry(
        "player.health",
        "() -> number?",
        "player.read",
        "Half hearts, 20 when full.",
    ),
    entry(
        "player.dimension",
        "() -> number?",
        "player.read",
        "0 in the overworld, -1 in the Nether.",
    ),
    entry(
        "player.sneaking",
        "() -> boolean?",
        "player.read",
        "Whether the player is sneaking, a mod's override included.",
    ),
    entry(
        "player.set_sneaking",
        "(sneaking: boolean?) -> ()",
        "player.move",
        "Holds the sneak control down (true) or up (false) whatever the player's key does, until it is called again; nil gives the control back. It stays held while a screen is open. If several mods hold it, the one that said so last wins.",
    ),
    entry(
        "player.sprinting",
        "() -> boolean?",
        "player.read",
        "Whether the player is sprinting. Beta has no sprinting: only a mod has them do it.",
    ),
    entry(
        "player.set_sprinting",
        "(sprinting: boolean?) -> ()",
        "player.move",
        "Has the player sprint wherever they can, until it is called again; false or nil ends it. They sprint as in release 1.6.4: 1.3 times as fast, leaping when they jump, and only while they run forward, do not sneak and have nothing in the way. If several mods say, the one that said so last wins.",
    ),
    entry(
        "player.flying",
        "() -> boolean?",
        "player.read",
        "Whether the player is in Creative flight.",
    ),
    entry(
        "player.can_fly",
        "() -> boolean?",
        "player.read",
        "Whether a second press of jump starts that flight: in Creative mode, or where a mod allows it (`player.set_movement`).",
    ),
    entry(
        "player.set_flying",
        "(flying: boolean) -> boolean",
        "player.move",
        "Starts or ends Creative flight, as a second press of jump does. False if the player may not fly.",
    ),
    entry(
        "player.set_movement",
        "(movement: Movement?) -> ()",
        "player.move",
        "Changes how the player moves, until it is called again; nil gives the game's own movement back. The fields are listed below. Where several mods change the same one, the mod that spoke last wins; different ones work together. A server still decides which moves it accepts, and counts falls for itself.",
    ),
    entry(
        "chat.print",
        "(text: string) -> ()",
        "",
        "Adds a line to the player's own chat. Nothing is sent. `§` colour codes work.",
    ),
    entry(
        "chat.send",
        "(text: string) -> boolean",
        "chat.send",
        "Sends a line of chat as the player: at most 100 characters, 5 lines in 10 seconds. The player sees which mod sent it. False if it was not sent.",
    ),
    entry(
        "ui.hud",
        "(name: string, draw: (d: Canvas) -> ()) -> ()",
        "ui",
        "Adds a HUD layer, or replaces the mod's layer of that name. `draw` is called while the HUD is shown, for every frame up to 250 a second; past that what it last drew is shown again, unless it asked where the camera is and that moved.",
    ),
    entry(
        "ui.remove_hud",
        "(name: string) -> boolean",
        "ui",
        "Removes a HUD layer. True if there was one.",
    ),
    entry(
        "ui.open",
        "(screen: Screen) -> boolean",
        "ui",
        "Shows a screen of the mod's over the game and gives it the pointer and the keys; the mod's open screen, if it has one, is replaced. `screen` is a table of the functions listed below, each optional. False if a menu of the game's is open or the player is in no world.",
    ),
    entry(
        "ui.close",
        "() -> boolean",
        "ui",
        "Closes the mod's screen and gives the player control again. True if one was open.",
    ),
    entry(
        "ui.is_open",
        "() -> boolean",
        "ui",
        "Whether the mod has a screen open.",
    ),
    entry(
        "ui.form",
        "(form: FormSpec) -> Form",
        "ui",
        "Makes a screen of buttons, tick boxes, sliders, text fields, lists and labels, drawn as the game draws its own. `form:open()` shows it; it is a screen like any other, so `ui.open` takes it too. The form and its widgets are listed below.",
    ),
    entry(
        "assets.image",
        "(path: string, options: { filter: string? }?) -> Image",
        "ui",
        "An image from the mod's pack: a PNG under `assets/`, named by its path from there. `filter` is `nearest` (the default), `linear` or `sharp` (`set_filter`). A mod holds 256 images and maps, 16 MiB decoded, none over 1024 pixels a side.",
    ),
    entry(
        "assets.game",
        "(sheet: string) -> Image",
        "ui",
        "One of the game's own sheets, as the texture pack in use has it: `gui` (buttons, the hotbar), `icons` (hearts, the crosshair), `items` or `terrain`. Its parts are told by `u0` to `v1`, in shares of the sheet. It counts as none of the mod's images.",
    ),
    entry(
        "assets.font",
        "(path: string, options: { columns: number?, rows: number?, chars: string?, height: number?, spacing: number?, filter: string? }?) -> Font",
        "ui",
        "A font from a PNG under `assets/`: letters in cells of one size, `columns` to a row and `rows` of them (16 and 16 if left out). `chars` says which letter each cell holds, in order; left out, a cell holds the letter of its number. Each letter is as wide as what is drawn in its cell. `height` is a line's in GUI units (8), `spacing` what is left between letters (1). It counts as one of the mod's images.",
    ),
    entry(
        "assets.model",
        "(path: string, texture: string?) -> Model",
        "ui",
        "A model from the pack for `w:model`: Bedrock geometry (`.geo.json`, which Blockbench writes), with a PNG of the same name beside it or `texture`. `texture` may instead name one of the game's own pictures of mobs and armour, such as `game:mob/cow.png`: the model wears it as the texture pack in use has it, and again when the player changes pack, and is clear until the game has given it. Its picture is fitted to 64 pixels square, and counts as one of the mod's images.",
    ),
    entry(
        "assets.text",
        "(path: string) -> string",
        "ui",
        "The text of a `.json`, `.csv` or `.lang` file under the pack's `assets/`, 1 MiB at most.",
    ),
    entry(
        "assets.json",
        "(path: string) -> any",
        "ui",
        "What a `.json` file under the pack's `assets/` holds, as tables.",
    ),
    entry(
        "assets.tile",
        "(path: string, part: { x: number?, y: number?, width: number?, height: number?, pack: string?, frames: { time: number?, order: { number }? }? }?) -> number",
        "world.draw",
        "Puts a picture from the mod's pack into one of the terrain atlas's unused tiles and returns the tile's number, for a block's model or a particle. `part` chooses a rectangle of the image in pixels; the whole image if left out. `pack` names a PNG by its path in a texture pack: while the player's pack has that file, the same part of it is shown in place of the mod's own, so a pack can restyle a mod. The picture is fitted to the atlas's tile size, which grows to the picture's, up to 64 pixels a side, where the player's textures are coarser; the picture itself is 256 pixels a side at most. The atlas has 16 rows of tiles below Beta's for the mods, and Beta's own unused tiles; those come first, and only they show in the far land. A mod fills at most 256 tiles and all the mods together 326; they are free again when the mod stops. With `frames` the picture moves, as a texture's `.mcmeta` animation does: the part is square frames one under another (256 at most), each shown for `time` ticks (1 if left out), in the `order` given by their numbers from 0, or each in turn; while a pack's picture stands in, it stands still.",
    ),
    entry(
        "world.block",
        "(x: number, y: number, z: number) -> (number?, number?)",
        "world.read",
        "The block at a place and its metadata: 0 for air. Nothing where no chunk is loaded or outside a world. The first call may give nothing: the game fills the blocks in while a mod reads them, as it does for `light` and `weather`. They are a tick old at most, and reach 10 chunks from the player.",
    ),
    entry(
        "world.light",
        "(x: number, y: number, z: number) -> (number?, number?)",
        "world.read",
        "The light the blocks give a place and the light the sky gives it, each from 0 to 15, as the chunk holds them: the sky's is not dimmed by night or rain.",
    ),
    entry(
        "world.brightness",
        "(x: number, y: number, z: number) -> number?",
        "world.read",
        "How bright a place is drawn just now, from 0 to 1, night, rain and the player's Brightness setting counted in. Meant for the `light` of what `oxide.render` draws.",
    ),
    entry(
        "world.weather",
        "() -> (number?, number?)",
        "world.read",
        "How hard it is raining and thundering, each from 0 to 1. Beta counts it as raining above 0.2 and as thundering above 0.9. A Beta server tells its players of rain and never of thunder.",
    ),
    entry(
        "world.time",
        "() -> number?",
        "world.read",
        "The world's time in ticks, with the part of a tick: 24000 a day, and it goes on counting from day to day. A day begins at sunrise; 6000 into it is noon and 18000 midnight. Nothing outside a world.",
    ),
    entry(
        "world.biome",
        "(x: number, z: number) -> (string?, number?, number?)",
        "world.read",
        "The biome of a column by Beta's name (`Forest`, `Seasonal Forest`, `Hell`), and its temperature and humidity, each from 0 to 1. It follows from the world's seed, so no chunk need be loaded.",
    ),
    entry(
        "world.height",
        "(x: number, z: number, solid: boolean?) -> number?",
        "world.read",
        "The height just above a column's highest block, or with `solid` its highest that stops the player; 0 for an empty column, nil where no chunk is loaded.",
    ),
    entry(
        "world.raycast",
        "(x: number, y: number, z: number, dx: number, dy: number, dz: number, reach: number?, options: { liquids: boolean? }?) -> Hit?",
        "world.read",
        "The first block a ray from a place in a direction meets, as the game picks the block looked at; nil if it meets none. `reach` is 5 blocks if left out, 128 at most. With `liquids`, still water and lava stop it. The hit's `side` is the face met, `bottom`, `top`, `north`, `south`, `west` or `east`, and `hit_x`, `hit_y`, `hit_z` the very place on it.",
    ),
    entry(
        "world.boxes",
        "(x: number, y: number, z: number) -> { { number } }?",
        "world.read",
        "The boxes of a block that stop the player, each six numbers: the least x, y and z, then the greatest. Empty for air and plants; nil where no chunk is loaded.",
    ),
    entry(
        "world.collides",
        "(x0: number, y0: number, z0: number, x1: number, y1: number, z1: number) -> boolean?",
        "world.read",
        "Whether a box between two corners, 16 blocks a side at most, touches a block that stops the player; nil where a chunk is not loaded.",
    ),
    entry(
        "world.map",
        "(side: number?) -> Map",
        "world.read",
        "A map of the terrain: a texture `side` texels square (64, 128, 256 or 512; 256 if left out), one texel a block, which the game draws on request (`map:render`). It draws as an image does. A mod has at most 4.",
    ),
    entry(
        "blocks.model",
        "(id: number, model: BlockModel?) -> ()",
        "world.draw",
        "Draws every block of this id the way `model` says, in place of the game's own way; nil gives the block back. Only whole cubes can be given a model (the opaque ones, and leaves, glass, ice and the spawner), 32 blocks a mod. The terrain in view is drawn again, so set models once as the mod starts, not as the game runs. If two mods give a block a model, the one that started last wins. The model's fields are listed below.",
    ),
    entry(
        "blocks.light",
        "(id: number, color: number?, metadata: number?) -> ()",
        "world.draw",
        "Colours the light of a block that gives light, in `0xRRGGBB`: the corners of the cube faces that touch such a block take its colour in place of their own light, fading to nothing a block away, as the original BetterLight painted a torch's glow. `blocks.glow` spreads the light itself. With `metadata`, only for that kind of the block; nil for the colour takes it away. 64 a mod. The terrain in view is drawn again, so set colours once as the mod starts.",
    ),
    entry(
        "blocks.glow",
        "(id: number, color: number?, metadata: number?) -> ()",
        "world.draw",
        "Has the light of a block spread in a colour, in `0xRRGGBB`, as far as the light itself goes and round the same corners; fading in a round; where several meet they add up, and by day they warm no more than what is near them. Everything in the light takes it: land, plants, water, creatures and what the player holds. With `metadata` only that kind of the block; nil for the plain light again. While any block has a colour, the light of the others spreads the same way in white. `blocks.halo` has the blocks glow themselves, and `blocks.light` colours only the faces that touch the block, as BetterLight did. 64 blocks, or kinds of one, a mod. The land is not meshed again for it, nor when lights come and go, so colours may be changed at any time.",
    ),
    entry(
        "blocks.shape",
        "(id: number, shape: BlockShape?) -> ()",
        "world.draw",
        "Draws every block of this id as boxes of the mod's own, in place of the game's way; nil gives the block back. Any block that is not a whole opaque cube or a liquid can have one: torches, plants, fences, slabs, leaves. What the player bumps into and can point at stays the game's. 32 blocks a mod.",
    ),
    entry(
        "blocks.shading",
        "(shading: Shading?) -> ()",
        "world.draw",
        "How the faces of blocks are shaded, all over the world: how bright each side is beside the top, and how dark smooth lighting makes the corners. nil gives the game's back. If several mods say, the one that spoke last wins. It costs nothing to change.",
    ),
    entry(
        "blocks.halo",
        "(halo: Halo?) -> ()",
        "world.draw",
        "Has the blocks `blocks.glow` names glow themselves: the flame of a torch, the mouth of a lit furnace, the grains of glowstone and all of a lava lake are drawn bright in any dark, in the world, in the hand and dropped, and shed a soft halo on the screen. So do the eyes of spiders, and the sky's lights as much as `sky` says. Nothing else does, however bright, and what is in front of a light hides its glow. nil for none, as there is until a mod asks. If several mods say, the one that spoke last wins. It costs one pass over the screen at a quarter of its size and a little more where the scene is laid on it, and nothing where no coloured light is loaded; at strength 0 the blocks still glow and the halo costs nothing.",
    ),
    entry(
        "blocks.on_display_tick",
        "(ids: { number }, handler: (x: number, y: number, z: number, id: number, metadata: number) -> ()) -> ()",
        "world.read",
        "Calls `handler` for the display ticks of the blocks with these ids. Every tick Beta picks 1000 blocks at random within 16 of the player and lets each show something (a torch its flame); `handler` hears of the ones picked that are listed here, 256 a tick at most. None are picked while particles are off in the options.",
    ),
    entry(
        "particles.spawn",
        "(particle: Particle) -> boolean",
        "world.draw",
        "Adds a particle to the world: a tile of the terrain atlas that faces the camera, lit by where it is, and moves as Beta's particles do. False outside a world or when the mod has asked for 256 since the game's last turn; all the mods together have at most 1000 in the air, and none while particles are off in the options. The particle's fields are listed below.",
    ),
    entry(
        "audio.play",
        "(sound: string, options: { x: number?, y: number?, z: number?, volume: number?, pitch: number? }?) -> boolean",
        "audio",
        "Plays one of the game's sounds by Beta's name (`random.click`, `ambient.cave.cave`), at a place in the world or, without one, at the player's ears. `volume` is 1 and `pitch` is 1 if left out. At most 20 a second; false past that or outside a world. A name the game has no sound for plays nothing.",
    ),
    entry(
        "audio.play_file",
        "(path: string, options: { x: number?, y: number?, z: number?, volume: number?, pitch: number? }?) -> boolean",
        "audio",
        "Plays a sound from the mod's pack once: an Ogg Vorbis file under `assets/`, named by its path from there, of which 30 seconds at most are heard. The options and the limits are those of `audio.play`; it follows the player's volume for ambient sounds. The first time it plays a moment late, as it is decoded.",
    ),
    entry(
        "audio.loop",
        "(path: string) -> Loop",
        "audio",
        "A sound from the mod's pack that plays over and over: an Ogg Vorbis file under `assets/`, 4 MiB at most, named by its path from there. It is silent until its volume is set (`loop:set`), follows the player's volume for the weather if it is rain and for ambient sounds if not, and ends when the mod stops. A mod has at most 4. A file whose name begins with `rain` is rain: with Raytraced Audio on, it plays at its own speed, as loud as the rain drawn around the player, and is heard through the roofs and walls there are.",
    ),
    entry(
        "weather.set",
        "(weather: Weather?) -> ()",
        "world.draw",
        "Puts weather of the mod's own in the game's place, as BetterWeather has it: clouds with depth that drift across the sky, and rain and snow that fall only under the clouds of a rain front. The world's own rain brings such a front over everything (`storm_front` says how strong), and the ground is splashed only where rain falls. The game builds and draws it from the maps the mod names; nil gives the game's own weather back. While it is set, the game's own clouds and rain are not drawn. The table's fields are listed below.",
    ),
    entry(
        "weather.here",
        "() -> (number?, boolean?, number?)",
        "world.read",
        "The weather of the mod's making where the camera is: how much of the ground within six blocks is rained on, from 0 to 1 (snow is not rain); whether something overhead keeps the rain off; and how far inside a cloud the camera is, from 0 to 1. Nothing while no mod's weather is set, or outside a world.",
    ),
    entry(
        "sky.set",
        "(sky: Sky?) -> ()",
        "world.draw",
        "Fixes stars of the mod's own in the sky, in the game's place, and lines among them: the game builds them once and turns them with the sky, by its own celestial angle or as `sky.draw` says. nil gives the game's stars back. Where two mods fix a sky, the one loaded last wins. The table's fields are listed below.",
    ),
    entry(
        "sky.draw",
        "(frame: SkyFrame?) -> ()",
        "world.draw",
        "What the mod has in the sky from now until it says otherwise: how the stars are turned and how bright they are, sprites placed among the stars or by the world's axes (a sun, a moon with its phase, planets, meteors), and whether the game's own sun and moon are drawn. Call it each frame for what moves. Everything is drawn behind the land and the clouds, nothing below the horizon, and rain hides it as it hides the game's sun. nil draws nothing. The table's fields are listed below.",
    ),
    entry(
        "fog.set",
        "(near: number?, far: number?) -> ()",
        "world.draw",
        "Where the fog over the land begins and where it is whole, as shares of the render distance: the game's own are 0.25 and 1, and `oxide.fog.set(0, 1000)` leaves none in sight, as NoFog does. One left out is the game's; with neither, the fog is the game's again. Each is 0 or more, 1000 at most, and `far` is past `near`. It is the fog on the land, the clouds and what moves among them: the sky's fade into the horizon, the fog under water and in lava, and the Nether's beginning at the eye stay the game's. Where two mods set it, the one loaded last wins.",
    ),
    entry(
        "lod.set",
        "(options: Lod?) -> ()",
        "world.draw",
        "Does nothing: the game draws the land past the full-detail chunks itself, as far as the player's Render Distance says. It had that done, for the Distant Lands mod, and is kept so that mods written for it still load.",
    ),
    entry(
        "lod.progress",
        "() -> (number, number, number)",
        "world.draw",
        "Three zeros. It told how much of the land `lod.set` asked for was ready.",
    ),
    entry(
        "camera.project",
        "(x: number, y: number, z: number) -> (number?, number?, number?)",
        "player.read",
        "Where a point of the world is on the screen, in GUI units, as the frame being drawn sees it, and how far it is from the camera. The place may be off the screen's edge. Nothing if the point is behind the camera, or outside a world.",
    ),
    entry(
        "camera.position",
        "() -> (number?, number?, number?)",
        "player.read",
        "Where the frame's camera is: x, y, z. In third person it is not where the player is.",
    ),
    entry(
        "camera.direction",
        "() -> (number?, number?, number?)",
        "player.read",
        "The way it points, as a line one block long.",
    ),
    entry(
        "camera.set",
        "(view: View?) -> ()",
        "camera",
        "Changes the view, until it is called again; nil gives it back. The fields are listed below. It is the view alone: where the player looks, and what they reach, stay as they are. What several mods change adds up: widths multiply, turns and steps are added, and the perspective is the one set last.",
    ),
    entry(
        "camera.shake",
        "(strength: number, seconds: number) -> boolean",
        "camera",
        "Shakes the view, `strength` degrees at first (10 at most) and dying away over `seconds` (5 at most). False if the mod has 8 shakes going already.",
    ),
    entry(
        "render.world",
        "(name: string, draw: (w: WorldCanvas) -> ()) -> ()",
        "world.draw",
        "Adds a layer drawn in the world, or replaces the mod's layer of that name. `draw` is called every frame in a world, HUD or no HUD, with a canvas whose places are the world's own.",
    ),
    entry(
        "render.remove",
        "(name: string) -> boolean",
        "world.draw",
        "Removes such a layer. True if there was one.",
    ),
    entry(
        "render.shape",
        "(parts: { ShapePart }) -> Shape",
        "world.draw",
        "A shape for `render.place`, kept on the graphics card: made once, it can stand in any number of places at next to no cost. What is seen through lies over what was drawn before it: shapes are drawn in the order they were made. Each part is quads on one image that move together. At most 4096 quads a shape, and 65536 in all of a mod's shapes at once; one no longer held or standing is let go.",
    ),
    entry(
        "render.place",
        "(shape: Shape, x: number, y: number, z: number, look: PlacedLook?) -> Placed",
        "world.draw",
        "Stands a shape in the world, its middle at a place, until it is taken away (`Placed:remove`) or the mod stops. The game draws it each frame without calling the mod: a machine is placed when it is loaded and told of what changes as it changes, not drawn by a layer of `render.world`. Things stay when the player leaves the world: take them away on `leave`. A mod has at most 65536 standing.",
    ),
    entry(
        "render.place_item",
        "(item: number | { [any]: any }, x: number, y: number, z: number, look: PlacedLook?) -> Placed",
        "world.draw",
        "Stands an item in the world, drawn as `w:item` draws it, `scale` blocks across.",
    ),
    entry(
        "render.place_box",
        "(image: Image?, x0: number, y0: number, z0: number, x1: number, y1: number, z1: number, look: PlacedLook?) -> Placed",
        "world.draw",
        "Stands a box between two corners. With an image each face wears it once a block, in pieces along its longest side: a beam. Without, it is filled with the colour, or with `edges` its twelve edges are drawn.",
    ),
    entry(
        "render.place_line",
        "(x0: number, y0: number, z0: number, x1: number, y1: number, z1: number, look: PlacedLook?) -> Placed",
        "world.draw",
        "Stands a line, drawn as `w:line` draws it, `width` blocks wide.",
    ),
    entry(
        "entities.list",
        "(kinds: (string | { string })?) -> { Entity }",
        "entities.read",
        "The other entities the client knows of, each with `id`, `kind` (`player`, `animal`, `mob`, `slime`, `squid`, `item`, `object`, `painting`, or `mod` for a creature a mod added), `x`, `y`, `z`, `yaw` in degrees, for a player or a mod's creature `name`, and for a mob `species`, its number in Beta's entity list (50 a creeper, 56 a ghast). `invisible` is true for one the game draws nothing of. They are where the frame being drawn has them, between two ticks. A creature also has what one is drawn by: `body_yaw`, `head_turn` and `pitch` in degrees, `limb_phase` and `limb_amount` (how far along their stride its legs are, and how wide it is), `hurt` and `dying` (Beta's hurtTime and deathTime), `health`, `flags`, `burning`, and `partial`, how far the frame is into the tick from 0 to 1; a mod's creature has its `shown` numbers of this tick and `shown_before` of the last. The first call may give none: the game fills the list while a mod reads it. With `kinds`, one of the kinds or a list of them, only those are given: ask for what you use, as a world may hold thousands of arrows and each one listed costs time.",
    ),
    entry(
        "inventory.slots",
        "() -> { [number]: Item }?",
        "inventory.read",
        "What the player carries, by Beta's slot numbers: 0 the crafted item, 1 to 4 the crafting square, 5 to 8 the armour from the head down, 9 to 35 the bag and 36 to 44 the hotbar. An empty slot is nil. Nothing outside a world, as with every `inventory` read.",
    ),
    entry(
        "inventory.selected",
        "() -> number?",
        "inventory.read",
        "The hotbar slot in hand, from 1 to 9.",
    ),
    entry(
        "inventory.held",
        "() -> Item?",
        "inventory.read",
        "The item in hand, or nil.",
    ),
    entry(
        "inventory.cursor",
        "() -> Item?",
        "inventory.read",
        "The item the pointer holds in an open container, or nil.",
    ),
    entry(
        "inventory.window",
        "() -> { kind: string, title: string, size: number, slots: { [number]: Item } }?",
        "inventory.read",
        "The container that is open, or nil: its `kind` (`player`, `chest`, `workbench`, `furnace`, `dispenser` or `other`), its title, and its own slots, `size` of them from 0.",
    ),
    entry(
        "inventory.item",
        "(id: number, damage: number?) -> ItemKind?",
        "inventory.read",
        "What an item is: its English name, how many stack, how much use it takes, and whether it is a block. nil if Beta has no such item.",
    ),
    entry(
        "anim.play",
        "(emote: string) -> boolean",
        "anim",
        "Has the player play an emote: one the client knows, by its id (`anim.list`), or one from the mod's pack, by its path under `assets/` ending in `.json`, in any format the emote folder takes, with its models in a `models` folder beside it. Where the server passes emotes on, others see it. False if there is no such emote; the game also plays none while the player sneaks, rides or sleeps.",
    ),
    entry(
        "anim.stop",
        "() -> boolean",
        "anim",
        "Ends the player's emote. False if there is none.",
    ),
    entry(
        "anim.playing",
        "() -> string?",
        "anim",
        "The id of the emote the player is playing, or nil.",
    ),
    entry(
        "anim.list",
        "() -> { { id: string, name: string } }",
        "anim",
        "The emotes the client knows: its own, and those in the player's emote folder.",
    ),
    entry(
        "mods.list",
        "() -> { { id: string, name: string, version: string } }",
        "",
        "The mods that are running, this one among them.",
    ),
    entry(
        "mods.export",
        "(name: string, offered: ((...any) -> ...any)?) -> ()",
        "",
        "Lets the other mods call a function of this one by `name`; nil takes it back. A mod offers at most 64.",
    ),
    entry(
        "mods.call",
        "(id: string, name: string, ...any) -> ...any",
        "",
        "Calls a function another mod offers and returns what it returns. What passes is copied, as plain data, 16 values at most each way. It runs in the other mod, for 2 seconds at most, and that time is the caller's too; a mod that runs past it is stopped. Raises an error if the mod is not running, offers no such function, fails, or is itself waiting for this call. Load after a mod by naming it in `depends`.",
    ),
    entry(
        "blocks.add",
        "(id: number, block: { [string]: any }?) -> ()",
        "content",
        "Adds a block to the game's own, by a number from 97 to 255 that Beta does not use: the game digs, drops, places, lights and draws it as it does Beta's, in singleplayer and wherever a world holds one. nil takes it away. `name` is what players read, with `names` by the item's damage; `subtypes` has the item keep the block's metadata. `shape` is `cube` (the default), `cutout` (a cube with holes in its picture, as leaves), `clear` (a cube seen through, as ice), `cross` (a plant), `torch` or `pane` (a thin sheet, as a portal); `solid` says whether it stops what walks into it. `tile` is its picture for every face, from the terrain atlas or `oxide.assets.tile`, and `tiles` names faces (`top`, `bottom`, `side`, `north`, `south`, `west`, `east`) or, by metadata, a tile or such a table; `color` and `colors` by metadata tint it. `hardness`, `resistance`, `slipperiness` and `sound` (`stone`, `wood`, `gravel`, `grass`, `cloth`, `sand`, `glass`) are Beta's. `light` is what it gives, 0 to 15, and `opacity` what it stops, 0 to 255. `tool` (`pickaxe`, `shovel`, `axe`, `sword`, `hoe`) digs it faster, `level` is the least that harvests it (0 wood, 1 stone, 2 iron, 3 diamond) and `needs_tool` leaves nothing without one. `drops` is what it leaves, `{ item, count, damage, metadata }` or a list of them with the first that fits its metadata taken, `count` a number or `{ least, most }`; false for nothing, itself if left out. `on` lists the blocks it must stand on, `placed` is metadata set on one a player puts down, `fuel` the ticks its item burns, `ticks` has its random ticks told as `block_ticked` and `usable` its use as `block_used`: true, or a list of the metadata at which it is (an item that puts the block itself down is still placed against it, and with `lets_place` any item that puts a block down is). `redstone` has it able to give redstone power (`world.set_power`), and wire join it; such a block is not a full cube to redstone, so torches and wire do not stand on it and power does not go through it, as from Minecraft 1.5 on. `item` is how its item is drawn in the hand, in a slot, dropped and worn, for a block drawn as a model of its own (`tiles.look`): boxes as `blocks.shape` takes them, `{ boxes = ..., states = ... }`, each face's tile the box's or the block's own; a cube of its tiles if left out. A mod adds at most 96.",
    ),
    entry(
        "items.add",
        "(id: number, item: { [string]: any }?) -> ()",
        "content",
        "Adds an item, by a number from 360 to 31999 that is not 2256 or 2257: nil takes it away. `name`, `names` by damage and `subtypes` are as a block's. `icon` is its picture, a tile from `oxide.assets.item_tile`, with `icons` by damage; or `tile`, with `tiles` by damage, draws it from the terrain atlas (Beta's tiles or `oxide.assets.tile`) as a sapling's item is drawn, which leaves the sheet of items for others. `stack` is how many stack (64 if left out) and `durability` how much use it takes. `tool` is `{ kind, speed, level }`: it digs what Beta's tool of that kind and level digs, at its own speed, and the mods' blocks made for its kind. `attack` is what a hit with it takes in half hearts, `food` what eating it heals, `places` a block it puts down (an id, or `{ id, metadata }`), `fuel` the ticks it burns, `handheld` has it held by its handle as a tool is, and `usable` has its use told as `item_used` and nothing else done with the click. `armor` has it worn: `{ slot, points, like }`, `slot` one of `head`, `chest`, `legs` and `feet`, `points` what it keeps off as Beta's armour does (a helmet's and boots' 3, a chestplate's 8 and leggings' 6 if left out), wearing out by its `durability`, and `like` the armour of Beta's it is drawn as on the body (`leather`, `chain`, `iron`, `diamond` or `gold`; iron if left out). `shape` draws it as boxes in a slot, in the hand, dropped and worn, as a block's item is: boxes as `blocks.shape` takes them, `{ boxes = ..., states = ... }` with `states` by damage up to 15, each face's tile the box's or, for an item drawn from the terrain atlas (`tile`), its own. A mod adds at most 512.",
    ),
    entry(
        "items.claim",
        "(item: number, block: number?) -> ()",
        "content",
        "Takes the use of an item for the mod's own: when the player uses `item` on `block`, or anywhere at all if no block is given, the game does nothing with the click but tell the mods (`item_used`). It may be one of Beta's items: a bucket of water on glowstone, say. A mod takes at most 256.",
    ),
    entry(
        "recipes.add",
        "(recipe: { [string]: any }) -> ()",
        "content",
        "Adds a recipe to the crafting grid or the furnace. `output` is what is made: an item's id, or `{ id, count, damage }`. A shaped recipe has `shape`, one to three rows of letters with a space for an empty cell, and `key`, what each letter is: an id, or `{ id, damage }` (any damage if left out). A shapeless one has `ingredients`, a list of the same. `smelt` is the id of what a furnace smelts into `output`. Beta's own recipes come first where both fit. A mod adds at most 1024, which go when it stops.",
    ),
    entry(
        "recipes.craft",
        "(grid: { [any]: any }) -> { [string]: any }?",
        "content",
        "What a crafting grid makes, as an auto-crafting table works it out: the grid's cells 1 to 9 row by row (1 to `size` squared with `size`, 3 if left out), each an id, `{ id, count, damage }`, or nil or false for an empty cell. Beta's recipes are tried first, then the mod's own, then those of the other mods the game has. Gives the stack made, as `inventory.slots` gives one, or nil. Nothing is used up.",
    ),
    entry(
        "recipes.smelt",
        "(item: number | { number }) -> { [string]: any }?",
        "content",
        "What a furnace makes of an item, Beta's or a mod's, as `inventory.slots` gives a stack; nil for what does not smelt.",
    ),
    entry(
        "items.burn_time",
        "(item: number | { number }) -> number",
        "content",
        "The ticks an item burns in a furnace (TileEntityFurnace.getItemBurnTime), with the mods' `fuel`; 0 for what does not burn.",
    ),
    entry(
        "blocks.info",
        "(id: number, metadata: number?) -> { [string]: any }?",
        "content",
        "What the game knows of a block, Beta's or a mod's, by its id: `name`, `hardness` (-1 for what cannot be broken), `resistance`, `solid` (Material.isSolid: what liquids stop at), `opaque` (a whole cube that hides the faces beside it), `liquid` (`water`, `lava` or a mod's liquid's name), `light` it gives, `opacity` to light, `by_hand` (a hand harvests it) and `mod` (a mod added it). nil for an id no block has.",
    ),
    entry(
        "items.info",
        "(item: number | { number }) -> { [string]: any }?",
        "content",
        "What the game knows of an item, Beta's or any mod's, by its id and damage: `id`, `damage`, `name`, `mod` (the id of the mod that added it; nil for Beta's), `block` (it is a block's item), `subtypes` (its damage makes it another thing), `stack` and `durability` (0 for what does not wear). nil for a number no item has. With it a mod can use another's items as its own: in recipes, in what it lets through, in what it draws.",
    ),
    entry(
        "items.find",
        "(name: string) -> { { [string]: any } }",
        "content",
        "Every item, Beta's and the mods', named so (in English, case and spaces at the ends ignored), as `items.info` gives each: how a mod finds another mod's item without knowing its number. Empty if none is.",
    ),
    entry(
        "items.list",
        "(mod: string?) -> { { [string]: any } }",
        "content",
        "Every item there is, in the order HowManyItems lists them, as `items.info` gives each: Beta's, then the mods', each kind of an item with subtypes. `mod` keeps only those a mod added, by its id; \"\" only Beta's.",
    ),
    entry(
        "liquids.add",
        "(id: number, liquid: { [string]: any }?) -> ()",
        "content",
        "Adds a liquid that flows, as two blocks: flowing at `id` and still at `id + 1`, as Beta's water is 8 and 9 (so `id` is from 97 to 254 and both are free). nil takes it away. It spreads, settles and is drawn as water does, and it is water to everything that asks what a block is made of (swimming in it, its current, the view under it, putting out fire, an empty bucket), or lava with `like = \"lava\"`; it spreads into its own kind alone, so it and water keep out of each other's way, and hardens nothing. `name` is what players read. `still` is the tile of its resting surface and bottom and `flowing` of its sides and running surface (the still one if left out), from the terrain atlas or `oxide.assets.tile`. `rate` is the ticks between its steps (water's 5, lava's 30), `reach` how many blocks it runs from a source (water's 7, lava's 3), `infinite` whether two sources make a third as water's do (water's way if left out), `light` what it gives and `opacity` what it stops. `bucket` is an item of the mod's, added with `items.add`: an empty bucket takes a source of it into that item, and that item pours one. Its blocks leave nothing and are not listed in HowManyItems or the creative inventory.",
    ),
    entry(
        "dimensions.add",
        "(id: number, dimension: { [string]: any }?) -> ()",
        "content",
        "Adds a dimension to singleplayer, by a number from 1 to 127: nil takes it away. Its chunks are kept in the world's `DIM<id>` folder, as the Nether's are in `DIM-1`. `name` is what the loading screen calls it (\"the Aether\"). `land` is `{ stone, top, filler }`: islands of `stone` floating in an empty sky, as Beta's unused sky dimension has them, topped with `top` over `filler`. `features` are what is put on them, in order, each a table with a `kind`: `lake` (`liquid`, `chance`), `vein` (`block`, `size`, `count`, `below`), `plants` (`block`, `count`, `chance`), `cloud` (`block`, `size`, `flat`, `chance`, `from`, `span`), `shelf` (`block`, `chance`, `below`), `trees` (`count`, `kinds`: each `{ log, leaves, tall, weight }`) and `spring` (`liquid`, `count`); a block is an id or `{ id, metadata }`, `chance` is one chunk in so many and `count` so many tries a chunk. `sky` and `fog` are colours as `0xRRGGBB`, `time` an hour it always is (6000 noon), `clouds` their height or false, `weather` whether it rains, and `below` `{ dimension, y }`: where a player who falls out of the bottom comes out. None of Beta's creatures spawn there. A mod adds at most 4.",
    ),
    entry(
        "assets.item_tile",
        "(path: string) -> number",
        "content",
        "Puts a picture from the mod's pack on the sheet of items, in one of the tiles Beta leaves unused, and returns the tile's number for an item's `icon`. The picture is fitted to the sheet's tiles and is 256 pixels a side at most. All the mods together fill at most 102; the tiles are free again when the mod stops.",
    ),
    entry(
        "tiles.set",
        "(x: number, y: number, z: number, data: any) -> boolean",
        "world.write",
        "Keeps data of the mod's own with one of the blocks a mod added, in a singleplayer world, as a chest keeps its items: plain data as `storage.set` takes, 256 KiB at most written out. The game saves it with the block's chunk and gives it back when the chunk is loaded (`tile_loaded`), and it goes when the block does (`tile_removed`), but not when only its metadata changes. nil forgets it. It is done after the script returns, and only where the block is a mod's in a loaded chunk; another mod's data is not changed. False as `world.set_block` is.",
    ),
    entry(
        "tiles.look",
        "(x: number, y: number, z: number, boxes: { { any } }?, solid: boolean?) -> boolean",
        "world.write",
        "Draws one of the blocks a mod added, where it stands in a singleplayer world, as boxes of its own, in place of how its kind is drawn: the boxes are as `blocks.shape` takes them, with a face's tile false for a face not drawn. Unless `solid` is false they are also what bumps into the block, and in any case what a player points at, the box the ray meets first: a pipe's centre and its arms. The look is kept with the mod's tile there (`tiles.set`), which is made with nil data if there is none, saved with it, and drawn from the first time its chunk is; it goes with the block, or with nil. Give the block a shape of its kind that is not a whole cube, such as `cutout`, so the blocks beside it show their faces. False as `tiles.set` is.",
    ),
    entry(
        "world.container",
        "(x: number, y: number, z: number) -> { kind: string, size: number, slots: { [number]: { [string]: any } } }?",
        "world.read",
        "The chest, furnace or dispenser at a place in a singleplayer world, read while the game runs the mod (its events, `tick` and timers): `kind` is `chest`, `furnace` or `dispenser`, and `slots` holds each stack as `inventory.slots` does, by its slot from 0 (a furnace's are what it burns, its fuel and what it made). One half of a double chest is the chest at that place alone. nil elsewhere, and outside the game's turn.",
    ),
    entry(
        "world.set_slot",
        "(x: number, y: number, z: number, slot: number, item: (number | { number })?) -> boolean",
        "world.write",
        "Puts a stack in a slot of the chest, furnace or dispenser at a place, or empties it with nil, at once, in a singleplayer world while the game runs the mod. False where there is no such container or slot, outside the game's turn, or when the mod has asked too much at once.",
    ),
    entry(
        "world.powered",
        "(x: number, y: number, z: number) -> (boolean?, boolean?)",
        "world.read",
        "Whether redstone powers a block, in a singleplayer world while the game runs the mod: first through the blocks beside it as a door or a dispenser is (`isBlockIndirectlyGettingPowered`), then straight from a wire, torch or lever as a block of iron would carry it on (`isBlockGettingPowered`). Nothing outside the game's turn.",
    ),
    entry(
        "world.set_power",
        "(x: number, y: number, z: number, on: boolean) -> boolean",
        "world.write",
        "Has a block a mod added with `redstone = true` give redstone power to all six sides, or stop, at once, in a singleplayer world while the game runs the mod; the wires and blocks beside it are told. The power is forgotten when the block goes or its chunk is unloaded. False for any other block, outside the game's turn, or when the mod has asked too much at once.",
    ),
    entry(
        "world.harvest",
        "(x: number, y: number, z: number, effects: boolean?) -> { { [string]: any } }?",
        "world.write",
        "Breaks a block at once in a singleplayer world while the game runs the mod, and gives back the stacks it would have dropped, as a player's hand would break it, rather than dropping them: the mod does with them what it will. `effects`, true if left out, has the block's sound and pieces shown. nil for air, bedrock, liquids, a place no chunk holds, outside the game's turn, or when the mod has asked too much at once.",
    ),
    entry(
        "world.items",
        "(x0: number, y0: number, z0: number, x1: number, y1: number, z1: number) -> { { [string]: any } }",
        "world.read",
        "The items lying in a box of a singleplayer world, 64 blocks a side at most, while the game runs the mod; with the arrows players shot that stick in the ground. Each has its entity's `id`, `x`, `y`, `z`, its speed `vx`, `vy`, `vz`, `item` as `inventory.slots` gives a stack, `delay` (ticks until a player can pick it up) and `age` (ticks it has lain), and `arrow` for an arrow. Empty outside the game's turn.",
    ),
    entry(
        "world.take",
        "(entity: number) -> { [string]: any }?",
        "world.write",
        "Takes an item or a stuck arrow that `world.items` found out of a singleplayer world, at once, and gives back its stack. nil when it is gone, outside the game's turn, or when the mod has asked too much at once.",
    ),
    entry(
        "entities.add",
        "(name: string, kind: { [string]: any }?) -> ()",
        "content",
        "Adds a kind of creature to singleplayer, by a name of the mod's own (`moa`; 1 to 32 of `a-z`, `0-9` and `_`): nil takes it away. The game moves it, lets the player point at it and hit it, has it burn, drown and fall as Beta's creatures do, saves it with its chunk and shows it in `entities.list`; the mod draws it (`oxide.render.world`, `w:model`) and tells it what to do (`entities.mine`, `entities.set`) each `world_tick`. `width` and `height` are its box (0.6 by 1.8 if left out), `health` what it starts with (10), `speed` Beta's moveSpeed (0.7), `strength` what its hit takes (2) and `step` how high a step it walks up without a jump (0.5 of a block, 2 at most). `mind` is what the game thinks for it: `none` (the default: the mod steers it), `animal` (it strolls and looks about, as a pig) or `monster` (it also hunts the player it sees and hits them when near, as a zombie). `gait` is how it moves: `walk` (the default: weight, steps, swimming), `fly` (no weight, slowed by the air, as a ghast), `drift` (where its speed takes it, stopped by blocks) or `ghost` (through anything). `monster` has it gone in Peaceful and its hits grow with the difficulty; `fireproof`, `breathes_water`, `knockback` (true), `despawns` (true: far from the player it is gone) and `fall_damage` (true) are as they read. `body = false` is for what only flies about: nothing can point at it, bump into it or shoot it. `invulnerable` has nothing hurt it but the mod: a hit is told (`entity_attacked`) and `entities.hurt` does what the mod decides. `drops` is what it leaves, `{ item, count, damage }` or a list of them, `count` a number or `{ least, most }`; `sounds` is `{ idle, hurt, death }` by Beta's names, at `volume`. A mod adds at most 64, and the mods together 255.",
    ),
    entry(
        "entities.spawn",
        "(name: string, x: number, y: number, z: number, options: { yaw: number?, data: any }?) -> number?",
        "world.write",
        "Puts a creature in a singleplayer world, its feet at a place, while the game runs the mod (its events, `tick` and timers): one of the mod's own kinds by its name, another mod's as `mod:name`, or one of Beta's by Beta's name (`Pig`, `Zombie`). `data` is plain data kept with it, as `storage.set` takes, 16 KiB at most written out, and saved with it. Gives its id, or nil where no chunk is loaded, outside the game's turn, or when the mod has 512 of its own in the world.",
    ),
    entry(
        "entities.mine",
        "() -> { Creature }",
        "world.read",
        "The mod's own creatures in the singleplayer world, as they are this tick, while the game runs the mod; empty outside its turn. Each has `id`, `name` (`mod:name`), `x`, `y`, `z` (its feet), its speed `vx`, `vy`, `vz` in blocks a tick, `yaw` and `pitch` in degrees, `width`, `height`, `health`, `hurt` and `dying` (Beta's hurtTime and deathTime), `on_ground`, `in_water`, `collided` (it walked into something), `fire`, `ticks` it has lived, `fall` (how far it has fallen), `target` and `rider` (0 for the player, or an entity's id), `riding`, `flags`, `data`, `shown` (eight numbers of the mod's own, for how it is drawn), `has_path`, and its steering `strafe`, `forward` and `jumping`.",
    ),
    entry(
        "entities.near",
        "(x0: number, y0: number, z0: number, x1: number, y1: number, z1: number) -> { Creature }",
        "world.read",
        "Every creature in a box of a singleplayer world, 128 blocks a side at most, Beta's and the mods', as `entities.mine` gives them (`name` is Beta's for Beta's: `Pig`); what a thing a mod throws may hit. Empty outside the game's turn.",
    ),
    entry(
        "entities.get",
        "(id: number) -> Creature?",
        "world.read",
        "One creature by its id, as `entities.mine` gives it; nil when it is gone or outside the game's turn.",
    ),
    entry(
        "entities.set",
        "(id: number, change: { [string]: any }) -> boolean",
        "world.write",
        "Changes a creature in a singleplayer world, at once, while the game runs the mod: only what is given. `x`, `y`, `z` move it; `vx`, `vy`, `vz` are its speed (10 at most each way); `yaw`, `pitch`, `health`, `fire`, `fall` and `flags` are as `entities.mine` reads them. `strafe`, `forward` (each from -1 to 1 as a player's keys are) and `jump` steer one that walks or flies, for this tick: the game moves it by them at its kind's speed. `target` is `\"player\"`, an entity's id, or false for nobody: a `monster` goes after it. `path` is `{ x, y, z }`, a place it walks to by the game's own path finding as far as 32 blocks, or false. `data` replaces what is kept with it (false for none), `shown = { [n] = number }` sets some of its eight shown numbers, `width` and `height` give it a box of its own, `persistent` keeps it from going when the player is far away, and `think = false` has the game leave a creature with a mind to its mod, until it is true again: one being ridden. False for no such creature, outside the game's turn, or when the mod has asked too much at once.",
    ),
    entry(
        "entities.remove",
        "(id: number) -> boolean",
        "world.write",
        "Takes a creature out of a singleplayer world, leaving nothing behind. False as `entities.set` is.",
    ),
    entry(
        "entities.hurt",
        "(id: number, amount: number, from: { number }?, player: boolean?) -> boolean",
        "world.write",
        "Hits a creature for `amount` half hearts, Beta's or a mod's, as a blow from the place `{ x, y, z }` does: thrown back from there, red for half a second, and unharmed by a second hit as weak within that time. With `player` it is the player's doing, as their sword's is: a monster turns on them. It is the one thing that hurts an `invulnerable` kind. False if it took nothing, and as `entities.set` is.",
    ),
    entry(
        "player.hurt",
        "(amount: number, options: { x: number?, y: number?, z: number?, by: number? }?) -> boolean",
        "player.move",
        "Hits the player for `amount` half hearts in singleplayer, before their armour takes its share, while the game runs the mod: from a place, which throws them back, and by the entity `by` if one did it. Creative mode takes nothing. False if they took nothing, on a server, or outside the game's turn.",
    ),
    entry(
        "player.heal",
        "(amount: number) -> boolean",
        "player.move",
        "Gives the player half hearts back in singleplayer, up to the most they may have. False for the dead, on a server, or outside the game's turn.",
    ),
    entry(
        "player.set_max_health",
        "(health: number) -> boolean",
        "player.move",
        "The most health the player may have in singleplayer, in half hearts: Beta's is 20, and 200 the most. It lasts until the world is left, so set it again at `join`; the game's own hearts show the first 20. False on a server or outside the game's turn.",
    ),
    entry(
        "player.mount",
        "(id: number?) -> boolean",
        "player.move",
        "Sets the player on a creature's back in singleplayer, as on a saddled pig, or with nil (or the creature they ride) down again. The creature goes where it goes: a mod steers its own by the player's keys (`input.is_down`, `entities.set`). False as `player.hurt` is.",
    ),
    entry(
        "player.mounted",
        "() -> number?",
        "player.read",
        "The id of what the player rides in singleplayer, while the game runs the mod; nil for nothing.",
    ),
    entry(
        "world.explode",
        "(x: number, y: number, z: number, size: number, flaming: boolean?) -> boolean",
        "world.write",
        "An explosion at a place in a singleplayer world, at once, while the game runs the mod: TNT's size is 4, a creeper's 3, and 16 the most; with `flaming` it leaves fire. False where no chunk is loaded or outside the game's turn.",
    ),
    entry(
        "world.strike",
        "(x: number, y: number, z: number) -> boolean",
        "world.write",
        "A lightning bolt at a block of a singleplayer world, as a storm's: seen and heard, and it harms what stands there. False as `world.explode` is.",
    ),
    entry(
        "assets.parts",
        "(model: { [string]: any }) -> Model",
        "ui",
        "A model made of parts as Beta's own are (ModelRenderer), for `w:model`: a creature's model ported box for box. `texture` is an image from `oxide.assets.image`, counted `width` by `height` texels (64 by 32 if left out). `parts` lists them, each `{ name, pivot = { x, y, z }, rotation = { x, y, z }, parent, boxes }`: the pivot is setRotationPoint's, in sixteenths of a block with y downwards from 24 at the feet, the rotation in radians, `parent` the name of an earlier part it turns with, and each box `{ x, y, z, width, height, depth, u = , v = , inflate = , mirror = }` as addBox takes it, from the pivot, unfolded on the texture from `u`, `v`. 64 parts of 32 boxes at most.",
    ),
    entry(
        "world.set_block",
        "(x: number, y: number, z: number, id: number, metadata: number?) -> boolean",
        "world.write",
        "Has a block of a singleplayer world be another, the blocks beside it told as when a player places one; 0 is air. While the game runs the mod (its events, `tick` and timers) it is done at once, and `world.block` reads it back; otherwise after the script returns. False on a server, whose world is its own, outside a world, or when the mod has asked too much at once.",
    ),
    entry(
        "world.fill",
        "(x0: number, y0: number, z0: number, x1: number, y1: number, z1: number, id: number, metadata: number?) -> boolean",
        "world.write",
        "Has every block of the box between two corners be one block, in a singleplayer world: 32768 blocks at most. False as `world.set_block` is.",
    ),
    entry(
        "world.drop",
        "(x: number, y: number, z: number, item: number | { number }, speed: { number }?, delay: number?) -> boolean",
        "world.write",
        "Drops an item in a singleplayer world: an id, or `{ id, count, damage }`. `speed`, `{ vx, vy, vz }` in blocks a tick (10 at most each way), throws it as a dispenser or a pipe does; left out, it is tossed a little as Beta tosses what a block drops. `delay` is the ticks before a player can pick it up, 10 if left out. False as `world.set_block` is.",
    ),
    entry(
        "world.grow_tree",
        "(x: number, y: number, z: number, tree: { [string]: any }) -> boolean",
        "world.write",
        "Grows a tree at a place in a singleplayer world, in place of whatever plant stands there, which stays if the tree has no room: `log` and `leaves` are blocks (an id, or `{ id, metadata }`), `tall` has a tall trunk under a ball of leaves rather than Beta's small round tree, and `soil` lists the block it grows on and the one that is left under it. False as `world.set_block` is.",
    ),
    entry(
        "player.travel",
        "(dimension: number, x: number?, y: number?, z: number?) -> boolean",
        "player.move",
        "Sends the player to another dimension in singleplayer: 0 the Overworld, -1 the Nether, or one a mod added. They come out at `x` and `z`, their own if left out, and at `y` or else on top of the land there, the nearest in the land that is built about them (120 blocks); the game builds the land behind a loading screen and then tells the mods (`arrived`). To the dimension they are in, it only sets them down at the place given. False on a server, outside a world, or for a dimension there is not.",
    ),
    entry(
        "player.launch",
        "(vx: number, vy: number, vz: number) -> boolean",
        "player.move",
        "Has the player move at a speed, in blocks a tick and at most 10 each way, and forgets how far they have fallen: a block that throws them up, or lets them down gently. Singleplayer only; false elsewhere.",
    ),
    entry(
        "inventory.give",
        "(item: number | { number }) -> boolean",
        "inventory.write",
        "Gives the player an item in singleplayer: an id, or `{ id, count, damage }`. What does not fit is dropped at their feet. False on a server or outside a world.",
    ),
    entry(
        "inventory.set",
        "(slot: number, item: (number | { number })?) -> boolean",
        "inventory.write",
        "Puts an item in one of the player's slots in singleplayer, by Beta's numbers from 5 to 44 (5 to 8 the armour from the head down, 36 to 44 the hotbar), or empties it with nil. False on a server or outside a world.",
    ),
];

/// What the events give their handlers, in the order of `EVENTS`.
#[cfg(test)]
pub const EVENT_DOCS: [(&str, &str, &str); 32] = [
    (
        "tick",
        "()",
        "A twentieth of a second of play. Not sent outside a world or while singleplayer is paused.",
    ),
    (
        "frame",
        "(seconds: number)",
        "A frame is about to be drawn, `seconds` after the last.",
    ),
    (
        "join",
        "(world: { singleplayer: boolean, server: string? })",
        "The player entered a world.",
    ),
    ("leave", "()", "The player left the world."),
    (
        "chat",
        "(text: string)",
        "A line of chat arrived from the server (feature `chat.read`). Passwords in it are blanked.",
    ),
    (
        "dimension",
        "(dimension: number)",
        "The player went to another dimension: 0 the overworld, -1 the Nether.",
    ),
    ("respawn", "()", "The player is alive again after dying."),
    (
        "resize",
        "(width: number, height: number)",
        "The GUI is another size, in its units: the window was resized or the scale changed.",
    ),
    (
        "chunk_loaded",
        "(x: number, z: number)",
        "A chunk can be read: it was loaded, or came within 10 chunks of the player. Its blocks begin at `x * 16`, `z * 16`. On joining, every chunk already there is told of.",
    ),
    (
        "chunk_unloaded",
        "(x: number, z: number)",
        "A chunk can no longer be read.",
    ),
    (
        "block_changed",
        "(x: number, y: number, z: number, id: number, metadata: number, old_id: number, old_metadata: number)",
        "A block within that reach is another than it was. A chunk where more than 512 change at once is told of as unloaded and loaded.",
    ),
    (
        "entity_added",
        "(entity: Entity)",
        "An entity came into view, as `entities.list` gives it. On joining, those already there are told of.",
    ),
    (
        "entity_removed",
        "(id: number)",
        "An entity went out of view or is gone.",
    ),
    (
        "emote_started",
        "(id: string)",
        "The player began an emote.",
    ),
    ("emote_ended", "(id: string)", "The player's emote ended."),
    (
        "block_ticked",
        "(x: number, y: number, z: number, id: number, metadata: number)",
        "A block a mod added with `ticks` was given a random tick in singleplayer, as Beta gives a sapling its own.",
    ),
    (
        "block_broken",
        "(x: number, y: number, z: number, id: number, metadata: number, tool: number)",
        "The player dug out a block a mod added, or any block with a tool a mod added, in singleplayer: `tool` is the item in hand, 0 for none.",
    ),
    (
        "block_used",
        "(x: number, y: number, z: number, id: number, metadata: number, face: number, item: Item?)",
        "The player used a block a mod added with `usable`, in singleplayer: on `face` of it (0 bottom, 1 top, 2 north, 3 south, 4 west, 5 east), with `item` in hand.",
    ),
    (
        "block_placed",
        "(x: number, y: number, z: number, id: number, metadata: number, face: number, item: Item, yaw: number, pitch: number)",
        "The player put down a block a mod added, in singleplayer: against `face` of the block they clicked (0 bottom to 5 east, as `block_used` has them), from `item`, an item of the block's own or one that `places` it, while looking at `yaw` and `pitch` degrees as `player.look` gives them. What a block of Minecraft's turns to face the player by (onBlockPlacedBy) is the mod's to do here.",
    ),
    (
        "item_used",
        "(item: Item, x: number?, y: number?, z: number?, face: number?)",
        "The player used an item a mod added with `usable`, or one a mod took the use of (`items.claim`), in singleplayer: on a face of the block at `x`, `y`, `z`, or on nothing.",
    ),
    (
        "arrived",
        "(dimension: number, x: number, y: number, z: number)",
        "The player came out in a dimension, in singleplayer, the land about them built: through a portal, by `player.travel`, or back from the dead.",
    ),
    (
        "world_tick",
        "(time: number)",
        "The singleplayer world ticked, and its time is now `time`. Told once for every tick the world runs, as many as it ran since the mods' last turn and none while it is paused or loading, so a machine that works by the world's ticks keeps its pace whatever the frame rate. The mods' own `tick` keeps time by the clock instead.",
    ),
    (
        "chunk_generated",
        "(x: number, z: number, dimension: number, seed: number)",
        "A chunk of a singleplayer world was made for the first time, at chunk `x`, `z` (blocks `x * 16` to `x * 16 + 15`), and Beta's decorations (ores, trees, lakes) were put on it. As Beta decorates, the chunks east, south and south-east of it are loaded too, so what a mod puts in the 16 by 16 blocks from `x * 16 + 8`, `z * 16 + 8` fits however it straddles them: oil wells, springs. `seed` is the chunk's own, the same each time the same world is made, for a mod's own random numbers. Told in the game's turn, so `world.set_block` is done at once.",
    ),
    (
        "tile_loaded",
        "(x: number, y: number, z: number, data: any, id: number, metadata: number)",
        "A block holding data of the mod's own (`tiles.set`) came into the singleplayer world with its chunk, with the data as it was saved and the block it is kept with. A mod that starts while a world is open is told of each of its tiles there. Only the mod whose data it is hears of it.",
    ),
    (
        "tile_unloaded",
        "(x: number, y: number, z: number)",
        "That block's chunk left the world, saved with the data it held, or the player went to another dimension.",
    ),
    (
        "tile_removed",
        "(x: number, y: number, z: number, data: any, id: number, metadata: number)",
        "That block is gone, broken or replaced by another, and its data with it: `data` is the last it held and `id` and `metadata` the block that was there. A change of the block's metadata alone keeps the data.",
    ),
    (
        "entity_hurt",
        "(id: number, name: string, amount: number, by: (number | string)?, health: number)",
        "A creature of the mod's own (`entities.add`) was hurt and lives, with `health` left: `by` is `\"player\"`, the id of the entity that hit it, or nil for a fall, fire and the like. Only the mod whose creature it is hears of it, as with the three below.",
    ),
    (
        "entity_attacked",
        "(id: number, name: string, amount: number, by: (number | string)?, x: number?, y: number?, z: number?)",
        "A creature of a kind that only its mod hurts (`invulnerable`) was hit, for what would have been `amount`, from the place given if the hit came from one. Nothing was done to it: `entities.hurt` does what the mod decides.",
    ),
    (
        "entity_died",
        "(id: number, name: string, x: number, y: number, z: number, by: (number | string)?, data: any, shown: { number })",
        "A creature of the mod's own died of a hit, at a place, with the data and the shown numbers it had. What its kind `drops` is dropped already; the creature itself is gone a second later.",
    ),
    (
        "entity_used",
        "(id: number, name: string, item: Item?)",
        "The player used a creature of the mod's own (the right mouse button), with `item` in hand: a saddle put on, a creature fed or mounted (`player.mount`).",
    ),
    (
        "player_hurt",
        "(amount: number, by: number?, health: number)",
        "The player was hurt in singleplayer, by `amount` half hearts after their armour, and has `health` left: by the entity `by`, or by a fall, fire and the like.",
    ),
    (
        "attack",
        "(id: number, name: string, item: Item?, health: number)",
        "The player hit a creature in singleplayer, Beta's (`name` is Beta's: `Pig`) or a mod's (`mod:name`), with `item` in hand, and it has `health` left: what a sword of a mod's own does beyond its hit (`entities.set`, `entities.hurt`, `world.strike`).",
    ),
];

/// The canvas a HUD layer or a screen draws with.
#[cfg(test)]
pub const CANVAS: [(&str, &str, &str); 18] = [
    (
        "text",
        "(self: Canvas, x: number, y: number, text: string, color: number?, options: { shadow: boolean?, alpha: number?, font: Font? }?) -> ()",
        "Draws text in the game's font with its shadow, in `0xRRGGBB` (white if left out), or in a `font` of the mod's. `§` colour codes work.",
    ),
    (
        "rect",
        "(self: Canvas, x: number, y: number, width: number, height: number, color: number?, alpha: number?) -> ()",
        "Fills a rectangle; `alpha` from 0 to 1.",
    ),
    (
        "item",
        "(self: Canvas, item: number | { [any]: any }, x: number, y: number, options: { size: number?, alpha: number? }?) -> ()",
        "An item's icon over a square from `x`, `y`, `size` units a side (16, a slot's, if left out), as the game's slots show one: a block that is a whole cube turned to show its top and sides, anything else flat, and the count in the corner when there are more than one. `item` is an id, `{ id, count, damage }` or a stack as `inventory.slots` gives one.",
    ),
    (
        "head",
        "(self: Canvas, name: string, x: number, y: number, size: number, alpha: number?) -> ()",
        "A player's head from the front, hat and all, `size` units a side with its middle at `x`, `y`. A player whose skin the client has not got, as before it comes, has the texture pack's; names are taken in any case.",
    ),
    (
        "image",
        "(self: Canvas, image: Image, x: number, y: number, width: number, height: number, options: { u0: number?, v0: number?, u1: number?, v1: number?, color: number?, alpha: number?, filter: string? }?) -> ()",
        "Draws an image or a map over a rectangle. `u0`, `v0`, `u1`, `v1` choose the part shown, from 0 to 1 across the image; `color` tints it.",
    ),
    (
        "quad",
        "(self: Canvas, image: Image?, corners: { number }, color: number?, alpha: number?) -> ()",
        "Draws a four-cornered shape. `corners` holds 16 numbers: `x`, `y`, `u`, `v` for each corner in order round the shape. With nil for the image the shape is filled with the colour.",
    ),
    (
        "push",
        "(self: Canvas) -> ()",
        "Remembers the transform, for `pop` to bring back. At most 32 deep.",
    ),
    (
        "pop",
        "(self: Canvas) -> ()",
        "Brings back the transform the matching `push` remembered.",
    ),
    (
        "translate",
        "(self: Canvas, x: number, y: number) -> ()",
        "Moves what is drawn next. Transforms apply as OpenGL's do: the last one given is applied to the shape first.",
    ),
    (
        "rotate",
        "(self: Canvas, degrees: number) -> ()",
        "Turns what is drawn next about the origin, clockwise on the screen.",
    ),
    (
        "scale",
        "(self: Canvas, x: number, y: number?) -> ()",
        "Scales what is drawn next from the origin; `y` is `x` if left out.",
    ),
    (
        "mask",
        "(self: Canvas, image: Image, x: number, y: number, width: number, height: number, keep: string?) -> ()",
        "Hides what is drawn next by an image placed over a rectangle: with `clear` (the default) it shows only where the image is clear, with `solid` only where it is solid. Outside the rectangle counts as clear. One mask at a time.",
    ),
    ("unmask", "(self: Canvas) -> ()", "Ends the mask."),
    (
        "clip",
        "(self: Canvas, x: number, y: number, width: number, height: number) -> ()",
        "Holds what is drawn next to a rectangle: what would stick out of it is cut off. It turns and scales with the transform. One inside another holds to both, at most 16 deep.",
    ),
    (
        "unclip",
        "(self: Canvas) -> ()",
        "Ends the innermost such rectangle.",
    ),
    (
        "measure",
        "(self: Canvas, text: string, font: Font?) -> number",
        "The width `text` would be drawn at.",
    ),
    ("width", "number", "The window's width in GUI units."),
    ("height", "number", "The window's height in GUI units."),
];

/// The canvas a layer in the world draws with (`oxide.render.world`).
#[cfg(test)]
pub const WORLD_CANVAS: [(&str, &str, &str); 8] = [
    (
        "line",
        "(self: WorldCanvas, x0: number, y0: number, z0: number, x1: number, y1: number, z1: number, look: Look?) -> ()",
        "A line, its flat side to the camera, `width` blocks wide (0.03 if left out).",
    ),
    (
        "box",
        "(self: WorldCanvas, x0: number, y0: number, z0: number, x1: number, y1: number, z1: number, look: Look?) -> ()",
        "The box between two corners, filled, or with `edges` its twelve edges as lines.",
    ),
    (
        "quad",
        "(self: WorldCanvas, image: Image?, corners: { number }, look: Look?) -> ()",
        "A four-cornered shape, seen from both sides. `corners` holds 20 numbers: `x`, `y`, `z`, `u`, `v` for each corner in order round the shape. With nil for the image it is filled with the colour.",
    ),
    (
        "quads",
        "(self: WorldCanvas, image: Image?, corners: { number } | buffer, look: Look?) -> ()",
        "Many such shapes at once, 20 numbers each one after another in a list, or as f64s in a buffer: a tenth of what as many `w:quad`s cost. What stands still or moves the same way each time is better placed (`render.place`), which costs nothing a frame.",
    ),
    (
        "image",
        "(self: WorldCanvas, image: Image, x: number, y: number, z: number, width: number, height: number, look: Look?) -> ()",
        "An image that always faces the camera, its middle at a place, `width` by `height` blocks.",
    ),
    (
        "text",
        "(self: WorldCanvas, x: number, y: number, z: number, text: string, look: Look?) -> ()",
        "A line of text that always faces the camera, its middle at a place, as large as a player's name times `scale`.",
    ),
    (
        "item",
        "(self: WorldCanvas, item: number | { [any]: any }, x: number, y: number, z: number, look: Look?) -> ()",
        "An item, its middle at a place, as one lying on the ground is drawn: a block that is a whole cube as a little cube of it, anything else as its icon facing the camera; `scale` is how many blocks across, a quarter if left out. `item` is an id, `{ id, count, damage }` or a stack as `inventory.slots` gives one: the items in a pipe.",
    ),
    (
        "model",
        "(self: WorldCanvas, model: Model, x: number, y: number, z: number, look: Look?) -> ()",
        "A model from `oxide.assets.model` or `oxide.assets.parts`, its foot at a place, turned by `yaw`, `pitch` and `roll` in degrees and `scale` times its size. A creature standing where `entities.list` has it takes `yaw = body_yaw + 180`. `pose` holds it another way than it rests.",
    ),
];

/// A part of a shape (`oxide.render.shape`).
#[cfg(test)]
pub const SHAPE_PART: [(&str, &str, &str); 5] = [
    (
        "image",
        "Image?",
        "What it wears; a plain colour if left out.",
    ),
    (
        "quads",
        "{ { number } }",
        "Each 20 numbers as `w:quad` takes them, in blocks from the shape's middle.",
    ),
    (
        "goals",
        "{ { number } }?",
        "The same quads as they are at phase 1, `quads` being as at 0: each corner goes straight from the one to the other, its place on the image too, so that a tank fills by its phase. Not with a track.",
    ),
    (
        "track",
        "{ { number } }?",
        "Where the part is by the thing's phase: up to four steps `{ phase, x, y, z }` in the order of their phases, how far it is from where its quads say. It goes straight from one to the next, and stays at the first before and at the last after.",
    ),
    (
        "shown",
        "{ number }?",
        "`{ from, to }`: the phases it is drawn at, both among them. Always if left out.",
    ),
];

/// How a thing standing in the world is drawn.
#[cfg(test)]
pub const PLACED_LOOK: [(&str, &str, &str); 11] = [
    (
        "color",
        "number?",
        "In `0xRRGGBB`, over the image if there is one; white if left out.",
    ),
    (
        "alpha",
        "number?",
        "From 0 to 1, the default. Below 1 it is seen through.",
    ),
    (
        "light",
        "(number | string | { number })?",
        "How bright it is: a number from 0 to 1 (the default), `\"world\"` for as bright as a block at its place would be, or `{ x, y, z }` for as bright as one there. The game keeps up with the world's light by itself.",
    ),
    (
        "through",
        "boolean?",
        "It shows through whatever is before it, and through fog.",
    ),
    (
        "facing",
        "number?",
        "Shapes: the side their up points to, from 0 to 5: down, up (the default), north, south, west, east.",
    ),
    (
        "phase",
        "number?",
        "Shapes: where in their parts' tracks they are; 0 if left out.",
    ),
    (
        "reach",
        "number?",
        "How far from the player it is drawn, in blocks along each axis; however far if left out.",
    ),
    ("shown", "boolean?", "Off to place it unseen."),
    ("width", "number?", "Lines and edges: how wide, in blocks."),
    (
        "edges",
        "boolean?",
        "Boxes without an image: the edges alone.",
    ),
    (
        "scale",
        "number?",
        "Items: how many blocks across, a quarter if left out.",
    ),
];

/// A thing standing in the world. Each of its functions says false once it is taken away.
#[cfg(test)]
pub const PLACED: [(&str, &str, &str); 8] = [
    (
        "move",
        "(self: Placed, x: number, y: number, z: number, ...number) -> boolean",
        "Puts it at another place; with a fourth number it glides there from where it was last sent, taking so many seconds: 0.05 for a tick. A box or a line takes its two corners, six numbers, and then the seconds.",
    ),
    (
        "phase",
        "(self: Placed, from: number, to: number?, seconds: number?) -> boolean",
        "Sets its phase, or has it go from one to another in so many seconds.",
    ),
    (
        "shape",
        "(self: Placed, shape: Shape) -> boolean",
        "Gives it another shape.",
    ),
    (
        "light",
        "(self: Placed, light: number | string | { number }) -> boolean",
        "How bright it is, as in its look.",
    ),
    (
        "color",
        "(self: Placed, color: number?, alpha: number?) -> boolean",
        "Its colour, how much of it shows, or both.",
    ),
    (
        "face",
        "(self: Placed, facing: number) -> boolean",
        "Turns a shape's up to a side.",
    ),
    (
        "show",
        "(self: Placed, shown: boolean) -> boolean",
        "Whether it is drawn.",
    ),
    (
        "remove",
        "(self: Placed) -> boolean",
        "Takes it away for good.",
    ),
];

/// How a shape in the world is drawn: the last thing each of them takes.
#[cfg(test)]
pub const LOOK: [(&str, &str, &str); 20] = [
    (
        "color",
        "number?",
        "In `0xRRGGBB`, over the image if there is one; white if left out.",
    ),
    (
        "alpha",
        "number?",
        "From 0 to 1, the default. Below 1 it is seen through, and hides nothing behind it.",
    ),
    (
        "light",
        "number?",
        "How bright it is, from 0 to 1, the default: `oxide.world.brightness` gives what a block there would have.",
    ),
    (
        "through",
        "boolean?",
        "It shows through whatever is before it, and through fog. Off if left out.",
    ),
    ("width", "number?", "Lines and edges: how wide, in blocks."),
    ("edges", "boolean?", "Boxes: the edges alone."),
    (
        "u0",
        "number?",
        "Images: the part shown, from 0 to 1 across the image.",
    ),
    ("v0", "number?", ""),
    ("u1", "number?", ""),
    ("v1", "number?", ""),
    (
        "shadow",
        "boolean?",
        "Text: with its shadow. Off if left out.",
    ),
    (
        "scale",
        "number?",
        "Text and models: how many times their size.",
    ),
    (
        "yaw",
        "number?",
        "Models: turned clockwise from above, in degrees.",
    ),
    ("pitch", "number?", ""),
    ("roll", "number?", ""),
    (
        "sx",
        "number?",
        "Models: how many times their size along each of their own axes, over `scale`: a creature squashed as it lands.",
    ),
    ("sy", "number?", ""),
    ("sz", "number?", ""),
    (
        "texture",
        "Image?",
        "Models: an image they wear in place of their own, laid out the same: a creature's other coat.",
    ),
    (
        "pose",
        "{ [string]: any }?",
        "Models: how each part named is held, in place of how it rests: `{ rx, ry, rz }` its turn in radians as ModelRenderer's rotateAngleX, Y and Z, with `x`, `y`, `z` for where its pivot is, `scale` (or `sx`, `sy`, `sz`) for its size about the pivot and `hide`; or false for a part not drawn. What hangs from a part goes with it.",
    ),
];

/// A font of a mod's own (`oxide.assets.font`).
#[cfg(test)]
pub const FONT: [(&str, &str, &str); 2] = [
    ("height", "number", "How high a line is, in GUI units."),
    (
        "measure",
        "(self: Font, text: string) -> number",
        "The width `text` would be drawn at.",
    ),
];

/// A shape of a block's (`oxide.blocks.shape`).
#[cfg(test)]
pub const BLOCK_SHAPE: [(&str, &str, &str); 2] = [
    (
        "boxes",
        "{ { [any]: any } }?",
        "The boxes it is drawn as, 64 at most. Each is six numbers from -1 to 2, the least x, y and z and then the greatest, where the block goes from 0 to 1; with `tile`, a tile of the terrain atlas or one from `oxide.assets.tile`, or `tiles` for single faces by name: `{ 0, 0, 0, 1, 0.5, 1, tile = 4, tiles = { top = 5 } }`. The faces are `top`, `bottom`, `north`, `south`, `east` and `west`; one left out has the block's own tile.",
    ),
    (
        "states",
        "{ [number]: { { [any]: any } } }?",
        "Boxes by the block's metadata, from 0 to 15, in place of `boxes` for those kinds.",
    ),
];

/// How the faces of blocks are shaded (`oxide.blocks.shading`).
#[cfg(test)]
pub const SHADING: [(&str, &str, &str); 5] = [
    (
        "top",
        "number?",
        "How bright the top is, from 0 to 1; 1 if left out, as in Beta.",
    ),
    (
        "north_south",
        "number?",
        "The sides to the north and south: 0.8.",
    ),
    (
        "east_west",
        "number?",
        "The sides to the east and west: 0.6.",
    ),
    ("bottom", "number?", "0.5."),
    (
        "corners",
        "number?",
        "How dark smooth lighting makes the corners between blocks: 1 as the game has them, 0 not at all.",
    ),
];

/// The halo about blocks that glow (`oxide.blocks.halo`).
#[cfg(test)]
pub const HALO: [(&str, &str, &str); 3] = [
    (
        "strength",
        "number?",
        "How bright it is, from 0 to 4; 1 if left out. At 0 the blocks glow without one.",
    ),
    (
        "spread",
        "number?",
        "How much of it lies far out, from 0, close about the light, to 1; 0.8 if left out.",
    ),
    (
        "sky",
        "number?",
        "How much the sky's lights glow beside the blocks, from 0 to 4; 1 if left out: the sun, the moon, the stars and the glow of sunrise and sunset, and the bodies of a mod's sky (`oxide.sky`).",
    ),
];

/// What `oxide.ui.form` takes.
#[cfg(test)]
pub const FORM_SPEC: [(&str, &str, &str); 8] = [
    (
        "widgets",
        "{ Widget }?",
        "What is on it, in the order it is drawn.",
    ),
    ("title", "string?", "Written across the top."),
    (
        "width",
        "number?",
        "The form's size in GUI units. It stands in the middle of the window, and the widgets' places count from its top left; it fills the window if left out.",
    ),
    ("height", "number?", ""),
    (
        "background",
        "boolean?",
        "The world behind it is darkened. On if left out.",
    ),
    (
        "draw",
        "((d: Canvas, mouse_x: number, mouse_y: number, x: number, y: number) -> ())?",
        "Called every frame before the widgets are drawn; `x` and `y` are the form's top left.",
    ),
    (
        "key_pressed",
        "((key: string, text: string?, shift: boolean, form: Form) -> boolean?)?",
        "A key no field took, as a screen's.",
    ),
    (
        "closed",
        "((reason: string, form: Form) -> ())?",
        "As a screen's.",
    ),
];

/// What a form can do.
#[cfg(test)]
pub const FORM: [(&str, &str, &str); 4] = [
    (
        "open",
        "(self: Form) -> boolean",
        "Shows it, as `oxide.ui.open` does. `oxide.ui.close()` closes it.",
    ),
    (
        "get",
        "(self: Form, id: string) -> Widget?",
        "A widget by its `id`. Its `text`, `value`, `items`, `selected`, `enabled` and `visible` can be read and changed while the form is open.",
    ),
    (
        "add",
        "(self: Form, widget: Widget) -> Widget",
        "Adds a widget.",
    ),
    (
        "remove",
        "(self: Form, id: string) -> boolean",
        "Takes one away. True if there was one.",
    ),
];

/// A widget of a form's.
#[cfg(test)]
pub const WIDGET: [(&str, &str, &str); 25] = [
    (
        "type",
        "string",
        "`button`, `checkbox`, `slider`, `field`, `list` or `label`.",
    ),
    ("id", "string?", "What `form:get` finds it by."),
    ("x", "number?", "Its top left, from the form's."),
    ("y", "number?", ""),
    (
        "width",
        "number?",
        "Left out, what the game's own of its kind have.",
    ),
    ("height", "number?", ""),
    (
        "text",
        "string?",
        "What is written on it, or beside a tick box.",
    ),
    ("enabled", "boolean?", "It can be used. On if left out."),
    ("visible", "boolean?", "It is there at all. On if left out."),
    (
        "value",
        "any",
        "A tick box's true or false, a slider's number, a field's text.",
    ),
    (
        "on_click",
        "((form: Form, widget: Widget) -> ())?",
        "Buttons: it was pressed.",
    ),
    (
        "on_change",
        "((value: any, form: Form, widget: Widget) -> ())?",
        "Tick boxes, sliders and fields: the value is another.",
    ),
    (
        "on_submit",
        "((value: string, form: Form, widget: Widget) -> ())?",
        "Fields: Return was pressed.",
    ),
    (
        "limit",
        "number?",
        "Fields: how many letters they hold; 100 if left out.",
    ),
    (
        "placeholder",
        "string?",
        "Fields: shown while they are empty.",
    ),
    ("min", "number?", "Sliders: the least value; 0 if left out."),
    ("max", "number?", "Sliders: the greatest; 1 if left out."),
    ("step", "number?", "Sliders: values this far apart alone."),
    (
        "format",
        "((value: number) -> string)?",
        "Sliders: what is written on them, in place of the text and the value.",
    ),
    ("items", "{ any }?", "Lists: the rows."),
    ("selected", "number?", "Lists: the row chosen, from 1."),
    (
        "row",
        "number?",
        "Lists: how high a row is; 12 if left out.",
    ),
    (
        "on_select",
        "((row: number, item: any, form: Form, widget: Widget) -> ())?",
        "Lists: a row was clicked.",
    ),
    ("color", "number?", "Labels: the colour."),
    ("center", "boolean?", "Labels: `x` is the text's middle."),
];

/// The functions of a screen (`oxide.ui.open`). Each is optional.
#[cfg(test)]
pub const SCREEN: [(&str, &str, &str); 6] = [
    (
        "draw",
        "((d: Canvas, mouse_x: number, mouse_y: number) -> ())?",
        "Called every frame the screen is open, after the HUD layers. It draws over everything.",
    ),
    (
        "mouse_pressed",
        "((x: number, y: number, button: number) -> ())?",
        "A mouse button went down: 0 the left, 1 the right, 2 the middle.",
    ),
    (
        "mouse_released",
        "((x: number, y: number, button: number) -> ())?",
        "A mouse button came up.",
    ),
    (
        "mouse_scrolled",
        "((x: number, y: number, notches: number) -> ())?",
        "The wheel turned: positive away from the player.",
    ),
    (
        "key_pressed",
        "((key: string, text: string?, shift: boolean) -> boolean?)?",
        "A key went down or repeated, by Beta's name (`ESCAPE`, `RETURN`, `BACK`, `A`), with the text it typed and whether Shift is held. Returning true for `ESCAPE` keeps the screen open; pressing Escape twice in a row always closes it.",
    ),
    (
        "closed",
        "((reason: string) -> ())?",
        "The game closed the screen: `escape`, `game` (another screen took its place, or the world was left) or `replaced` (another mod opened one). Not called when the mod closes or replaces it itself. It may open another screen.",
    ),
];

/// What an image and a map can do, besides being drawn.
#[cfg(test)]
pub const IMAGE: [(&str, &str, &str); 7] = [
    ("width", "number", "The image's width in pixels."),
    ("height", "number", "The image's height in pixels."),
    (
        "set_filter",
        "(self: Image, filter: string) -> ()",
        "`nearest`, `linear` or `sharp`: how the image is drawn from now on. `sharp` keeps each texel one flat colour with a smooth edge a pixel wide, however large or turned the image is.",
    ),
    (
        "render",
        "(self: Map, options: MapOptions) -> boolean",
        "Maps only. Asks for a picture of the terrain, centred on the block `x`, `z`; it is drawn on a worker and takes the texture's place when done. False while the last one is still being drawn, or outside a world. The options are listed below.",
    ),
    (
        "busy",
        "(self: Map) -> boolean",
        "Maps only. Whether a picture is still being drawn.",
    ),
    (
        "stale",
        "(self: Map) -> boolean",
        "Maps only. Whether the land of the last picture asked for has changed since: a chunk of it loaded or was built in, the sky over it grew darker or lighter, or the texture pack changed. True before the first. It does not say that the player has walked off: compare `drawn`.",
    ),
    (
        "drawn",
        "(self: Map) -> (number?, number?, number?)",
        "Maps only. The `x` and `z` at the centre of the picture the texture holds, and how many pictures it has held; nothing before the first.",
    ),
];

/// A map picture's options (`map:render`).
#[cfg(test)]
pub const MAP_OPTIONS: [(&str, &str, &str); 16] = [
    ("x", "number", "The block at the picture's centre."),
    (
        "y",
        "number",
        "The height the depth shading and the cave view are taken from.",
    ),
    ("z", "number", ""),
    (
        "radius",
        "number?",
        "How many chunks out from the centre's are drawn, up to 16; 8 if left out. The rest of the picture stays clear.",
    ),
    (
        "mode",
        "string?",
        "`surface` (the default) or `cave`: open space around `y`, in green.",
    ),
    (
        "style",
        "string?",
        "`rei` (the default): Rei's Minimap's own colours and shading. `pack`: each block in the average colour of its tile in the texture pack in use, mods' blocks too, with water darker as it deepens; `depth`, `omit_height` and `light_angle` do nothing there, and the Nether is read from `y` down, below its ceiling. The cave view is the same in both.",
    ),
    (
        "background",
        "number?",
        "What shows, as `0xRRGGBB`, where no chunk is loaded and through what is seen through. Those parts are clear if left out.",
    ),
    (
        "lighting",
        "string?",
        "`dynamic` (the default: the sky as it is), `day`, `night` or `none`.",
    ),
    (
        "undulate",
        "boolean?",
        "Slopes are lit from one side and shaded on the other. On if left out.",
    ),
    (
        "light_angle",
        "number?",
        "The side slopes are lit from, in degrees; -45 if left out.",
    ),
    (
        "depth",
        "boolean?",
        "Ground higher than `y` is lighter and lower ground darker. On if left out.",
    ),
    (
        "transparency",
        "boolean?",
        "Water, glass and the like show what is under them. On if left out.",
    ),
    (
        "environment",
        "boolean?",
        "Grass and leaves take the biome's colour. On if left out.",
    ),
    (
        "omit_height",
        "boolean?",
        "Each column is read from its highest block that stops light, not from the top of the world: faster, and blind to glass roofs. On if left out.",
    ),
    (
        "hide_snow",
        "boolean?",
        "Snow cover is looked through. Off if left out.",
    ),
    (
        "slime",
        "boolean?",
        "Chunks slimes spawn in are tinted, red or in the `pack` style green, in the overworld, where the world's seed is known. Off if left out.",
    ),
];

/// The player's movement (`oxide.player.set_movement`).
#[cfg(test)]
pub const MOVEMENT: [(&str, &str, &str); 11] = [
    (
        "speed",
        "number?",
        "How fast the player walks, beside the game's speed: 2 is twice as fast. From 0 to 10, as the factors below are; 1 if left out.",
    ),
    (
        "fly_speed",
        "number?",
        "How fast Creative flight is, sideways and up and down.",
    ),
    ("jump", "number?", "How hard the player jumps."),
    (
        "gravity",
        "number?",
        "How hard the player is pulled down out of water; 0 and they float.",
    ),
    (
        "step",
        "number?",
        "How high a step the player walks up without jumping, from 0 to 2 blocks: Beta's is 0.5.",
    ),
    (
        "fly",
        "boolean?",
        "Whether a second press of jump starts Creative flight, whatever the game mode. On a server that speaks the Evolutions protocol, only where the server lets the player fly. Landing ends it, and what was flown down does not hurt in singleplayer.",
    ),
    (
        "fall_damage",
        "boolean?",
        "Whether falls hurt, in singleplayer. They do if left out.",
    ),
    (
        "dig",
        "number?",
        "How many times as fast the player digs, in singleplayer: a tool that quickens as it wears.",
    ),
    (
        "reach",
        "number?",
        "How far the player reaches, blocks and creatures alike, from 1 to 32 blocks, in singleplayer: Beta's is 4 blocks, and 3 for creatures.",
    ),
    (
        "drown",
        "boolean?",
        "Whether being under water takes the player's breath, in singleplayer. It does if left out.",
    ),
    (
        "fireproof",
        "boolean?",
        "Whether fire and lava leave the player unhurt, in singleplayer. Off if left out.",
    ),
];

/// What a mod makes of the view (`oxide.camera.set`).
#[cfg(test)]
pub const VIEW: [(&str, &str, &str); 9] = [
    (
        "fov",
        "number?",
        "How wide the view is beside the player's own field of view, from 0.05 to 2: a quarter is a zoom of about four. 1 if left out.",
    ),
    (
        "smooth",
        "boolean?",
        "The width glides there, half the way each tick, rather than jumping. To glide back, set `fov` to 1 with this on.",
    ),
    (
        "perspective",
        "string?",
        "`first`, `back` or `front`, in place of the one the player chose.",
    ),
    (
        "yaw",
        "number?",
        "Degrees added to where the camera points, as those below; 0 if left out.",
    ),
    ("pitch", "number?", "Downwards."),
    ("roll", "number?", "Clockwise."),
    (
        "right",
        "number?",
        "Blocks the camera is moved by, up to 4. It stops short of a block in its way.",
    ),
    ("up", "number?", ""),
    ("forward", "number?", ""),
];

/// A block's model (`oxide.blocks.model`).
#[cfg(test)]
pub const BLOCK_MODEL: [(&str, &str, &str); 6] = [
    (
        "tile",
        "number?",
        "The tile every face is drawn from: one of the terrain atlas's, or one from `oxide.assets.tile`. The block's own if left out.",
    ),
    (
        "tiles",
        "{ [number]: number }?",
        "Tiles by the block's metadata, from 0 to 15, over `tile`: `{ [1] = spruce }`.",
    ),
    (
        "cube",
        "boolean?",
        "The block's six faces are drawn. On if left out; without them only the cross is. An opaque block keeps its faces: only leaves, glass, ice and the spawner can go without.",
    ),
    (
        "rotate",
        "boolean?",
        "Each block's faces are turned by a number of quarter turns its position chooses, so that a wall of them does not repeat. Off if left out.",
    ),
    (
        "cross",
        "{ tile: number?, tiles: { [number]: number }?, size: number?, jitter: { number }?, shade: number? }?",
        "Two upright planes crossing on the block's diagonals, tinted as the block is. `tile` and `tiles` are what they are drawn from, named as the model's own are; the model's if left out, so `cross = { tile = bushy }` alone keeps the faces as the game has them. `size` is how far they reach from their centre (0.5 is the block's side, and the default; 1.5 at most), `jitter` how far the centre may be from the block's along x, y and z, chosen by the block's position, and `shade` their brightness beside the block's light, from 0 to 1.",
    ),
    (
        "hide_enclosed",
        "boolean?",
        "A block with one of its own kind or an opaque cube on all six sides is not drawn at all. Off if left out.",
    ),
];

/// A particle (`oxide.particles.spawn`).
#[cfg(test)]
pub const PARTICLE: [(&str, &str, &str); 21] = [
    ("x", "number", "Where it starts: its centre."),
    ("y", "number", ""),
    ("z", "number", ""),
    (
        "tile",
        "number?",
        "The tile it is drawn from: one of the terrain atlas's, or one from `oxide.assets.tile`. It needs this or an `image`.",
    ),
    (
        "image",
        "Image?",
        "An image of the mod's it is drawn from instead, or the part of it from `u0`, `v0` to `u1`, `v1`, so that many particles can come from one sheet. It takes none of the atlas's tiles.",
    ),
    (
        "u0",
        "number?",
        "With an image: the part shown, from 0 to 1.",
    ),
    ("v0", "number?", ""),
    ("u1", "number?", ""),
    ("v1", "number?", ""),
    (
        "bright",
        "boolean?",
        "With an image: it shines in the dark. Off if left out.",
    ),
    (
        "vx",
        "number?",
        "Its speed in blocks a tick, 4 at most; 0 if left out.",
    ),
    ("vy", "number?", ""),
    ("vz", "number?", ""),
    (
        "size",
        "number?",
        "1 is a fifth of a block across, and the default; from 0.05 to 8.",
    ),
    (
        "lifetime",
        "number?",
        "How many ticks it lasts: 20 if left out, 1200 at most.",
    ),
    (
        "gravity",
        "number?",
        "Taken from its upward speed every tick: 0.04 falls as a broken block's bits do. 0 if left out.",
    ),
    (
        "drag",
        "number?",
        "What is left of its speed after each tick, from 0 to 1; 0.98 if left out. On the ground it slows further.",
    ),
    (
        "fade",
        "number?",
        "Over this many of its last ticks it shrinks to nothing. 0 if left out.",
    ),
    (
        "color",
        "number?",
        "A tint in `0xRRGGBB`; white if left out.",
    ),
    ("flip", "boolean?", "Drawn mirrored. Off if left out."),
    (
        "collide",
        "boolean?",
        "Blocks stop it, as they stop Beta's particles. On if left out.",
    ),
];

/// A mod's weather (`oxide.weather.set`).
#[cfg(test)]
pub const WEATHER: [(&str, &str, &str); 16] = [
    (
        "main_shape",
        "string",
        "The map the clouds' outline is read from: a square PNG under `assets/`, as every map here. Only its blue channel is read, and it repeats in every direction.",
    ),
    (
        "large_details",
        "string",
        "The map that roughens the outline.",
    ),
    (
        "variation",
        "string",
        "The map that varies a cloud with height.",
    ),
    (
        "fronts",
        "string",
        "The map of rain fronts: where it is bright, clouds thicken and darken, and above a fifth it rains under them.",
    ),
    (
        "rain_density",
        "string",
        "A second map the fronts are multiplied by, so that most of the sky is fair.",
    ),
    (
        "cloud",
        "number",
        "The tile a cloud's cell is drawn from, from `oxide.assets.tile`: its alpha is the cell's shape.",
    ),
    (
        "circles",
        "{ number }?",
        "Six tiles, the frames of the ring a raindrop makes on still water. Without them no rings are drawn.",
    ),
    (
        "vanilla_clouds",
        "string?",
        "With this map the clouds are flat and shaped by it, as the game's own are, in place of the three maps above.",
    ),
    (
        "clouds_speed",
        "number?",
        "How fast the clouds drift south, in 32-block chunks a tick; 0.001 if left out, 0.1 at most.",
    ),
    (
        "eternal_rain",
        "boolean?",
        "A rain front covers the whole world. Off if left out.",
    ),
    (
        "frequent_rain",
        "boolean?",
        "The second map is left out, so fronts are larger and more common. Off if left out.",
    ),
    (
        "cloud_height",
        "number?",
        "The height of the clouds' floor, from 0 to 512; they reach 64 blocks up from it, and rain falls from a little above it. If left out it is the player's own Cloud Height setting, which is 108 unless they change it.",
    ),
    (
        "storm_front",
        "number?",
        "How strong a front the world's own rain lays over everything, from 0 to 1; 0.25 if left out. At 1 the sky is one blanket of cloud and it rains under three quarters of the land; at 0.25 a third of the sky stays open and it rains under a third; below 0.2 the world's rain brings cloud and no rain; at 0 the world's weather is not heeded at all.",
    ),
    (
        "rain_fog",
        "number?",
        "How much of its reach the fog loses in the thick of the rain, from 0 to 1; 0.75 if left out, which is BetterWeather's.",
    ),
    (
        "rain_darkness",
        "number?",
        "How much of their light the sky and the fog lose in the thick of the rain, from 0 to 1; 0.75 if left out, which is BetterWeather's.",
    ),
    (
        "sunset_glow",
        "number?",
        "How much of the low sun's colour the clouds take at sunrise and sunset, from 0 to 1: a warm pink toward the sun and a cooler, fainter one across the sky from it, on the far clouds as on the near. 0 if left out, which is BetterWeather's. Set again with only this changed, the clouds stay as they are built.",
    ),
];

/// What `oxide.lod.set` took.
#[cfg(test)]
pub const LOD: [(&str, &str, &str); 2] = [
    ("distance", "number?", "Not used."),
    ("detail", "number?", "Not used."),
];

/// What a mod fixes in the sky (`oxide.sky.set`).
#[cfg(test)]
pub const SKY: [(&str, &str, &str); 3] = [
    (
        "stars",
        "{ number }?",
        "Stars in the game's place, four numbers each: right ascension and declination in degrees, how many degrees across the star is drawn (the game's own are from 0.3 to 0.6), and its light as `0xRRGGBB`. Each is a plain square turned its own way, as the game's are. 8192 stars at most. Without it the game's own stars stay.",
    ),
    (
        "haze",
        "{ number }?",
        "Patches of faint light among the stars, each a plain square turned its own way as a star is, four numbers each as a star's: right ascension, declination, degrees across (40 at most) and light. Many faint ones overlapping make a Milky Way. 1024 at most. They are as bright as `frame.stars` says, and do not twinkle.",
    ),
    (
        "lines",
        "{ number }?",
        "Lines among the stars, four numbers each: the right ascension and declination of one end, then of the other. 1024 at most. They are drawn only as strongly as `frame.lines` says.",
    ),
];

/// What a mod draws in the sky (`oxide.sky.draw`).
#[cfg(test)]
pub const SKY_FRAME: [(&str, &str, &str); 11] = [
    (
        "latitude",
        "number?",
        "How far the stars' pole stands above the horizon, in degrees, at -X; 0 if left out, which is the game's sky: the pole on the horizon.",
    ),
    (
        "sidereal",
        "number?",
        "The right ascension that is on the meridian, in degrees: what turns the stars. Left out, they turn as the game's do, with right ascension 0 on the equator where the game's sun is.",
    ),
    (
        "stars",
        "number?",
        "How bright the fixed stars are, from 0 to 1. Left out, as bright as the game's own at that hour.",
    ),
    (
        "twinkle",
        "number?",
        "How much of its light a star loses and regains as it twinkles, from 0 to 1; 0 if left out.",
    ),
    (
        "lines",
        "number?",
        "How strongly the fixed lines are drawn, from 0 to 1; 0 if left out.",
    ),
    ("line_color", "number?", "The lines' colour as `0xRRGGBB`."),
    (
        "sun",
        "boolean?",
        "False leaves the game's own sun out, for a sprite to stand in for it. The light of day still follows the game's sun.",
    ),
    ("moon", "boolean?", "False leaves the game's own moon out."),
    (
        "darkness",
        "number?",
        "How much of their light the sky and the fog lose, from 0 to 1, as in an eclipse; the land under the sky darkens with them as it does at night. 0 if left out.",
    ),
    (
        "glow",
        "number?",
        "Degrees the glow of sunrise and sunset is turned about the vertical, for a sun that does not rise at -Z: positive from -Z toward +X in the morning, and from +Z toward -X in the evening.",
    ),
    (
        "sprites",
        "{ Sprite }?",
        "What else is in the sky, drawn in this order over the stars: 256 at most.",
    ),
];

/// A sprite in the sky (`frame.sprites`).
#[cfg(test)]
pub const SPRITE: [(&str, &str, &str); 19] = [
    (
        "ra",
        "number?",
        "Where it is among the stars: right ascension and declination, in degrees. It turns with them.",
    ),
    ("dec", "number?", ""),
    (
        "x",
        "number?",
        "Or where it is by the world's axes, `y` up, from the eye: any length. The game's sun rises at -Z and sets at +Z.",
    ),
    ("y", "number?", ""),
    ("z", "number?", ""),
    (
        "size",
        "number?",
        "Degrees across and up; 1 if left out. The game's sun is 33 and its moon 23.",
    ),
    ("width", "number?", "Degrees across, over `size`."),
    ("height", "number?", "Degrees up, over `size`."),
    (
        "texture",
        "(string | number)?",
        "What it is drawn from: `dot` (a round point of light with a soft edge, and the default), `square` (a plain square, as the game's stars are), `disc`, `glow` (light fading from the centre), `streak` (a trail whose head is at the sprite's place and which lies `width` degrees behind it), `sun` or `moon` (the game's pictures, a texture pack's included), or a tile of the terrain atlas, such as `oxide.assets.tile` gives.",
    ),
    (
        "color",
        "number?",
        "A tint as `0xRRGGBB`; white if left out.",
    ),
    (
        "alpha",
        "number?",
        "How strongly it is drawn, from 0 to 4; 1 if left out.",
    ),
    (
        "solid",
        "boolean?",
        "It covers what is behind it. Left out, its light is added to the sky's, as the game's sun, moon and stars are: black is nothing.",
    ),
    (
        "rotation",
        "number?",
        "Degrees it is turned, anticlockwise. Unturned, its top is toward the stars' pole, or for a place by the world's axes toward the zenith.",
    ),
    (
        "toward",
        "{ ra: number?, dec: number?, x: number?, y: number?, z: number? }?",
        "A place its right-hand side points at, in place of `rotation`: where a streak is going, or the sun for a moon's lit side.",
    ),
    (
        "phase",
        "number?",
        "How much of the body is lit: from 0 (new) to 1 (full) the right-hand side is lit, and from 1 on to 2 (new again) the left-hand side is, as a moon wanes. The rest is all but dark.",
    ),
    (
        "dark",
        "number?",
        "How strongly the unlit part of the body is drawn beside the lit, from 0 to 1: the earth's light on a crescent moon. 0 if left out.",
    ),
    (
        "body",
        "number?",
        "How much of the sprite the body fills, from its centre: 1 if left out. The moon of the game's own picture fills half.",
    ),
    (
        "round",
        "boolean?",
        "The body is a disc; a square if left out, as the game's sun and moon are.",
    ),
    (
        "mask",
        "{ ra: number?, dec: number?, x: number?, y: number?, z: number?, size: number?, round: boolean? }?",
        "A square (or, with `round`, a disc) `size` degrees across at a place in the sky, inside which the sprite is not drawn: the moon before the sun.",
    ),
];

/// A looping sound (`oxide.audio.loop`).
#[cfg(test)]
pub const LOOP: [(&str, &str, &str); 2] = [
    (
        "set",
        "(self: Loop, volume: number, pitch: number?) -> ()",
        "How loud it is beside the player's volume for such sounds, from 0 (silent, and paused) to 4, and how fast it plays, from 0.25 to 2; 1 if left out.",
    ),
    (
        "stop",
        "(self: Loop) -> ()",
        "Ends the sound. The handle does nothing afterwards.",
    ),
];

/// Whether this client has a feature or a function by this name.
pub fn has(name: &str) -> bool {
    API.iter()
        .any(|entry| entry.name == name || (!entry.feature.is_empty() && entry.feature == name))
        || name == "chat.read"
}

/// `oxide.d.luau`: the API's types, for an editor's completion and checking.
#[cfg(test)]
pub fn definitions() -> String {
    let mut text = format!(
        "-- The Oxide mod API, version {}.{}. Written by the client from its API list\n\
         -- (crates/oxide-client/src/modding/mod_api/registry.rs); do not edit it by hand.\n\n",
        API_VERSION.0, API_VERSION.1
    );
    let mut table = |name: &str, rows: &[(&str, &str, &str)]| {
        text.push_str(&format!("export type {name} = {{\n"));
        for (field, signature, doc) in rows {
            if !doc.is_empty() {
                text.push_str(&format!("\t-- {doc}\n"));
            }
            text.push_str(&format!("\t{field}: {signature},\n"));
        }
        text.push_str("}\n\n");
    };
    table("Movement", &MOVEMENT);
    table("View", &VIEW);
    table("MapOptions", &MAP_OPTIONS);
    table("BlockModel", &BLOCK_MODEL);
    table("BlockShape", &BLOCK_SHAPE);
    table("Shading", &SHADING);
    table("Halo", &HALO);
    table("Particle", &PARTICLE);
    table("Weather", &WEATHER);
    table("Lod", &LOD);
    table("Sky", &SKY);
    table("Sprite", &SPRITE);
    table("SkyFrame", &SKY_FRAME);
    table("Loop", &LOOP);
    table("Image", &IMAGE[..3]);
    table("Map", &IMAGE);
    table("Font", &FONT);
    table("Model", &[("faces", "number", "How many faces it has.")]);
    table("Canvas", &CANVAS);
    table("Look", &LOOK);
    table("WorldCanvas", &WORLD_CANVAS);
    table("Shape", &[("quads", "number", "How many quads it has.")]);
    table("ShapePart", &SHAPE_PART);
    table("PlacedLook", &PLACED_LOOK);
    table("Placed", &PLACED);
    table("Screen", &SCREEN);
    table("Widget", &WIDGET);
    table("Form", &FORM);
    table("FormSpec", &FORM_SPEC);
    text.push_str(
        "export type Entity = { id: number, kind: string, species: number?, name: string?, x: number, y: number, z: number, yaw: number, invisible: boolean?, body_yaw: number?, head_turn: number?, pitch: number?, limb_phase: number?, limb_amount: number?, hurt: number?, dying: number?, health: number?, flags: number?, burning: boolean?, partial: number?, shown: { number }?, shown_before: { number }? }\n\nexport type Creature = { id: number, name: string, mod: boolean, x: number, y: number, z: number, vx: number, vy: number, vz: number, yaw: number, pitch: number, width: number, height: number, health: number, hurt: number, dying: number, on_ground: boolean, in_water: boolean, collided: boolean, fire: number, ticks: number, fall: number, target: number?, rider: number?, riding: number?, flags: number, data: any, shown: { number }, has_path: boolean, strafe: number, forward: number, jumping: boolean }\n\n",
    );
    text.push_str(
        "export type Item = { id: number, count: number, damage: number, name: string?, max_damage: number? }\n\n",
    );
    text.push_str(
        "export type ItemKind = { id: number, damage: number, name: string?, max_damage: number?, max_stack: number, block: boolean }\n\n",
    );
    text.push_str(
        "export type Hit = { x: number, y: number, z: number, id: number, metadata: number, side: string, distance: number, hit_x: number, hit_y: number, hit_z: number }\n\n",
    );
    text.push_str("declare oxide: {\n");
    text.push_str("\tapi: { major: number, minor: number, version: string },\n");
    text.push_str("\tmod: { id: string, name: string, version: string },\n");
    let mut namespace = "";
    for entry in API {
        let (space, function) = entry.name.split_once('.').unwrap_or(("", entry.name));
        if space != namespace {
            if !namespace.is_empty() {
                text.push_str("\t},\n");
            }
            if !space.is_empty() {
                text.push_str(&format!("\t{space}: {{\n"));
            }
            namespace = space;
        }
        let indent = if space.is_empty() { "\t" } else { "\t\t" };
        text.push_str(&format!(
            "{indent}-- {}\n{indent}{function}: {},\n",
            entry.doc, entry.signature
        ));
    }
    if !namespace.is_empty() {
        text.push_str("\t},\n");
    }
    text.push_str("}\n");
    text
}

/// The reference table of docs/MODDING.md, between its markers.
#[cfg(test)]
pub fn reference() -> String {
    let mut text = format!(
        "API version {}.{}.\n\n| Function | Feature | What it does |\n| --- | --- | --- |\n",
        API_VERSION.0, API_VERSION.1
    );
    for entry in API {
        text.push_str(&format!(
            "| `oxide.{}{}` | {} | {} |\n",
            entry.name,
            entry.signature.replace('|', "\\|"),
            if entry.feature.is_empty() {
                "none".to_owned()
            } else {
                format!("`{}`", entry.feature)
            },
            entry.doc.replace('|', "\\|")
        ));
    }
    text.push_str("\n| Event | Handler | When |\n| --- | --- | --- |\n");
    for (name, signature, doc) in EVENT_DOCS {
        text.push_str(&format!("| `{name}` | `{signature}` | {doc} |\n"));
    }
    let mut table = |title: &str, object: &str, rows: &[(&str, &str, &str)]| {
        text.push_str(&format!(
            "\n| {title} | Type | What it does |\n| --- | --- | --- |\n"
        ));
        for (name, signature, doc) in rows {
            let call = if signature.starts_with("(self") {
                ':'
            } else {
                '.'
            };
            text.push_str(&format!(
                "| `{object}{call}{name}` | `{}` | {doc} |\n",
                signature.replace('|', "\\|")
            ));
        }
    };
    table("Canvas", "d", &CANVAS);
    table("World canvas", "w", &WORLD_CANVAS);
    table("Look", "look", &LOOK);
    table("Shape part", "part", &SHAPE_PART);
    table("Placed look", "look", &PLACED_LOOK);
    table("Placed", "placed", &PLACED);
    table("Screen", "screen", &SCREEN);
    table("Form spec", "spec", &FORM_SPEC);
    table("Form", "form", &FORM);
    table("Widget", "widget", &WIDGET);
    table("Font", "font", &FONT);
    table("Image and Map", "image", &IMAGE);
    table("Movement", "movement", &MOVEMENT);
    table("View", "view", &VIEW);
    table("Map options", "options", &MAP_OPTIONS);
    table("Block model", "model", &BLOCK_MODEL);
    table("Block shape", "shape", &BLOCK_SHAPE);
    table("Shading", "shading", &SHADING);
    table("Halo", "halo", &HALO);
    table("Particle", "particle", &PARTICLE);
    table("Weather", "weather", &WEATHER);
    table("Lod", "lod", &LOD);
    table("Sky", "sky", &SKY);
    table("Sky frame", "frame", &SKY_FRAME);
    table("Sprite", "sprite", &SPRITE);
    table("Loop", "loop", &LOOP);
    text
}
