--!strict
-- BuildCraft|Silicon: the laser (TileLaser), which gives power to an assembly table near
-- it, and the assembly table (TileAssemblyTable), which makes the chipsets, the gates and
-- the pipe wires (AssemblyRecipe) out of what it holds with the lasers' power.

local ids = require("ids")
local power = require("power")
local inventories = require("inventories")
local pipes = require("pipes")
local machines = require("machines")
local B, I, beta = ids.block, ids.item, ids.beta
local SIDES, key = ids.SIDES, ids.key

local silicon = {}

-- TileLaser.getMaxPowerSent, and how often it looks for a table (nextLaserSearch).
local LASER_POWER = 4
local LASER_SEARCH = 100
-- TileAssemblyTable's slots.
local TABLE_SLOTS = 12

-- ItemRedstoneChipset, by damage.
silicon.CHIPSETS = {
	[0] = { name = "Redstone Chipset", icon = "redstone_red_chipset" },
	[1] = { name = "Iron Chipset", icon = "redstone_iron_chipset" },
	[2] = { name = "Golden Chipset", icon = "redstone_gold_chipset" },
	[3] = { name = "Diamond Chipset", icon = "redstone_diamond_chipset" },
	[4] = { name = "Pulsating Chipset", icon = "redstone_pulsating_chipset" },
}

-- An AssemblyRecipe: what it takes (each `{ id, count, damage }`), the MJ it needs, and
-- what it makes.
export type Recipe = { input: { { number } }, energy: number, output: { number } }

local RECIPES: { Recipe } = {}
silicon.RECIPES = RECIPES

local function recipe(input: { { number } }, energy: number, output: { number })
	table.insert(RECIPES, { input = input, energy = energy, output = output })
end

-- BuildCraftSilicon.loadRecipes and BuildCraftTransport's wires. An ender pearl is not in
-- Beta: glowstone dust stands for it.
local function add_recipes()
	local CHIP = I.REDSTONE_CHIPSET
	recipe({ { beta.REDSTONE, 1, 0 } }, 10000, { CHIP, 1, 0 })
	recipe({ { beta.REDSTONE, 1, 0 }, { beta.IRON, 1, 0 } }, 20000, { CHIP, 1, 1 })
	recipe({ { beta.REDSTONE, 1, 0 }, { beta.GOLD, 1, 0 } }, 40000, { CHIP, 1, 2 })
	recipe({ { beta.REDSTONE, 1, 0 }, { beta.DIAMOND, 1, 0 } }, 80000, { CHIP, 1, 3 })
	recipe({ { beta.REDSTONE, 1, 0 }, { beta.GLOWSTONE_DUST, 1, 0 } }, 40000, { CHIP, 2, 4 })
	recipe({ { CHIP, 1, 0 } }, 20000, { I.GATE, 1, 0 })
	local red, blue, green, yellow = I.RED_PIPE_WIRE, I.BLUE_PIPE_WIRE, I.GREEN_PIPE_WIRE, I.YELLOW_PIPE_WIRE
	local gates_made = {
		{ 1, { { CHIP, 1, 1 }, { red, 1, 0 } }, 40000 },
		{ 2, { { CHIP, 1, 1 }, { red, 1, 0 } }, 40000 },
		{ 3, { { CHIP, 1, 2 }, { red, 1, 0 }, { blue, 1, 0 } }, 80000 },
		{ 4, { { CHIP, 1, 2 }, { red, 1, 0 }, { blue, 1, 0 } }, 80000 },
		{ 5, { { CHIP, 1, 3 }, { red, 1, 0 }, { blue, 1, 0 }, { green, 1, 0 }, { yellow, 1, 0 } }, 160000 },
		{ 6, { { CHIP, 1, 3 }, { red, 1, 0 }, { blue, 1, 0 }, { green, 1, 0 }, { yellow, 1, 0 } }, 160000 },
	}
	-- The autarchic gates: the gate, a pulsating chipset and an iron one.
	local AUTARCHIC = { [0] = 10000, 20000, 20000, 40000, 40000, 80000, 80000 }
	recipe({ { I.GATE, 1, 0 }, { CHIP, 1, 4 }, { CHIP, 1, 1 } }, AUTARCHIC[0], { I.GATE_AUTARCHIC, 1, 0 })
	for _, made in gates_made do
		local damage = made[1] :: number
		recipe(made[2] :: { { number } }, made[3] :: number, { I.GATE, 1, damage })
		recipe({ { I.GATE, 1, damage }, { CHIP, 1, 4 }, { CHIP, 1, 1 } }, AUTARCHIC[damage], { I.GATE_AUTARCHIC, 1, damage })
	end
	-- Eight of a wire from its dye (rose red, lapis, cactus green, dandelion yellow),
	-- redstone and iron.
	local DYES = { [0] = 1, 4, 2, 11 }
	for c = 0, 3 do
		recipe({ { beta.DYE, 1, DYES[c] }, { beta.REDSTONE, 1, 0 }, { beta.IRON, 1, 0 } }, 500, { I.RED_PIPE_WIRE + c, 8, 0 })
	end
