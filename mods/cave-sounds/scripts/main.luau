--!strict
-- Cave sounds on servers.
--
-- Beta plays its cave sounds from World.updateBlocksAndPlayCaveSounds, which only the world
-- that runs the game calls: a multiplayer client's WorldClient leaves it out, so servers
-- are silent underground. The jar mod this is a port of put the sound's half of that
-- method into WorldClient (moodSoundAndLightCheck). This does the same through `oxide`.
--
-- Every tick, for each chunk within 9 of a player, one block is picked. If it is air, dark,
-- out of the sky's reach, within 8 blocks of a player and more than 2 from them, the cave
-- sound plays there, and no other for five to fifteen minutes.

local REACH = 9
-- EntityPlayer.posY is the eyes for the player and the feet for everyone else.
local EYES = 1.62

-- World.updateLCG and World.soundCounter.
local lcg = 0
local wait = 0

local mod = {}

-- Every player the client knows of: x, y, z of each, one after another.
local function players(): { number }
	local list = {}
	local x, y, z = oxide.player.position()
	if x and y and z then
		table.insert(list, x)
		table.insert(list, y + EYES)
		table.insert(list, z)
	end
	for _, entity in oxide.entities.list("player") do
		if entity.kind == "player" then
			table.insert(list, entity.x)
			table.insert(list, entity.y)
			table.insert(list, entity.z)
		end
	end
	return list
end

-- World.getClosestPlayer(x, y, z, 8): the square of how far the closest player within 8
-- blocks is, or nil if none is.
local function closest(list: { number }, x: number, y: number, z: number): number?
	local best: number? = nil
	for i = 1, #list, 3 do
		local dx, dy, dz = list[i] - x, list[i + 1] - y, list[i + 2] - z
		local distance = dx * dx + dy * dy + dz * dz
		if distance < 64 and (best == nil or distance < best) then
			best = distance
		end
	end
	return best
end

-- moodSoundAndLightCheck for one chunk. True if the sound played.
local function check(chunk_x: number, chunk_z: number, list: { number }): boolean
	lcg = bit32.band(lcg * 3 + 1013904223, 0xFFFFFFFF)
	local picked = bit32.rshift(lcg, 2)
	local x = chunk_x * 16 + bit32.band(picked, 15)
	local z = chunk_z * 16 + bit32.band(bit32.rshift(picked, 8), 15)
	local y = bit32.band(bit32.rshift(picked, 16), 127)
	-- Nothing comes back where the chunk is not loaded.
	if oxide.world.block(x, y, z) ~= 0 then
		return false
	end
	local block, sky = oxide.world.light(x, y, z)
	-- getFullBlockLightValue is the brighter of the two, and the sky's must be none.
	if not block or not sky or sky > 0 or block > math.random(0, 7) then
		return false
	end
	local distance = closest(list, x + 0.5, y + 0.5, z + 0.5)
	if not distance or distance <= 4 then
		return false
	end
	oxide.audio.play("ambient.cave.cave", {
		x = x + 0.5,
		y = y + 0.5,
		z = z + 0.5,
		volume = 0.7,
		pitch = 0.8 + math.random() * 0.2,
	})
	return true
end

local function tick()
	-- The game's own world plays them itself.
	if oxide.client.singleplayer() then
		return
	end
	if wait > 0 then
		wait -= 1
	end
	if wait ~= 0 then
		return
	end
	local list = players()
	local seen: { [number]: boolean } = {}
	for i = 1, #list, 3 do
		local chunk_x, chunk_z = math.floor(list[i] / 16), math.floor(list[i + 2] / 16)
		for x = chunk_x - REACH, chunk_x + REACH do
			for z = chunk_z - REACH, chunk_z + REACH do
				local key = x * 4194304 + z
				if not seen[key] then
					seen[key] = true
					if check(x, z, list) then
						wait = math.random(0, 11999) + 6000
						return
					end
				end
			end
		end
	end
end

function mod.init()
	lcg = math.random(0, 0x7FFFFFFF)
	-- World's constructor: the first sound is up to ten minutes off.
	wait = math.random(0, 11999)
	oxide.events.on("join", function()
		wait = math.random(0, 11999)
	end)
	oxide.events.on("tick", tick)
end

return mod
