--!strict
-- BuildCraft|Energy's oil and fuel (BlockBuildcraftFluid, ItemBucketBuildcraft), the
-- oil wells and lakes OilPopulate puts in the world, and the liquid tanks the machines keep
-- them in (Tank, FluidUtils), by the names Forge's FluidRegistry gives them: `water`,
-- `lava`, `oil` and `fuel`, in thousandths of a bucket.

local ids = require("ids")
local B, I, beta = ids.block, ids.item, ids.beta
local SIDES = ids.SIDES

local liquids = {}

-- FluidContainerRegistry.BUCKET_VOLUME.
liquids.BUCKET = 1000

-- Each liquid's blocks, flowing and still, and its filled bucket.
local BLOCKS: { [string]: { number } } = {
	water = { beta.WATER_MOVING, beta.WATER },
	lava = { beta.LAVA_MOVING, beta.LAVA },
	oil = { B.OIL, B.OIL + 1 },
	fuel = { B.FUEL, B.FUEL + 1 },
}
local BUCKETS: { [string]: number } = {
	water = beta.WATER_BUCKET,
	lava = beta.LAVA_BUCKET,
	oil = I.BUCKET_OIL,
	fuel = I.BUCKET_FUEL,
}

-- The frames of the still liquids' `.mcmeta`: up through twenty and back down.
local function ping_pong(): { number }
	local order = {}
	for frame = 0, 19 do
		table.insert(order, frame)
	end
	for frame = 18, 1, -1 do
		table.insert(order, frame)
	end
	return order
end

-- A moving tile: a strip of square frames, `width` pixels a side.
local function moving(path: string, width: number, time: number, order: { number }?): number
	return oxide.assets.tile(`blocks/{path}.png`, { width = width, height = width * 32, frames = { time = time, order = order } })
end

function liquids.add()
	oxide.items.add(I.BUCKET_OIL, { name = "Oil Bucket", icon = oxide.assets.item_tile("items/bucketOil.png"), stack = 1 })
	oxide.items.add(I.BUCKET_FUEL, { name = "Fuel Bucket", icon = oxide.assets.item_tile("items/bucketFuel.png"), stack = 1 })
	-- BCFluid "oil" (viscosity 1500) and "fuel" (1000) as BlockFluidClassic flows them:
	-- Forge's tickRate is the viscosity over 200, its eight quanta reach seven blocks, and no
	-- two sources make a third. Both are Material.water.
	oxide.liquids.add(B.OIL, {
		name = "Oil",
		still = moving("oil_still", 16, 4, ping_pong()),
		flowing = moving("oil_flow", 32, 2),
		rate = 7,
		reach = 7,
		infinite = false,
		bucket = I.BUCKET_OIL,
	})
	oxide.liquids.add(B.FUEL, {
		name = "Fuel",
		still = moving("fuel_still", 16, 3, ping_pong()),
		flowing = moving("fuel_flow", 32, 2),
		rate = 5,
		reach = 7,
		infinite = false,
		bucket = I.BUCKET_FUEL,
	})
end

-- The liquid a block is, by its id.
function liquids.of_block(id: number?): string?
	for name, pair in BLOCKS do
		if id == pair[1] or id == pair[2] then
			return name
		end
	end
	return nil
end

-- The block a liquid is let out into the world as: its flowing one (FluidUtils
-- .getFluidBlockId(fluid, true)), which a metadata of 0 makes a source.
function liquids.block(name: string): number?
	local pair = BLOCKS[name]
	return if pair then pair[1] else nil
end

-- The liquid a filled bucket holds.
function liquids.of_bucket(item: number?): string?
	for name, bucket in BUCKETS do
		if item == bucket then
			return name
		end
	end
	return nil
end

-- A liquid's filled bucket.
function liquids.bucket(name: string): number?
	return BUCKETS[name]
end

-- BlockUtil.drainBlock without draining: the liquid a source block at a place is (one
-- whose metadata is 0, still or flowing).
function liquids.source(x: number, y: number, z: number): string?
	local id, meta = oxide.world.block(x, y, z)
	local name = liquids.of_block(id)
	if name and meta == 0 then
		return name
	end
	return nil
end