end

export type Laser = {
	x: number,
	y: number,
	z: number,
	facing: number,
	handler: power.Handler,
	-- The table it gives to, by place, and the mode a gate last set (On, Off, or none).
	target: string?,
	mode: string,
	search: number,
	-- What it sent this tick, for the beam.
	sent: number,
	dirty: boolean,
}

export type Table = {
	x: number,
	y: number,
	z: number,
	slots: { [number]: inventories.Stack? },
	-- The recipes the player chose, by number, in order, and the one it is making.
	planned: { number },
	current: number?,
	energy: number,
	recent: number,
	dirty: boolean,
}

local lasers: { [string]: Laser } = {}
local tables: { [string]: Table } = {}
silicon.lasers = lasers
silicon.tables = tables

local function tile(name: string): number
	return oxide.assets.tile(`blocks/{name}.png`)
end

-- BlockLaserTable's height: nine pixels.
local TABLE_HEIGHT = 9 / 16

function silicon.add()
	local names, icons = {}, {}
	for damage, chip in silicon.CHIPSETS do
		names[damage] = chip.name
		icons[damage] = oxide.assets.item_tile(`items/{chip.icon}.png`)
	end
	oxide.items.add(I.REDSTONE_CHIPSET, { name = "Redstone Chipset", names = names, icon = icons[0], icons = icons })
	-- BlockLaser: it faces away from the block it was put against (its top there).
	local top, side, bottom = tile("laser_top"), tile("laser_side"), tile("laser_bottom")
	local NAMES = { [0] = "bottom", [1] = "top", [2] = "north", [3] = "south", [4] = "west", [5] = "east" }
	local by_meta: { [number]: any } = {}
	for meta = 0, 5 do
		local faces: { [string]: number } = {}
		for face = 0, 5 do
			faces[NAMES[face]] = if face == meta then top elseif face == ids.opposite(meta) then bottom else side
		end
		by_meta[meta] = faces
	end
	local SIDE_TILES = { north = side, south = side, west = side, east = side }
	local function faces(up: number, down: number): { [string]: number }
		local named = table.clone(SIDE_TILES)
		named.top, named.bottom = up, down
		return named
	end
	oxide.blocks.add(B.LASER, {
		name = "Laser",
		-- SiliconRenderBlock: a plate against the block it was put on and the emitter out
		-- of it, drawn as its looks (`LASER_LOOKS`); its item is the one facing down's plate
		-- under the one facing up's emitter, as renderInventoryBlock has it.
		shape = "cutout",
		opacity = 0,
		item = {
			boxes = {
				{ 0, 0, 0, 1, 0.25, 1, tiles = faces(bottom, top) },
				{ 0.3125, 0.25, 0.3125, 0.6875, 0.8125, 0.6875, tiles = faces(top, bottom) },
			},
		},
		tiles = by_meta,
		hardness = 10,
		resistance = 10,
		sound = "stone",
		tool = "pickaxe",
	})
	local t_top, t_side, t_bottom = tile("assemblytable_top"), tile("assemblytable_side"), tile("assemblytable_bottom")
	silicon.table_look = {
		{ 0, 0, 0, 1, TABLE_HEIGHT, 1, tiles = { top = t_top, bottom = t_bottom, north = t_side, south = t_side, west = t_side, east = t_side } },
	}
	oxide.blocks.add(B.ASSEMBLY_TABLE, {
		name = "Assembly Table",
		shape = "cutout",
		item = { boxes = silicon.table_look },
		tiles = { top = t_top, bottom = t_bottom, side = t_side },
		hardness = 10,
		resistance = 10,
		sound = "stone",
		tool = "pickaxe",
		opacity = 0,
		usable = true,
	})
	oxide.recipes.add({ output = B.LASER, shape = { "ORR", "DDR", "ORR" }, key = { O = beta.OBSIDIAN, R = beta.REDSTONE, D = beta.DIAMOND } })
	oxide.recipes.add({ output = B.ASSEMBLY_TABLE, shape = { "ORO", "ODO", "OGO" }, key = { O = beta.OBSIDIAN, R = beta.REDSTONE, D = beta.DIAMOND, G = I.DIAMOND_GEAR } })
	-- An iron AND gate and an OR gate are one another with a redstone chipset.
	oxide.recipes.add({ output = { I.GATE, 1, 2 }, ingredients = { { I.REDSTONE_CHIPSET, 0 }, { I.GATE, 1 } } })
	oxide.recipes.add({ output = { I.GATE, 1, 1 }, ingredients = { { I.REDSTONE_CHIPSET, 0 }, { I.GATE, 2 } } })
	add_recipes()
