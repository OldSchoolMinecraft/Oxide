--!strict
-- BuildCraft|Factory's quarry (TileQuarry, BlockQuarry) and its frame (BlockFrame): it
-- clears and frames the box beside it (BptBuilderBlueprint, as its robot builds), then digs
-- every column inside the frame down to bedrock with its arm (EntityMechanicalArm), and
-- gives what it dug to an inventory or a pipe beside it.

local ids = require("ids")
local power = require("power")
local inventories = require("inventories")
local pipes = require("pipes")
local machines = require("machines")
local liquids = require("liquids")
local core = require("core")
local B, I, beta = ids.block, ids.item, ids.beta
local SIDES, key = ids.SIDES, ids.key

local quarry = {}

-- DefaultAreaProvider's box: 11 by 5 by 11 (and TileQuarry's least height of 5).
local SIZE_X, SIZE_Y, SIZE_Z = 11, 5, 11
-- BuildCraftFactory.miningDepth.
local MINING_DEPTH = 256
-- What a frame costs its builder (buildFrame) and a block the quarry digs (dig).
local FRAME_COST = 25
local DIG_COST = 64

export type Quarry = {
	x: number,
	y: number,
	z: number,
	-- The box: its least and greatest corners.
	box: { number },
	handler: power.Handler,
	-- What the builder has still to clear and to frame, in order: `{ x, y, z, frame }`.
	plan: { { any } },
	built: boolean,
	-- isDigging, inProcess, and the head's place and target.
	digging: boolean,
	moving: boolean,
	head: { number },
	before: { number },
	target: { number },
	horizontal: boolean,
	vertical: boolean,
	trajectory: number,
	visits: { { number } },
	dirty: boolean,
	-- Its builder (EntityRobot) while it frames its box: where it floats and is going, where
	-- it was the tick before, and the piece its laser is on while it has the power to build.
	robot: Robot?,
}

export type Robot = {
	at: { number },
	before: { number },
	dest: { number },
	speed: { number },
	laser: { number }?,
	-- Ticks since it last built, so the laser stays on between steps.
	idle: number,
}

local loaded: { [string]: Quarry } = {}
quarry.loaded = loaded

local frame_tile = 0

local function tile(name: string): number
	return oxide.assets.tile(`blocks/{name}.png`)
end

function quarry.add()
	local front, side, top = tile("quarry_front"), tile("quarry_side"), tile("quarry_top")
	-- BlockQuarry.getIcon: its front where it faces, its top up, the side elsewhere.
	local NAMES = { [2] = "north", [3] = "south", [4] = "west", [5] = "east" }
	local by_meta: { [number]: any } = {}
	for meta = 2, 5 do
		local faces: { [string]: number } = { top = top, bottom = side, north = side, south = side, west = side, east = side }
		faces[NAMES[meta]] = front
		by_meta[meta] = faces
	end
	by_meta[0] = by_meta[3]
	oxide.blocks.add(B.QUARRY, {
		name = "Quarry",
		tiles = by_meta,
		hardness = 10,
		resistance = 10,
		sound = "stone",
		tool = "pickaxe",
		usable = true,
	})
	frame_tile = tile("blockFrame")
	-- BlockFrame: a beam a quarter of a block from each side, joined to the frames about it;
	-- it leaves nothing.
	oxide.blocks.add(B.FRAME, {
		name = "Frame",
		shape = "cutout",
		tile = frame_tile,
		hardness = 0.5,
		resistance = 10,
		sound = "stone",
		opacity = 0,
		drops = false,
		item = { boxes = { { 0.25, 0, 0.25, 0.75, 1, 0.75 } } },
	})
	oxide.recipes.add({
		output = B.QUARRY,
		shape = { "ipi", "gig", "dDd" },
		key = { i = I.IRON_GEAR, p = beta.REDSTONE, g = I.GOLDEN_GEAR, d = I.DIAMOND_GEAR, D = 278 },
	})
