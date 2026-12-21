--!strict
-- BuildCraft|Transport's pipes: BlockGenericPipe and TileGenericPipe, the pipes of
-- PipeItems*, PipeFluids* and PipePower*, and their gates and wires. Each transport has a
-- block of its own, its metadata the kind of pipe; the mod keeps each pipe's contents,
-- facing, gate and wires with it (`oxide.tiles`) and works them every tick of the world.
-- The items travelling in item pipes (PipeTransportItems, TravelingItem) are here; the
-- liquids in `fluidpipes.luau`, the power in `powerpipes.luau`, the gates in `gates.luau`.

local ids = require("ids")
local core = require("core")
local power = require("power")
local liquids = require("liquids")
local inventories = require("inventories")
local machines = require("machines")
local gates = require("gates")
local fluidpipes = require("fluidpipes")
local powerpipes = require("powerpipes")
local B, I, beta = ids.block, ids.item, ids.beta
local SIDES, opposite, key = ids.SIDES, ids.opposite, ids.key

local pipes = {}

-- No way out: ForgeDirection.UNKNOWN.
local UNKNOWN = 6
-- TransportConstants.PIPE_NORMAL_SPEED, and TransportUtils.getPipeFloorOf: items ride a
-- quarter of a block up.
local NORMAL_SPEED = 0.01
local FLOOR = 0.25
-- PipeTransportItems: a pipe holding more stacks than this bursts.
local MAX_STACKS = 64
-- Utils.pipeMinPos and pipeMaxPos: the pipe's middle box.
local MIN, MAX = 0.25, 0.75
-- How far out of the middle a gate stands, and the wires' thickness.
local GATE = 0.01
local WIRE = 1 / 16

