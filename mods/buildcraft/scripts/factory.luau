--!strict
-- BuildCraft|Factory's machines: the tank (TileTank), the pump (TilePump), the mining well
-- and its pipe (TileMiningWell, BlockPlainPipe) and the refinery (TileRefinery), each kept
-- with its block (`oxide.tiles`) and worked every tick of the world.

local ids = require("ids")
local power = require("power")
local liquids = require("liquids")
local inventories = require("inventories")
local pipes = require("pipes")
local machines = require("machines")
local B, I, beta = ids.block, ids.item, ids.beta
local SIDES, key = ids.SIDES, ids.key

local factory = {}

-- TileTank, TilePump.MAX_LIQUID and TileRefinery.LIQUID_PER_SLOT.
local TANK_CAPACITY = 16000
local PUMP_CAPACITY = 16000
local REFINERY_CAPACITY = 4000
-- TilePump: how far it looks for a liquid's blocks, and how often it looks again.
local PUMP_REACH = 64
local REBUILD_DELAY = 512
-- The most blocks of a lake the pump keeps in mind at once.
local PUMP_QUEUE = 4096
-- BuildCraftFactory.miningDepth.
local MINING_DEPTH = 256
-- RefineryRecipes, as BuildCraftEnergy adds its one: a thousandth of oil to one of fuel for
-- 12 MJ, each tick.
local REFINERY_RECIPES: { [string]: { result: string, energy: number } } = {
	oil = { result = "fuel", energy = 12 },
}

export type Machine = {
	x: number,
	y: number,
	z: number,
	id: number,
	tank: liquids.Tank,
	-- The refinery's second tank and what it makes.
	tank2: liquids.Tank,
	result: liquids.Tank,
	handler: power.Handler,
	-- The pump: redstone stops it; where its tube is and is going; the source blocks it
	-- found, by layer; and its ticks.
	powered: boolean,
	tube: number,
	aim: number,
	layers: { [number]: { { number } } },
	found: number,
	rebuilt: number,
	tick: number,
	-- The mining well has dug as far as it can.
	digging: boolean,
	-- The refinery is at work (isActive), and its animation (animationSpeed).
	active: boolean,
	animation: number,
	dirty: boolean,
}

local loaded: { [string]: Machine } = {}
factory.loaded = loaded

local function tile(name: string): number
	return oxide.assets.tile(`blocks/{name}.png`)
end

-- A block's faces by metadata for a machine that faces the player who put it down (2 to 5,
-- Beta's numbers for north, south, west and east): its front that way, its back across.
local function facing(front: number, back: number, side: number, top: number, bottom: number, east: number?, west: number?): { [number]: any }
	local NAMES = { [2] = "north", [3] = "south", [4] = "west", [5] = "east" }
	local by_meta = {}
	for meta = 2, 5 do
		local faces: { [string]: number } = { top = top, bottom = bottom }
		for other = 2, 5 do
			faces[NAMES[other]] = side
		end
		faces[NAMES[meta]] = front
		faces[NAMES[ids.opposite(meta)]] = back
		if east and west then
			-- The refinery's sides to the right and left of its front.
			local right = { [2] = 4, [3] = 5, [4] = 3, [5] = 2 }
			faces[NAMES[right[meta]]] = east
			faces[NAMES[ids.opposite(right[meta])]] = west
		end
		by_meta[meta] = faces
	end
	by_meta[0] = by_meta[3]
	return by_meta
end

-- The tank's faces, for the box it is drawn as.
local tank_faces: { [string]: number } = {}

