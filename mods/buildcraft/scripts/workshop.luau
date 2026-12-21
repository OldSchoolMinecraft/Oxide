--!strict
-- The rest of BuildCraft|Factory's machines but the quarry: the auto workbench
-- (TileAutoWorkbench), the hopper (TileHopper) and the flood gate (TileFloodGate), each kept
-- with its block (`oxide.tiles`) and worked every tick of the world.

local ids = require("ids")
local liquids = require("liquids")
local inventories = require("inventories")
local core = require("core")
local B, I, beta = ids.block, ids.item, ids.beta
local key = ids.key

local workshop = {}

-- TileAutoWorkbench.CRAFT_TIME and UPDATE_TIME.
local CRAFT_TIME = 256
local UPDATE_TIME = 16
-- TileFloodGate.MAX_LIQUID and REBUILD_DELAY.
local FLOOD_CAPACITY = 2000
local REBUILD_DELAY = { 128, 256, 512, 1024, 2048, 4096, 8192, 16384 }
-- The most places a flood gate keeps in mind at once.
local FLOOD_QUEUE = 4096

export type Machine = {
	x: number,
	y: number,
	z: number,
	id: number,
	-- The auto workbench's grid (1 to 9) and what it made; the hopper's four slots.
	slots: { [number]: inventories.Stack? },
	result: inventories.Stack?,
	progress: number,
	update: number,
	-- The auto workbench may use the last of each stack (useLast), once.
	use_last: boolean,
	-- The flood gate.
	tank: liquids.Tank,
	powered: boolean,
	tick: number,
	delay: number,
	layers: { [number]: { { number } } },
	visited: { [string]: boolean },
	dirty: boolean,
}

local loaded: { [string]: Machine } = {}
workshop.loaded = loaded

local function tile(name: string): number
	return oxide.assets.tile(`blocks/{name}.png`)
end

function workshop.add()
	local bench_top, bench_side = tile("autoWorkbench_top"), tile("autoWorkbench_side")
	oxide.blocks.add(B.AUTO_WORKBENCH, {
		name = "Autocrafting Table",
		tiles = { top = bench_top, bottom = bench_top, side = bench_side },
		hardness = 1,
		sound = "wood",
		tool = "axe",
		usable = true,
	})
	-- BlockHopper, drawn as its model's three parts.
	local top, side, bottom, middle = tile("hopperTop"), tile("hopperSide"), tile("hopperBottom"), tile("hopper_middle")
	workshop.hopper_boxes = {
		{ 0, 0.625, 0, 1, 1, 1, tiles = { top = top, bottom = side, north = side, south = side, west = side, east = side } },
		{ 0.25, 0.25, 0.25, 0.75, 0.625, 0.75, tile = middle },
		{ 0.375, 0, 0.375, 0.625, 0.25, 0.625, tile = bottom },
	}
	oxide.blocks.add(B.HOPPER, {
		name = "Hopper",
		shape = "cutout",
		item = { boxes = workshop.hopper_boxes },
		tiles = { top = top, bottom = bottom, side = side },
		hardness = 5,
		resistance = 10,
		sound = "stone",
		tool = "pickaxe",
		opacity = 0,
		usable = true,
	})
	oxide.blocks.add(B.FLOOD_GATE, {
		name = "Flood Gate",
		tiles = { top = tile("floodgate_top"), bottom = tile("floodgate_bottom"), side = tile("floodgate_side") },
		hardness = 5,
		resistance = 10,
		sound = "stone",
		tool = "pickaxe",
		usable = true,
	})
	-- BuildCraftFactory.loadRecipes. Iron bars are not in Beta: iron ingots in their place.
	oxide.recipes.add({ output = B.AUTO_WORKBENCH, shape = { " g ", "gwg", " g " }, key = { w = beta.WORKBENCH, g = I.WOODEN_GEAR } })
	oxide.recipes.add({ output = B.HOPPER, shape = { "ICI", "IGI", " I " }, key = { I = beta.IRON, C = beta.CHEST, G = I.STONE_GEAR } })
	oxide.recipes.add({
		output = B.FLOOD_GATE,
		shape = { "IGI", "FTF", "IFI" },
		key = { I = beta.IRON, T = B.TANK, G = I.IRON_GEAR, F = beta.IRON },
	})
end

local function make(x: number, y: number, z: number, id: number, data: any): Machine
	local machine: Machine = {
		x = x,
		y = y,
		z = z,
		id = id,
		slots = {},
		result = nil,
		progress = 0,
		update = math.random(0, 15),
		use_last = false,
		tank = liquids.tank(FLOOD_CAPACITY),
		powered = false,
		tick = math.random(0, 15),
		delay = 1,
		layers = {},
		visited = {},
		dirty = false,
	}
	if type(data) == "table" then
		machine.slots = inventories.load_list(data.slots, 9)
		local result = inventories.load_list(data.result, 1)
		machine.result = result[1]
		machine.progress = tonumber(data.progress) or 0
		machine.use_last = data.use_last == true
		liquids.load(machine.tank, data.tank)
		machine.powered = data.powered == true
	end
	if id == B.HOPPER then
		oxide.tiles.look(x, y, z, workshop.hopper_boxes)
	end
	return machine
