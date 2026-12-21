--!strict
-- BuildCraft|Energy's engines: BlockEngine and TileEngine, with TileEngineWood (the
-- redstone engine), TileEngineStone (the steam engine, which burns what a furnace burns)
-- and TileEngineIron (the combustion engine, which burns oil or fuel and is cooled by
-- water). While redstone powers one, each stroke of its piston hands the power it holds to
-- the machine or pipe it faces (`power.luau`).

local ids = require("ids")
local core = require("core")
local power = require("power")
local liquids = require("liquids")
local inventories = require("inventories")
local machines = require("machines")
local B, I, beta = ids.block, ids.item, ids.beta
local SIDES, key = ids.SIDES, ids.key

local engines = {}

-- TileEngine.EnergyStage.
engines.BLUE, engines.GREEN, engines.YELLOW, engines.RED, engines.OVERHEAT = 0, 1, 2, 3, 4
engines.WOOD, engines.STONE, engines.IRON = 0, 1, 2

-- TileEngine's heats.
local MIN_HEAT, IDEAL_HEAT, MAX_HEAT = 20, 100, 250

-- What each kind holds at most (getMaxEnergy), gives at most a stroke
-- (maxEnergyExtracted), and how fast its piston goes at full heat (getPistonSpeed).
type Kind = { name: string, max: number, extracted: number, speed: number }
local KINDS: { [number]: Kind } = {
	[0] = { name = "Redstone Engine", max = 100, extracted = 1.01, speed = 0.08 },
	[1] = { name = "Steam Engine", max = 1000, extracted = 100, speed = 0.16 },
	[2] = { name = "Combustion Engine", max = 10000, extracted = 500, speed = 0.07 },
}
engines.KINDS = KINDS

-- TileEngineIron: its tanks, and IronEngineFuel and IronEngineCoolant as BuildCraftEnergy
-- fills them.
local IRON_TANK = 10000
local HEAT_PER_MJ = 0.0023
local COOLDOWN_RATE = 0.05
local MAX_COOLANT_PER_TICK = 40
local FUELS: { [string]: { power: number, burn: number } } = {
	oil = { power = 3, burn = 5000 },
	fuel = { power = 6, burn = 25000 },
}
local COOLANTS: { [string]: number } = { water = 0.0023 }

export type Engine = {
	x: number,
	y: number,
	z: number,
	kind: number,
	orientation: number,
	energy: number,
	heat: number,
	stage: number,
	progress: number,
	-- The stroke: 0 at rest, 1 going out, 2 coming back (progressPart).
	part: number,
	pumping: boolean,
	powered: boolean,
	-- What it made the last tick it burnt (currentOutput).
	output: number,
	-- The steam engine's fuel slot, its burning and its output's PI loop (esum).
	fuel: inventories.Stack?,
	burn: number,
	total: number,
	esum: number,
	-- The combustion engine's tanks, its cooling down after it was stopped, and whether it
	-- burnt at the tick before.
	tank: liquids.Tank,
	coolant: liquids.Tank,
	penalty: number,
	last_powered: boolean,
	-- The progress at the tick before, which the drawing goes on from.
	before: number,
	dirty: boolean,
}

local loaded: { [string]: Engine } = {}
engines.loaded = loaded

local function tile(name: string): number
	return oxide.assets.tile(`blocks/{name}.png`)
end

