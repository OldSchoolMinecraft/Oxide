-- EnumOption and EnumOptionValue, and ReiMinimap's setOption, getOption, saveOptions and
-- loadOptions. The options keep the original's names, values, order, pages and colours.

local S = require("state")
local util = require("util")

local options = {}

local GREEN, RED, BLUE, CYAN, ORANGE, GREY =
	0xA000FF00, 0xA0FF0000, 0xA00000FF, 0xA000FFFF, 0xA0FF8000, 0xA0404040

-- EnumOptionValue: the text shown and the colour behind it.
local function value(id: string, color: number, text: string?)
	return { id = id, color = color, text = text or util.capitalize(id) }
end

local V = {
	ENABLE = value("ENABLE", GREEN),
	DISABLE = value("DISABLE", RED),
	SURFACE = value("SURFACE", GREEN),
	CAVE = value("CAVE", RED),
	SQUARE = value("SQUARE", BLUE),
	ROUND = value("ROUND", GREEN),
	DYNAMIC = value("DYNAMIC", GREEN),
	DAY_TIME = value("DAY_TIME", CYAN),
	NIGHT_TIME = value("NIGHT_TIME", ORANGE),
	VERY_LOW = value("VERY_LOW", BLUE),
	LOW = value("LOW", CYAN),
	MIDDLE = value("MIDDLE", GREEN),
	HIGH = value("HIGH", ORANGE),
	VERY_HIGH = value("VERY_HIGH", RED),
	SUB_OPTION = value("SUB_OPTION", GREY, "->"),
	UPPER_LEFT = value("UPPER_LEFT", GREEN),
	LOWER_LEFT = value("LOWER_LEFT", GREEN),
	UPPER_RIGHT = value("UPPER_RIGHT", GREEN),
	LOWER_RIGHT = value("LOWER_RIGHT", GREEN),
	X0_5 = value("X0_5", GREEN, "x0.5"),
	X1_0 = value("X1_0", GREEN, "x1.0"),
	X1_5 = value("X1_5", GREEN, "x1.5"),
	X2_0 = value("X2_0", GREEN, "x2.0"),
	X4_0 = value("X4_0", GREEN, "x4.0"),
	X8_0 = value("X8_0", GREEN, "x8.0"),
	VERSION = value("VERSION", GREEN, "v1.8"),
	AUTHER = value("AUTHER", GREEN, "ReiFNSK"),
}
options.V = V

local ON_OFF = { V.ENABLE, V.DISABLE }
local LEVELS = { V.VERY_LOW, V.LOW, V.MIDDLE, V.HIGH, V.VERY_HIGH }

-- EnumOption, in its order: the name shown, the page it is on and its values.
local function option(id: string, text: string, page: number, values)
	return { id = id, text = text, page = page, values = values }
end

options.list = {
	option("MINIMAP", "Rei's Minimap", 0, ON_OFF),
	option("RENDER_TYPE", "Render Type", 0, { V.SURFACE, V.CAVE }),
	option("DEATH_POINT", "Death Point", 0, ON_OFF),
	option("MINIMAP_OPTION", "Minimap Options", 0, { V.SUB_OPTION }),
	option("SURFACE_MAP_OPTION", "SurfaceMap Options", 0, { V.SUB_OPTION }),
	option("ENTITIES_RADAR_OPTION", "EntitiesRadar Options", 0, { V.SUB_OPTION }),
	option("ABOUT_MINIMAP", "About Minimap", 0, { V.SUB_OPTION }),
	option("MAP_SHAPE", "Map Shape", 1, { V.SQUARE, V.ROUND }),
	option("MAP_POSITION", "Map Position", 1, { V.UPPER_LEFT, V.LOWER_LEFT, V.UPPER_RIGHT, V.LOWER_RIGHT }),
	option("MAP_TRANSPARENCY", "Map Transparency", 1, ON_OFF),
	option("FILTERING", "Filtering", 1, ON_OFF),
	option("SHOW_COORDINATES", "Show Coordinates", 1, ON_OFF),
	option("SHOW_MENU_KEY", "Show MenuKey", 1, ON_OFF),
	option("DEFAULT_ZOOM", "Default Zoom", 1, { V.X0_5, V.X1_0, V.X1_5, V.X2_0, V.X4_0, V.X8_0 }),
	option("UPDATE_FREQUENCY", "Update Frequency", 1, LEVELS),
	option("THREADING", "Threading", 1, ON_OFF),
	option("THREAD_PRIORITY", "Thread Priority", 1, LEVELS),
	option("LIGHTING", "Lighting", 2, { V.DYNAMIC, V.DAY_TIME, V.NIGHT_TIME, V.DISABLE }),
	option("TERRAIN_UNDULATE", "Terrain Undulate", 2, ON_OFF),
	option("TERRAIN_DEPTH", "Terrain Depth", 2, ON_OFF),
	option("TRANSPARENCY", "Transparency", 2, ON_OFF),
	option("ENVIRONMENT_COLOR", "Environment Color", 2, ON_OFF),
	option("OMIT_HEIGHT_CALC", "Omit Height Calc", 2, ON_OFF),
	option("HIDE_SNOW", "Hide Snow", 2, ON_OFF),
	option("SHOW_SLIME_CHUNK", "Show Slime Chunk", 2, ON_OFF),
	option("ENTITIES_RADAR", "Entities Radar", 3, ON_OFF),
	option("ENTITY_PLAYER", "Player", 3, ON_OFF),
	option("ENTITY_ANIMAL", "Animal", 3, ON_OFF),
	option("ENTITY_MOB", "Mob", 3, ON_OFF),
	option("ENTITY_SLIME", "Slime", 3, ON_OFF),
	option("ENTITY_SQUID", "Squid", 3, ON_OFF),
	option("ENTITY_DIRECTION", "Show Direction", 3, ON_OFF),
	option("ABOUT_VERSION", "Version", 4, { V.VERSION }),
	option("ABOUT_AUTHER", "Auther", 4, { V.AUTHER }),
	option("ENG_FORUM", "Forum (en)", 4, { V.SUB_OPTION }),
	option("JP_FORUM", "Forum (jp)", 4, { V.SUB_OPTION }),
}