end

local function save(machine: Machine)
	oxide.tiles.set(machine.x, machine.y, machine.z, {
		slots = inventories.save_list(machine.slots, 9),
		result = inventories.save_list({ machine.result }, 1),
		progress = machine.progress,
		use_last = machine.use_last,
		tank = liquids.save(machine.tank),
		powered = machine.powered,
	})
	machine.dirty = false
end
workshop.save = save

function workshop.at(x: number, y: number, z: number): Machine?
	return loaded[key(x, y, z)]
end

---------------------------------------------------------------------------------------
-- The auto workbench.

-- What a filled container leaves behind when it is used up (Item.getContainerItem).
local CONTAINERS: { [number]: number } = { [beta.WATER_BUCKET] = beta.BUCKET, [beta.LAVA_BUCKET] = beta.BUCKET, [335] = beta.BUCKET }

-- TileAutoWorkbench.findRecipe: nothing that does not stack, nor a container, in the grid.
local function recipe_output(bench: Machine): inventories.Stack?
	local grid = {}
	for slot = 1, 9 do
		local stack = bench.slots[slot]
		if stack then
			if inventories.max_stack(stack.id) <= 1 or CONTAINERS[stack.id] or liquids.of_bucket(stack.id) then
				return nil
			end
			grid[slot] = { stack.id, 1, stack.damage }
		else
			grid[slot] = false
		end
	end
	local made = oxide.recipes.craft(grid)
	if not made then
		return nil
	end
	return { id = made.id, count = made.count or 1, damage = made.damage or 0 }
end
workshop.recipe_output = recipe_output

-- TileAutoWorkbench.balanceSlots: a stack gives one to another of the same that has two
-- fewer, slot by slot.
local function balance(bench: Machine)
	for a = 1, 9 do
		local stack_a = bench.slots[a]
		if stack_a then
			for b = 1, 9 do
				local stack_b = bench.slots[b]
				if a ~= b and stack_b and stack_a.id == stack_b.id and stack_a.damage == stack_b.damage and stack_a.count > stack_b.count + 1 then
					stack_a = { id = stack_a.id, count = stack_a.count - 1, damage = stack_a.damage }
					bench.slots[a] = stack_a
					bench.slots[b] = { id = stack_b.id, count = stack_b.count + 1, damage = stack_b.damage }
					bench.dirty = true
				end
			end
		end
	end
end

-- TileAutoWorkbench.isLast: some stack of the grid has one left.
local function is_last(bench: Machine): boolean
	local least = 64
	for slot = 1, 9 do
		local stack = bench.slots[slot]
		if stack and stack.count < least then
			least = stack.count
		end
	end
	return least <= 1
end

-- TileAutoWorkbench.updateCrafting: every sixteen ticks it goes on, and makes the recipe
-- when it has gone 256; each stack of the grid gives one (SlotCrafting.onPickupFromSlot).
local function craft(bench: Machine)
	local made = recipe_output(bench)
	if not made then
		bench.progress = 0
		return
	end
	if not bench.use_last and is_last(bench) then
		bench.progress = 0
		return
	end
	bench.progress += UPDATE_TIME
	bench.dirty = true
	if bench.progress < CRAFT_TIME then
		return
	end
	bench.progress = 0
	bench.use_last = false
	for slot = 1, 9 do
		local stack = bench.slots[slot]
		if stack then
			if stack.count > 1 then
				bench.slots[slot] = { id = stack.id, count = stack.count - 1, damage = stack.damage }
			else
				bench.slots[slot] = nil
			end
		end
	end
	bench.result = made
end

---------------------------------------------------------------------------------------
-- The hopper.

-- TileHopper.updateEntity: every other tick, one item of its first slot that the inventory
-- under it takes.
local function hopper_update(hopper: Machine)
	local x, y, z = hopper.x, hopper.y - 1, hopper.z
	if not inventories.at(x, y, z) then
		return
	end
	for slot = 1, 4 do
		local stack = hopper.slots[slot]
		if stack then
			local one = { id = stack.id, count = 1, damage = stack.damage }
			if inventories.add(x, y, z, ids.UP, one, true) > 0 then
				hopper.slots[slot] = if stack.count > 1 then { id = stack.id, count = stack.count - 1, damage = stack.damage } else nil
				hopper.dirty = true
				return
			end
		end
	end
end

---------------------------------------------------------------------------------------
-- The flood gate.