end

-- TileQuarry.setBoundaries with DefaultAreaProvider: the box behind the quarry's front.
local function default_box(x: number, y: number, z: number, meta: number): { number }
	local behind = ids.opposite(meta)
	local x0, z0
	if behind == ids.EAST then
		x0, z0 = x + 1, z - 5
	elseif behind == ids.WEST then
		x0, z0 = x - 11, z - 5
	elseif behind == ids.SOUTH then
		x0, z0 = x - 5, z + 1
	else
		x0, z0 = x - 5, z - 11
	end
	return { x0, y, z0, x0 + SIZE_X - 1, y + SIZE_Y - 1, z0 + SIZE_Z - 1 }
end

-- Whether a place of the box is one of its frame's (initializeBluePrintBuilder): the edges
-- of its top and bottom, and its four upright corners.
local function is_frame_place(box: { number }, x: number, y: number, z: number): boolean
	local on_x = x == box[1] or x == box[4]
	local on_z = z == box[3] or z == box[6]
	local on_y = y == box[2] or y == box[5]
	return (on_y and (on_x or on_z)) or (on_x and on_z)
end

-- BlockUtil.canChangeBlock and isSoftBlock, as the quarry and its builder see a block.
local SOFT = { [0] = true, [8] = true, [9] = true, [31] = true, [32] = true, [51] = true, [78] = true }
local function changeable(id: number?): boolean
	if id == nil then
		return false
	end
	if id == 0 then
		return true
	end
	local info = oxide.blocks.info(id)
	if not info or (info.hardness or -1) < 0 then
		return false
	end
	-- Lava and oil stop it; water does not.
	local liquid = liquids.of_block(id)
	return liquid == nil or liquid == "water"
end

local function soft(id: number?): boolean
	return id ~= nil and (SOFT[id] == true or liquids.of_block(id) == "water")
end

-- BptBuilderBlueprint: first what is in the way, top down, then the frames, bottom up.
local function make_plan(q: Quarry)
	local box = q.box
	local clear, frames = {}, {}
	-- Each block read once (the box is 605 of them): what is in the way top down, and the
	-- frame's places, gathered top down and then turned bottom up.
	for y = box[5], box[2], -1 do
		local layer = {}
		for x = box[1], box[4] do
			for z = box[3], box[6] do
				local id = oxide.world.block(x, y, z)
				local frame = is_frame_place(box, x, y, z)
				if not (frame and id == B.FRAME) and not soft(id) and changeable(id) then
					table.insert(clear, { x, y, z, false })
				end
				if frame and id ~= B.FRAME then
					table.insert(layer, { x, y, z, true })
				end
			end
		end
		table.insert(frames, 1, layer)
	end
	q.plan = clear
	for _, layer in frames do
		for _, step in layer do
			table.insert(q.plan, step)
		end
	end
end

-- A frame's beams: to each side where its box has a frame beside it.
local function frame_look(box: { number }, x: number, y: number, z: number)
	local MIN, MAX = 0.25, 0.75
	local boxes = { { MIN, MIN, MIN, MAX, MAX, MAX, tile = frame_tile } }
	for side = 0, 5 do
		local d = SIDES[side]
		local nx, ny, nz = x + d[1], y + d[2], z + d[3]
		local inside = nx >= box[1] and nx <= box[4] and ny >= box[2] and ny <= box[5] and nz >= box[3] and nz <= box[6]
		if inside and is_frame_place(box, nx, ny, nz) then
			local a, b = { MIN, MIN, MIN }, { MAX, MAX, MAX }
			for axis = 1, 3 do
				if d[axis] < 0 then
					a[axis], b[axis] = 0, MIN
				elseif d[axis] > 0 then
					a[axis], b[axis] = MAX, 1
				end
			end
			table.insert(boxes, { a[1], a[2], a[3], b[1], b[2], b[3], tile = frame_tile })
		end
	end
	oxide.tiles.look(x, y, z, boxes)
