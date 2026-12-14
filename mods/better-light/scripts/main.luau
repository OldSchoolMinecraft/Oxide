--!strict
-- BetterLight: coloured light.
--
-- A port of mod_BetterLight ("ChessChickenPort-ModifedByGameHerobrine-0.11") for Beta 1.7.3,
-- which replaced RenderBlocks. Where a face's corner touches a block that gives light, the
-- corner takes the light's colour instead of its own shade, so a torch warms the blocks
-- around it and the glow fades out a block away. The colours are the original's
-- (DeMixined.inject$Minecraft$1); how a corner takes them (RenderBlocks.light_getColor) is
-- done by the game's mesher, which `oxide.blocks.light` tells of them.

local WARM = 0xFFD249
local RED = 0xFF0000

-- Block.fire, Block.torchWood, Block.lightStone, Block.lavaMoving, Block.lavaStill.
local warm = { 51, 50, 89, 10, 11 }
-- Block.torchRedstoneActive.
local REDSTONE_TORCH = 76

local mod = {}

function mod.init()
	for _, id in warm do
		oxide.blocks.light(id, WARM)
	end
	oxide.blocks.light(REDSTONE_TORCH, RED)
end

return mod