export type Item = {
	stack: inventories.Stack,
	x: number,
	y: number,
	z: number,
	-- Where it was at the tick before, which the drawing goes on from.
	px: number,
	py: number,
	pz: number,
	speed: number,
	input: number,
	output: number,
	to_center: boolean,
	-- What a lapis pipe painted it (TravelingItem.color, EnumColor's number), or nil.
	color: number?,
}

export type Pipe = {
	x: number,
	y: number,
	z: number,
	-- Its block, which says its transport, and its kind of that transport.
	block: number,
	transport: string,
	kind: number,
	items: { Item },
	-- The wooden pipes' source and the iron pipes' way out: a side, or UNKNOWN.
	facing: number,
	-- The wooden item pipes' energy (PowerHandler), in MJ.
	energy: number,
	-- The iron pipes' redstone at the last look (PipeLogicIron.lastPower).
	powered: boolean,
	-- The lapis and daizuli pipes' colour (EnumColor, 0 black to 15 white).
	color: number,
	-- The diamond pipe's filters, nine stacks a side by Beta's face numbers; the emerald
	-- pipe's nine and the emzuli pipe's four as side 0.
	filters: { [number]: { [number]: inventories.Stack } },
	-- The emerald and emzuli pipes' filter in turn, the emerald pipe's blocking, the emzuli
	-- pipe's paint by filter (an EnumColor + 1, 0 for none) and the presets a gate set.
	filter: number,
	blocking: boolean,
	paints: { [number]: number },
	presets: { [number]: boolean },
	-- The obsidian pipe's PowerHandler.
	handler: power.Handler,
	fluid: fluidpipes.State?,
	power: powerpipes.State?,
	gate: gates.Gate?,
	-- Its wires by colour, and the signal on each (Pipe.signalStrength).
	wires: { [number]: boolean },
	signal: { [number]: number },
	signal_dirty: boolean,
	-- What redstone it gives out now (`world.set_power`), as the world was last told.
	powering: boolean,
	-- The sides it joins, as last looked.
	joined: { [number]: boolean },
	look: string?,
	dirty: boolean,
}

-- Each kind, by the block's metadata: its item, its name, its textures, and its recipe:
-- the material of "ABC" (glass in the middle), or what it is made of without a shape.
type Kind = {
	item: number,
	name: string,
	texture: string,
	solid: string?,
	sides: { any }?,
	from: { any }?,
}

local ITEMS: { [number]: Kind } = {
	[0] = { item = I.PIPE_ITEMS_WOOD, name = "Wooden Transport Pipe", texture = "pipeItemsWood_standard", solid = "pipeAllWood_solid", sides = { beta.PLANKS, beta.PLANKS } },
	[1] = { item = I.PIPE_ITEMS_COBBLESTONE, name = "Cobblestone Transport Pipe", texture = "pipeItemsCobblestone", sides = { beta.COBBLESTONE, beta.COBBLESTONE } },
	[2] = { item = I.PIPE_ITEMS_STONE, name = "Stone Transport Pipe", texture = "pipeItemsStone", sides = { beta.STONE, beta.STONE } },
	[3] = { item = I.PIPE_ITEMS_IRON, name = "Iron Transport Pipe", texture = "pipeItemsIron_standard", solid = "pipeAllIron_solid", sides = { beta.IRON, beta.IRON } },
	[4] = { item = I.PIPE_ITEMS_GOLD, name = "Golden Transport Pipe", texture = "pipeItemsGold", sides = { beta.GOLD, beta.GOLD } },
	-- Ink sac, dyeBlack, and redstone.
	[5] = { item = I.PIPE_ITEMS_VOID, name = "Void Transport Pipe", texture = "pipeItemsVoid", sides = { { beta.DYE, 0 }, beta.REDSTONE } },
	[6] = { item = I.PIPE_ITEMS_SANDSTONE, name = "Sandstone Transport Pipe", texture = "pipeItemsSandstone", sides = { beta.SANDSTONE, beta.SANDSTONE } },
	[7] = { item = I.PIPE_ITEMS_DIAMOND, name = "Diamond Transport Pipe", texture = "pipeItemsDiamond_center", sides = { beta.DIAMOND, beta.DIAMOND } },
	[8] = { item = I.PIPE_ITEMS_OBSIDIAN, name = "Obsidian Transport Pipe", texture = "pipeItemsObsidian", sides = { beta.OBSIDIAN, beta.OBSIDIAN } },
	[9] = { item = I.PIPE_ITEMS_LAPIS, name = "Lapis Transport Pipe", texture = "pipeItemsLapis_black", sides = { beta.LAPIS_BLOCK, beta.LAPIS_BLOCK } },
	[10] = { item = I.PIPE_ITEMS_DAIZULI, name = "Daizuli Transport Pipe", texture = "pipeItemsDaizuli_black", solid = "pipeAllDaizuli_solid", sides = { beta.LAPIS_BLOCK, beta.DIAMOND } },
	-- Emerald is not in Beta: a diamond and a gold ingot (emerald, glass, emerald).
	[11] = { item = I.PIPE_ITEMS_EMERALD, name = "Emerald Transport Pipe", texture = "pipeItemsEmerald_standard", solid = "pipeAllEmerald_solid", sides = { beta.DIAMOND, beta.GOLD } },
	-- Lapis and a gold ingot (lapis block, glass, emerald).
	[12] = { item = I.PIPE_ITEMS_EMZULI, name = "Emzuli Transport Pipe", texture = "pipeItemsEmzuli_standard", solid = "pipeAllEmzuli_solid", sides = { beta.LAPIS_BLOCK, beta.GOLD } },
	-- Nether quartz is not in Beta: glowstone in its place.
	[13] = { item = I.PIPE_ITEMS_QUARTZ, name = "Quartz Transport Pipe", texture = "pipeItemsQuartz", sides = { beta.GLOWSTONE, beta.GLOWSTONE } },
}
local WOOD, COBBLESTONE, STONE, IRON, GOLD, VOID, SANDSTONE = 0, 1, 2, 3, 4, 5, 6
local DIAMOND, OBSIDIAN, LAPIS, DAIZULI, EMERALD, EMZULI, QUARTZ = 7, 8, 9, 10, 11, 12, 13
pipes.DIAMOND, pipes.EMERALD, pipes.EMZULI = DIAMOND, EMERALD, EMZULI

-- BuildCraftTransport: waterproof pipes are a pipe and sealant, kinesis pipes a pipe and
-- redstone.
local FLUIDS: { [number]: Kind } = {
	[0] = { item = I.PIPE_FLUIDS_WOOD, name = "Wooden Waterproof Pipe", texture = "pipeFluidsWood_standard", solid = "pipeAllWood_solid", from = { I.PIPE_WATERPROOF, I.PIPE_ITEMS_WOOD } },
	[1] = { item = I.PIPE_FLUIDS_COBBLESTONE, name = "Cobblestone Waterproof Pipe", texture = "pipeFluidsCobblestone", from = { I.PIPE_WATERPROOF, I.PIPE_ITEMS_COBBLESTONE } },
	[2] = { item = I.PIPE_FLUIDS_STONE, name = "Stone Waterproof Pipe", texture = "pipeFluidsStone", from = { I.PIPE_WATERPROOF, I.PIPE_ITEMS_STONE } },
	[3] = { item = I.PIPE_FLUIDS_IRON, name = "Iron Waterproof Pipe", texture = "pipeFluidsIron_standard", solid = "pipeAllIron_solid", from = { I.PIPE_WATERPROOF, I.PIPE_ITEMS_IRON } },
	[4] = { item = I.PIPE_FLUIDS_GOLD, name = "Golden Waterproof Pipe", texture = "pipeFluidsGold", from = { I.PIPE_WATERPROOF, I.PIPE_ITEMS_GOLD } },
	[5] = { item = I.PIPE_FLUIDS_VOID, name = "Void Waterproof Pipe", texture = "pipeFluidsVoid", from = { I.PIPE_WATERPROOF, I.PIPE_ITEMS_VOID } },
	[6] = { item = I.PIPE_FLUIDS_SANDSTONE, name = "Sandstone Waterproof Pipe", texture = "pipeFluidsSandstone", from = { I.PIPE_WATERPROOF, I.PIPE_ITEMS_SANDSTONE } },
	[7] = { item = I.PIPE_FLUIDS_EMERALD, name = "Emerald Waterproof Pipe", texture = "pipeFluidsEmerald_standard", solid = "pipeAllEmerald_solid", from = { I.PIPE_WATERPROOF, I.PIPE_ITEMS_EMERALD } },
}
local POWER: { [number]: Kind } = {
	[0] = { item = I.PIPE_POWER_WOOD, name = "Wooden Kinesis Pipe", texture = "pipePowerWood_standard", solid = "pipeAllWood_solid", from = { beta.REDSTONE, I.PIPE_ITEMS_WOOD } },
	[1] = { item = I.PIPE_POWER_COBBLESTONE, name = "Cobblestone Kinesis Pipe", texture = "pipePowerCobblestone", from = { beta.REDSTONE, I.PIPE_ITEMS_COBBLESTONE } },
	[2] = { item = I.PIPE_POWER_STONE, name = "Stone Kinesis Pipe", texture = "pipePowerStone", from = { beta.REDSTONE, I.PIPE_ITEMS_STONE } },
	[3] = { item = I.PIPE_POWER_IRON, name = "Iron Kinesis Pipe", texture = "pipePowerIronM128", from = { beta.REDSTONE, I.PIPE_ITEMS_IRON } },
	[4] = { item = I.PIPE_POWER_GOLD, name = "Golden Kinesis Pipe", texture = "pipePowerGold", from = { beta.REDSTONE, I.PIPE_ITEMS_GOLD } },
	[5] = { item = I.PIPE_POWER_DIAMOND, name = "Diamond Kinesis Pipe", texture = "pipePowerDiamond", from = { beta.REDSTONE, I.PIPE_ITEMS_DIAMOND } },
	[6] = { item = I.PIPE_POWER_QUARTZ, name = "Quartz Kinesis Pipe", texture = "pipePowerQuartz", from = { beta.REDSTONE, I.PIPE_ITEMS_QUARTZ } },
}

-- The transports by block, and each one's kinds.
local TRANSPORT: { [number]: string } = { [B.PIPE] = "items", [B.FLUID_PIPE] = "fluids", [B.POWER_PIPE] = "power" }
local KINDS_OF: { [string]: { [number]: Kind } } = { items = ITEMS, fluids = FLUIDS, power = POWER }
pipes.KINDS = ITEMS
pipes.TRANSPORT = TRANSPORT

-- EnumColor, by number, as the lapis and daizuli textures name them.
local COLORS = {
	[0] = "black", "red", "green", "brown", "blue", "purple", "cyan", "lightgray",
	"gray", "pink", "lime", "yellow", "lightblue", "magenta", "orange", "white",
}
pipes.COLORS = COLORS
-- PipeItemsDiamond's arms, by Beta's face numbers.
local DIRECTIONS = { [0] = "down", "up", "north", "south", "west", "east" }

-- The tiles each kind is drawn with: standard and solid; the lapis and daizuli pipes' by
-- colour, the diamond pipe's arms by side, the iron kinesis pipe's by its limit.
type Tiles = { standard: number, solid: number, colors: { [number]: number }, arms: { [number]: number }, modes: { [number]: number } }
local tiles: { [string]: { [number]: Tiles } } = { items = {}, fluids = {}, power = {} }
-- The gates' tiles by name, and the wires' by colour, dark and lit.
local gate_tiles: { [string]: number } = {}
local wire_tiles: { [number]: { number } } = {}

-- The pipes in loaded chunks, by place.
local loaded: { [string]: Pipe } = {}
pipes.loaded = loaded

-- One tile for each picture, however many kinds use it.
local by_path: { [string]: number } = {}
local function tile(name: string): number
	local found = by_path[name]
	if not found then
		found = oxide.assets.tile(`blocks/{name}.png`)
		by_path[name] = found
	end
	return found
end

local function item_icon(name: string): number
	return oxide.assets.item_tile(`items/{name}.png`)
end

-- The name of a gate's tile (GateVanilla.getTextureIconIndex).
local function gate_tile_name(kind: number, autarchic: boolean, lit: boolean): string
	local look = gates.LOOKS[kind]
	return "gate_"
		.. (if autarchic then "autarchic_" else "")
		.. (if look ~= "" then look .. "_" else "")
		.. (if lit then "lit" else "dark")
end

-- One pipe block, for a transport: its kinds' tiles, items and recipes.
-- A pipe's item, and a pipe block's: a tube along its length.
local PIPE_ITEM = { boxes = { { 0.25, 0, 0.25, 0.75, 1, 0.75 } } }

local function add_block(block: number, transport: string)
	local kinds = KINDS_OF[transport]
	local names: { [number]: string } = {}
	local by_meta: { [number]: number } = {}
	local drops = {}
	for kind, spec in kinds do
		local standard = tile(spec.texture)
		local set: Tiles = {
			standard = standard,
			solid = if spec.solid then tile(spec.solid :: string) else standard,
			colors = {},
			arms = {},
			modes = {},
		}
		if transport == "items" and (kind == LAPIS or kind == DAIZULI) then
			local prefix = if kind == LAPIS then "pipeItemsLapis" else "pipeItemsDaizuli"
			for color, name in COLORS do
				set.colors[color] = tile(`{prefix}_{name}`)
			end
		elseif transport == "items" and kind == DIAMOND then
			for side, name in DIRECTIONS do
				set.arms[side] = tile(`pipeItemsDiamond_{name}`)
			end
		elseif transport == "power" and kind == powerpipes.IRON then
			for mode, limit in powerpipes.MODES do
				set.modes[mode] = tile(`pipePowerIronM{limit}`)
			end
		end
		tiles[transport][kind] = set
		names[kind] = spec.name
		by_meta[kind] = standard
		table.insert(drops, { metadata = kind, item = spec.item, damage = 0 })
		local icon = if transport == "items" and kind == DIAMOND then tile("pipeItemsDiamond_item") else standard
		-- PipeItemRenderer: a tube end to end, of the pipe's picture for its item.
		oxide.items.add(spec.item, { name = spec.name, tile = icon, places = { block, kind }, shape = PIPE_ITEM })
		if spec.sides then
			-- BuildCraftTransport.buildPipe: eight from a row of its material, glass between.
			local sides = spec.sides :: { any }
			oxide.recipes.add({ output = { spec.item, 8 }, shape = { "ABC" }, key = { A = sides[1], B = beta.GLASS, C = sides[2] } })
		elseif spec.from then
			-- One from the two without a shape, and the pipe it was back from it alone.
			local from = spec.from :: { any }
			oxide.recipes.add({ output = spec.item, ingredients = { from[1], from[2] } })
			oxide.recipes.add({ output = from[2], ingredients = { spec.item } })
		end
	end
	-- BlockGenericPipe: of glass, a quarter as hard as dirt is (PIPES_DURABILITY). A click
	-- on it opens its screen or its gate's, or puts a gate or a wire on it; a block is
	-- still placed against it. Its gate may give redstone out.
	oxide.blocks.add(block, {
		name = "Pipe",
		names = names,
		shape = "cutout",
		tiles = by_meta,
		hardness = 0.25,
		resistance = 3,
		sound = "glass",
		opacity = 0,
		drops = drops,
		usable = true,
		lets_place = true,
		redstone = true,
		-- PipeItemRenderer: its item is a tube, end to end.
		item = PIPE_ITEM,
	})
	-- The wrench turns wooden and iron pipes, paints lapis ones and sets the iron kinesis
	-- pipe's limit; nothing else is done with the click.
	oxide.items.claim(I.WRENCH, block)
end

function pipes.add()
	-- ItemBuildCraft pipeWaterproof: from green dye (cactus green).
	oxide.items.add(I.PIPE_WATERPROOF, { name = "Pipe Sealant", icon = item_icon("pipeWaterproof") })
	oxide.recipes.add({ output = I.PIPE_WATERPROOF, ingredients = { { beta.DYE, 2 } } })
	add_block(B.PIPE, "items")
	add_block(B.FLUID_PIPE, "fluids")
	add_block(B.POWER_PIPE, "power")
	-- ItemGate: each kind of gate and of autarchic gate, by damage.
	local gate_names, gate_icons, autarchic_names, autarchic_icons = {}, {}, {}, {}
	for kind = 1, 7 do
		local look = gates.LOOKS[kind]
		local suffix = if look ~= "" then "_" .. look else ""
		gate_names[kind - 1] = gates.NAMES[kind]
		gate_icons[kind - 1] = item_icon(`gate{suffix}`)
		autarchic_names[kind - 1] = if kind == 1 then "Autarchic Gate" else `Autarchic {gates.NAMES[kind]}`
		autarchic_icons[kind - 1] = item_icon(`autarchic_gate{suffix}`)
		for _, autarchic in { false, true } do
			for _, lit in { false, true } do
				local name = gate_tile_name(kind, autarchic, lit)
				gate_tiles[name] = tile(name)
			end
		end
	end
	oxide.items.add(I.GATE, { name = gates.NAMES[1], names = gate_names, icon = gate_icons[0], icons = gate_icons })
	oxide.items.add(I.GATE_AUTARCHIC, { name = "Autarchic Gate", names = autarchic_names, icon = autarchic_icons[0], icons = autarchic_icons })
	-- ItemPipeWire: one item a colour.
	for c = 0, 3 do
		local color = gates.WIRES[c]
		local Name = color:sub(1, 1):upper() .. color:sub(2)
		oxide.items.add(I.RED_PIPE_WIRE + c, { name = `{Name} Pipe Wire`, icon = item_icon(`{color}PipeWire`) })
		wire_tiles[c] = { tile(`texture_{color}_dark`), tile(`texture_{color}_lit`) }
	end
end

-- The pipe at a place, if a loaded one is.
function pipes.at(x: number, y: number, z: number): Pipe?
	return loaded[key(x, y, z)]
end

-- PipeConnectionBans: pipes that never join each other.
local function banned(transport: string, a: number, b: number): boolean
	if transport == "items" then
		local stony = { [STONE] = true, [COBBLESTONE] = true, [QUARTZ] = true }
		if stony[a] and stony[b] and a ~= b then
			return true
		end
		return a == b and (a == WOOD or a == OBSIDIAN or a == EMZULI)
	elseif transport == "fluids" then
		if (a == STONE and b == COBBLESTONE) or (a == COBBLESTONE and b == STONE) then
			return true
		end
		return a == WOOD and b == WOOD
	end
	return a == powerpipes.WOOD and b == powerpipes.WOOD
end

-- Pipe.canPipeConnect, through `side`: a pipe of the same transport that is not banned,
-- or what that transport takes.
local function connects(pipe: Pipe, side: number): boolean
	local d = SIDES[side]
	local x, y, z = pipe.x + d[1], pipe.y + d[2], pipe.z + d[3]
	local id, meta = oxide.world.block(x, y, z)
	local transport = TRANSPORT[id or 0]
	if transport then
		return transport == pipe.transport and not banned(transport, pipe.kind, meta :: number)
	end
	-- Sandstone pipes join pipes alone.
	if pipe.kind == SANDSTONE and pipe.transport ~= "power" then
		return false
	end
	if pipe.transport == "items" then
		if inventories.at(x, y, z) then
			return true
		end
		local machine = machines.at(x, y, z)
		return machine ~= nil and machine.solids == true
	elseif pipe.transport == "fluids" then
		return liquids.handler(x, y, z) ~= nil
	end
	local receiver = power.at(x, y, z)
	if receiver and receiver.machine then
		return true
	end
	return pipe.kind == powerpipes.WOOD and power.emits(x, y, z, opposite(side))
end

-- The pipe of its own transport joined to a pipe through a side.
local function joined_pipe(pipe: Pipe, side: number): Pipe?
	if not pipe.joined[side] then
		return nil
	end
	local d = SIDES[side]
	local other = loaded[key(pipe.x + d[1], pipe.y + d[2], pipe.z + d[3])]
	if other and other.transport == pipe.transport then
		return other
	end
	return nil
end

-- Looks again at what a pipe joins.
local function rejoin(pipe: Pipe)
	for side = 0, 5 do
		pipe.joined[side] = connects(pipe, side)
	end
end

---------------------------------------------------------------------------------------
-- Items.

-- What lies through a side: an item pipe of the mod's, an inventory, or nothing.
local function beside(pipe: Pipe, side: number): (Pipe?, boolean)
	local d = SIDES[side]
	local x, y, z = pipe.x + d[1], pipe.y + d[2], pipe.z + d[3]
	local other = loaded[key(x, y, z)]
	if other then
		return if other.transport == "items" then other else nil, false
	end
	return nil, inventories.at(x, y, z)
end

-- Pipe.outputOpen: an iron pipe lets out its facing alone.
local function output_open(pipe: Pipe, side: number): boolean
	local iron = (pipe.transport == "items" and (pipe.kind == IRON)) or (pipe.transport == "fluids" and pipe.kind == IRON)
	return not iron or side == pipe.facing
end

-- PipeTransportItems.canReceivePipeObjects.
local function can_receive(pipe: Pipe, side: number, item: Item): boolean
	if not connects(pipe, side) then
		return false
	end
	local other, inventory = beside(pipe, side)
	if other then
		return true
	end
	if inventory then
		local d = SIDES[side]
		return inventories.add(pipe.x + d[1], pipe.y + d[2], pipe.z + d[3], opposite(side), item.stack, false) > 0
	end
	return false
end

-- StackHelper.isMatchingItem: the same item, and damage for those that have kinds.
local function matches(filter: inventories.Stack, stack: inventories.Stack): boolean
	return filter.id == stack.id and (filter.damage == stack.damage or filter.damage == -1)
end

-- PipeItemsDiamond's FindDest: the sides whose filters hold the item, or else those with
-- no filter at all.
local function diamond_filter(pipe: Pipe, item: Item, choices: { number }): { number }
	local filtered, open = {}, {}
	for _, side in choices do
		local any = false
		for _, filter in pipe.filters[side] or {} do
			any = true
			if matches(filter, item.stack) then
				table.insert(filtered, side)
			end
		end
		if not any then
			table.insert(open, side)
		end
	end
	return if #filtered > 0 then filtered else open
end

-- PipeItemsDaizuli's FindDest: an item of its colour goes out its facing alone, and no other
-- item does.
local function daizuli_filter(pipe: Pipe, item: Item, choices: { number }): { number }
	local rest = {}
	for _, side in choices do
		if side == pipe.facing then
			if item.color == pipe.color then
				return { side }
			end
		else
			table.insert(rest, side)
		end
	end
	return rest
end

-- PipeTransportItems.resolveDestination: any side it may go out of but the one it came
-- in by, at random (Collections.shuffle); UNKNOWN when there is none.
local function destination(pipe: Pipe, item: Item): number
	local choices = {}
	local back = opposite(item.input)
	for side = 0, 5 do
		if side ~= back and output_open(pipe, side) and can_receive(pipe, side, item) then
			table.insert(choices, side)
		end
	end
	if pipe.kind == DIAMOND then
		choices = diamond_filter(pipe, item, choices)
	elseif pipe.kind == DAIZULI then
		choices = daizuli_filter(pipe, item, choices)
	end
	if #choices == 0 then
		return UNKNOWN
	end
	return choices[math.random(#choices)]
end

-- PipeTransportItems.readjustSpeed: each kind's AdjustSpeed, or the default.
local function adjust_speed(pipe: Pipe, item: Item)
	local speed = item.speed
	if pipe.kind == GOLD then
		speed = math.clamp(speed * 4, 0.04, 0.19999999)
	else
		local slowing = 0.01
		if pipe.kind == LAPIS or pipe.kind == DAIZULI or pipe.kind == QUARTZ then
			slowing = 0.0025
		elseif pipe.kind == STONE then
			slowing = 0.005
		end
		if speed > 0.01 then
			speed -= slowing
		end
		speed = math.max(speed, 0.01)
	end
	item.speed = speed
end

-- PipeTransportItems.readjustPosition.
local function adjust_position(pipe: Pipe, item: Item)
	item.x = math.clamp(item.x, pipe.x + 0.01, pipe.x + 0.99)
	item.y = math.clamp(item.y, pipe.y + 0.01, pipe.y + 0.99)
	item.z = math.clamp(item.z, pipe.z + 0.01, pipe.z + 0.99)
	if item.input ~= ids.UP and item.input ~= ids.DOWN then
		item.y = pipe.y + FLOOR
	end
end

-- Keeps what a pipe holds with its block, as TileGenericPipe.writeToNBT does: the items as
-- `{ id, count, damage, x, y, z, speed, input, output, to_center, color }` from the block's
-- corner, the liquids and power as their modules keep them, the gate and the wires.
function pipes.save(pipe: Pipe)
	local items = {}
	for _, item in pipe.items do
		table.insert(items, {
			item.stack.id,
			item.stack.count,
			item.stack.damage,
			item.x - pipe.x,
			item.y - pipe.y,
			item.z - pipe.z,
			item.speed,
			item.input,
			item.output,
			item.to_center,
			item.color or false,
		})
	end
	local filters = {}
	for side, list in pipe.filters do
		local row = {}
		for slot, stack in list do
			row[tostring(slot)] = { stack.id, stack.damage }
		end
		filters[tostring(side)] = row
	end
	oxide.tiles.set(pipe.x, pipe.y, pipe.z, {
		items = items,
		facing = pipe.facing,
		energy = pipe.energy,
		powered = pipe.powered,
		color = pipe.color,
		filters = filters,
		filter = pipe.filter,
		blocking = pipe.blocking,
		paints = { pipe.paints[0], pipe.paints[1], pipe.paints[2], pipe.paints[3] },
		stored = pipe.handler.stored,
		fluid = if pipe.fluid then fluidpipes.save(pipe.fluid :: fluidpipes.State) else false,
		power = if pipe.power then powerpipes.save(pipe.power :: powerpipes.State) else false,
		gate = gates.save(pipe.gate),
		wires = { pipe.wires[0], pipe.wires[1], pipe.wires[2], pipe.wires[3] },
		signal = { pipe.signal[0], pipe.signal[1], pipe.signal[2], pipe.signal[3] },
	})
	pipe.dirty = false
end

-- TravelingItem.toEntityItem: it leaves the pipe the way it was going, at
-- 0.1 + twice its speed, and cannot be picked up for ten ticks.
local function drop(item: Item)
	local d = SIDES[item.output] or { 0, 0, 0 }
	local speed = 0.1 + item.speed * 2
	oxide.world.drop(item.x, item.y, item.z, item.stack, { d[1] * speed, d[2] * speed, d[3] * speed }, 10)
end

-- Breaks a pipe as BlockUtil.explodeBlock does when it holds too much.
local function burst(pipe: Pipe)
	oxide.world.harvest(pipe.x, pipe.y, pipe.z, true)
end

-- PipeTransportItems.injectItem: an item comes into a pipe by `input`, the way it moves.
function pipes.inject(pipe: Pipe, item: Item, input: number)
	item.to_center = true
	item.input = input
	adjust_speed(pipe, item)
	adjust_position(pipe, item)
	item.output = destination(pipe, item)
	item.px, item.py, item.pz = item.x, item.y, item.z
	table.insert(pipe.items, item)
	pipe.dirty = true
	if #pipe.items > MAX_STACKS then
		burst(pipe)
	end
end

-- PipeTransportItems.reverseItem: what an inventory would not take goes back the way it came.
local function reverse(pipe: Pipe, item: Item)
	item.to_center = true
	item.input = opposite(item.output)
	adjust_speed(pipe, item)
	adjust_position(pipe, item)
	item.output = destination(pipe, item)
end

-- PipeTransportItems.middleReached, endReached and outOfBounds.
local function middle_reached(pipe: Pipe, item: Item): boolean
	local limit = item.speed * 1.01
	return math.abs(pipe.x + 0.5 - item.x) < limit
		and math.abs(pipe.y + FLOOR - item.y) < limit
		and math.abs(pipe.z + 0.5 - item.z) < limit
end

local function end_reached(pipe: Pipe, item: Item): boolean
	return item.x > pipe.x + 1 or item.x < pipe.x or item.y > pipe.y + 1 or item.y < pipe.y or item.z > pipe.z + 1 or item.z < pipe.z
end

local function out_of_bounds(pipe: Pipe, item: Item): boolean
	return item.x > pipe.x + 2 or item.x < pipe.x - 1 or item.y > pipe.y + 2 or item.y < pipe.y - 1 or item.z > pipe.z + 2 or item.z < pipe.z - 1
end

-- PipeTransportItems.handleTileReached: into the next pipe, or an inventory, or out.
local function reached(pipe: Pipe, item: Item): boolean
	local other, inventory = beside(pipe, item.output)
	if other then
		pipes.inject(other, item, item.output)
		return true
	end
	if inventory then
		local d = SIDES[item.output]
		local added = inventories.add(pipe.x + d[1], pipe.y + d[2], pipe.z + d[3], opposite(item.output), item.stack, true)
		local rest = item.stack.count - added
		if rest > 0 then
			item.stack = { id = item.stack.id, count = rest, damage = item.stack.damage }
			reverse(pipe, item)
			pipe.dirty = true
			return false
		end
		return true
	end
	drop(item)
	return true
end

-- PipeTransportItems.moveSolids: one tick of every item in the pipe.
local function move(pipe: Pipe)
	if #pipe.items == 0 then
		return
	end
	local kept = {}
	local moving = pipe.items
	-- What comes in while the pipe's items move waits for its next tick (TravelerSet).
	pipe.items = {}
	for _, item in moving do
		item.px, item.py, item.pz = item.x, item.y, item.z
		local way = SIDES[if item.to_center then item.input else item.output]
		local gone = false
		if way then
			item.x += way[1] * item.speed
			item.y += way[2] * item.speed
			item.z += way[3] * item.speed
		end
		if (item.to_center and middle_reached(pipe, item)) or out_of_bounds(pipe, item) then
			item.to_center = false
			item.x, item.y, item.z = pipe.x + 0.5, pipe.y + FLOOR, pipe.z + 0.5
			-- PipeItemsLapis's ReachedCenter: the item takes its colour.
			if pipe.kind == LAPIS then
				item.color = pipe.color
				pipe.dirty = true
			end
			if item.output == UNKNOWN then
				drop(item)
				gone = true
			elseif pipe.kind == VOID then
				-- PipeItemsVoid: what reaches its middle is gone.
				gone = true
			end
		elseif not item.to_center and end_reached(pipe, item) then
			gone = reached(pipe, item)
		end
		if gone then
			pipe.dirty = true
		else
			table.insert(kept, item)
		end
	end
	for _, item in pipe.items do
		table.insert(kept, item)
	end
	pipe.items = kept
end

-- The kinds that draw out of what they face (PipeLogicWood), and those that turn
-- (PipeLogicIron).
local function is_wood(pipe: Pipe): boolean
	if pipe.transport == "items" then
		return pipe.kind == WOOD or pipe.kind == EMERALD or pipe.kind == EMZULI
	elseif pipe.transport == "fluids" then
		return pipe.kind == WOOD or pipe.kind == EMERALD
	end
	return false
end

local function is_iron(pipe: Pipe): boolean
	if pipe.transport == "items" then
		return pipe.kind == IRON or pipe.kind == DAIZULI
	end
	return pipe.transport == "fluids" and pipe.kind == IRON
end

-- PipeLogicWood: the wooden pipe faces what it draws from beside it, the next one round
-- from its facing when it must change (switchSource).
local function wood_source(pipe: Pipe, change: boolean)
	local valid = function(side: number): boolean
		local d = SIDES[side]
		local x, y, z = pipe.x + d[1], pipe.y + d[2], pipe.z + d[3]
		if loaded[key(x, y, z)] ~= nil then
			return false
		end
		if pipe.transport == "fluids" then
			local handler = liquids.handler(x, y, z)
			return handler ~= nil and not handler.pipe and handler.drain ~= nil
		end
		return inventories.at(x, y, z)
	end
	if not change and pipe.facing ~= UNKNOWN and valid(pipe.facing) then
		return
	end
	-- From the side after its facing round to the facing itself, last.
	local from = if pipe.facing == UNKNOWN then 0 else pipe.facing + 1
	for step = 0, 5 do
		local side = (from + step) % 6
		if valid(side) then
			if pipe.facing ~= side then
				pipe.facing = side
				pipe.dirty = true
			end
			return
		end
	end
	if pipe.facing ~= UNKNOWN then
		pipe.facing = UNKNOWN
		pipe.dirty = true
	end
end

-- PipeLogicIron.switchPosition: the next side round from its facing that it joins.
local function iron_switch(pipe: Pipe)
	local from = if pipe.facing == UNKNOWN then 0 else pipe.facing + 1
	for step = 0, 5 do
		local side = (from + step) % 6
		if side ~= pipe.facing and connects(pipe, side) then
			pipe.facing = side
			pipe.dirty = true
			return
		end
	end
end

-- PipeItemsEmerald and PipeItemsEmzuli: their filters, by slot.
local function filter_list(pipe: Pipe): { [number]: inventories.Stack }
	local list = pipe.filters[0]
	if not list then
		list = {}
		pipe.filters[0] = list
	end
	return list
end

-- PipeItemsEmerald.incrementFilter (and the emzuli pipe's): on to the next filter that
-- holds something.
local function next_filter(pipe: Pipe, size: number)
	local list = filter_list(pipe)
	pipe.filter += 1
	local count = 0
	while list[pipe.filter % size] == nil and count < size do
		pipe.filter += 1
		count += 1
	end
end

-- What an emerald or emzuli pipe takes now: the filter in turn, or nil for nothing.
local function current_filter(pipe: Pipe, size: number): inventories.Stack?
	local list = filter_list(pipe)
	if list[pipe.filter % size] == nil then
		next_filter(pipe, size)
	end
	return list[pipe.filter % size]
end

-- PipeItemsWood.checkExtract and the emerald and emzuli pipes' own: a stack out of what it
-- faces, as much as `most` joules pay for, or nil.
local function extract(pipe: Pipe, most: number): inventories.Stack?
	local d = SIDES[pipe.facing]
	local x, y, z, face = pipe.x + d[1], pipe.y + d[2], pipe.z + d[3], opposite(pipe.facing)
	if pipe.kind == EMERALD then
		local function attempt(): inventories.Stack?
			local filter = current_filter(pipe, 9)
			if not filter then
				return nil
			end
			local taken = inventories.take(x, y, z, face, most, function(stack)
				return matches(filter :: inventories.Stack, stack)
			end)
			if taken then
				next_filter(pipe, 9)
			end
			return taken
		end
		local taken = attempt()
		-- Not blocking: the other filters are tried in turn.
		local count = 1
		while not taken and not pipe.blocking and count < 9 do
			next_filter(pipe, 9)
			taken = attempt()
			count += 1
		end
		return taken
	elseif pipe.kind == EMZULI then
		local any = false
		for n = 0, 3 do
			any = any or pipe.presets[n] == true
		end
		if not any then
			return nil
		end
		next_filter(pipe, 4)
		local filter = filter_list(pipe)[pipe.filter % 4]
		if not filter or not pipe.presets[pipe.filter % 4] then
			return nil
		end
		return inventories.take(x, y, z, face, most, function(stack)
			return matches(filter :: inventories.Stack, stack)
		end)
	end
	return inventories.take(x, y, z, face, most)
end

-- The wooden item pipes' power (PipeItemsWood's PowerHandler: 1 to 64.1 MJ at once, and
-- it works as soon as it holds 1). What an engine gives it; gives back what it took.
function pipes.receive(pipe: Pipe, energy: number): number
	if pipe.transport ~= "items" or not is_wood(pipe) or energy < 1 then
		return 0
	end
	local used = math.min(energy, 64.1)
	pipe.energy = math.min(pipe.energy + used, 64.1)
	-- PipeItemsWood.doWork, at once (applyWork).
	if pipe.energy >= 1 then
		if #pipe.items < MAX_STACKS and pipe.facing ~= UNKNOWN then
			local taken = extract(pipe, math.floor(pipe.energy))
			if taken then
				local d = SIDES[pipe.facing]
				local ix, iy, iz = pipe.x + d[1], pipe.y + d[2], pipe.z + d[3]
				-- new Position(tile + 0.5, side.getOpposite()).moveForwards(0.6)
				local back = SIDES[opposite(pipe.facing)]
				local item: Item = {
					stack = taken,
					x = ix + 0.5 + back[1] * 0.6,
					y = iy + 0.5 + back[2] * 0.6,
					z = iz + 0.5 + back[3] * 0.6,
					px = 0,
					py = 0,
					pz = 0,
					speed = NORMAL_SPEED,
					input = opposite(pipe.facing),
					output = UNKNOWN,
					to_center = true,
				}
				-- PipeItemsEmzuli.makeItem: painted as its filter says.
				if pipe.kind == EMZULI then
					local paint = pipe.paints[pipe.filter % 4] or 0
					if paint > 0 then
						item.color = paint - 1
					end
				end
				pipes.inject(pipe, item, opposite(pipe.facing))
			end
		end
		pipe.energy = 0
		pipe.dirty = true
	end
	return used
end

-- Pipe.getOpenOrientation: the side across from a pipe's one join, if it has one alone.
local function open_side(pipe: Pipe): number
	local found = UNKNOWN
	for side = 0, 5 do
		if connects(pipe, side) then
			if found ~= UNKNOWN then
				return UNKNOWN
			end
			found = side
		end
	end
	return if found == UNKNOWN then UNKNOWN else opposite(found)
end

-- PipeItemsObsidian.getSuckingBox: the slab `distance` blocks out of its open side, as
-- wide again as it is far.
local function sucking_box(pipe: Pipe, side: number, distance: number): { number }
	local d = SIDES[side]
	local at = { pipe.x, pipe.y, pipe.z }
	local low, high = {}, {}
	for axis = 1, 3 do
		if d[axis] > 0 then
			low[axis], high[axis] = at[axis] + distance, at[axis] + distance + 1
		elseif d[axis] < 0 then
			low[axis], high[axis] = at[axis] - distance, at[axis] - distance + 1
		else
			low[axis], high[axis] = at[axis] - distance, at[axis] + distance + 1
		end
	end
	return { low[1], low[2], low[3], high[1], high[2], high[3] }
end

-- PipeItemsObsidian.pullItemIntoPipe: an item lying in the world into the pipe, for a
-- joule a block it was away. True if it took one.
local function suck(pipe: Pipe, distance: number): boolean
	local side = open_side(pipe)
	if side == UNKNOWN then
		return false
	end
	local box = if distance == 0
		then { pipe.x, pipe.y, pipe.z, pipe.x + 1, pipe.y + 1, pipe.z + 1 }
		else sucking_box(pipe, side, distance)
	for _, found in oxide.world.items(box[1], box[2], box[3], box[4], box[5], box[6]) do
		-- canSuck: not what a pipe just let fall (entitiesDropped), nor an arrow.
		if not found.arrow and (found.delay or 0) <= 0 and pipe.handler.stored >= distance then
			local stack = oxide.world.take(found.id)
			if stack then
				power.use(pipe.handler, distance, stack.count * distance, true)
				oxide.audio.play("random.pop", { x = found.x, y = found.y, z = found.z, volume = 0.2 })
				local speed = math.sqrt((found.vx or 0) ^ 2 + (found.vy or 0) ^ 2 + (found.vz or 0) ^ 2) / 2 - 0.05
				local item: Item = {
					stack = { id = stack.id, count = stack.count, damage = stack.damage or 0 },
					x = pipe.x + 0.5,
					y = pipe.y + FLOOR,
					z = pipe.z + 0.5,
					px = 0,
					py = 0,
					pz = 0,
					speed = math.max(speed, 0.01),
					input = opposite(side),
					output = UNKNOWN,
					to_center = true,
				}
				pipes.inject(pipe, item, opposite(side))
				return true
			end
		end
	end
	return false
end

-- PipeItemsObsidian.doWork: the nearest item from one to four blocks out.
local function obsidian_work(pipe: Pipe)
	for distance = 1, 4 do
		if suck(pipe, distance) then
			return
		end
	end
end

-- Utils.addToRandomPipeAround: a stack a machine at a place gives into an item pipe beside
-- it, out of the machine at random among those that take it. True if one did.
function pipes.insert(x: number, y: number, z: number, stack: inventories.Stack): boolean
	local choices = {}
	for side = 0, 5 do
		local d = SIDES[side]
		local pipe = loaded[key(x + d[1], y + d[2], z + d[3])]
		if pipe and pipe.transport == "items" and pipe.kind ~= SANDSTONE and not is_wood(pipe) then
			table.insert(choices, side)
		end
	end
	if #choices == 0 then
		return false
	end
	local side = choices[math.random(#choices)]
	local d = SIDES[side]
	local pipe = loaded[key(x + d[1], y + d[2], z + d[3])] :: Pipe
	local item: Item = {
		stack = stack,
		x = x + 0.5 + d[1] * 0.5,
		y = y + 0.5 + d[2] * 0.5,
		z = z + 0.5 + d[3] * 0.5,
		px = 0,
		py = 0,
		pz = 0,
		speed = NORMAL_SPEED,
		input = side,
		output = UNKNOWN,
		to_center = true,
	}
	pipes.inject(pipe, item, side)
	return true
end

---------------------------------------------------------------------------------------
-- What the transports and the gates are lent.

local fluid_net: fluidpipes.Net = {
	joined = function(pipe: any, side: number): boolean
		return pipe.joined[side] == true
	end,
	output_open = function(pipe: any, side: number): boolean
		return output_open(pipe, side)
	end,
	handler = function(pipe: any, side: number): liquids.Handler?
		local d = SIDES[side]
		local x, y, z = pipe.x + d[1], pipe.y + d[2], pipe.z + d[3]
		local other = loaded[key(x, y, z)]
		if other then
			if other.transport ~= "fluids" then
				return nil
			end
			return {
				fill = function(liquid: string, amount: number, really: boolean): number
					return fluidpipes.fill(other, opposite(side), liquid, amount, really, true)
				end,
				pipe = true,
			}
		end
		return liquids.handler(x, y, z)
	end,
}

local power_net: powerpipes.Net = {
	joined = function(pipe: any, side: number): boolean
		return pipe.joined[side] == true
	end,
	pipe = function(pipe: any, side: number): any?
		return joined_pipe(pipe, side)
	end,
}

-- TriggerPipeContents.isTriggerActive.
local function contents(pipe: Pipe, tag: string, param: inventories.Stack?): boolean
	local state = tag:sub(#"buildcraft.pipe.contents." + 1)
	if pipe.transport == "items" then
		if state == "empty" then
			return #pipe.items == 0
		elseif state == "containsItems" then
			for _, item in pipe.items do
				if param == nil or matches(param :: inventories.Stack, item.stack) then
					return true
				end
			end
		end
		return false
	elseif pipe.transport == "fluids" then
		local searched = if param then liquids.of_bucket(param.id) else nil
		local any = false
		for _, section in fluidpipes.sections(pipe) do
			if section.liquid and section.amount > 0 and (searched == nil or searched == section.liquid) then
				any = true
			end
		end
		if state == "empty" then
			return not any
		end
		return state == "containsFluids" and any
	end
	if state == "empty" then
		return not powerpipes.carries(pipe)
	elseif state == "containsEnergy" then
		return powerpipes.carries(pipe)
	elseif state == "requestsEnergy" then
		return pipe.kind == powerpipes.WOOD and powerpipes.requests(pipe)
	elseif state == "tooMuchEnergy" then
		return powerpipes.overloaded(pipe)
	end
	return false
end

local gate_net: gates.Net = {
	at = function(x: number, y: number, z: number): any?
		return loaded[key(x, y, z)]
	end,
	joined = function(pipe: any, side: number): boolean
		return pipe.joined[side] == true
	end,
	contents = contents,
	receptor = function(pipe: any): power.Receiver?
		return power.at(pipe.x, pipe.y, pipe.z)
	end,
}
pipes.gate_net = gate_net

-- Pipe.getActions: what a pipe itself does at a gate's word.
function pipes.actions(pipe: Pipe): { string }
	local list = {}
	if is_iron(pipe) then
		for side = 0, 5 do
			if pipe.joined[side] then
				table.insert(list, `buildcraft.pipe.dir.{gates.DIRECTIONS[side]}`)
			end
		end
	end
	if pipe.transport == "items" and (pipe.kind == LAPIS or pipe.kind == DAIZULI) then
		for _, tag in gates.COLOR_TAGS do
			table.insert(list, `buildcraft.pipe.{tag}`)
		end
	end
	if pipe.transport == "items" and pipe.kind == EMZULI then
		for _, color in { "red", "blue", "green", "yellow" } do
			table.insert(list, `buildcraft.extraction.preset.{color}`)
		end
	end
	if pipe.transport == "power" and pipe.kind == powerpipes.IRON then
		for _, limit in powerpipes.MODES do
			table.insert(list, `buildcraft.power.limiter.m{limit}`)
		end
	end
	return list
end

-- Pipe.actionsActivated: the pipe's own actions that a gate has on this tick.
local COLOR_OF: { [string]: number } = {}
for n, tag in gates.COLOR_TAGS do
	COLOR_OF[`buildcraft.pipe.{tag}`] = n
end
local SIDE_OF: { [string]: number } = {}
for side, name in gates.DIRECTIONS do
	SIDE_OF[`buildcraft.pipe.dir.{name}`] = side
end
local PRESET_OF = {
	["buildcraft.extraction.preset.red"] = 0,
	["buildcraft.extraction.preset.blue"] = 1,
	["buildcraft.extraction.preset.green"] = 2,
	["buildcraft.extraction.preset.yellow"] = 3,
}
local function actions_activated(pipe: Pipe, active: { [string]: boolean })
	if pipe.transport == "items" and pipe.kind == EMZULI then
		pipe.presets = {}
	end
	for action, on in active do
		if on then
			local side = SIDE_OF[action]
			local color = COLOR_OF[action]
			local preset = PRESET_OF[action]
			if side and is_iron(pipe) and pipe.facing ~= side then
				pipe.facing = side
				pipe.dirty = true
			elseif color and pipe.transport == "items" and (pipe.kind == LAPIS or pipe.kind == DAIZULI) then
				if pipe.color ~= color then
					pipe.color = color
					pipe.dirty = true
				end
			elseif preset and pipe.transport == "items" and pipe.kind == EMZULI then
				pipe.presets[preset] = true
			elseif action:find("^buildcraft%.power%.limiter%.m") and pipe.power then
				local limit = tonumber(action:match("m(%d+)$"))
				for mode, value in powerpipes.MODES do
					if value == limit then
						powerpipes.set_mode(pipe, mode)
					end
				end
			end
		end
	end
end

---------------------------------------------------------------------------------------
-- Drawing.

-- A box's faces by the names `blocks.shape` gives them, from Beta's face numbers.
local FACE_NAMES = { [0] = "bottom", [1] = "top", [2] = "north", [3] = "south", [4] = "west", [5] = "east" }

-- The box from the middle out of a side, between `low` and `high` across it.
local function arm_box(side: number, low: number, high: number): ({ number }, { number })
	local d = SIDES[side]
	local a, b = { low, low, low }, { high, high, high }
	for axis = 1, 3 do
		if d[axis] < 0 then
			a[axis], b[axis] = 0, MIN
		elseif d[axis] > 0 then
			a[axis], b[axis] = MAX, 1
		end
	end
	return a, b
end

-- Where each wire runs beside the pipe: a corner of the middle box, by axis offsets
-- (PipeRendererWorld's wire positions: red low-low, blue high-high, green high-low, yellow
-- low-high), as the other two axes of a run along one.
local WIRE_AT = { [0] = { -1, -1 }, { 1, 1 }, { 1, -1 }, { -1, 1 } }

local function wire_boxes(pipe: Pipe, boxes: { any })
	for c = 0, 3 do
		if pipe.wires[c] then
			local t = wire_tiles[c][if (pipe.signal[c] or 0) > 0 then 2 else 1]
			local function across(offset: number): (number, number)
				if offset < 0 then
					return MIN - WIRE, MIN
				end
				return MAX, MAX + WIRE
			end
			-- The run along each axis: x uses (y, z), y uses (x, z), z uses (x, y).
			local o = WIRE_AT[c]
			local function run(axis: number, from: number, to: number)
				local low, high = { 0, 0, 0 }, { 0, 0, 0 }
				local others = if axis == 1 then { 2, 3 } elseif axis == 2 then { 1, 3 } else { 1, 2 }
				low[axis], high[axis] = from, to
				for n, other in others do
					low[other], high[other] = across(o[n])
				end
				table.insert(boxes, { low[1], low[2], low[3], high[1], high[2], high[3], tile = t })
			end
			local any = false
			for side = 0, 5 do
				local other = joined_pipe(pipe, side)
				if other and other.wires[c] then
					any = true
					local axis = if side <= 1 then 2 elseif side <= 3 then 3 else 1
					local d = SIDES[side]
					local positive = d[1] + d[2] + d[3] > 0
					if positive then
						run(axis, MAX + WIRE, 1)
					else
						run(axis, 0, MIN - WIRE)
					end
				end
			end
			-- Round the middle, along x.
			run(1, MIN - WIRE, MAX + WIRE)
			if any then
				run(2, MIN - WIRE, MAX + WIRE)
			end
		end
	end
end

-- The boxes a pipe is drawn as and bumped into: its middle, an arm to each side it joins,
-- its gate and its wires. A wooden pipe's arm to its source and an iron pipe's arms but
-- its way out are drawn solid (getIconIndex).
local function look(pipe: Pipe)
	rejoin(pipe)
	local gate = pipe.gate
	local lit = gate ~= nil and gates.lit(gate :: gates.Gate)
	local mode = if pipe.power then (pipe.power :: powerpipes.State).mode else 0
	local signature = { tostring(pipe.facing), tostring(pipe.color), tostring(mode), ":" }
	for side = 0, 5 do
		table.insert(signature, if pipe.joined[side] then "1" else "0")
	end
	if gate then
		table.insert(signature, `g{gate.kind}{gate.autarchic}{lit}`)
	end
	for c = 0, 3 do
		if pipe.wires[c] then
			table.insert(signature, `w{c}{(pipe.signal[c] or 0) > 0}`)
			for side = 0, 5 do
				local other = joined_pipe(pipe, side)
				table.insert(signature, if other and other.wires[c] then "1" else "0")
			end
		end
	end
	local text = table.concat(signature)
	if pipe.look == text then
		return
	end
	pipe.look = text
	local set = tiles[pipe.transport][pipe.kind]
	local middle = set.colors[pipe.color] or set.modes[mode] or set.standard
	local function arm_tile(side: number): number
		if is_wood(pipe) then
			return if side == pipe.facing then set.solid else middle
		elseif is_iron(pipe) then
			if pipe.kind == DAIZULI then
				return if side == pipe.facing then middle else set.solid
			end
			return if side == pipe.facing then set.standard else set.solid
		elseif pipe.transport == "items" and pipe.kind == DIAMOND then
			return set.arms[side]
		end
		return middle
	end
	local middle_faces = {}
	for side = 0, 5 do
		middle_faces[FACE_NAMES[side]] = if pipe.joined[side] then false else middle
	end
	local boxes: { any } = { { MIN, MIN, MIN, MAX, MAX, MAX, tile = middle, tiles = middle_faces } }
	for side = 0, 5 do
		if pipe.joined[side] then
			local low, high = arm_box(side, MIN, MAX)
			-- The arm's end against the middle is never seen.
			local faces = { [FACE_NAMES[opposite(side)]] = false }
			table.insert(boxes, { low[1], low[2], low[3], high[1], high[2], high[3], tile = arm_tile(side), tiles = faces })
		end
	end
	if gate then
		-- The gate's plate on each face of the middle that joins nothing.
		local g = gate :: gates.Gate
		local plate = gate_tiles[gate_tile_name(g.kind, g.autarchic, lit)]
		local faces = {}
		for side = 0, 5 do
			faces[FACE_NAMES[side]] = if pipe.joined[side] then false else plate
		end
		table.insert(boxes, { MIN - GATE, MIN - GATE, MIN - GATE, MAX + GATE, MAX + GATE, MAX + GATE, tile = plate, tiles = faces })
	end
	wire_boxes(pipe, boxes)
	oxide.tiles.look(pipe.x, pipe.y, pipe.z, boxes)
end
pipes.relook = look

---------------------------------------------------------------------------------------
-- Making, keeping and working pipes.

-- A pipe at a place, from the data kept with it (nil for a new one).
local function make(x: number, y: number, z: number, block: number, kind: number, data: any): Pipe
	local transport = TRANSPORT[block] or "items"
	local pipe: Pipe = {
		x = x,
		y = y,
		z = z,
		block = block,
		transport = transport,
		kind = kind,
		items = {},
		facing = UNKNOWN,
		energy = 0,
		powered = false,
		color = 0,
		filters = {},
		filter = 0,
		blocking = true,
		paints = { [0] = 0, 0, 0, 0 },
		presets = {},
		-- PipeItemsObsidian: 1 to 64 at once, 256 at most, half a joule lost a tick.
		handler = power.handler(1, 64, 1, 256, 0.5),
		fluid = nil,
		power = nil,
		gate = nil,
		wires = { [0] = false, false, false, false },
		signal = { [0] = 0, 0, 0, 0 },
		signal_dirty = false,
		powering = false,
		joined = {},
		look = nil,
		dirty = false,
	}
	local saved = if type(data) == "table" then data else {}
	if transport == "fluids" then
		pipe.fluid = fluidpipes.make(kind, saved.fluid)
	elseif transport == "power" then
		pipe.power = powerpipes.make(kind, saved.power)
	end
	if type(data) == "table" then
		pipe.facing = tonumber(data.facing) or UNKNOWN
		pipe.energy = tonumber(data.energy) or 0
		pipe.powered = data.powered == true
		pipe.color = math.clamp(tonumber(data.color) or 0, 0, 15)
		pipe.filter = tonumber(data.filter) or 0
		pipe.blocking = data.blocking ~= false
		pipe.handler.stored = tonumber(data.stored) or 0
		if type(data.paints) == "table" then
			for n = 0, 3 do
				pipe.paints[n] = tonumber(data.paints[n + 1]) or 0
			end
		end
		if type(data.filters) == "table" then
			for side, row in data.filters do
				local list = {}
				for slot, stack in row do
					list[tonumber(slot) :: number] = { id = stack[1], count = 1, damage = stack[2] }
				end
				pipe.filters[tonumber(side) :: number] = list
			end
		end
		for _, row in data.items or {} do
			local item: Item = {
				stack = { id = row[1], count = row[2], damage = row[3] },
				x = x + row[4],
				y = y + row[5],
				z = z + row[6],
				px = x + row[4],
				py = y + row[5],
				pz = z + row[6],
				speed = row[7],
				input = row[8],
				output = row[9],
				to_center = row[10],
				color = if type(row[11]) == "number" then row[11] else nil,
			}
			table.insert(pipe.items, item)
		end
		pipe.gate = gates.load(data.gate)
		if type(data.wires) == "table" then
			for c = 0, 3 do
				pipe.wires[c] = data.wires[c + 1] == true
				pipe.signal[c] = if type(data.signal) == "table" then tonumber(data.signal[c + 1]) or 0 else 0
			end
		end
	end
	return pipe
end

-- What comes out of a pipe that goes: the gate and wires on it (BlockGenericPipe
-- .getBlockDropped) and the items in it.
local function drop_parts(pipe: Pipe)
	local x, y, z = pipe.x + 0.5, pipe.y + 0.5, pipe.z + 0.5
	for _, item in pipe.items do
		oxide.world.drop(x, y, z, item.stack)
	end
	if pipe.gate then
		local stack = gates.item(pipe.gate :: gates.Gate, I.GATE, I.GATE_AUTARCHIC)
		oxide.world.drop(x, y, z, { id = stack[1], count = stack[2], damage = stack[3] })
	end
	for c = 0, 3 do
		if pipe.wires[c] then
			oxide.world.drop(x, y, z, { id = I.RED_PIPE_WIRE + c, count = 1, damage = 0 })
		end
	end
end

-- Tells the world what redstone a pipe's gate gives out.
local function send_power(pipe: Pipe)
	local wanted = pipe.gate ~= nil and (pipe.gate :: gates.Gate).redstone
	if wanted ~= pipe.powering then
		if oxide.world.set_power(pipe.x, pipe.y, pipe.z, wanted) then
			pipe.powering = wanted
		end
	end
end

-- The screens of a pipe and of its gate (`screens.luau` sets them).
pipes.screens = {} :: { [string]: (pipe: Pipe) -> () }

-- The parts of a pipe a click may hit: its gate, when the point the player looks at is
-- on the middle box, or else the pipe.
local function hits_gate(pipe: Pipe): boolean
	local cx, cy, cz = oxide.camera.position()
	local dx, dy, dz = oxide.camera.direction()
	if not cx or not dx then
		return true
	end
	local hit = oxide.world.raycast(cx :: number, cy :: number, cz :: number, dx :: number, dy :: number, dz :: number, 6)
	if not hit or hit.x ~= pipe.x or hit.y ~= pipe.y or hit.z ~= pipe.z then
		return true
	end
	local lx, ly, lz = hit.hit_x - pipe.x, hit.hit_y - pipe.y, hit.hit_z - pipe.z
	local low, high = MIN - GATE - 1e-3, MAX + GATE + 1e-3
	return lx >= low and lx <= high and ly >= low and ly <= high and lz >= low and lz <= high
end

-- BlockGenericPipe.onBlockActivated: a wire or a gate goes onto the pipe; sneaking with
-- nothing in hand takes them off; otherwise the gate's screen or the pipe's own opens.
local function used(pipe: Pipe, item: any)
	if item and item.id >= I.RED_PIPE_WIRE and item.id <= I.YELLOW_PIPE_WIRE then
		local c = item.id - I.RED_PIPE_WIRE
		if not pipe.wires[c] then
			pipe.wires[c] = true
			pipe.signal_dirty = true
			core.use_held(1, item)
			pipe.dirty = true
		end
		return
	end
	if item and (item.id == I.GATE or item.id == I.GATE_AUTARCHIC) then
		if not pipe.gate then
			pipe.gate = gates.make(math.clamp((item.damage or 0) + 1, 1, 7), item.id == I.GATE_AUTARCHIC)
			core.use_held(1, item)
			pipe.dirty = true
		end
		return
	end
	if not item and oxide.player.sneaking() == true then
		-- BlockGenericPipe.stripEquipment.
		if pipe.gate or pipe.wires[0] or pipe.wires[1] or pipe.wires[2] or pipe.wires[3] then
			local items = pipe.items
			pipe.items = {}
			drop_parts(pipe)
			pipe.items = items
			pipe.gate = nil
			pipe.wires = { [0] = false, false, false, false }
			pipe.signal = { [0] = 0, 0, 0, 0 }
			send_power(pipe)
			pipe.dirty = true
		end
		return
	end
	if item and core.is_wrench(item) then
		return
	end
	local own: ((Pipe) -> ())? = nil
	if pipe.transport == "items" then
		if pipe.kind == DIAMOND then
			own = pipes.screens.diamond
		elseif pipe.kind == EMERALD then
			own = pipes.screens.emerald
		elseif pipe.kind == EMZULI then
			own = pipes.screens.emzuli
		end
	end
	if pipe.gate and pipes.screens.gate and (own == nil or hits_gate(pipe)) then
		pipes.screens.gate(pipe)
	elseif own then
		(own :: (Pipe) -> ())(pipe)
	end
end

-- Pipe.updateEntity: the transport, then the gate.
local function tick(pipe: Pipe, time: number)
	if pipe.transport == "items" then
		move(pipe)
		if pipe.kind == OBSIDIAN then
			-- PipeItemsObsidian.onEntityCollidedWithBlock: what falls into it, for nothing.
			suck(pipe, 0)
			power.tick(pipe.handler)
		end
	elseif pipe.transport == "fluids" then
		fluidpipes.tick(pipe, fluid_net, time)
	else
		powerpipes.tick(pipe, power_net, time)
	end
	if is_iron(pipe) then
		-- PipeLogicIron.switchOnRedstone: each change of the power turns it.
		local now = (oxide.world.powered(pipe.x, pipe.y, pipe.z)) == true
		if now ~= pipe.powered then
			pipe.powered = now
			iron_switch(pipe)
			pipe.dirty = true
		end
	end
	if pipe.gate then
		local active, redstone_changed, signals_changed = gates.resolve(pipe, gate_net)
		actions_activated(pipe, active)
		if redstone_changed or signals_changed then
			pipe.dirty = true
			pipe.look = nil
		end
	elseif pipe.transport == "items" and pipe.kind == EMZULI and next(pipe.presets) then
		pipe.presets = {}
	end
	send_power(pipe)
	if pipe.wires[0] or pipe.wires[1] or pipe.wires[2] or pipe.wires[3] then
		local before = {}
		for c = 0, 3 do
			before[c] = (pipe.signal[c] or 0) > 0
		end
		gates.update_signals(pipe, gate_net)
		for c = 0, 3 do
			if before[c] ~= ((pipe.signal[c] or 0) > 0) then
				pipe.look = nil
			end
		end
	end
end

function pipes.start()
	power.register(function(x, y, z)
		local pipe = loaded[key(x, y, z)]
		if not pipe then
			return nil
		end
		if pipe.transport == "power" then
			return powerpipes.receptor(pipe)
		elseif pipe.transport == "fluids" then
			local receiver = fluidpipes.receptor(pipe)
			if receiver then
				receiver.machine = false
			end
			return receiver
		elseif is_wood(pipe) then
			-- PipeItemsWood's PowerHandler: 1 to 64.1 at once.
			return {
				min = 1,
				max = 64.1,
				pipe = true,
				machine = false,
				receive = function(energy: number): number
					return pipes.receive(pipe, energy)
				end,
				request = function(): number
					return 64.1 - pipe.energy
				end,
			}
		elseif pipe.kind == OBSIDIAN then
			return {
				min = pipe.handler.min,
				max = pipe.handler.max,
				pipe = true,
				machine = false,
				receive = function(energy: number, from_pipe: boolean?): number
					if energy < pipe.handler.min and not from_pipe then
						return 0
					end
					local used_now = math.min(energy, pipe.handler.max)
					pipe.handler.stored = math.min(pipe.handler.stored + used_now, pipe.handler.capacity)
					if pipe.handler.stored >= pipe.handler.activation then
						obsidian_work(pipe)
					end
					pipe.dirty = true
					return used_now
				end,
				request = function(): number
					return power.request(pipe.handler)
				end,
			}
		end
		return nil
	end)
	-- What liquids are given into a waterproof pipe by a machine beside it.
	liquids.register(function(x, y, z)
		local pipe = loaded[key(x, y, z)]
		if not pipe or pipe.transport ~= "fluids" then
			return nil
		end
		return {
			fill = function(liquid: string, amount: number, really: boolean, from: number?): number
				return fluidpipes.fill(pipe, from or fluidpipes.CENTER, liquid, amount, really, false)
			end,
			tanks = function(): { liquids.Tank }
				local list = {}
				for _, section in fluidpipes.sections(pipe) do
					table.insert(list, { liquid = section.liquid, amount = section.amount, capacity = fluidpipes.CAPACITY })
				end
				return list
			end,
			pipe = true,
		}
	end)
	oxide.events.on("tile_loaded", function(x, y, z, data, id, meta)
		if TRANSPORT[id] then
			local pipe = make(x, y, z, id, meta, data)
			loaded[key(x, y, z)] = pipe
		end
	end)
	oxide.events.on("tile_unloaded", function(x, y, z)
		loaded[key(x, y, z)] = nil
	end)
	oxide.events.on("tile_removed", function(x, y, z, data, id, meta)
		local pipe = loaded[key(x, y, z)]
		loaded[key(x, y, z)] = nil
		if not TRANSPORT[id] then
			return
		end
		-- BlockGenericPipe.breakBlock: what it held and what was on it come out.
		drop_parts(pipe or make(x, y, z, id, meta or 0, data))
	end)
	oxide.events.on("block_placed", function(x, y, z, id, meta)
		if not TRANSPORT[id] then
			return
		end
		local pipe = make(x, y, z, id, meta, nil)
		loaded[key(x, y, z)] = pipe
		if is_wood(pipe) then
			wood_source(pipe, false)
		elseif is_iron(pipe) then
			-- PipeLogicIron.onBlockPlaced: from up, round to a side it joins.
			pipe.facing = ids.UP
			iron_switch(pipe)
			pipe.powered = (oxide.world.powered(x, y, z)) == true
		end
		pipes.save(pipe)
		look(pipe)
	end)
	oxide.events.on("block_used", function(x, y, z, id, meta, face, item)
		if not TRANSPORT[id] then
			return
		end
		local pipe = loaded[key(x, y, z)]
		if pipe then
			used(pipe, item)
			if pipe.dirty then
				pipes.save(pipe)
			end
			look(pipe)
		end
	end)
	oxide.events.on("item_used", function(item, x, y, z)
		if not x or not core.is_wrench(item) then
			return
		end
		local pipe = loaded[key(x :: number, y :: number, z :: number)]
		if not pipe then
			return
		end
		local sneaking = oxide.player.sneaking() == true
		if is_wood(pipe) then
			wood_source(pipe, true)
		elseif pipe.transport == "power" and pipe.kind == powerpipes.IRON then
			powerpipes.switch_mode(pipe, sneaking)
		elseif is_iron(pipe) and not (pipe.kind == DAIZULI and sneaking) then
			iron_switch(pipe)
		elseif pipe.transport == "items" and (pipe.kind == DAIZULI or pipe.kind == LAPIS) then
			-- EnumColor.getNext, or getPrevious for a lapis pipe while sneaking.
			local step = if pipe.kind == LAPIS and sneaking then 15 else 1
			pipe.color = (pipe.color + step) % 16
			pipe.dirty = true
		end
		pipes.save(pipe)
		look(pipe)
	end)
	oxide.events.on("world_tick", function(time)
		for _, pipe in loaded do
			if next(pipe.joined) == nil then
				rejoin(pipe)
			end
			tick(pipe, time)
			-- Neighbours come and go: the pipe looks again now and then.
			if (time + pipe.x + pipe.z) % 10 == 0 then
				if is_wood(pipe) then
					wood_source(pipe, false)
				end
				if pipe.fluid then
					fluidpipes.neighbor_changed(pipe, fluid_net)
				end
				look(pipe)
			elseif pipe.look == nil then
				look(pipe)
			end
			if pipe.dirty then
				pipes.save(pipe)
			end
		end
	end)
	oxide.events.on("block_changed", function(x, y, z)
		-- A block beside a pipe changed: it may join it now, or no longer.
		for side = 0, 5 do
			local d = SIDES[side]
			local pipe = loaded[key(x + d[1], y + d[2], z + d[3])]
			if pipe then
				if is_wood(pipe) then
					wood_source(pipe, false)
				end
				look(pipe)
				if pipe.fluid then
					fluidpipes.neighbor_changed(pipe, fluid_net)
				end
			end
		end
	end)
end

return pipes
