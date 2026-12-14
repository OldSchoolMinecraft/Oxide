--!strict
-- NoFog: the land without its fog.
--
-- A port of NoFog for Beta 1.7.3, which replaced EntityRenderer (px.class) to change two
-- numbers in setupFog: the fog over the land began at the far plane times 0 instead of
-- 0.25, and was whole at the far plane times 1000 instead of 1. Everything else it left
-- as it was: the sky's fade into the horizon, the fog under water and in lava. The numbers
-- are the original's; the fog is drawn by the game, which `oxide.fog.set` tells of them.

local NEAR = 0
local FAR = 1000

local mod = {}

function mod.init()
	oxide.fog.set(NEAR, FAR)
end

return mod
