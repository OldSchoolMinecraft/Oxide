--!strict
-- The map's options: their names, what they start at, how each reads on its row and what a
-- click on it does. They are kept in the mod's storage.

local settings = {}

local SIZES = { "Small", "Medium", "Large" }

export type Shape = { name: string, points: { { number } } }

-- The player's marker, pointing up, in GUI units from its middle.
settings.SHAPES = {
	{ name = "Arrow", points = { { 0, -5 }, { -3, 3 }, { 3, 3 } } },
	{ name = "Chevron", points = { { 0, 1 }, { 4, 3 }, { 0, -5 }, { -4, 3 } } },
	{ name = "Diamond", points = { { 0, -4 }, { -3, 0 }, { 0, 4 }, { 3, 0 } } },
	{
		name = "Dot",
		points = { { -1, -2.5 }, { -2.5, -1 }, { -2.5, 1 }, { -1, 2.5 }, { 1, 2.5 }, { 2.5, 1 }, { 2.5, -1 }, { 1, -2.5 } },
	},
	{
		name = "Head Arrow",
		points = { { 0, -5.6 }, { 1.7, -4.45 }, { 2.3, -5.05 }, { 0, -6.9 }, { -2.3, -5.05 }, { -1.7, -4.45 } },
	},
} :: { Shape }
settings.HEAD_ARROW = 5

settings.COLORS = {
	{ name = "Red", rgb = 0xFF3838 },
	{ name = "Orange", rgb = 0xFF8024 },
	{ name = "Yellow", rgb = 0xFFD152 },
	{ name = "Green", rgb = 0x66F259 },
	{ name = "Cyan", rgb = 0x40EBFF },
	{ name = "Blue", rgb = 0x5994FF },
	{ name = "Purple", rgb = 0xC773FF },
	{ name = "White", rgb = 0xFFFFFF },
}

settings.ZOOMS = { 0.5, 1, 1.5, 2, 4, 8 }

local function names(list: { { name: string } }): { string }
	local out = {}
	for _, item in list do
		table.insert(out, item.name)
	end
	return out
end

local ZOOM_NAMES = {}
for _, zoom in settings.ZOOMS do
	table.insert(ZOOM_NAMES, `{zoom}x`)
end

-- An option with `choices` holds the number of one, from 1; any other is on or off, and is
-- said in the two words of `words` if it has them. `old` is its name among the options of the
-- minimap that was built into the game, which counted from 0.
export type Option = {
	id: string,
	label: string,
	start: any,
	old: string,
	choices: { string }?,
	words: { string }?,
	-- The row has buttons for the choice before and the one after.
	arrows: boolean?,
	-- What the server must allow for it: "cave", "radar" or a kind of entity.
	needs: string?,
}

local function option(id: string, label: string, start: any, old: string, more: { [string]: any }?): Option
	local made: any = { id = id, label = label, start = start, old = old }
	for key, value in more or {} do
		made[key] = value
	end
	return made
end