-- BuildCraftAPI.softBlocks, as BuildCraftCore marks them: what a liquid may flow into.
local SOFT = { [0] = true, [8] = true, [9] = true, [10] = true, [11] = true, [31] = true, [32] = true, [51] = true, [78] = true }

local function soft(id: number?): boolean
	return id ~= nil and (SOFT[id] == true or liquids.of_block(id) ~= nil)
end
workshop.soft = soft

-- TileFloodGate.canPlaceFluidAt: soft, and not a source already.
local function can_place(x: number, y: number, z: number): boolean
	local id, meta = oxide.world.block(x, y, z)
	if not soft(id) then
		return false
	end
	return not (liquids.of_block(id) ~= nil and meta == 0)
end

-- TileFloodGate.queueForFilling.
local function queue(gate: Machine, x: number, y: number, z: number, found: { { number } })
	local k = key(x, y, z)
	if gate.visited[k] then
		return
	end
	gate.visited[k] = true
	if (x - gate.x) ^ 2 + (z - gate.z) ^ 2 > 4096 or y < 1 then
		return
	end
	local id = oxide.world.block(x, y, z)
	if liquids.of_block(id) == gate.tank.liquid then
		table.insert(found, { x, y, z })
	end
	if can_place(x, y, z) then
		gate.layers[y] = gate.layers[y] or {}
		local layer = gate.layers[y]
		if #layer < FLOOD_QUEUE then
			table.insert(layer, { x, y, z })
		end
	end
end

-- TileFloodGate.queueAdjacent: under it and about it, never above.
local function adjacent(gate: Machine, x: number, y: number, z: number, found: { { number } })
	if not gate.tank.liquid then
		return
	end
	queue(gate, x, y - 1, z, found)
	queue(gate, x + 1, y, z, found)
	queue(gate, x - 1, y, z, found)
	queue(gate, x, y, z + 1, found)
	queue(gate, x, y, z - 1, found)
end

-- TileFloodGate.expandQueue: on through the liquid it has let out already.
local function expand(gate: Machine, found: { { number } })
	local count = 0
	while #found > 0 and count < FLOOD_QUEUE do
		local next_found = {}
		for _, at in found do
			adjacent(gate, at[1], at[2], at[3], next_found)
			count += 1
		end
		found = next_found
	end
end

-- TileFloodGate.rebuildQueue.
local function rebuild(gate: Machine)
	gate.layers = {}
	gate.visited = {}
	local found = {}
	adjacent(gate, gate.x, gate.y, gate.z, found)
	expand(gate, found)
end
workshop.rebuild = rebuild

-- TileFloodGate.getNextIndexToFill: the lowest layer's first.
local function next_index(gate: Machine): { number }?
	while true do
		local low = nil
		for y in gate.layers do
			if not low or y < low then
				low = y
			end
		end
		if not low then
			return nil
		end
		local layer = gate.layers[low]
		if #layer > 0 then
			return table.remove(layer, 1)
		end
		gate.layers[low] = nil
	end
end