function factory.add()
	local top, side = tile("tank_top"), tile("tank_bottom_side")
	tank_faces = { top = top, bottom = top, north = side, south = side, west = side, east = side }
	oxide.blocks.add(B.TANK, {
		name = "Tank",
		shape = "clear",
		item = { boxes = { { 0.125, 0, 0.125, 0.875, 1, 0.875, tiles = tank_faces } } },
		tiles = { top = top, bottom = top, side = side },
		hardness = 0.5,
		sound = "glass",
		opacity = 0,
		usable = true,
	})
	oxide.blocks.add(B.PUMP, {
		name = "Pump",
		tiles = { top = tile("pump_top"), bottom = tile("pump_bottom"), side = tile("pump_side") },
		hardness = 5,
		resistance = 10,
		sound = "stone",
		tool = "pickaxe",
	})
	oxide.blocks.add(B.MINING_WELL, {
		name = "Mining Well",
		tiles = facing(tile("miningwell_front"), tile("miningwell_back"), tile("miningwell_side"), tile("miningwell_top"), tile("miningwell_top")),
		hardness = 5,
		resistance = 10,
		sound = "stone",
		tool = "pickaxe",
	})
	oxide.blocks.add(B.PLAIN_PIPE, {
		name = "Mining Pipe",
		shape = "cutout",
		tile = tile("blockPlainPipe"),
		hardness = 0.5,
		sound = "stone",
		opacity = 0,
		drops = false,
	})
	oxide.blocks.add(B.REFINERY, {
		name = "Refinery",
		shape = "cutout",
		tiles = facing(
			tile("refineryFront"),
			tile("refineryBack"),
			tile("refineryEast"),
			tile("refineryTop"),
			tile("refineryBottom"),
			tile("refineryEast"),
			tile("refineryWest")
		),
		hardness = 5,
		resistance = 10,
		sound = "stone",
		tool = "pickaxe",
		opacity = 0,
		usable = true,
	})
	-- BuildCraftFactory.loadRecipes.
	oxide.recipes.add({
		output = B.MINING_WELL,
		shape = { "ipi", "igi", "iPi" },
		key = { p = beta.REDSTONE, i = beta.IRON, g = I.IRON_GEAR, P = beta.IRON_PICKAXE },
	})
	oxide.recipes.add({
		output = B.PUMP,
		shape = { "iri", "iTi", "gpg" },
		key = { r = beta.REDSTONE, i = beta.IRON, T = B.TANK, g = I.IRON_GEAR, p = I.PIPE_FLUIDS_GOLD },
	})
	oxide.recipes.add({ output = B.TANK, shape = { "ggg", "g g", "ggg" }, key = { g = beta.GLASS } })
	oxide.recipes.add({
		output = B.REFINERY,
		shape = { "RTR", "TGT" },
		key = { T = B.TANK, G = I.DIAMOND_GEAR, R = beta.REDSTONE_TORCH },
	})
end

local function make(x: number, y: number, z: number, id: number, data: any): Machine
	local machine: Machine = {
		x = x,
		y = y,
		z = z,
		id = id,
		tank = liquids.tank(TANK_CAPACITY),
		tank2 = liquids.tank(REFINERY_CAPACITY),
		result = liquids.tank(REFINERY_CAPACITY),
		handler = power.handler(1, 1, 1, 1, 0),
		powered = false,
		tube = y,
		aim = y,
		layers = {},
		found = 0,
		rebuilt = 0,
		tick = math.random(0, 127),
		digging = true,
		active = false,
		animation = 0,
		dirty = false,
	}
	if id == B.PUMP then
		-- TilePump.initPowerProvider: 1 to 15 at once, 10 to work, 100 at most, a joule
		-- lost each hundred ticks.
		machine.tank = liquids.tank(PUMP_CAPACITY)
		machine.handler = power.handler(1, 15, 10, 100, 0.01)
	elseif id == B.MINING_WELL then
		-- TileMiningWell: 100 at once, 64 to dig, 1000 at most, a joule lost a tick.
		machine.handler = power.handler(100, 100, 64, 1000, 1)
	elseif id == B.REFINERY then
		machine.tank = liquids.tank(REFINERY_CAPACITY)
		machine.handler = power.handler(50, 150, 25, 1000, 1)
	end
	if type(data) == "table" then
		liquids.load(machine.tank, data.tank)
		liquids.load(machine.tank2, data.tank2)
		liquids.load(machine.result, data.result)
		machine.handler.stored = tonumber(data.stored) or 0
		machine.tube = tonumber(data.tube) or y
		machine.aim = tonumber(data.aim) or y
		machine.powered = data.powered == true
		machine.digging = data.digging ~= false
	end
	if id == B.TANK then
		-- BlockTank's bounds: two pixels in from each side.
		oxide.tiles.look(x, y, z, { { 0.125, 0, 0.125, 0.875, 1, 0.875, tiles = tank_faces } })
	end
	return machine
end

local function save(machine: Machine)
	oxide.tiles.set(machine.x, machine.y, machine.z, {
		tank = liquids.save(machine.tank),
		tank2 = liquids.save(machine.tank2),
		result = liquids.save(machine.result),
		stored = machine.handler.stored,
		tube = machine.tube,
		aim = machine.aim,
		powered = machine.powered,
		digging = machine.digging,
	})
	machine.dirty = false