end

-- TileQuarry.mineStack: into an inventory beside it, else a pipe, else thrown up.
local function give(q: Quarry, stack: inventories.Stack)
	local left = stack.count
	local sides = { 0, 1, 2, 3, 4, 5 }
	for n = #sides, 2, -1 do
		local m = math.random(n)
		sides[n], sides[m] = sides[m], sides[n]
	end
	for _, side in sides do
		local d = SIDES[side]
		local x, y, z = q.x + d[1], q.y + d[2], q.z + d[3]
		if left > 0 and not pipes.at(x, y, z) and inventories.at(x, y, z) then
			left -= inventories.add(x, y, z, ids.opposite(side), { id = stack.id, count = left, damage = stack.damage }, true)
		end
	end
	if left > 0 and pipes.insert(q.x, q.y, q.z, { id = stack.id, count = left, damage = stack.damage }) then
		left = 0
	end
	if left > 0 then
		oxide.world.drop(q.x + 0.5, q.y + 1, q.z + 0.5, { stack.id, left, stack.damage }, { 0, 0.3, 0 })
	end
end

local function take_block(q: Quarry, x: number, y: number, z: number)
	local stacks = oxide.world.harvest(x, y, z, true)
	if stacks == nil and oxide.world.block(x, y, z) ~= 0 then
		oxide.world.set_block(x, y, z, 0)
	end
	for _, stack in stacks or {} do
		give(q, { id = stack.id, count = stack.count, damage = stack.damage or 0 })
	end
end

