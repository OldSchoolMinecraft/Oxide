-- Waypoint, and ReiMinimap's loadWaypoints and saveWaypoints. The original kept one file a
-- world and dimension (`<world>.DIM<n>.points`) in mods/rei_minimap; here each world is a
-- key of the mod's storage, holding its dimensions.

local S = require("state")

local waypoints = {}

waypoints.NORMAL = 0
waypoints.DEATH_POINT = 1

function waypoints.new(name: string?, x: number, y: number, z: number, enable: boolean, r: number, g: number, b: number, kind: number?)
	local t = kind or 0
	return {
		name = name or "",
		x = x,
		y = y,
		z = z,
		enable = enable,
		red = r,
		green = g,
		blue = b,
		type = math.max(0, if t <= 1 then t else 0),
	}
end

function waypoints.copy(pt)
	return waypoints.new(pt.name, pt.x, pt.y, pt.z, pt.enable, pt.red, pt.green, pt.blue, pt.type)
end

-- Waypoint.set.
function waypoints.assign(to, from)
	to.name, to.x, to.y, to.z = from.name, from.x, from.y, from.z
	to.enable, to.red, to.green, to.blue = from.enable, from.red, from.green, from.blue
	to.type = math.max(0, if from.type <= 1 then from.type else 0)
end

-- A waypoint's colour as 0xRRGGBB, as Waypoint.toString wrote it.
function waypoints.rgb(pt): number
	local function byte(v: number): number
		return bit32.band(math.floor(v * 255), 255)
	end
	return byte(pt.red) * 65536 + byte(pt.green) * 256 + byte(pt.blue)
end

-- ChatAllowedCharacters.allowedCharactersArray: what a file name may not hold.
local FORBIDDEN = '[/\n\r\t%z\f`%?%*\\<>|":]'

-- The name the original knew the world by: a singleplayer world's own, or the server's
-- host, with its port in brackets when that is not 25565.
function waypoints.levelName(): string?
	local name
	if oxide.client.singleplayer() then
		name = oxide.client.world() or "world"
	else
		local server = oxide.client.server()
		if not server then
			return nil
		end
		local host, port = string.match(server, "^(.*):(%d+)$")
		if host and string.sub(host, 1, 1) == "[" then
			-- An IPv6 address in brackets.
			host = string.sub(host, 2, -2)
		end
		name = host or server
		if port and port ~= "25565" then
			name = name .. "[" .. port .. "]"
		end
	end
	return (string.gsub(name, FORBIDDEN, "_"))
end

local function key(): string
	-- A storage key holds 64 bytes.
	return "points:" .. string.sub(S.currentLevelName or "", 1, 56)
end

-- saveWaypoints: every dimension of the world, as the original's files held them.
function waypoints.save()
	local saved = {}
	for dimension, list in S.wayPtsMap do
		local rows = {}
		for _, pt in list do
			table.insert(rows, { pt.name, pt.x, pt.y, pt.z, pt.enable, waypoints.rgb(pt), pt.type })
		end
		if #rows > 0 then
			saved[tostring(dimension)] = rows
		end
	end
	local ok = pcall(oxide.storage.set, key(), if next(saved) then saved else nil)
	if not ok then
		oxide.chat.print("\u{00A7}E[Rei's Minimap] Error Saving Waypoints")
	end
end

-- loadWaypoints.
function waypoints.load()
	S.wayPtsMap = {}
	local loaded = 0
	local saved = oxide.storage.get(key())
	if type(saved) == "table" then
		for dimension, rows in saved do
			local number = tonumber(dimension)
			if number and type(rows) == "table" then
				local list = {}
				for _, row in rows do
					local rgb = tonumber(row[6]) or 0xFFFFFF
					table.insert(
						list,
						waypoints.new(
							tostring(row[1] or ""),
							tonumber(row[2]) or 0,
							tonumber(row[3]) or 0,
							tonumber(row[4]) or 0,
							row[5] == true,
							bit32.band(bit32.rshift(rgb, 16), 255) / 255,
							bit32.band(bit32.rshift(rgb, 8), 255) / 255,
							bit32.band(rgb, 255) / 255,
							tonumber(row[7]) or 0
						)
					)
					loaded += 1
				end
				S.wayPtsMap[number] = list
			end
		end
	end
	waypoints.select(S.currentDimension)
	if loaded ~= 0 then
		oxide.chat.print(
			"\u{00A7}E[Rei's Minimap] " .. loaded .. " Waypoints loaded for " .. tostring(S.currentLevelName)
		)
	end
end

-- The list of the dimension the player is in, made if it has none yet.
function waypoints.select(dimension: number)
	S.waypointDimension = dimension
	local list = S.wayPtsMap[dimension]
	if not list then
		list = {}
		S.wayPtsMap[dimension] = list
	end
	S.wayPts = list
end

return waypoints