end

function factory.at(x: number, y: number, z: number): Machine?
	return loaded[key(x, y, z)]
end

-- TileTank.getTankBelow and getTankAbove.
local function tank_at(x: number, y: number, z: number): Machine?
	local machine = loaded[key(x, y, z)]
	return if machine and machine.id == B.TANK then machine else nil
end

local function bottom(tank: Machine): Machine
	local below = tank_at(tank.x, tank.y - 1, tank.z)
	while below do
		tank = below
		below = tank_at(tank.x, tank.y - 1, tank.z)
	end
	return tank
end

-- TileTank.fill: into the bottom tank of a stack, and what does not fit up through those
-- above, if the bottom holds the same liquid or none.
local function tank_fill(tank: Machine, liquid: string, amount: number, really: boolean): number
	local at: Machine? = bottom(tank)
	local first = (at :: Machine).tank
	if first.liquid and first.liquid ~= liquid and first.amount > 0 then
		return 0
	end
	local total = 0
	while at and amount > 0 do
		local used = liquids.fill(at.tank, liquid, amount, really)
		if used > 0 and really then
			at.dirty = true
		end
		amount -= used
		total += used
		at = tank_at(at.x, at.y + 1, at.z)
	end
	return total
end

-- TileTank.drain: from the bottom tank.
local function tank_drain(tank: Machine, amount: number, really: boolean): (string?, number)
	local low = bottom(tank)
	if really then
		low.dirty = true
	end
	return liquids.drain(low.tank, amount, really)
end

-- What the whole stack holds (TileTank.getTankInfo), for its screen: the bottom's liquid and
-- all of it above, and the room there is.
function factory.stack(tank: Machine): (string?, number, number)
	local at: Machine? = bottom(tank)
	local liquid = (at :: Machine).tank.liquid
	local amount, capacity = 0, 0
	while at do
		if at.tank.liquid == liquid then
			amount += at.tank.amount
		end
		capacity += at.tank.capacity
		at = tank_at(at.x, at.y + 1, at.z)
	end
	return liquid, amount, capacity
end

-- TileTank.moveFluidBelow.
local function settle(tank: Machine)
	local below = tank_at(tank.x, tank.y - 1, tank.z)
	if not below or not tank.tank.liquid then
		return
	end
	local used = liquids.fill(below.tank, tank.tank.liquid :: string, tank.tank.amount, true)
	if used > 0 then
		liquids.drain(tank.tank, used, true)
		tank.dirty = true
		below.dirty = true
	end
end

-- TileRefinery.fill: a liquid a recipe takes goes into a tank that holds it, or an empty one.
local function refinery_fill(refinery: Machine, liquid: string, amount: number, really: boolean): number
	if not REFINERY_RECIPES[liquid] then
		return 0
	end
	local used = 0
	if refinery.tank.liquid == liquid or (not refinery.tank.liquid and refinery.tank2.liquid ~= liquid) then
		used = liquids.fill(refinery.tank, liquid, amount, really)
	end
	if used == 0 and (refinery.tank2.liquid == liquid or not refinery.tank2.liquid) then
		used = liquids.fill(refinery.tank2, liquid, amount, really)
	end
	if used > 0 and really then
		refinery.dirty = true
	end
	return used
end

-- TileRefinery.updateEntity: one thousandth of each ingredient into its result, while it
-- holds the joules.
local function refine(refinery: Machine)
	refinery.active = false
	local liquid = refinery.tank.liquid or refinery.tank2.liquid
	local recipe = if liquid then REFINERY_RECIPES[liquid :: string] else nil
	if not recipe then
		refinery.animation = math.max(refinery.animation - 0.1, 0)
		return
	end
	if liquids.fill(refinery.result, recipe.result, 1, false) ~= 1 then
		refinery.animation = math.max(refinery.animation - 0.1, 0)
		return
	end
	refinery.active = true
	if refinery.handler.stored >= recipe.energy then
		refinery.animation = math.min(refinery.animation + 0.1, 5)
	else
		refinery.animation = math.max(refinery.animation - 0.1, 0)
	end
	if power.use(refinery.handler, recipe.energy, recipe.energy, true) > 0 then
		local from = if refinery.tank.liquid == liquid and refinery.tank.amount > 0 then refinery.tank else refinery.tank2
		liquids.drain(from, 1, true)
		liquids.fill(refinery.result, recipe.result, 1, true)
		refinery.dirty = true
	end