options.byId = {}
for _, entry in options.list do
	options.byId[entry.id] = entry
end

-- EnumOption.getValue(EnumOptionValue): the value's place, from 0, or -1.
function options.indexOf(entry, v): number
	for i, candidate in entry.values do
		if candidate == v then
			return i - 1
		end
	end
	return -1
end

-- EnumOption.getValue(int): out of range is the first.
function options.valueAt(entry, index: number)
	return entry.values[index + 1] or entry.values[1]
end

local function bool(flag: boolean)
	return if flag then V.ENABLE else V.DISABLE
end

-- The options that are a switch, and the field each one is.
local SWITCHES = {
	MINIMAP = "enable",
	SHOW_MENU_KEY = "showMenuKey",
	MAP_TRANSPARENCY = "mapTransparency",
	FILTERING = "filtering",
	SHOW_COORDINATES = "showCoordinate",
	THREADING = "threading",
	TERRAIN_UNDULATE = "undulate",
	TERRAIN_DEPTH = "heightmap",
	TRANSPARENCY = "transparency",
	ENVIRONMENT_COLOR = "environmentColor",
	OMIT_HEIGHT_CALC = "omitHeightCalc",
	HIDE_SNOW = "hideSnow",
	SHOW_SLIME_CHUNK = "showSlimeChunk",
	ENTITIES_RADAR = "configEntitiesRadar",
	DEATH_POINT = "deathPoint",
	ENTITY_PLAYER = "configEntityPlayer",
	ENTITY_ANIMAL = "configEntityAnimal",
	ENTITY_MOB = "configEntityMob",
	ENTITY_SLIME = "configEntitySlime",
	ENTITY_SQUID = "configEntitySquid",
	ENTITY_DIRECTION = "configEntityDirection",
}

-- The options that are a choice kept as a number.
local CHOICES = {
	MAP_POSITION = "mapPosition",
	UPDATE_FREQUENCY = "updateFrequencySetting",
	THREAD_PRIORITY = "threadPriority",
	LIGHTING = "lightmap",
	RENDER_TYPE = "renderType",
	DEFAULT_ZOOM = "defaultZoom",
}

-- The pages the sub-options open, and the links the forum buttons showed.
options.PAGES = {
	MINIMAP_OPTION = 1,
	SURFACE_MAP_OPTION = 2,
	ABOUT_MINIMAP = 4,
	ENTITIES_RADAR_OPTION = 3,
}
options.LINKS = {
	ENG_FORUM = "http://www.minecraftforum.net/index.php?showtopic=482147",
	JP_FORUM = "http://forum.minecraftuser.jp/viewtopic.php?f=13&t=153",
}

-- ReiMinimap.getOption.
function options.get(entry)
	local id = entry.id
	if SWITCHES[id] then
		return bool(S[SWITCHES[id]])
	elseif id == "MAP_SHAPE" then
		return if S.roundmap then V.ROUND else V.SQUARE
	elseif CHOICES[id] then
		return options.valueAt(entry, S[CHOICES[id]])
	end
	return options.valueAt(entry, 0)
end

-- ReiMinimap.setOption, without the screens the sub-options open: `screens` does those.
function options.set(entry, v)
	local id = entry.id
	if SWITCHES[id] then
		S[SWITCHES[id]] = v == V.ENABLE
	elseif id == "MAP_SHAPE" then
		S.roundmap = v == V.ROUND
	elseif CHOICES[id] then
		S[CHOICES[id]] = math.max(0, options.indexOf(entry, v))
	end
	S.forceUpdate = true
	S.stripCount = 0
end

-- saveOptions: every option that is not a sub-option, the version or the author.
function options.save()
	local saved = {}
	for _, entry in options.list do
		local v = options.get(entry)
		if v ~= V.SUB_OPTION and v ~= V.VERSION and v ~= V.AUTHER then
			saved[entry.id] = v.id
		end
	end
	oxide.storage.set("options", saved)
end

-- loadOptions. A value that is no longer one of an option's is left at its default.
function options.load()
	local saved = oxide.storage.get("options")
	if type(saved) ~= "table" then
		return
	end
	for _, entry in options.list do
		local v = V[saved[entry.id]]
		if v and options.indexOf(entry, v) ~= -1 then
			options.set(entry, v)
		end
	end
	S.flagZoom = S.defaultZoom
end

return options
