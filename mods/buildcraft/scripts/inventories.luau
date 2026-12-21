--!strict
-- What BuildCraft's pipes do with Beta's chests, furnaces and dispensers: Utils.getInventory
-- (a double chest is one inventory of both halves), the slots TileEntityFurnace lets each
-- face reach (ISidedInventory, as Minecraft 1.6.4 has it), and TransactorSimple's way of
-- adding a stack: onto the stacks of the same item first, then into empty slots.

local ids = require("ids")
local beta = ids.beta

local inventories = {}

export type Stack = { id: number, count: number, damage: number }
-- A slot of an inventory: where its block is and its number there.
type Slot = { x: number, y: number, z: number, slot: number }

local stacking: { [number]: number } = {}

-- How many of an item stack, by Beta's tables or a mod's.
function inventories.max_stack(id: number): number
	local known = stacking[id]
	if known then
		return known
	end
	local kind = oxide.inventory.item(id)
	local most = if kind then kind.max_stack else 64
	stacking[id] = most
	return most
end

-- An inventory of the mod's own machines (IInventory on a TileEntity of BuildCraft's): what
-- a face lets in of a stack, and what it lets out.
export type Own = {
	add: (face: number, stack: Stack, really: boolean) -> number,
	take: (face: number, most: number, match: ((stack: Stack) -> boolean)?) -> Stack?,
	-- What its slots that the face reaches hold, for the gates (InventoryIterator), and
	-- whether each would take a stack.
	slots: ((face: number) -> { View })?,
}

-- A slot as a gate reads it: what is in it, and whether a stack may go in.
export type View = { stack: Stack?, fits: (stack: Stack) -> boolean }

local finders: { (x: number, y: number, z: number) -> Own? } = {}

-- Has a part of the mod answer for its machines' inventories.
function inventories.register(find: (x: number, y: number, z: number) -> Own?)
	table.insert(finders, find)
end

local function own(x: number, y: number, z: number): Own?
	for _, find in finders do
		local found = find(x, y, z)
		if found then
			return found
		end
	end
	return nil
end

-- Whether there is an inventory at a place.
function inventories.at(x: number, y: number, z: number): boolean
	return own(x, y, z) ~= nil or oxide.world.container(x, y, z) ~= nil
end

-- The other half of a double chest, as BlockChest finds it: a chest on the four sides.
local function other_half(x: number, y: number, z: number): (number?, number?, number?)
	for side = ids.NORTH, ids.EAST do
		local d = ids.SIDES[side]
		local id = oxide.world.block(x + d[1], y, z + d[3])
		if id == beta.CHEST then
			return x + d[1], y, z + d[3]
		end
	end
	return nil, nil, nil
end