end

---------------------------------------------------------------------------------------
-- The assembly table.

-- AssemblyRecipe.canBeDone: it holds enough of each thing the recipe takes.
local function can_be_done(t: Table, r: Recipe): boolean
	for _, need in r.input do
		local found = 0
		for slot = 1, TABLE_SLOTS do
			local stack = t.slots[slot]
			if stack and stack.id == need[1] and stack.damage == need[3] then
				found += stack.count
			end
		end
		if found < need[2] then
			return false
		end
	end
	return true
end
silicon.can_be_done = can_be_done

-- TileAssemblyTable.getPotentialOutputs.
function silicon.potential(t: Table): { number }
	local list = {}
	for n, r in RECIPES do
		if can_be_done(t, r) then
			table.insert(list, n)
		end
	end
	return list
end

local function planned(t: Table, n: number): boolean
	return table.find(t.planned, n) ~= nil
end
silicon.planned = planned

-- TileAssemblyTable.setNextCurrentRecipe: the next planned recipe it can make after the
-- one it was making, or the first.
local function next_recipe(t: Table)
	local after = false
	for _, n in t.planned do
		if n == t.current then
			after = true
		elseif after and can_be_done(t, RECIPES[n]) then
			t.current = n
			return
		end
	end
	for _, n in t.planned do
		if can_be_done(t, RECIPES[n]) then
			t.current = n
			return
		end
	end
	t.current = nil
end

-- TileAssemblyTable.planOutput and cancelPlanOutput, from a click on a recipe.
function silicon.toggle(t: Table, n: number)
	local at = table.find(t.planned, n)
	if at then
		if t.current == n then
			t.current = nil
		end
		table.remove(t.planned, at)
		if #t.planned > 0 then
			t.current = t.planned[1]
		end
	else
		table.insert(t.planned, n)
		if t.current == nil or not planned(t, t.current :: number) then
			t.current = n
		end
	end
	t.dirty = true
end

