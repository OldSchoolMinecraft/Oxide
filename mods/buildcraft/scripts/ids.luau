--!strict
-- The numbers BuildCraft's blocks and items have here. Items keep BuildCraft 4.2.2's own
-- (DefaultProps), shifted by 256 as Forge shifts them. Its blocks were numbered from 1500,
-- which Beta's world cannot hold: they are given free numbers below 256 instead, clear of the
-- Aether's (165 to 198).

local ids = {}

-- Forge's ItemStack number for an item made with `new Item(id)`.
local function item(number: number): number
	return number + 256
end

ids.block = {
	-- BlockGenericPipe: every item pipe, its kind the block's metadata.
	PIPE = 230,
	-- BlockEngine: metadata 0 the redstone engine, 1 the steam engine, 2 the combustion one.
	ENGINE = 231,
	-- BlockBuildcraftFluid: oil and fuel, each a flowing block and the still one after it, as
	-- Beta numbers its water and lava (`oxide.liquids.add`).
	OIL = 232,
	FUEL = 234,
	-- BuildCraft|Factory.
	TANK = 236,
	PUMP = 237,
	MINING_WELL = 238,
	-- BlockPlainPipe: the mining well's pipe, down to what it digs.
	PLAIN_PIPE = 239,
	REFINERY = 240,
	-- BlockGenericPipe again, for the waterproof (fluid) pipes and the kinesis (power) ones:
	-- one block each, the kind of pipe its metadata, as the item pipes have.
	FLUID_PIPE = 241,
	POWER_PIPE = 242,
	-- BuildCraft|Factory: the quarry and its frame, the automatic workbench, the hopper and
	-- the flood gate.
	QUARRY = 243,
	FRAME = 244,
	AUTO_WORKBENCH = 245,
	HOPPER = 246,
	FLOOD_GATE = 247,
	-- BuildCraft|Silicon: the laser and the assembly table, which make gates and wires.
	LASER = 248,
	ASSEMBLY_TABLE = 249,
}

ids.item = {
	WOODEN_GEAR = item(19100),
	STONE_GEAR = item(19101),
	IRON_GEAR = item(19102),
	GOLDEN_GEAR = item(19103),
	DIAMOND_GEAR = item(19104),
	WRENCH = item(19106),
	BUCKET_OIL = item(19107),
	BUCKET_FUEL = item(19110),

	PIPE_ITEMS_WOOD = item(19160),
	PIPE_ITEMS_COBBLESTONE = item(19161),
	PIPE_ITEMS_STONE = item(19162),
	PIPE_ITEMS_IRON = item(19163),
	PIPE_ITEMS_GOLD = item(19164),
	PIPE_ITEMS_DIAMOND = item(19165),
	PIPE_ITEMS_OBSIDIAN = item(19166),
	PIPE_ITEMS_LAPIS = item(19169),
	PIPE_ITEMS_DAIZULI = item(19170),
	PIPE_ITEMS_VOID = item(19220),
	PIPE_ITEMS_SANDSTONE = item(19222),
	PIPE_ITEMS_EMERALD = item(19167),
	PIPE_ITEMS_EMZULI = item(19171),
	PIPE_ITEMS_QUARTZ = item(19168),

	-- The waterproof pipes, and the sealant they are made with.
	PIPE_WATERPROOF = item(19109),
	PIPE_FLUIDS_WOOD = item(19180),
	PIPE_FLUIDS_COBBLESTONE = item(19181),
	PIPE_FLUIDS_STONE = item(19182),
	PIPE_FLUIDS_IRON = item(19183),
	PIPE_FLUIDS_GOLD = item(19184),
	PIPE_FLUIDS_VOID = item(19221),
	PIPE_FLUIDS_SANDSTONE = item(19223),
	PIPE_FLUIDS_EMERALD = item(19187),

	-- The kinesis pipes.
	PIPE_POWER_WOOD = item(19200),
	PIPE_POWER_COBBLESTONE = item(19201),
	PIPE_POWER_STONE = item(19202),
	PIPE_POWER_IRON = item(19203),
	PIPE_POWER_GOLD = item(19204),
	PIPE_POWER_DIAMOND = item(19205),
	PIPE_POWER_QUARTZ = item(19208),

	-- Gates (their kind the damage: 0 basic, 1 and 2 iron AND and OR, 3 and 4 golden, 5 and
	-- 6 diamond), autarchic gates, and the four pipe wires.
	GATE = item(19111),
	GATE_AUTARCHIC = item(19140),
	RED_PIPE_WIRE = item(19113),
	BLUE_PIPE_WIRE = item(19114),
	GREEN_PIPE_WIRE = item(19115),
	YELLOW_PIPE_WIRE = item(19116),
	-- BuildCraft|Silicon's chipsets, their kind the damage: 0 redstone, 1 iron, 2 golden,
	-- 3 diamond, 4 pulsating.
	REDSTONE_CHIPSET = item(19117),
}

-- Beta's blocks and items the recipes and machines use.
ids.beta = {
	STONE = 1,
	COBBLESTONE = 4,
	PLANKS = 5,
	GLASS = 20,
	SANDSTONE = 24,
	PISTON = 33,
	CHEST = 54,
	FURNACE = 61,
	FURNACE_LIT = 62,
	DISPENSER = 23,
	LAPIS_BLOCK = 22,
	OBSIDIAN = 49,
	REDSTONE_TORCH = 76,
	WATER_MOVING = 8,
	WATER = 9,
	LAVA_MOVING = 10,
	LAVA = 11,
	IRON_PICKAXE = 257,
	BUCKET = 325,
	WATER_BUCKET = 326,
	LAVA_BUCKET = 327,
	IRON = 265,
	GOLD = 266,
	DIAMOND = 264,
	STICK = 280,
	REDSTONE = 331,
	DYE = 351,
	WORKBENCH = 58,
	GLOWSTONE = 89,
	GLOWSTONE_DUST = 348,
}

-- ForgeDirection: a face's number, as `block_used` and `block_placed` give them, and the
-- way it goes. Their opposites are the number xor 1.
ids.DOWN, ids.UP, ids.NORTH, ids.SOUTH, ids.WEST, ids.EAST = 0, 1, 2, 3, 4, 5
ids.SIDES = {
	[0] = { 0, -1, 0 },
	[1] = { 0, 1, 0 },
	[2] = { 0, 0, -1 },
	[3] = { 0, 0, 1 },
	[4] = { -1, 0, 0 },
	[5] = { 1, 0, 0 },
}

function ids.opposite(side: number): number
	return bit32.bxor(side, 1)
end

-- The place a block's position and the key the mod keeps its machines by.
function ids.key(x: number, y: number, z: number): string
	return `{x},{y},{z}`
end

return ids