local HUB = {
	-- Not taken over: who installs the mod wants its map, whatever they made of the old one.
	option("enabled", "Minimap", true, ""),
	option("cave", "Map layer", false, "map_cave", { words = { "Cave", "Surface" }, needs = "cave" }),
	option("deathPoint", "Death waypoint", false, "map_death_point"),
	option("unannounced", "Radar without server flags", true, "map_radar_unannounced"),
}
local DISPLAY = {
	option("round", "Shape", false, "map_round", { words = { "Round", "Square" } }),
	option("corner", "Corner", 2, "map_corner", {
		choices = { "Top left", "Top right", "Bottom left", "Bottom right" },
	}),
	option("headingUp", "Orientation", false, "map_heading_up", { words = { "Heading up", "North up" } }),
	option("shape", "Player indicator", 1, "map_player_marker_shape", {
		choices = names(settings.SHAPES :: any),
		arrows = true,
	}),
	option("color", "Indicator colour", 1, "map_player_marker_color", {
		choices = names(settings.COLORS :: any),
		arrows = true,
	}),
	option("scale", "Map scale", 1, "map_scale", {
		choices = { "Match GUI", "Classic", "Small", "Medium", "Large" },
	}),
	option("compassSize", "Compass size", 1, "map_compass_size", { choices = SIZES }),
	option("transparent", "Transparent map", false, "map_transparent"),
	option("filtering", "Map filtering", true, "map_filtering"),
	option("coordinates", "Coordinates", true, "map_coordinates"),
	option("coordinateSize", "Coordinate size", 1, "map_coordinate_size", { choices = SIZES }),
	option("menuHint", "Menu hint", true, "map_menu_hint"),
	option("menuHintSize", "Menu hint size", 1, "map_menu_hint_size", { choices = SIZES }),
	option("zoom", "Zoom", 2, "map_zoom", { choices = ZOOM_NAMES }),
	option("waypoints", "Show waypoints", true, "map_waypoints"),
}
local SURFACE = {
	option("lighting", "World lighting", true, "map_lighting"),
	option("relief", "Terrain shading", true, "map_relief"),
	option("depth", "Water depth", true, "map_depth"),
	option("biome", "Biome colors", true, "map_biome"),
	option("snow", "Show snow", true, "map_snow"),
	option("slime", "Slime chunks", false, "map_slime"),
}
local RADAR = {
	option("radar", "Entity radar", true, "map_radar", { needs = "radar" }),
	option("players", "Players", true, "", { needs = "player" }),
	option("playerSize", "Player head size", 2, "map_radar_player_size", { choices = SIZES }),
	option("animals", "Animals", false, "", { needs = "animal" }),
	option("mobs", "Monsters", false, "", { needs = "mob" }),
	option("slimes", "Slimes", false, "", { needs = "slime" }),
	option("squid", "Squid", false, "", { needs = "squid" }),
	option("headings", "Entity headings", false, "map_radar_heading"),
}
settings.PAGES = { hub = HUB, display = DISPLAY, surface = SURFACE, radar = RADAR }

-- What each option is now, by its id.
settings.now = {} :: { [string]: any }

local function each(visit: (Option) -> ())
	for _, page in { HUB, DISPLAY, SURFACE, RADAR } do
		for _, item in page do
			visit(item)
		end
	end
end

-- Takes `value` for an option if it is one the option can have.
local function take(item: Option, value: any)
	if item.choices then
		if type(value) == "number" and item.choices[value] then
			settings.now[item.id] = value
		end
	elseif type(value) == "boolean" then
		settings.now[item.id] = value
	end
end

local function save()
	settings.now.version = 2
	oxide.storage.set("settings", settings.now)
end

function settings.load()
	local saved = oxide.storage.get("settings")
	each(function(item)
		settings.now[item.id] = item.start
		if type(saved) == "table" then
			take(item, saved[item.id])
		end
	end)
	-- The first version took over that the old map was off, and so was never seen.
	if type(saved) == "table" and saved.version == nil then
		settings.now.enabled = true
	end
end

-- The first time the mod runs: the options of the minimap that was built into the game.
-- `old` is what options.txt has of them, as text.
function settings.adopt(old: { [string]: string })
	if oxide.storage.get("settings") ~= nil then
		return
	end
	each(function(item)
		local text = old[item.old]
		if item.choices then
			local number = tonumber(text)
			take(item, number and number + 1)
		elseif text == "true" or text == "false" then
			take(item, text == "true")
		end
	end)
	if old.map_scale == nil and old.map_follow_gui == "false" then
		settings.now.scale = 2
	end
	-- The kinds on the radar were the bits of one number.
	local kinds = tonumber(old.map_radar_categories)
	if kinds then
		for bit, id in { "players", "animals", "mobs", "slimes", "squid" } do
			settings.now[id] = bit32.btest(kinds, bit32.lshift(1, bit))
		end
	end
	save()
end

function settings.text(item: Option): string
	local value = settings.now[item.id]
	if item.choices then
		return item.choices[value]
	end
	local words = item.words or { "ON", "OFF" }
	return if value then words[1] else words[2]
end

-- The next of an option's choices, or with `back` the one before.
function settings.change(item: Option, back: boolean?)
	local value = settings.now[item.id]
	if item.choices then
		local count = #item.choices
		settings.now[item.id] = (value - 1 + (if back then -1 else 1)) % count + 1
	else
		settings.now[item.id] = not value
	end
	save()
end

function settings.find(id: string): Option
	local found
	each(function(item)
		if item.id == id then
			found = item
		end
	end)
	return found
end

return settings