-- Utils.addToRandomInventoryAround, then a pipe, then the world.
local function give(t: Table, stack: inventories.Stack)
	local left = stack.count
	for side = 0, 5 do
		local d = SIDES[side]
		local x, y, z = t.x + d[1], t.y + d[2], t.z + d[3]
		if left > 0 and not pipes.at(x, y, z) and inventories.at(x, y, z) then
			left -= inventories.add(x, y, z, ids.opposite(side), { id = stack.id, count = left, damage = stack.damage }, true)
		end
	end
	if left > 0 and pipes.insert(t.x, t.y, t.z, { id = stack.id, count = left, damage = stack.damage }) then
		left = 0
	end
	if left > 0 then
		oxide.world.drop(t.x + 0.5, t.y + 0.7, t.z + 0.5, { stack.id, left, stack.damage })
	end
end

-- TileAssemblyTable.useItems: each thing the recipe takes, from its slots.
local function use_items(t: Table, r: Recipe)
	for _, need in r.input do
		local left = need[2]
		for slot = 1, TABLE_SLOTS do
			local stack = t.slots[slot]
			if left > 0 and stack and stack.id == need[1] and stack.damage == need[3] then
				local taken = math.min(left, stack.count)
				left -= taken
				t.slots[slot] = if stack.count > taken then { id = stack.id, count = stack.count - taken, damage = stack.damage } else nil
			end
		end
	end
end

-- TileAssemblyTable.updateEntity: once the lasers have given what the recipe needs, it is
-- made.
local function table_update(t: Table)
	t.recent *= 0.95
	if t.current == nil then
		return
	end
	if not can_be_done(t, RECIPES[t.current :: number]) then
		next_recipe(t)
		if t.current == nil then
			return
		end
	end
	local r = RECIPES[t.current :: number]
	if t.energy >= r.energy then
		t.energy = 0
		if can_be_done(t, r) then
			use_items(t, r)
			give(t, { id = r.output[1], count = r.output[2], damage = r.output[3] })
			next_recipe(t)
		end
		t.dirty = true
	end
end

-- ILaserTarget.requiresLaserEnergy.
local function wants_power(t: Table): boolean
	return t.current ~= nil and t.energy < RECIPES[t.current :: number].energy
end

-- TileAssemblyTable.getCompletionRatio.
function silicon.completion(t: Table): number
	if t.current == nil then
		return 0
	end
	return math.min(t.energy / RECIPES[t.current :: number].energy, 1)
end

---------------------------------------------------------------------------------------
-- The laser.

-- TileLaser.findTable: a table that wants power within five blocks on its front's side.
local function find_table(laser: Laser)
	local x0, y0, z0, x1, y1, z1 = laser.x - 5, laser.y - 5, laser.z - 5, laser.x + 5, laser.y + 5, laser.z + 5
	local f = laser.facing
	if f == ids.WEST then
		x1 = laser.x
	elseif f == ids.EAST then
		x0 = laser.x
	elseif f == ids.DOWN then
		y1 = laser.y
	elseif f == ids.UP then
		y0 = laser.y
	elseif f == ids.NORTH then
		z1 = laser.z
	else
		z0 = laser.z
	end
	local found = {}
	for k, t in tables do
		if t.x >= x0 and t.x <= x1 and t.y >= y0 and t.y <= y1 and t.z >= z0 and t.z <= z1 and wants_power(t) then
			table.insert(found, k)
		end
	end
	laser.target = if #found > 0 then found[math.random(#found)] else nil
end

local function valid_target(laser: Laser): Table?
	local t = if laser.target then tables[laser.target :: string] else nil
	if t and wants_power(t) then
		return t
	end
	return nil
end

-- TileLaser.updateEntity: up to 4 MJ a tick into its table.
local function laser_update(laser: Laser)
	laser.sent = 0
	if laser.mode == "off" then
		return
	end
	local t = valid_target(laser)
	if not t then
		laser.search -= 1
		if laser.search <= 0 then
			laser.search = LASER_SEARCH
			find_table(laser)
			t = valid_target(laser)
		end
	end
	if not t or laser.handler.stored <= 0 then
		return
	end
	local sent = power.use(laser.handler, 0, LASER_POWER, true)
	local target = t :: Table
	target.energy += sent
	target.recent += sent
	laser.sent = sent