-- The slots of the inventory at a place that its `face` reaches, with what is in them.
-- InventoryLargeChest puts the half at the least coordinates first.
local function slots(x: number, y: number, z: number, face: number): ({ Slot }, { [number]: Stack? }, string?)
	local found = oxide.world.container(x, y, z)
	if not found then
		return {}, {}, nil
	end
	local places: { Slot } = {}
	local held: { [number]: Stack? } = {}
	local function add(px: number, py: number, pz: number, container: any, numbers: { number }?)
		local list = numbers
		if not list then
			local all = {}
			for n = 0, container.size - 1 do
				table.insert(all, n)
			end
			list = all
		end
		for _, n in list :: { number } do
			table.insert(places, { x = px, y = py, z = pz, slot = n })
			held[#places] = container.slots[n]
		end
	end
	if found.kind == "chest" then
		local ox, oy, oz = other_half(x, y, z)
		local other = if ox then oxide.world.container(ox, oy :: number, oz :: number) else nil
		if other and ox and oz and (ox < x or oz < z) then
			add(ox, y, oz, other)
			add(x, y, z, found)
		else
			add(x, y, z, found)
			if other and ox and oz then
				add(ox, y, oz, other)
			end
		end
	elseif found.kind == "furnace" then
		-- TileEntityFurnace.getAccessibleSlotsFromSide: the bottom reaches what it made and
		-- its fuel, the top what it burns, the sides the fuel.
		if face == ids.DOWN then
			add(x, y, z, found, { 2, 1 })
		elseif face == ids.UP then
			add(x, y, z, found, { 0 })
		else
			add(x, y, z, found, { 1 })
		end
	else
		add(x, y, z, found)
	end
	return places, held, found.kind
end

-- TileEntityFurnace.canInsertItem: nothing into what it made, only fuel into the fuel.
local function can_insert(kind: string?, slot: number, stack: Stack): boolean
	if kind ~= "furnace" then
		return true
	end
	if slot == 2 then
		return false
	end
	return slot ~= 1 or oxide.items.burn_time(stack) > 0
end

-- TileEntityFurnace.canExtractItem: from the bottom, the fuel only as an empty bucket.
local function can_extract(kind: string?, slot: number, stack: Stack, face: number): boolean
	return kind ~= "furnace" or face ~= ids.DOWN or slot ~= 1 or stack.id == 325
end

-- Puts as much of `stack` as fits into the inventory at a place through its `face`, or only
-- works out how much would when `really` is false. Returns how many went in.
function inventories.add(x: number, y: number, z: number, face: number, stack: Stack, really: boolean): number
	local machine = own(x, y, z)
	if machine then
		return machine.add(face, stack, really)
	end
	local places, held, kind = slots(x, y, z, face)
	local left = stack.count
	local most = inventories.max_stack(stack.id)
	-- Onto stacks of the same item, then into empty slots.
	for pass = 1, 2 do
		for n, place in places do
			if left <= 0 then
				break
			end
			local there = held[n]
			if can_insert(kind, place.slot, stack) then
				if pass == 1 and there and there.id == stack.id and there.damage == stack.damage and there.count < most then
					local moved = math.min(left, most - there.count)
					left -= moved
					local now = { id = there.id, count = there.count + moved, damage = there.damage }
					held[n] = now
					if really then
						oxide.world.set_slot(place.x, place.y, place.z, place.slot, now)
					end
				elseif pass == 2 and there == nil then
					local moved = math.min(left, most)
					left -= moved
					local now = { id = stack.id, count = moved, damage = stack.damage }
					held[n] = now
					if really then
						oxide.world.set_slot(place.x, place.y, place.z, place.slot, now)
					end
				end
			end
		end
	end
	return stack.count - left
end

-- PipeItemsWood.checkExtractGeneric: takes up to `most` of the first stack the face reaches
-- that may be taken out (and that `match` takes, for the emerald pipe's filters). Returns
-- what it took, or nil.
function inventories.take(x: number, y: number, z: number, face: number, most: number, match: ((stack: Stack) -> boolean)?): Stack?
	local machine = own(x, y, z)
	if machine then
		return machine.take(face, most, match)
	end
	local places, held, kind = slots(x, y, z, face)
	for n, place in places do
		local there = held[n]
		if there and there.count > 0 and can_extract(kind, place.slot, there, face) and (not match or match(there)) then
			local taken = math.min(most, there.count)
			local rest = there.count - taken
			oxide.world.set_slot(
				place.x,
				place.y,
				place.z,
				place.slot,
				if rest > 0 then { id = there.id, count = rest, damage = there.damage } else nil
			)
			return { id = there.id, count = taken, damage = there.damage }
		end
	end
	return nil
end

-- The slots of the inventory at a place that a face reaches, for the gates' triggers; nil
-- where there is no inventory.
function inventories.view(x: number, y: number, z: number, face: number): { View }?
	local machine = own(x, y, z)
	if machine then
		return if machine.slots then machine.slots(face) else {}
	end
	local places, held, kind = slots(x, y, z, face)
	if not kind then
		return nil
	end
	local views: { View } = {}
	for n, place in places do
		table.insert(views, {
			stack = held[n],
			fits = function(stack: Stack): boolean
				return can_insert(kind, place.slot, stack)
			end,
		})
	end
	return views
end

-- A simple inventory of the mod's own (SimpleInventory): `size` slots, each nil or a stack.
-- Adds as TransactorSimple does, onto stacks of the same item first.
function inventories.add_into(list: { [number]: Stack? }, size: number, stack: Stack, really: boolean, fits: ((slot: number, stack: Stack) -> boolean)?): number
	local left = stack.count
	local most = inventories.max_stack(stack.id)
	for pass = 1, 2 do
		for slot = 1, size do
			if left <= 0 then
				break
			end
			local there = list[slot]
			if not fits or fits(slot, stack) then
				if pass == 1 and there and there.id == stack.id and there.damage == stack.damage and there.count < most then
					local moved = math.min(left, most - there.count)
					left -= moved
					if really then
						list[slot] = { id = there.id, count = there.count + moved, damage = there.damage }
					end
				elseif pass == 2 and there == nil then
					local moved = math.min(left, most)
					left -= moved
					if really then
						list[slot] = { id = stack.id, count = moved, damage = stack.damage }
					end
				end
			end
		end
	end
	return stack.count - left
end

-- Takes up to `most` of the first stack in such an inventory that `match` takes.
function inventories.take_from(list: { [number]: Stack? }, size: number, most: number, match: ((stack: Stack) -> boolean)?, from: number?): Stack?
	for slot = from or 1, size do
		local there = list[slot]
		if there and there.count > 0 and (not match or match(there)) then
			local taken = math.min(most, there.count)
			list[slot] = if there.count > taken then { id = there.id, count = there.count - taken, damage = there.damage } else nil
			return { id = there.id, count = taken, damage = there.damage }
		end
	end
	return nil
end

-- Such an inventory's slots, as a gate reads them.
function inventories.views_of(list: { [number]: Stack? }, size: number, fits: ((slot: number, stack: Stack) -> boolean)?): { View }
	local views: { View } = {}
	for slot = 1, size do
		table.insert(views, {
			stack = list[slot],
			fits = function(stack: Stack): boolean
				return not fits or fits(slot, stack)
			end,
		})
	end
	return views
end

-- A list kept with a block, and back.
function inventories.save_list(list: { [number]: Stack? }, size: number): any
	local rows = {}
	for slot = 1, size do
		local stack = list[slot]
		rows[slot] = if stack then { stack.id, stack.count, stack.damage } else false
	end
	return rows
end

function inventories.load_list(data: any, size: number): { [number]: Stack? }
	local list: { [number]: Stack? } = {}
	if type(data) == "table" then
		for slot = 1, size do
			local row = data[slot]
			if type(row) == "table" and type(row[1]) == "number" then
				list[slot] = { id = row[1], count = row[2] or 1, damage = row[3] or 0 }
			end
		end
	end
	return list
end

return inventories