-- A liquid tank (Tank, SingleUseTank): one liquid at a time, `amount` of it, at most
-- `capacity`.
export type Tank = {
	liquid: string?,
	amount: number,
	capacity: number,
}

function liquids.tank(capacity: number): Tank
	return { liquid = nil, amount = 0, capacity = capacity }
end

-- FluidTank.fill: as much of `amount` of a liquid as fits, if the tank is empty or holds
-- it. Returns how much went in, or would have.
function liquids.fill(tank: Tank, liquid: string, amount: number, really: boolean): number
	if amount <= 0 or (tank.liquid and tank.liquid ~= liquid and tank.amount > 0) then
		return 0
	end
	local used = math.min(amount, tank.capacity - tank.amount)
	if really and used > 0 then
		tank.liquid = liquid
		tank.amount += used
	end
	return used
end

-- FluidTank.drain: up to `amount` of what it holds. Returns what came out and how much.
function liquids.drain(tank: Tank, amount: number, really: boolean): (string?, number)
	local liquid = tank.liquid
	local taken = math.min(amount, tank.amount)
	if really then
		tank.amount -= taken
		if tank.amount <= 0 then
			tank.amount = 0
			tank.liquid = nil
		end
	end
	return liquid, taken
end

-- A tank as it is kept with its block, and back.
function liquids.save(tank: Tank): any
	return { tank.liquid or false, tank.amount }
end

function liquids.load(tank: Tank, data: any)
	if type(data) == "table" and type(data[1]) == "string" and BLOCKS[data[1]] then
		tank.liquid = data[1]
		tank.amount = math.clamp(tonumber(data[2]) or 0, 0, tank.capacity)
	end
end

-- IFluidHandler.fill as the pump and the refinery see it, which gives back what it took;
-- `from` is the face of it the liquid comes in by.
export type Consumer = (liquid: string, amount: number, really: boolean, from: number?) -> number

-- An IFluidHandler: fill; drain, for those that let it out (a wooden waterproof pipe's
-- extraction); and getTankInfo, which the gates read.
export type Handler = {
	fill: Consumer,
	drain: ((amount: number, really: boolean) -> (string?, number))?,
	tanks: (() -> { Tank })?,
	-- A pipe's: a waterproof pipe joins it as any pipe, and draws nothing from it.
	pipe: boolean?,
}

local finders: { (x: number, y: number, z: number) -> Handler? } = {}

-- Has a part of the mod answer for what holds liquids at a place.
function liquids.register(find: (x: number, y: number, z: number) -> Handler?)
	table.insert(finders, find)
end

function liquids.handler(x: number, y: number, z: number): Handler?
	for _, find in finders do
		local found = find(x, y, z)
		if found then
			return found
		end
	end
	return nil
end

function liquids.consumer(x: number, y: number, z: number): Consumer?
	local found = liquids.handler(x, y, z)
	return if found then found.fill else nil
end

-- FluidUtils.pushFluidToConsumers: up to `most` of a tank's liquid into each thing beside
-- it that takes it.
function liquids.push(tank: Tank, most: number, x: number, y: number, z: number)
	for side = 0, 5 do
		local liquid = tank.liquid
		if not liquid or tank.amount <= 0 then
			return
		end
		local d = SIDES[side]
		local consumer = liquids.consumer(x + d[1], y + d[2], z + d[3])
		if consumer then
			local _, offered = liquids.drain(tank, most, false)
			local used = consumer(liquid, offered, true, ids.opposite(side))
			if used > 0 then
				liquids.drain(tank, used, true)
			end
		end
	end
end

-- The player's use of a tank with a bucket (BlockTank.onBlockActivated, FluidUtils
-- .handleRightClick): a full bucket is poured in and an empty one is filled from it. True
-- when the click did something.
function liquids.bucket_used(item: any, fill: Consumer, drain: ((amount: number, really: boolean) -> (string?, number))?): boolean
	if not item then
		return false
	end
	local slot = 35 + (oxide.inventory.selected() or 1)
	local held = liquids.of_bucket(item.id)
	if held then
		if fill(held, liquids.BUCKET, false) == liquids.BUCKET then
			fill(held, liquids.BUCKET, true)
			oxide.inventory.set(slot, { beta.BUCKET, 1, 0 })
		end
		return true
	end
	if item.id == beta.BUCKET and drain then
		local liquid, amount = drain(liquids.BUCKET, false)
		local full = if liquid then liquids.bucket(liquid) else nil
		if full and amount >= liquids.BUCKET then
			drain(liquids.BUCKET, true)
			oxide.inventory.set(slot, { full, 1, 0 })
		end
		return true
	end
	return false