end

-- BlockUtil.canChangeBlock: not what cannot be broken, nor a liquid.
local function breakable(x: number, y: number, z: number): boolean
	local id = oxide.world.block(x, y, z)
	if not id then
		return false
	end
	if id == 0 then
		return true
	end
	local info = oxide.blocks.info(id)
	return info ~= nil and (info.hardness or -1) >= 0 and info.liquid == nil
end

-- Utils.addToRandomInventoryAround, then addToRandomPipeAround, then the world above.
local function give(machine: Machine, stack: inventories.Stack)
	local left = stack.count
	local sides = { 0, 1, 2, 3, 4, 5 }
	for n = #sides, 2, -1 do
		local m = math.random(n)
		sides[n], sides[m] = sides[m], sides[n]
	end
	for _, side in sides do
		local d = SIDES[side]
		local x, y, z = machine.x + d[1], machine.y + d[2], machine.z + d[3]
		if left > 0 and not pipes.at(x, y, z) and inventories.at(x, y, z) then
			left -= inventories.add(x, y, z, ids.opposite(side), { id = stack.id, count = left, damage = stack.damage }, true)
		end
	end
	if left > 0 and pipes.insert(machine.x, machine.y, machine.z, { id = stack.id, count = left, damage = stack.damage }) then
		left = 0
	end
	if left > 0 then
		-- Thrown up out of the well.
		oxide.world.drop(machine.x + 0.5, machine.y + 1.5, machine.z + 0.5, { stack.id, left, stack.damage }, { 0, 0.3, 0 })
	end
end

-- TileMiningWell.doWork: 64 MJ a block, down through its own pipe.
local function dig(well: Machine)
	if power.use(well.handler, 64, 64, true) ~= 64 then
		return
	end
	local depth = well.y - 1
	while oxide.world.block(well.x, depth, well.z) == B.PLAIN_PIPE do
		depth -= 1
	end
	if depth < 1 or depth < well.y - MINING_DEPTH or not breakable(well.x, depth, well.z) then
		well.digging = false
		well.dirty = true
		return
	end
	local was_air = oxide.world.block(well.x, depth, well.z) == 0
	local stacks = if was_air then nil else oxide.world.harvest(well.x, depth, well.z, true)
	oxide.world.set_block(well.x, depth, well.z, B.PLAIN_PIPE, 0)
	for _, stack in stacks or {} do
		give(well, { id = stack.id, count = stack.count, damage = stack.damage or 0 })
	end
end

-- BlockMiningWell.breakBlock (TileMiningWell.invalidate): its pipe goes with it.
local function remove_pipes(x: number, y: number, z: number)
	local depth = y - 1
	while depth > 0 and oxide.world.block(x, depth, z) == B.PLAIN_PIPE do
		oxide.world.set_block(x, depth, z, 0)
		depth -= 1
	end
end