-- TileFloodGate.updateEntity: a bucket's worth let out every sixteen ticks, unless
-- redstone holds it.
local function flood_update(gate: Machine)
	local now = (oxide.world.powered(gate.x, gate.y, gate.z)) == true
	if now ~= gate.powered then
		gate.powered = now
		gate.dirty = true
		if not now then
			rebuild(gate)
		end
	end
	if gate.powered then
		return
	end
	gate.tick += 1
	if gate.tick % 16 ~= 0 then
		return
	end
	local liquid, amount = liquids.drain(gate.tank, liquids.BUCKET, false)
	if not liquid or amount < liquids.BUCKET then
		return
	end
	-- No water in the Nether.
	if liquid == "water" and oxide.player.dimension() == -1 then
		liquids.drain(gate.tank, liquids.BUCKET, true)
		gate.dirty = true
		return
	end
	if gate.tick % REBUILD_DELAY[gate.delay] == 0 then
		gate.delay = math.min(gate.delay + 1, #REBUILD_DELAY)
		rebuild(gate)
	end
	local index = next_index(gate)
	if index and can_place(index[1], index[2], index[3]) then
		local block = liquids.block(liquid :: string)
		if block and oxide.world.set_block(index[1], index[2], index[3], block, 0) then
			liquids.drain(gate.tank, liquids.BUCKET, true)
			gate.delay = 1
			gate.dirty = true
			local found = {}
			adjacent(gate, index[1], index[2], index[3], found)
			expand(gate, found)
		end
	end
end

---------------------------------------------------------------------------------------

-- The screens of the auto workbench and the hopper (`screens.luau` sets this).
workshop.open = function(_: Machine) end

local MACHINES = { [B.AUTO_WORKBENCH] = true, [B.HOPPER] = true, [B.FLOOD_GATE] = true }

function workshop.start()
	inventories.register(function(x, y, z)
		local machine = loaded[key(x, y, z)]
		if not machine or machine.id == B.FLOOD_GATE then
			return nil
		end
		if machine.id == B.HOPPER then
			return {
				add = function(_, stack, really)
					local added = inventories.add_into(machine.slots, 4, stack, really)
					if added > 0 and really then
						machine.dirty = true
					end
					return added
				end,
				take = function(_, most, match)
					local taken = inventories.take_from(machine.slots, 4, most, match)
					if taken then
						machine.dirty = true
					end
					return taken
				end,
				slots = function()
					return inventories.views_of(machine.slots, 4)
				end,
			}
		end
		-- TileAutoWorkbench: what comes in tops up the grid's stacks (isItemValidForSlot: a
		-- slot that holds something); what goes out is what it made.
		local function fits(slot: number, stack: inventories.Stack): boolean
			local there = machine.slots[slot]
			return there ~= nil and there.id == stack.id and there.damage == stack.damage
		end
		return {
			add = function(_, stack, really)
				local added = inventories.add_into(machine.slots, 9, stack, really, fits)
				if added > 0 and really then
					machine.dirty = true
				end
				return added
			end,
			take = function(_, most, match)
				local result = machine.result
				if not result or (match and not match(result)) then
					return nil
				end
				local taken = math.min(most, result.count)
				machine.result = if result.count > taken then { id = result.id, count = result.count - taken, damage = result.damage } else nil
				machine.dirty = true
				return { id = result.id, count = taken, damage = result.damage }
			end,
			slots = function()
				local views = { { stack = machine.result, fits = function()
					return false
				end } }
				for _, view in inventories.views_of(machine.slots, 9, fits) do
					table.insert(views, view)
				end
				return views
			end,
		}
	end)
	liquids.register(function(x, y, z)
		local machine = loaded[key(x, y, z)]
		if not machine or machine.id ~= B.FLOOD_GATE then
			return nil
		end
		return {
			fill = function(liquid, amount, really)
				local used = liquids.fill(machine.tank, liquid, amount, really)
				if used > 0 and really then
					machine.dirty = true
				end
				return used
			end,
			tanks = function()
				return { machine.tank }
			end,
		}
	end)
	oxide.events.on("tile_loaded", function(x, y, z, data, id)
		if MACHINES[id] then
			loaded[key(x, y, z)] = make(x, y, z, id, data)
		end
	end)
	oxide.events.on("tile_unloaded", function(x, y, z)
		loaded[key(x, y, z)] = nil
	end)
	oxide.events.on("tile_removed", function(x, y, z, data, id)
		local machine = loaded[key(x, y, z)]
		loaded[key(x, y, z)] = nil
		if not MACHINES[id] or id == B.FLOOD_GATE then
			return
		end
		-- What it held comes out (Utils.preDestroyBlock).
		local held = machine or make(x, y, z, id, data)
		for slot = 1, 9 do
			local stack = held.slots[slot]
			if stack then
				oxide.world.drop(x + 0.5, y + 0.5, z + 0.5, stack)
			end
		end
		if held.result then
			oxide.world.drop(x + 0.5, y + 0.5, z + 0.5, held.result)
		end
	end)
	oxide.events.on("block_placed", function(x, y, z, id)
		if not MACHINES[id] then
			return
		end
		local machine = make(x, y, z, id, nil)
		loaded[key(x, y, z)] = machine
		if id == B.FLOOD_GATE then
			machine.powered = (oxide.world.powered(x, y, z)) == true
		end
		save(machine)
	end)
	oxide.events.on("block_used", function(x, y, z, id, _, _, item)
		local machine = loaded[key(x, y, z)]
		if not MACHINES[id] or not machine then
			return
		end
		if id == B.FLOOD_GATE then
			-- BlockFloodGate.onBlockActivated: the wrench has it look again; a bucket pours in.
			if core.is_wrench(item) then
				rebuild(machine)
				return
			end
			liquids.bucket_used(item, function(liquid, amount, really)
				local used = liquids.fill(machine.tank, liquid, amount, really)
				if used > 0 and really then
					machine.dirty = true
				end
				return used
			end, nil)
			return
		end
		workshop.open(machine)
	end)
	oxide.events.on("world_tick", function(time)
		for _, machine in loaded do
			if machine.id == B.AUTO_WORKBENCH then
				balance(machine)
				if not machine.result then
					machine.update += 1
					if machine.update % UPDATE_TIME == 0 then
						craft(machine)
					end
				end
			elseif machine.id == B.HOPPER then
				if time % 2 == 0 then
					hopper_update(machine)
				end
			else
				flood_update(machine)
			end
			if machine.dirty then
				save(machine)
			end
		end
	end)
end

workshop.CRAFT_TIME = CRAFT_TIME

return workshop