end

-- Where the beam leaves the laser and meets the table (TileLaser.updateLaser).
function silicon.beam(laser: Laser): { number }?
	if laser.sent <= 0 then
		return nil
	end
	local t = valid_target(laser)
	if not t then
		return nil
	end
	local d = SIDES[laser.facing] or { 0, 0, 1 }
	local target = t :: Table
	return {
		laser.x + 0.5 + d[1] * 0.3,
		laser.y + 0.5 + d[2] * 0.3,
		laser.z + 0.5 + d[3] * 0.3,
		target.x + 0.475,
		target.y + TABLE_HEIGHT,
		target.z + 0.475,
	}
end

---------------------------------------------------------------------------------------

-- SiliconRenderBlock.renderWorldBlock: by which way the laser faces, its plate and its
-- emitter.
local LASER_LOOKS: { [number]: { { number } } } = {
	[0] = { { 0, 0.75, 0, 1, 1, 1 }, { 0.3125, 0.1875, 0.3125, 0.6875, 0.75, 0.6875 } },
	[1] = { { 0, 0, 0, 1, 0.25, 1 }, { 0.3125, 0.25, 0.3125, 0.6875, 0.8125, 0.6875 } },
	[2] = { { 0, 0, 0.75, 1, 1, 1 }, { 0.3125, 0.3125, 0.1875, 0.6875, 0.6875, 0.75 } },
	[3] = { { 0, 0, 0, 1, 1, 0.25 }, { 0.3125, 0.3125, 0.25, 0.6875, 0.6875, 0.8125 } },
	[4] = { { 0.75, 0, 0, 1, 1, 1 }, { 0.1875, 0.3125, 0.3125, 0.75, 0.6875, 0.6875 } },
	[5] = { { 0, 0, 0, 0.25, 1, 1 }, { 0.25, 0.3125, 0.3125, 0.8125, 0.6875, 0.6875 } },
}

local function make_laser(x: number, y: number, z: number, meta: number, data: any): Laser
	local laser: Laser = {
		x = x,
		y = y,
		z = z,
		facing = meta,
		-- TileLaser.initPowerProvider: 25 to 150 at once, 1000 at most, half a joule lost a
		-- tick.
		handler = power.handler(25, 150, 25, 1000, 0.5),
		target = nil,
		mode = "",
		search = 0,
		sent = 0,
		dirty = false,
	}
	if type(data) == "table" then
		laser.handler.stored = tonumber(data.stored) or 0
		laser.mode = if type(data.mode) == "string" then data.mode else ""
	end
	oxide.tiles.look(x, y, z, LASER_LOOKS[meta] or LASER_LOOKS[1])
	return laser
end

local function make_table(x: number, y: number, z: number, data: any): Table
	local t: Table = { x = x, y = y, z = z, slots = {}, planned = {}, current = nil, energy = 0, recent = 0, dirty = false }
	if type(data) == "table" then
		t.slots = inventories.load_list(data.slots, TABLE_SLOTS)
		if type(data.planned) == "table" then
			for _, n in data.planned do
				if type(n) == "number" and RECIPES[n] then
					table.insert(t.planned, n)
				end
			end
		end
		t.current = if type(data.current) == "number" and RECIPES[data.current] then data.current else nil
		t.energy = tonumber(data.energy) or 0
	end
	oxide.tiles.look(x, y, z, silicon.table_look)
	return t
end

local function save_laser(laser: Laser)
	oxide.tiles.set(laser.x, laser.y, laser.z, { stored = laser.handler.stored, mode = laser.mode })
	laser.dirty = false
end

local function save_table(t: Table)
	oxide.tiles.set(t.x, t.y, t.z, {
		slots = inventories.save_list(t.slots, TABLE_SLOTS),
		planned = t.planned,
		current = t.current or false,
		energy = t.energy,
	})
	t.dirty = false
