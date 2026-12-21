--!strict
-- BuildCraft|Core: the gears and the wrench, as BuildCraftCore.java makes them.

local ids = require("ids")
local I, beta = ids.item, ids.beta

local core = {}

local function icon(name: string): number
	return oxide.assets.item_tile(`items/{name}.png`)
end

function core.add()
	oxide.items.add(I.WOODEN_GEAR, { name = "Wooden Gear", icon = icon("woodenGearItem") })
	oxide.items.add(I.STONE_GEAR, { name = "Stone Gear", icon = icon("stoneGearItem") })
	oxide.items.add(I.IRON_GEAR, { name = "Iron Gear", icon = icon("ironGearItem") })
	oxide.items.add(I.GOLDEN_GEAR, { name = "Gold Gear", icon = icon("goldGearItem") })
	oxide.items.add(I.DIAMOND_GEAR, { name = "Diamond Gear", icon = icon("diamondGearItem") })
	-- ItemWrench: one to a stack, held by its handle. What it does is the blocks' own: each
	-- of BuildCraft's that a wrench turns hears of it in `block_used`.
	oxide.items.add(I.WRENCH, { name = "Wrench", icon = icon("wrenchItem"), stack = 1, handheld = true })

	-- BuildCraftCore.loadRecipes.
	oxide.recipes.add({ output = I.WRENCH, shape = { "I I", " G ", " I " }, key = { I = beta.IRON, G = I.STONE_GEAR } })
	oxide.recipes.add({ output = I.WOODEN_GEAR, shape = { " S ", "S S", " S " }, key = { S = beta.STICK } })
	local steps = {
		{ I.STONE_GEAR, beta.COBBLESTONE, I.WOODEN_GEAR },
		{ I.IRON_GEAR, beta.IRON, I.STONE_GEAR },
		{ I.GOLDEN_GEAR, beta.GOLD, I.IRON_GEAR },
		{ I.DIAMOND_GEAR, beta.DIAMOND, I.GOLDEN_GEAR },
	}
	for _, step in steps do
		oxide.recipes.add({ output = step[1], shape = { " I ", "IGI", " I " }, key = { I = step[2], G = step[3] } })
	end
end

-- Whether a stack is BuildCraft's wrench (IToolWrench).
function core.is_wrench(item: any): boolean
	return item ~= nil and item.id == I.WRENCH
end

-- Takes `count` of what the player holds (the stack in the hotbar's chosen slot).
function core.use_held(count: number, item: any?)
	local slot = 35 + (oxide.inventory.selected() or 1)
	local held = item or oxide.inventory.held()
	if not held then
		return
	end
	local rest = held.count - count
	oxide.inventory.set(slot, if rest > 0 then { held.id, rest, held.damage } else nil)
end

return core