end

-- OilPopulate: wells, lakes and springs of oil. A random number generator of its own, from
-- the chunk's seed, so the same world gets the same oil.
local Random = {}
Random.__index = Random

local function random(seed: number): any
	return setmetatable({ state = seed % 2147483647 + 1 }, Random)
end

-- A Park-Miller step: a number from 0 to 1.
function Random.next(self: any): number
	self.state = (self.state * 48271) % 2147483647
	return self.state / 2147483647
end

function Random.int(self: any, bound: number): number
	return math.floor(self:next() * bound)
end

-- OilPopulate.getTopBlock: the place under the highest block that is solid or a liquid
-- (a liquid itself), as the well's top and the lake's level.
local function top(x: number, z: number): number?
	local height = oxide.world.height(x, z)
	if not height then
		return nil
	end
	for y = height, 1, -1 do
		local id = oxide.world.block(x, y, z)
		if id and id ~= 0 then
			if liquids.of_block(id) then
				return y
			end
			local info = oxide.blocks.info(id)
			if info and info.solid then
				return y - 1
			end
		end
	end
	return nil
end

-- OilPopulate.surfaceDeviation: how far the land about a place strays from its level.
local function deviation(x: number, y: number, z: number, radius: number): number
	local sum = 0
	-- Every other column: what BuildCraft reads of 256, on a quarter of them.
	for i = 0, radius * 2 - 1, 2 do
		for k = 0, radius * 2 - 1, 2 do
			sum += ((top(x - radius + i, z - radius + k) or y) - y) * 4
		end
	end
	return math.abs(sum / y)
end

local function oil_at(x: number, y: number, z: number): boolean
	local id = oxide.world.block(x, y, z)
	return id == B.OIL or id == B.OIL + 1
end

local function solid(x: number, y: number, z: number): boolean
	local id = oxide.world.block(x, y, z)
	if not id or id == 0 then
		return false
	end
	local info = oxide.blocks.info(id)
	return info ~= nil and info.solid == true
end

local function air(x: number, y: number, z: number): boolean
	return oxide.world.block(x, y, z) == 0
end

-- OilPopulate.isReplaceableForLake: air, the land's top, or what is not solid.
local function replaceable(x: number, y: number, z: number): boolean
	local id = oxide.world.block(x, y, z)
	if not id then
		return false
	end
	return id == 0 or id == 2 or id == 3 or id == 12 or not solid(x, y, z)
end

-- OilPopulate.setOilColumnForLake: oil at a place, under air, `depth` deep where the
-- ground holds it.
local function column(x: number, y: number, z: number, depth: number)
	if not replaceable(x, y + 1, z) or not air(x, y + 2, z) then
		return
	end
	if not liquids.of_block(oxide.world.block(x, y, z)) and not solid(x, y - 1, z) then
		return
	end
	oxide.world.set_block(x, y, z, B.OIL + 1, 0)
	if not air(x, y + 1, z) then
		oxide.world.set_block(x, y + 1, z, 0)
	end
	for d = 1, depth - 1 do
		if liquids.of_block(oxide.world.block(x, y - d, z)) or not solid(x, y - d - 1, z) then
			return
		end
		oxide.world.set_block(x, y - d, z, B.OIL + 1, 0)
	end
end