end
silicon.save_table = save_table

-- The assembly table's screen (`screens.luau` sets this).
silicon.open = function(_: Table) end

function silicon.start()
	power.register(function(x, y, z)
		local laser = lasers[key(x, y, z)]
		return if laser then power.receiver(laser.handler) else nil
	end)
	inventories.register(function(x, y, z)
		local t = tables[key(x, y, z)]
		if not t then
			return nil
		end
		return {
			add = function(_, stack, really)
				local added = inventories.add_into(t.slots, TABLE_SLOTS, stack, really)
				if added > 0 and really then
					t.dirty = true
					if t.current == nil then
						next_recipe(t)
					end
				end
				return added
			end,
			take = function(_, most, match)
				local taken = inventories.take_from(t.slots, TABLE_SLOTS, most, match)
				if taken then
					t.dirty = true
				end
				return taken
			end,
			slots = function()
				return inventories.views_of(t.slots, TABLE_SLOTS)
			end,
		}
	end)
	machines.register(function(x, y, z)
		local laser = lasers[key(x, y, z)]
		if laser then
			return {
				active = function()
					return valid_target(laser) ~= nil
				end,
				allows = { on = true, off = true },
				act = function(action: string)
					if laser.mode ~= action then
						laser.mode = action
						laser.dirty = true
					end
				end,
			}
		end
		local t = tables[key(x, y, z)]
		if t then
			return {
				active = function()
					return t.current ~= nil
				end,
				solids = true,
			}
		end
		return nil
	end)
	oxide.events.on("tile_loaded", function(x, y, z, data, id, meta)
		if id == B.LASER then
			lasers[key(x, y, z)] = make_laser(x, y, z, meta, data)
		elseif id == B.ASSEMBLY_TABLE then
			tables[key(x, y, z)] = make_table(x, y, z, data)
		end
	end)
	oxide.events.on("tile_unloaded", function(x, y, z)
		lasers[key(x, y, z)] = nil
		tables[key(x, y, z)] = nil
	end)
	oxide.events.on("tile_removed", function(x, y, z, data, id)
		local t = tables[key(x, y, z)]
		lasers[key(x, y, z)] = nil
		tables[key(x, y, z)] = nil
		if id == B.ASSEMBLY_TABLE then
			local held = t or make_table(x, y, z, data)
			for slot = 1, TABLE_SLOTS do
				local stack = held.slots[slot]
				if stack then
					oxide.world.drop(x + 0.5, y + 0.5, z + 0.5, stack)
				end
			end
		end
	end)
	oxide.events.on("block_placed", function(x, y, z, id, _, face)
		if id == B.LASER then
			-- BlockLaser.onBlockPlaced: it faces out of the face it was put against.
			local meta = if face and face >= 0 and face <= 5 then face else ids.UP
			oxide.world.set_block(x, y, z, id, meta)
			local laser = make_laser(x, y, z, meta, nil)
			lasers[key(x, y, z)] = laser
			save_laser(laser)
		elseif id == B.ASSEMBLY_TABLE then
			local t = make_table(x, y, z, nil)
			tables[key(x, y, z)] = t
			save_table(t)
		end
	end)
	oxide.events.on("block_used", function(x, y, z, id)
		local t = tables[key(x, y, z)]
		if id == B.ASSEMBLY_TABLE and t then
			silicon.open(t)
		end
	end)
	oxide.events.on("world_tick", function(time)
		for _, laser in lasers do
			laser_update(laser)
			power.tick(laser.handler)
			if laser.dirty or (time + laser.x + laser.z) % 40 == 0 then
				save_laser(laser)
			end
		end
		for _, t in tables do
			table_update(t)
			if t.dirty or (t.current and (time + t.x + t.z) % 40 == 0) then
				save_table(t)
			end
		end
	end)
end

return silicon