function engines.add()
	local looks = {}
	for kind, prefix in { [0] = "engineWood", [1] = "engineStone", [2] = "engineIron" } do
		looks[kind] = { top = tile(`{prefix}Top`), bottom = tile(`{prefix}Bottom`), side = tile(`{prefix}Side`) }
	end
	-- RenderEngine.renderInventoryBlock: its item is the model at rest, facing up: the base,
	-- the plate on it and the blue trunk. A box's face shows the part of its tile where the
	-- face lies, so each tile is cut from the model's sheet so that the face's own picture
	-- falls there (sides read down from the tile's top).
	local function sheet(path: string, x: number, y: number, width: number?, height: number?): number
		return oxide.assets.tile(path, { x = x, y = y, width = width or 16, height = height or 16 })
	end
	local TRUNK = "models/trunk_blue.png"
	-- The trunk's side, 8 by 12 at (9, 9), over the middle half of the tile's top three
	-- quarters; its top, 8 by 8 at (17, 1), the whole tile (its middle shows).
	local trunk_side, trunk_top = sheet(TRUNK, 5, 9), sheet(TRUNK, 17, 1, 8, 8)
	local trunk = {
		0.25, 0.25, 0.25, 0.75, 1, 0.75,
		tiles = { top = trunk_top, bottom = trunk_top, north = trunk_side, south = trunk_side, west = trunk_side, east = trunk_side },
	}
	local states = {}
	for kind, base in { [0] = "models/base_wood.png", [1] = "models/base_stone.png", [2] = "models/base_iron.png" } do
		-- The sides, 16 by 4 at (16, 17): the base's in the tile's bottom quarter, the
		-- plate's in the one over it. The plate's top, 16 square at (32, 1); the base's
		-- bottom at (16, 1).
		local base_side, plate_side = sheet(base, 16, 5), sheet(base, 16, 9)
		local plate_top, base_bottom = sheet(base, 32, 1), sheet(base, 16, 1)
		local function sides(t: number, up: number?, down: number?): { [string]: number? }
			return { north = t, south = t, west = t, east = t, top = up, bottom = down }
		end
		states[kind] = {
			{ 0, 0, 0, 1, 0.25, 1, tiles = sides(base_side, plate_top, base_bottom) },
			{ 0, 0.25, 0, 1, 0.5, 1, tiles = sides(plate_side, plate_top, base_bottom) },
			trunk,
		}
	end
	oxide.blocks.add(B.ENGINE, {
		name = "Redstone Engine",
		item = { states = states },
		names = { [0] = KINDS[0].name, [1] = KINDS[1].name, [2] = KINDS[2].name },
		subtypes = true,
		-- BlockEngine is no opaque cube: the faces beside it show. Its own look is drawn
		-- by `draw.luau`; these tiles are its item's and its pieces'.
		shape = "cutout",
		tiles = looks,
		hardness = 0.5,
		sound = "wood",
		opacity = 0,
		-- The steam and combustion engines open their screens and take fuel; the redstone
		-- engine is only turned by the wrench (`items.claim`).
		usable = { 1, 2 },
	})
	-- BuildCraftEnergy.loadRecipes.
	local recipes = {
		{ 0, beta.PLANKS, I.WOODEN_GEAR },
		{ 1, beta.COBBLESTONE, I.STONE_GEAR },
		{ 2, beta.IRON, I.IRON_GEAR },
	}
	for _, recipe in recipes do
		oxide.recipes.add({
			output = { B.ENGINE, 1, recipe[1] },
			shape = { "www", " g ", "GpG" },
			key = { w = recipe[2], g = beta.GLASS, G = recipe[3], p = beta.PISTON },
		})
	end
	oxide.items.claim(I.WRENCH, B.ENGINE)
end

-- TileEngine.getHeatLevel: from none at MIN_HEAT to all at MAX_HEAT.
local function heat_level(engine: Engine): number
	return (engine.heat - MIN_HEAT) / (MAX_HEAT - MIN_HEAT)
end

-- TileEngine.computeEnergyStage, or TileEngineWood's by its energy alone, which never
-- overheats.
local function compute_stage(engine: Engine): number
	local level = if engine.kind == engines.WOOD then engine.energy / KINDS[0].max else heat_level(engine)
	if level < 0.25 then
		return engines.BLUE
	elseif level < 0.5 then
		return engines.GREEN
	elseif level < 0.75 then
		return engines.YELLOW
	elseif level < 1 or engine.kind == engines.WOOD then
		return engines.RED
	end
	return engines.OVERHEAT
end

function engines.stage(engine: Engine): number
	return engine.stage
end

-- TileEngine.getPistonSpeed on the server: the heat level, or the wooden engine's energy.
local function piston_speed(engine: Engine): number
	local level = if engine.kind == engines.WOOD then engine.energy / KINDS[0].max else heat_level(engine)
	return math.max(KINDS[engine.kind].speed * level, 0.01)
end

-- What it faces that takes power (TileEngine.isPoweredTile).
local function receiver(engine: Engine, side: number): power.Receiver?
	local d = SIDES[side]
	return power.at(engine.x + d[1], engine.y + d[2], engine.z + d[3])
end

-- TileEngine.extractEnergy.
local function extract(engine: Engine, least: number, most: number, really: boolean): number
	if engine.energy < least then
		return 0
	end
	local cap = math.min(most, KINDS[engine.kind].extracted)
	if cap < least then
		return 0
	end
	local taken = math.min(engine.energy, cap)
	if really then
		engine.energy -= taken
	end
	return taken
end

-- TileEngine.switchOrientation: the next side round that takes power, pipes first when
-- asked.
local function switch_to(engine: Engine, pipes_only: boolean): boolean
	for step = 1, 6 do
		local side = (engine.orientation + step) % 6
		local found = receiver(engine, side)
		if found and (found.pipe or not pipes_only) then
			engine.orientation = side
			engine.dirty = true
			return true
		end
	end
	return false
end

local function switch(engine: Engine, prefer_pipe: boolean): boolean
	return (prefer_pipe and switch_to(engine, true)) or switch_to(engine, false)
end

-- The engine breaks as it would blow up (TileEngine.addEnergy at OVERHEAT): no explosion
-- here, but it is gone, and drops itself.
local function overheat(engine: Engine)
	oxide.world.harvest(engine.x, engine.y, engine.z, true)
	oxide.audio.play("random.explode", { x = engine.x + 0.5, y = engine.y + 0.5, z = engine.z + 0.5, volume = 0.5 })
end

-- TileEngine.addEnergy.
local function add_energy(engine: Engine, energy: number)
	engine.energy += energy
	if engine.kind ~= engines.WOOD and engine.stage ~= engines.OVERHEAT then
		engine.stage = compute_stage(engine)
	end
	if engine.stage == engines.OVERHEAT then
		overheat(engine)
	end
	engine.energy = math.min(engine.energy, KINDS[engine.kind].max)
end

-- TileEngineStone.getCurrentOutput: a PI loop that keeps it near three eighths full.
local function stone_output(engine: Engine): number
	local e = 0.375 * KINDS[1].max - engine.energy
	engine.esum = math.clamp(engine.esum + e, -13.333332, 13.333332)
	return math.clamp(e + engine.esum * 0.05, 1 / 3, 1)
end

-- TileEngineStone.burn.
local function burn_stone(engine: Engine)
	if engine.burn > 0 then
		engine.burn -= 1
		engine.output = stone_output(engine)
		add_energy(engine, engine.output)
	else
		engine.output = 0
	end
	if engine.burn == 0 and engine.powered and engine.fuel then
		local fuel = engine.fuel :: inventories.Stack
		local time = oxide.items.burn_time({ fuel.id, 1, fuel.damage })
		engine.burn, engine.total = time, time
		if time > 0 then
			-- Utils.consumeItem: a lava bucket leaves its bucket.
			if fuel.id == beta.LAVA_BUCKET then
				engine.fuel = { id = beta.BUCKET, count = 1, damage = 0 }
			elseif fuel.count > 1 then
				engine.fuel = { id = fuel.id, count = fuel.count - 1, damage = fuel.damage }
			else
				engine.fuel = nil
			end
			engine.dirty = true
		end
	end
end

-- The temperature of the engine's biome as TileEngineIron.getBiomeTempScalar weighs it.
local function biome_scalar(engine: Engine): number
	local _, temperature = oxide.world.biome(engine.x, engine.z)
	return ((temperature or 0.8) - 1) * 0.5 + 1
end

-- TileEngineIron.burn.
local function burn_iron(engine: Engine)
	local fuel = if engine.tank.liquid then FUELS[engine.tank.liquid :: string] else nil
	engine.output = 0
	if not fuel then
		return
	end
	if engine.penalty <= 0 and engine.powered then
		engine.last_powered = true
		if engine.burn > 0 or engine.tank.amount > 0 then
			if engine.burn > 0 then
				engine.burn -= 1
			end
			if engine.burn <= 0 then
				liquids.drain(engine.tank, 1, true)
				engine.burn = fuel.burn / 1000
			end
			engine.output = fuel.power
			engine.heat += fuel.power * HEAT_PER_MJ * biome_scalar(engine)
			add_energy(engine, fuel.power)
		end
	elseif engine.penalty <= 0 and engine.last_powered then
		engine.last_powered = false
		engine.penalty = 10
	end
end

-- TileEngineIron.coolEngine: water takes the heat over `ideal`, forty thousandths a tick
-- at most.
local function cool(engine: Engine, ideal: number)
	local extra = engine.heat - ideal
	local liquid = engine.coolant.liquid
	local per = if liquid then COOLANTS[liquid :: string] else nil
	if not per or extra <= 0 then
		return
	end
	local cooling = per / biome_scalar(engine)
	local amount = math.min(MAX_COOLANT_PER_TICK, engine.coolant.amount)
	if amount * cooling > extra then
		liquids.drain(engine.coolant, math.floor(extra / cooling + 0.5), true)
		engine.heat -= extra
	else
		liquids.drain(engine.coolant, amount, true)
		engine.heat -= amount * cooling
	end
end

-- TileEngine.engineUpdate, and TileEngineWood's and TileEngineIron's own.
local function engine_update(engine: Engine, time: number)
	if engine.kind == engines.IRON then
		if engine.heat > MIN_HEAT and (engine.penalty > 0 or not engine.powered) then
			engine.heat -= COOLDOWN_RATE
			cool(engine, MIN_HEAT)
		elseif engine.heat > IDEAL_HEAT then
			cool(engine, IDEAL_HEAT)
		end
		if engine.heat <= MIN_HEAT and engine.penalty > 0 then
			engine.penalty -= 1
		end
		engine.heat = math.max(engine.heat, MIN_HEAT)
		return
	end
	if not engine.powered then
		engine.energy = if engine.energy >= 1 then engine.energy - 1 else 0
	elseif engine.kind == engines.WOOD and time % 16 == 0 then
		add_energy(engine, 1)
	end
end

-- TileEngine.updateEntity, for one tick of the world.
local function update(engine: Engine, time: number)
	engine.before = engine.progress
	engine.powered = (oxide.world.powered(engine.x, engine.y, engine.z)) == true
	if not engine.powered and engine.energy > 1 then
		engine.energy -= 1
	end
	-- TileEngine.updateHeatLevel: the heat follows the energy, but the combustion engine's.
	if engine.kind ~= engines.IRON then
		engine.heat = (MAX_HEAT - MIN_HEAT) * engine.energy / KINDS[engine.kind].max + MIN_HEAT
	end
	if engine.stage ~= engines.OVERHEAT then
		engine.stage = compute_stage(engine)
	end
	engine_update(engine, time)
	local target = receiver(engine, engine.orientation)
	-- TileEngine.checkOrienation, which later BuildCraft also raises when a block beside it
	-- changes: an engine facing nothing that takes power turns to what came to stand beside
	-- it since, a pipe first. Looked for every half second.
	if not target and time % 10 == 0 and switch(engine, true) then
		target = receiver(engine, engine.orientation)
	end
	if engine.part ~= 0 then
		engine.progress += piston_speed(engine)
		if engine.progress > 0.5 and engine.part == 1 then
			engine.part = 2
			-- TileEngine.sendPower.
			if target then
				local offered = extract(engine, target.min, target.max, false)
				if offered > 0 then
					local needed = target.receive(offered, false, ids.opposite(engine.orientation))
					extract(engine, target.min, needed, true)
				end
			end
		elseif engine.progress >= 1 then
			engine.progress = 0
			engine.before = 0
			engine.part = 0
		end
	elseif engine.powered and target and extract(engine, target.min, target.max, false) > 0 then
		engine.part = 1
		engine.pumping = true
	else
		engine.pumping = false
	end
	if engine.kind == engines.STONE then
		burn_stone(engine)
	elseif engine.kind == engines.IRON then
		burn_iron(engine)
	end
end

local function save(engine: Engine)
	oxide.tiles.set(engine.x, engine.y, engine.z, {
		orientation = engine.orientation,
		energy = engine.energy,
		heat = engine.heat,
		progress = engine.progress,
		part = engine.part,
		fuel = if engine.fuel then { engine.fuel.id, engine.fuel.count, engine.fuel.damage } else nil,
		burn = engine.burn,
		total = engine.total,
		esum = engine.esum,
		tank = liquids.save(engine.tank),
		coolant = liquids.save(engine.coolant),
		penalty = engine.penalty,
	})
	engine.dirty = false
end
engines.save = save

local function make(x: number, y: number, z: number, kind: number, data: any): Engine
	local engine: Engine = {
		x = x,
		y = y,
		z = z,
		kind = if KINDS[kind] then kind else 0,
		orientation = ids.UP,
		energy = 0,
		heat = MIN_HEAT,
		stage = engines.BLUE,
		progress = 0,
		part = 0,
		pumping = false,
		powered = false,
		output = 0,
		fuel = nil,
		burn = 0,
		total = 0,
		esum = 0,
		tank = liquids.tank(IRON_TANK),
		coolant = liquids.tank(IRON_TANK),
		penalty = 0,
		last_powered = false,
		before = 0,
		dirty = false,
	}
	if type(data) == "table" then
		engine.orientation = tonumber(data.orientation) or ids.UP
		engine.energy = tonumber(data.energy) or 0
		engine.heat = tonumber(data.heat) or MIN_HEAT
		engine.progress = tonumber(data.progress) or 0
		engine.part = tonumber(data.part) or 0
		engine.before = engine.progress
		engine.burn = tonumber(data.burn) or 0
		engine.total = tonumber(data.total) or 0
		engine.esum = tonumber(data.esum) or 0
		engine.penalty = tonumber(data.penalty) or 0
		if type(data.fuel) == "table" then
			engine.fuel = { id = data.fuel[1], count = data.fuel[2], damage = data.fuel[3] }
		end
		liquids.load(engine.tank, data.tank)
		liquids.load(engine.coolant, data.coolant)
	end
	engine.stage = compute_stage(engine)
	-- Bumped into as a whole block; drawn by `draw.luau`, so no face of this.
	local none = { top = false, bottom = false, north = false, south = false, east = false, west = false }
	oxide.tiles.look(x, y, z, { { 0, 0, 0, 1, 1, 1, tiles = none } })
	return engine
end

function engines.at(x: number, y: number, z: number): Engine?
	return loaded[key(x, y, z)]
end

-- TileEngineIron.fill: oil and fuel into its fuel tank, water into its coolant.
function engines.fill(engine: Engine, liquid: string, amount: number, really: boolean): number
	if engine.kind ~= engines.IRON then
		return 0
	end
	local tank = if COOLANTS[liquid] then engine.coolant elseif FUELS[liquid] then engine.tank else nil
	if not tank then
		return 0
	end
	local used = liquids.fill(tank, liquid, amount, really)
	if really and used > 0 then
		engine.dirty = true
	end
	return used
end

-- TileEngineWithInventory: the steam engine's one slot, for what burns.
local function slot_add(engine: Engine, stack: inventories.Stack, really: boolean): number
	if engine.kind ~= engines.STONE or oxide.items.burn_time({ stack.id, 1, stack.damage }) <= 0 then
		return 0
	end
	local there = engine.fuel
	if there and (there.id ~= stack.id or there.damage ~= stack.damage) then
		return 0
	end
	local held = if there then there.count else 0
	local moved = math.min(stack.count, inventories.max_stack(stack.id) - held)
	if really and moved > 0 then
		engine.fuel = { id = stack.id, count = held + moved, damage = stack.damage }
		engine.dirty = true
	end
	return math.max(moved, 0)
end
engines.slot_add = slot_add

-- What a pipe may take from the slot: an empty bucket a lava bucket left.
local function slot_take(engine: Engine, most: number, match: ((stack: inventories.Stack) -> boolean)?): inventories.Stack?
	local there = engine.fuel
	if not there or there.id ~= beta.BUCKET or (match and not match(there)) then
		return nil
	end
	engine.fuel = nil
	engine.dirty = true
	return there
end

function engines.start()
	inventories.register(function(x, y, z)
		local engine = loaded[key(x, y, z)]
		if not engine or engine.kind ~= engines.STONE then
			return nil
		end
		return {
			add = function(_, stack, really)
				return slot_add(engine, stack, really)
			end,
			take = function(_, most, match)
				return slot_take(engine, most, match)
			end,
			slots = function()
				return {
					{
						stack = engine.fuel,
						fits = function(stack)
							return oxide.items.burn_time(stack) > 0
						end,
					},
				}
			end,
		}
	end)
	liquids.register(function(x, y, z)
		local engine = loaded[key(x, y, z)]
		if not engine or engine.kind ~= engines.IRON then
			return nil
		end
		return {
			fill = function(liquid, amount, really)
				return engines.fill(engine, liquid, amount, really)
			end,
			tanks = function()
				return { engine.tank, engine.coolant }
			end,
		}
	end)
	-- TileEngine.canEmitPowerFrom: its facing alone.
	power.emitters(function(x, y, z, side)
		local engine = loaded[key(x, y, z)]
		return engine ~= nil and engine.orientation == side
	end)
	machines.register(function(x, y, z)
		local engine = loaded[key(x, y, z)]
		if not engine then
			return nil
		end
		return {
			-- TileEngine.isActive, and TileEngineIron's: not while it cools off.
			active = function()
				return engine.kind ~= engines.IRON or (engine.penalty or 0) <= 0
			end,
			stage = function()
				return engines.stage(engine)
			end,
		}
	end)
	oxide.events.on("tile_loaded", function(x, y, z, data, id, meta)
		if id == B.ENGINE then
			loaded[key(x, y, z)] = make(x, y, z, meta, data)
		end
	end)
	oxide.events.on("tile_unloaded", function(x, y, z)
		loaded[key(x, y, z)] = nil
	end)
	oxide.events.on("tile_removed", function(x, y, z, data, id, meta)
		local engine = loaded[key(x, y, z)]
		loaded[key(x, y, z)] = nil
		if id ~= B.ENGINE then
			return
		end
		-- BlockEngine.breakBlock: Utils.preDestroyBlock drops what its slot holds.
		local last = engine or make(x, y, z, meta, data)
		if last.fuel then
			oxide.world.drop(x + 0.5, y + 0.5, z + 0.5, { last.fuel.id, last.fuel.count, last.fuel.damage })
		end
	end)
	oxide.events.on("block_placed", function(x, y, z, id, meta)
		if id ~= B.ENGINE then
			return
		end
		-- BlockEngine.onBlockPlacedBy: up, unless something beside takes power.
		local engine = make(x, y, z, meta, nil)
		loaded[key(x, y, z)] = engine
		if not receiver(engine, engine.orientation) then
			switch(engine, true)
		end
		save(engine)
	end)
	oxide.events.on("item_used", function(item, x, y, z)
		if not x or not core.is_wrench(item) then
			return
		end
		local engine = loaded[key(x :: number, y :: number, z :: number)]
		if engine then
			-- BlockEngine.onBlockActivated with a wrench: switchOrientation(false).
			switch(engine, false)
			save(engine)
		end
	end)
	oxide.events.on("block_used", function(x, y, z, id, _, _, item)
		if id == B.ENGINE then
			engines.used(x, y, z, item)
		end
	end)
	oxide.events.on("world_tick", function(time)
		for _, engine in loaded do
			local before = engine.energy
			update(engine, time)
			if engine.part ~= 0 or engine.energy ~= before or engine.dirty or engine.output > 0 then
				-- Kept now and then while it works, at once when it stops; engines that work
				-- together are not all kept on the same tick.
				if engine.dirty or engine.part == 0 or (time + engine.x + engine.z) % 20 == 0 then
					save(engine)
				end
			end
		end
	end)
end

-- BlockEngine.onBlockActivated for the steam and combustion engines: the wrench turns it,
-- a bucket fills the combustion engine, what burns goes into the steam engine's slot, and
-- otherwise its screen opens (`screens.luau` sets `engines.open`).
engines.open = function(_: Engine) end

function engines.used(x: number, y: number, z: number, item: any)
	local engine = loaded[key(x, y, z)]
	if not engine then
		return
	end
	if core.is_wrench(item) then
		switch(engine, false)
		save(engine)
		return
	end
	if engine.kind == engines.IRON then
		local function fill(liquid: string, amount: number, really: boolean): number
			return engines.fill(engine, liquid, amount, really)
		end
		if liquids.bucket_used(item, fill, nil) then
			save(engine)
			return
		end
	elseif engine.kind == engines.STONE and item then
		local stack = { id = item.id, count = item.count, damage = item.damage }
		local moved = slot_add(engine, stack, true)
		if moved > 0 then
			local slot = 35 + (oxide.inventory.selected() or 1)
			local rest = item.count - moved
			oxide.inventory.set(slot, if rest > 0 then { item.id, rest, item.damage } else nil)
			save(engine)
			return
		end
	end
	engines.open(engine)
end

return engines