-- EntityRobot.getNewDestination: a soft place in the 3 by 3 by 3 round where it was going,
-- inside its box grown by one; then setDestination, at a 75th of the way a tick (the laser's
-- power, which hastens it, is taken as at its usual 1).
local function robot_move(q: Quarry, robot: Robot)
	local at, dest = robot.at, robot.dest
	robot.before = { at[1], at[2], at[3] }
	for n = 1, 3 do
		at[n] += robot.speed[n]
	end
	local dx, dy, dz = at[1] - dest[1], at[2] - dest[2], at[3] - dest[3]
	if dx * dx + dy * dy + dz * dz > 0.04 then
		return
	end
	local box = q.box
	local found = {}
	for x = dest[1] - 1, dest[1] + 1 do
		for y = dest[2] - 1, dest[2] + 1 do
			for z = dest[3] - 1, dest[3] + 1 do
				local inside = x >= box[1] - 1 and x <= box[4] + 1 and y >= box[2] - 1 and y <= box[5] + 1
					and z >= box[3] - 1 and z <= box[6] + 1
				if inside and soft(oxide.world.block(x, y, z)) then
					table.insert(found, { x, y, z })
				end
			end
		end
	end
	if #found > 0 then
		robot.dest = found[math.random(#found)]
		for n = 1, 3 do
			robot.speed[n] = (robot.dest[n] - at[n]) / 75 * 1.5
		end
	end
end

-- EntityRobot(world, box): at the middle of the box.
local function make_robot(box: { number }): Robot
	local middle = { math.floor((box[1] + box[4] + 1) / 2), math.floor((box[2] + box[5] + 1) / 2), math.floor((box[3] + box[6] + 1) / 2) }
	return {
		at = { middle[1], middle[2], middle[3] },
		before = { middle[1], middle[2], middle[3] },
		dest = middle,
		speed = { 0, 0, 0 },
		idle = 0,
	}
end

-- TileQuarry.buildFrame: 25 MJ a step of the builder's.
local function build(q: Quarry)
	if #q.plan == 0 then
		make_plan(q)
		if #q.plan == 0 then
			q.built = true
			q.head = { q.box[1] + 1, q.y + 2, q.box[3] + 1 }
			q.before = { q.head[1], q.head[2], q.head[3] }
			q.dirty = true
			return
		end
	end
	if power.use(q.handler, FRAME_COST, FRAME_COST, true) ~= FRAME_COST then
		return
	end
	local step = table.remove(q.plan, 1) :: { any }
	-- EntityRobot.updateLaser: on the piece it builds.
	if q.robot then
		q.robot.laser = { step[1], step[2], step[3] }
		q.robot.idle = 0
	end
	local x, y, z, frame = step[1], step[2], step[3], step[4]
	if frame then
		local id = oxide.world.block(x, y, z)
		if id ~= 0 and not soft(id) then
			take_block(q, x, y, z)
		end
		if oxide.world.set_block(x, y, z, B.FRAME, 0) then
			frame_look(q.box, x, y, z)
		end
	elseif not soft(oxide.world.block(x, y, z)) then
		take_block(q, x, y, z)
	end
	q.dirty = true
end

-- TileQuarry.createColumnVisitList: every block it will dig, from three over the quarry
-- down, the columns walked back and forth a layer at a time; a column ends at what it
-- cannot change.
local function make_visits(q: Quarry)
	local visits = {}
	local box = q.box
	local width, depth = box[4] - box[1] - 1, box[6] - box[3] - 1
	local heights: { [number]: number } = {}
	local blocked: { [number]: boolean } = {}
	local y = q.y + 3
	while y >= 1 and y >= q.y - MINING_DEPTH do
		local x_from, x_to, x_step = 0, width - 1, 1
		if y % 2 ~= 0 then
			x_from, x_to, x_step = width - 1, 0, -1
		end
		for sx = x_from, x_to, x_step do
			local z_from, z_to, z_step = 0, depth - 1, 1
			if sx % 2 ~= y % 2 then
				z_from, z_to, z_step = depth - 1, 0, -1
			end
			for sz = z_from, z_to, z_step do
				local column = sx * 1000 + sz
				if not blocked[column] then
					local bx, bz = box[1] + sx + 1, box[3] + sz + 1
					local height = heights[column]
					if height == nil then
						height = oxide.world.height(bx, bz) or 0
						heights[column] = height
					end
					if height <= 0 or height >= y then
						local id = oxide.world.block(bx, y, bz)
						if not changeable(id) then
							blocked[column] = true
						elseif not soft(id) then
							table.insert(visits, { bx, y, bz })
						end
						if #visits > (width + 2) * (depth + 2) * 2 then
							q.visits = visits
							return
						end
					end
				end
			end
		end
		y -= 1
	end
	q.visits = visits
end

-- TileQuarry.findTarget: the next block of the list, unless something has come over it
-- since, in which case the list is made again.
local function find_target(q: Quarry): boolean
	local fresh = false
	if #q.visits == 0 then
		make_visits(q)
		fresh = true
	end
	if #q.visits == 0 then
		return false
	end
	local nxt: { number }? = table.remove(q.visits, 1)
	if not fresh and nxt then
		local n = nxt :: { number }
		for y = n[2] + 1, q.y + 2 do
			local id = oxide.world.block(n[1], y, n[3])
			if not soft(id) then
				make_visits(q)
				nxt = if #q.visits > 0 then table.remove(q.visits, 1) else nil
				break
			end
		end
	end
	if not nxt then
		return false
	end
	local n = nxt :: { number }
	q.target = { n[1], n[2] + 1, n[3] }
	return true
end

-- TileQuarry.positionReached: the block under the head is dug, and the items lying about
-- the head are taken in.
local function reached(q: Quarry)
	q.moving = false
	local x, y, z = q.target[1], q.target[2] - 1, q.target[3]
	local id = oxide.world.block(x, y, z)
	if changeable(id) and not soft(id) then
		take_block(q, x, y, z)
	end
	local h = q.head
	for _, found in oxide.world.items(h[1] - 2, h[2] - 2, h[3] - 2, h[1] + 3, h[2] + 3, h[3] + 3) do
		if not found.arrow then
			local stack = oxide.world.take(found.id)
			if stack then
				give(q, { id = stack.id, count = stack.count, damage = stack.damage or 0 })
			end
		end
	end
	q.dirty = true
end

-- TileQuarry.moveHead: across first, and down or up at once, at `speed` blocks a tick.
local function move_head(q: Quarry, speed: number)
	local t, h = q.target, q.head
	if q.horizontal then
		if math.abs(t[1] - h[1]) < speed * 2 and math.abs(t[3] - h[3]) < speed * 2 then
			h[1], h[3] = t[1], t[3]
			q.horizontal = false
			if not q.vertical then
				reached(q)
				h[2] = t[2]
			end
		else
			h[1] += math.cos(q.trajectory) * speed
			h[3] += math.sin(q.trajectory) * speed
		end
	end
	if q.vertical then
		if math.abs(t[2] - h[2]) < speed * 2 then
			h[2] = t[2]
			q.vertical = false
			if not q.horizontal then
				reached(q)
				h[1], h[3] = t[1], t[3]
			end
		elseif t[2] > h[2] then
			h[2] += speed
		else
			h[2] -= speed
		end
	end
end

-- TileQuarry.dig: 64 MJ a block.
local function dig(q: Quarry)
	if power.use(q.handler, DIG_COST, DIG_COST, true) ~= DIG_COST then
		return
	end
	if not find_target(q) then
		-- Done: the head goes back to its corner.
		q.target = { q.box[1] + 1, q.y + 2, q.box[3] + 1 }
		q.digging = false
	end
	q.moving = true
	q.horizontal = true
	q.vertical = true
	q.trajectory = math.atan2(q.target[3] - q.head[3], q.target[1] - q.head[1])
	q.dirty = true
end

-- TileQuarry.updateEntity.
local function update(q: Quarry)
	q.before = { q.head[1], q.head[2], q.head[3] }
	if q.moving then
		local wanted = 2 + q.handler.stored / 500
		local energy = power.use(q.handler, wanted, wanted, true)
		if energy > 0 then
			move_head(q, 0.1 + energy / 200)
		end
		return
	end
	if not q.digging then
		return
	end
	if not q.built then
		-- PowerHandler.configure for building: 50 to 100 at once, 25 to work.
		q.handler.min, q.handler.max, q.handler.activation = 50, 100, FRAME_COST
		local robot = q.robot or make_robot(q.box)
		q.robot = robot
		robot_move(q, robot)
		robot.idle += 1
		-- Its laser goes out when it has nothing to build (EntityLaser.hide).
		if robot.idle > 20 then
			robot.laser = nil
		end
		build(q)
		if q.built then
			-- TileQuarry: the builder is done, and goes.
			q.robot = nil
		end
		return
	end
	-- And for digging: 100 to 500 at once, 64 to work.
	q.handler.min, q.handler.max, q.handler.activation = 100, 500, DIG_COST
	dig(q)
end

local function make(x: number, y: number, z: number, meta: number, data: any): Quarry
	local q: Quarry = {
		x = x,
		y = y,
		z = z,
		box = default_box(x, y, z, if meta >= 2 and meta <= 5 then meta else 3),
		-- TileQuarry.initPowerProvider: 15000 at most, two lost a tick.
		handler = power.handler(50, 100, FRAME_COST, 15000, 2),
		plan = {},
		built = false,
		digging = true,
		moving = false,
		head = { 0, 0, 0 },
		before = { 0, 0, 0 },
		target = { 0, 0, 0 },
		horizontal = false,
		vertical = false,
		trajectory = 0,
		visits = {},
		dirty = false,
	}
	q.head = { q.box[1] + 1, y + 2, q.box[3] + 1 }
	q.before = { q.head[1], q.head[2], q.head[3] }
	q.target = { q.head[1], q.head[2], q.head[3] }
	if type(data) == "table" then
		if type(data.box) == "table" and #data.box == 6 then
			q.box = data.box
		end
		q.built = data.built == true
		q.digging = data.digging ~= false
		q.moving = data.moving == true
		q.handler.stored = tonumber(data.stored) or 0
		if type(data.head) == "table" then
			q.head = { data.head[1], data.head[2], data.head[3] }
			q.before = { q.head[1], q.head[2], q.head[3] }
		end
		if type(data.target) == "table" then
			q.target = { data.target[1], data.target[2], data.target[3] }
		end
		q.horizontal = data.horizontal == true
		q.vertical = data.vertical == true
		q.trajectory = tonumber(data.trajectory) or 0
	end
	return q
end

local function save(q: Quarry)
	oxide.tiles.set(q.x, q.y, q.z, {
		box = q.box,
		built = q.built,
		digging = q.digging,
		moving = q.moving,
		stored = q.handler.stored,
		head = q.head,
		target = q.target,
		horizontal = q.horizontal,
		vertical = q.vertical,
		trajectory = q.trajectory,
	})
	q.dirty = false
end

-- BlockQuarry.breakBlock: its frame goes with it (markFrameForDecay).
local function remove_frame(box: { number })
	for x = box[1], box[4] do
		for y = box[2], box[5] do
			for z = box[3], box[6] do
				if is_frame_place(box, x, y, z) and oxide.world.block(x, y, z) == B.FRAME then
					oxide.world.set_block(x, y, z, 0)
				end
			end
		end
	end
end

-- Beta's face numbers for where a player looks (BlockQuarry.onBlockPlacedBy): the front
-- towards them.
local function towards(yaw: number): number
	local quarter = math.floor(yaw * 4 / 360 + 0.5) % 4
	return ({ [0] = 2, [1] = 5, [2] = 3, [3] = 4 })[quarter]
end

function quarry.start()
	power.register(function(x, y, z)
		local q = loaded[key(x, y, z)]
		return if q then power.receiver(q.handler) else nil
	end)
	machines.register(function(x, y, z)
		local q = loaded[key(x, y, z)]
		if not q then
			return nil
		end
		return {
			active = function()
				return q.digging
			end,
			solids = true,
		}
	end)
	oxide.events.on("tile_loaded", function(x, y, z, data, id, meta)
		if id == B.QUARRY then
			loaded[key(x, y, z)] = make(x, y, z, meta, data)
		end
	end)
	oxide.events.on("tile_unloaded", function(x, y, z)
		loaded[key(x, y, z)] = nil
	end)
	oxide.events.on("tile_removed", function(x, y, z, data, id, meta)
		local q = loaded[key(x, y, z)]
		loaded[key(x, y, z)] = nil
		if id == B.QUARRY then
			remove_frame((q or make(x, y, z, meta or 3, data)).box)
		end
	end)
	oxide.events.on("block_placed", function(x, y, z, id, _, _, _, yaw)
		if id ~= B.QUARRY then
			return
		end
		local meta = towards(yaw)
		oxide.world.set_block(x, y, z, id, meta)
		local q = make(x, y, z, meta, nil)
		loaded[key(x, y, z)] = q
		save(q)
	end)
	oxide.events.on("block_used", function(x, y, z, id, _, _, item)
		local q = loaded[key(x, y, z)]
		if id ~= B.QUARRY or not q then
			return
		end
		-- BlockQuarry.onBlockActivated: the wrench has it build its frame again.
		if core.is_wrench(item) and oxide.player.sneaking() ~= true then
			q.built = false
			q.plan = {}
			q.digging = true
			q.dirty = true
			save(q)
		end
	end)
	oxide.events.on("world_tick", function(time)
		for _, q in loaded do
			update(q)
			power.tick(q.handler)
			if q.dirty or (time + q.x + q.z) % 40 == 0 then
				save(q)
			end
		end
	end)
end

return quarry