-- OilPopulate.generateSurfaceDeposit: a pool round a place, ragged at its edge.
local function deposit(rng: any, x: number, y: number, z: number, radius: number)
	local depth = if rng:next() < 0.5 then 1 else 2
	column(x, y, z, depth)
	local function maybe(proba: number, px: number, pz: number)
		if
			rng:next() <= proba
			and (oxide.world.block(px, y - depth - 1, pz) or 0) ~= 0
			and (oil_at(px + 1, y, pz) or oil_at(px - 1, y, pz) or oil_at(px, y, pz + 1) or oil_at(px, y, pz - 1))
		then
			column(px, y, pz, depth)
		end
	end
	for w = 1, radius do
		local proba = (radius - w + 4) / (radius + 4)
		maybe(proba, x, z + w)
		maybe(proba, x, z - w)
		maybe(proba, x + w, z)
		maybe(proba, x - w, z)
		for i = 1, w do
			maybe(proba, x + i, z + w)
			maybe(proba, x + i, z - w)
			maybe(proba, x + w, z + i)
			maybe(proba, x - w, z + i)
			maybe(proba, x - i, z + w)
			maybe(proba, x - i, z - w)
			maybe(proba, x + w, z - i)
			maybe(proba, x - w, z - i)
		end
	end
	for dx = x - radius, x + radius do
		for dz = z - radius, z + radius do
			if
				not oil_at(dx, y, dz)
				and oil_at(dx + 1, y, dz)
				and oil_at(dx - 1, y, dz)
				and oil_at(dx, y, dz + 1)
				and oil_at(dx, y, dz - 1)
			then
				column(dx, y, dz, depth)
			end
		end
	end
end

-- OilPopulate.generateOil for a chunk: a large well, a medium one, a lake in the desert,
-- or (most often) nothing.
function liquids.generate(cx: number, cz: number, seed: number)
	local rng = random(seed)
	local x = cx * 16 + 8 + rng:int(16)
	local z = cz * 16 + 8 + rng:int(16)
	local biome = oxide.world.biome(x, z)
	if biome == "Hell" or biome == "Sky" then
		return
	end
	-- Beta's desert and taiga are the surface deposit biomes.
	local oil_biome = biome == "Desert" or biome == "Taiga"
	local bonus = if oil_biome then 3 else 1
	local kind
	if rng:next() <= 0.0004 * bonus then
		kind = "large"
	elseif rng:next() <= 0.001 * bonus then
		kind = "medium"
	elseif oil_biome and rng:next() <= 0.02 * bonus then
		kind = "lake"
	else
		return
	end
	local ground = top(x, z)
	if not ground or ground < 5 then
		return
	end
	if deviation(x, ground, z, 8) > 0.45 then
		return
	end
	if kind == "lake" then
		deposit(rng, x, ground, z, 5 + rng:int(10))
		return
	end
	local height = if kind == "large" then 16 else 6
	local most = ground + height
	if most >= 127 then
		return
	end
	local well_y = 20 + rng:int(10)
	local radius = if kind == "large" then 8 + rng:int(9) else 4 + rng:int(4)
	-- The pool deep down, a sphere of oil, a row along z at a time.
	for px = -radius, radius do
		for py = -radius, radius do
			local left = radius * radius - px * px - py * py
			if left >= 0 then
				local span = math.floor(math.sqrt(left))
				oxide.world.fill(x + px, well_y + py, z - span, x + px, well_y + py, z + span, B.OIL + 1, 0)
			end
		end
	end
	local lake = if kind == "large" then 25 + rng:int(20) else 5 + rng:int(10)
	deposit(rng, x, ground, z, lake)
	-- The column up out of the ground, a spring at its foot where bedrock is (BlockSpring:
	-- here no block of its own, so the well's foot is oil too).
	local base = if kind == "large" and rng:next() <= 0.25 then 0 else well_y
	oxide.world.fill(x, base + 1, z, x, most, z, B.OIL + 1, 0)
	if kind == "large" then
		local upper = most - height // 2
		oxide.world.fill(x + 1, well_y, z, x + 1, upper, z, B.OIL + 1, 0)
		oxide.world.fill(x - 1, well_y, z, x - 1, upper, z, B.OIL + 1, 0)
		oxide.world.fill(x, well_y, z + 1, x, upper, z + 1, B.OIL + 1, 0)
		oxide.world.fill(x, well_y, z - 1, x, upper, z - 1, B.OIL + 1, 0)
	end
end

function liquids.start()
	oxide.events.on("chunk_generated", function(cx, cz, dimension, seed)
		if dimension == 0 then
			liquids.generate(cx, cz, seed)
		end
	end)
end

return liquids
