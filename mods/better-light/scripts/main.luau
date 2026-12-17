--!strict
-- BetterLight: light in colour, and lamps that glow.
--
-- Every block that gives light in Beta gets the colour of what burns in it. The game spreads
-- that colour through the world as far as the light goes (`oxide.blocks.glow`) and has the
-- lamps themselves shine, with a soft halo (`oxide.blocks.halo`).

-- Block.lightValue is above nothing for these and no others.
local LIGHTS: { [number]: number } = {
	[10] = 0xFF7B2E, -- Block.lavaMoving
	[11] = 0xFF7B2E, -- Block.lavaStill
	[39] = 0xE0C8A0, -- Block.mushroomBrown, a faint one
	[50] = 0xFFB765, -- Block.torchWood
	[51] = 0xFF9A40, -- Block.fire
	[62] = 0xFFA04C, -- Block.stoneOvenActive
	[74] = 0xFF4030, -- Block.oreRedstoneGlowing
	[76] = 0xFF3B26, -- Block.torchRedstoneActive
	[89] = 0xFFD68C, -- Block.lightStone
	[90] = 0xA45CFF, -- Block.portal
	[91] = 0xFFA63E, -- Block.pumpkinLantern
	[94] = 0xFF3B26, -- Block.redstoneRepeaterActive
	[95] = 0xFFE2B8, -- Block.lockedChest
}

-- The halo about what glows: how bright, from 0 to 4; how much of it lies far out, from 0 to
-- 1; and how much the sun, the moon, the stars and the sunset glow beside the lamps, from 0
-- to 4. `nil` in its place for coloured light without one.
local HALO = { strength = 1.2, spread = 0.65, sky = 1 }

local mod = {}

function mod.init()
	for id, color in LIGHTS do
		oxide.blocks.glow(id, color)
	end
	oxide.blocks.halo(HALO)
end

return mod