-- The source blocks the pump will take next: the top layer's last.
local function next_source(pump: Machine, remove: boolean): { number }?
	local top = nil
	for y in pump.layers do
		if not top or y > top then
			top = y
		end
	end
	if not top then
		return nil
	end
	local layer = pump.layers[top]
	if #layer == 0 then
		pump.layers[top] = nil
		return next_source(pump, remove)
	end
	if remove then
		return table.remove(layer)
	end
	return layer[#layer]
end

-- TilePump.rebuildQueue: every source block of the liquid where the tube is, joined to it,
-- within 64 blocks across.
local function rebuild(pump: Machine)
	pump.layers = {}
	pump.found = 0
	local x, y, z = pump.x, pump.aim, pump.z
	local liquid = liquids.of_block(oxide.world.block(x, y, z))
	if not liquid or (pump.tank.liquid and pump.tank.liquid ~= liquid and pump.tank.amount > 0) then
		return
	end
	local seen: { [string]: boolean } = {}
	local frontier = {}
	local function visit(px: number, py: number, pz: number, into: { { number } })
		local k = key(px, py, pz)
		if seen[k] or pump.found >= PUMP_QUEUE then
			return
		end
		seen[k] = true
		if (px - pump.x) ^ 2 + (pz - pump.z) ^ 2 > PUMP_REACH * PUMP_REACH then
			return
		end
		if liquids.of_block(oxide.world.block(px, py, pz)) == liquid then
			table.insert(into, { px, py, pz })
			if liquids.source(px, py, pz) == liquid then
				pump.layers[py] = pump.layers[py] or {}
				table.insert(pump.layers[py], { px, py, pz })
				pump.found += 1
			end
		end
	end
	visit(x, y, z, frontier)
	while #frontier > 0 do
		local next_frontier = {}
		for _, at in frontier do
			visit(at[1], at[2] + 1, at[3], next_frontier)
			visit(at[1] + 1, at[2], at[3], next_frontier)
			visit(at[1] - 1, at[2], at[3], next_frontier)
			visit(at[1], at[2], at[3] + 1, next_frontier)
			visit(at[1], at[2], at[3] - 1, next_frontier)
			-- BuildCraftCore.consumeWaterSources is off: nine sources of water are as many as
			-- it needs to know of, for they fill again.
			if liquid == "water" and pump.found >= 9 then
				return
			end
		end
		frontier = next_frontier
	end
end

-- TilePump.updateEntity.
local function pump_update(pump: Machine)
	local now = (oxide.world.powered(pump.x, pump.y, pump.z)) == true
	if now ~= pump.powered then
		pump.powered = now
		pump.dirty = true
	end
	liquids.push(pump.tank, 400, pump.x, pump.y, pump.z)
	if pump.powered then
		-- Redstone stops it, and its tube goes back up (destroyTube).
		pump.layers = {}
		if pump.tube ~= pump.y then
			pump.tube, pump.aim = pump.y, pump.y
			pump.dirty = true
		end
		return
	end
	if pump.tube - pump.aim > 0.01 then
		pump.tube -= 0.01
		return
	end
	pump.tick += 1
	if pump.tick % 16 ~= 0 then
		return
	end
	local index = next_source(pump, false)
	local liquid = if index then liquids.source(index[1], index[2], index[3]) else nil
	if index and liquid then
		if
			liquids.fill(pump.tank, liquid, liquids.BUCKET, false) == liquids.BUCKET
			and power.use(pump.handler, 10, 10, true) == 10
		then
			if liquid ~= "water" or pump.found < 9 then
				local taken = next_source(pump, true) :: { number }
				oxide.world.set_block(taken[1], taken[2], taken[3], 0)
			end
			liquids.fill(pump.tank, liquid, liquids.BUCKET, true)
			pump.dirty = true
		end
	elseif index then
		-- It is gone: take the next.
		next_source(pump, true)
	elseif pump.tick % 128 == 0 or pump.rebuilt <= 0 then
		pump.rebuilt = REBUILD_DELAY // 16
		rebuild(pump)
		if not next_source(pump, false) then
			-- Down from the pump to the first liquid it may take, or to what stops the tube.
			for y = pump.y - 1, 1, -1 do
				local found = liquids.of_block(oxide.world.block(pump.x, y, pump.z))
				if found and (not pump.tank.liquid or pump.tank.liquid == found or pump.tank.amount == 0) then
					if pump.aim ~= y then
						pump.aim = y
						pump.dirty = true
					end
					return
				end
				local id = oxide.world.block(pump.x, y, pump.z)
				local info = if id and id ~= 0 then oxide.blocks.info(id) else nil
				if info and info.solid then
					return
				end
			end
		end
	else
		pump.rebuilt -= 1
	end
end

-- The screens of the tank and refinery (`screens.luau` sets this).
factory.open = function(_: Machine) end

local function used(x: number, y: number, z: number, item: any)
	local machine = loaded[key(x, y, z)]
	if not machine then
		return
	end
	if machine.id == B.TANK then
		local function fill(liquid: string, amount: number, really: boolean): number
			return tank_fill(machine, liquid, amount, really)
		end
		local function drain(amount: number, really: boolean): (string?, number)
			return tank_drain(machine, amount, really)
		end
		if not liquids.bucket_used(item, fill, drain) then
			factory.open(machine)
		end
	elseif machine.id == B.REFINERY then
		local function fill(liquid: string, amount: number, really: boolean): number
			return refinery_fill(machine, liquid, amount, really)
		end
		local function drain(amount: number, really: boolean): (string?, number)
			if really then
				machine.dirty = true
			end
			return liquids.drain(machine.result, amount, really)
		end
		if not liquids.bucket_used(item, fill, drain) then
			factory.open(machine)
		end
	end
end

-- Beta's face numbers for where a player looks (BlockMiningWell.onBlockPlacedBy): the
-- front towards them.
local function towards(yaw: number): number
	local quarter = math.floor(yaw * 4 / 360 + 0.5) % 4
	return ({ [0] = 2, [1] = 5, [2] = 3, [3] = 4 })[quarter]
end

function factory.start()
	power.register(function(x, y, z)
		local machine = loaded[key(x, y, z)]
		if machine and machine.id ~= B.TANK then
			return power.receiver(machine.handler)
		end
		return nil
	end)
	liquids.register(function(x, y, z)
		local machine = loaded[key(x, y, z)]
		if not machine then
			return nil
		end
		if machine.id == B.TANK then
			return {
				fill = function(liquid, amount, really)
					return tank_fill(machine, liquid, amount, really)
				end,
				drain = function(amount, really)
					return tank_drain(machine, amount, really)
				end,
				tanks = function()
					local liquid, held, capacity = factory.stack(machine)
					return { { liquid = liquid, amount = held, capacity = capacity } }
				end,
			}
		elseif machine.id == B.REFINERY then
			return {
				fill = function(liquid, amount, really)
					return refinery_fill(machine, liquid, amount, really)
				end,
				-- TileRefinery.drain: what it made.
				drain = function(amount, really)
					if really then
						machine.dirty = true
					end
					return liquids.drain(machine.result, amount, really)
				end,
				tanks = function()
					return { machine.tank, machine.tank2, machine.result }
				end,
			}
		elseif machine.id == B.PUMP then
			-- TilePump: nothing goes in; what it pumped may be drawn out.
			return {
				fill = function()
					return 0
				end,
				drain = function(amount, really)
					if really then
						machine.dirty = true
					end
					return liquids.drain(machine.tank, amount, really)
				end,
				tanks = function()
					return { machine.tank }
				end,
			}
		end
		return nil
	end)
	machines.register(function(x, y, z)
		local machine = loaded[key(x, y, z)]
		if not machine or machine.id == B.TANK then
			return nil
		end
		return {
			active = function()
				if machine.id == B.PUMP then
					-- TilePump.isActive: there is a source block to pump next.
					local index = next_source(machine, false)
					return index ~= nil and liquids.source(index[1], index[2], index[3]) ~= nil
				elseif machine.id == B.MINING_WELL then
					return machine.digging
				end
				return machine.active
			end,
			solids = machine.id == B.MINING_WELL or machine.id == B.REFINERY,
		}
	end)
	local MACHINES = { [B.TANK] = true, [B.PUMP] = true, [B.MINING_WELL] = true, [B.REFINERY] = true }
	oxide.events.on("tile_loaded", function(x, y, z, data, id)
		if MACHINES[id] then
			loaded[key(x, y, z)] = make(x, y, z, id, data)
		end
	end)
	oxide.events.on("tile_unloaded", function(x, y, z)
		loaded[key(x, y, z)] = nil
	end)
	oxide.events.on("tile_removed", function(x, y, z, _, id)
		loaded[key(x, y, z)] = nil
		if id == B.MINING_WELL then
			remove_pipes(x, y, z)
		end
	end)
	oxide.events.on("block_placed", function(x, y, z, id, _, _, _, yaw)
		if not MACHINES[id] then
			return
		end
		if id == B.MINING_WELL or id == B.REFINERY then
			oxide.world.set_block(x, y, z, id, towards(yaw))
		end
		local machine = make(x, y, z, id, nil)
		loaded[key(x, y, z)] = machine
		save(machine)
	end)
	oxide.events.on("block_used", function(x, y, z, id, _, _, item)
		if MACHINES[id] then
			used(x, y, z, item)
		end
	end)
	oxide.events.on("world_tick", function(time)
		for _, machine in loaded do
			if machine.id == B.TANK then
				settle(machine)
			elseif machine.id == B.PUMP then
				pump_update(machine)
				power.tick(machine.handler)
			elseif machine.id == B.MINING_WELL then
				-- PowerHandler.update: it works when it holds enough.
				if machine.handler.stored >= machine.handler.activation then
					dig(machine)
				end
				power.tick(machine.handler)
			elseif machine.id == B.REFINERY then
				refine(machine)
				power.tick(machine.handler)
			end
			if machine.dirty or (time + machine.x + machine.z) % 40 == 0 then
				save(machine)
			end
		end
	end)
end

-- Used by the tests and the screens: a tank's fill, as a pump gives it.
factory.tank_fill = tank_fill
factory.save = save

return factory
