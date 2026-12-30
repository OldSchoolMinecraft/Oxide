--!strict
-- The places the player marked, a list for each world and server, in the mod's storage.

local waypoints = {}

export type Waypoint = { name: string, x: number, y: number, z: number, dimension: number }

local LIMIT = 128
waypoints.NAME_LENGTH = 24

waypoints.list = {} :: { Waypoint }

local key: string? = nil

-- Reads the world's waypoints. The first time, they are those the minimap that was built into
-- the game kept for it.
function waypoints.join(old: { Waypoint }?)
	waypoints.list = {}
	-- A friend's world has no address to know it by, only a word of its own.
	local friend = if oxide.has("client.friend") then oxide.client.friend() else nil
	local kind, world = "server:", friend or oxide.client.server()
	if friend then
		kind = "friend:"
	elseif oxide.client.singleplayer() then
		kind, world = "world:", oxide.client.world() or "world"
	end
	if not world then
		key = nil
		return
	end
	-- A key of the storage holds 64 bytes.
	key = kind .. string.sub(world, -56)
	local saved = oxide.storage.get(key)
	if type(saved) == "table" then
		for _, row in saved do
			table.insert(waypoints.list, { name = row[1], x = row[2], y = row[3], z = row[4], dimension = row[5] })
		end
	elseif old and #old > 0 then
		waypoints.list = table.clone(old)
		waypoints.save()
	end
end

function waypoints.leave()
	waypoints.list = {}
	key = nil
end

function waypoints.save()
	if not key then
		return
	end
	local rows = {}
	for _, point in waypoints.list do
		table.insert(rows, { point.name, point.x, point.y, point.z, point.dimension } :: { any })
	end
	local kept, problem = pcall(oxide.storage.set, key, rows)
	if not kept then
		oxide.chat.print("Waypoints could not be saved: " .. tostring(problem))
	end
end

function waypoints.add(point: Waypoint)
	if #waypoints.list >= LIMIT then
		oxide.chat.print("Waypoint limit reached")
		return
	end
	table.insert(waypoints.list, point)
	waypoints.save()
end

function waypoints.remove(index: number)
	table.remove(waypoints.list, index)
	waypoints.save()
end

-- Marks where the player died, once for each place.
function waypoints.death(x: number, y: number, z: number, dimension: number)
	for _, point in waypoints.list do
		if
			point.name == "Death Point"
			and point.x == x
			and point.y == y
			and point.z == z
			and point.dimension == dimension
		then
			return
		end
	end
	waypoints.add({ name = "Death Point", x = x, y = y, z = z, dimension = dimension })
end

return waypoints
