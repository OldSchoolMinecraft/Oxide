--!strict
-- Distant Lands: the land drawn far beyond the render distance.
--
-- The idea is Distant Horizons': past the chunks the game draws, the land goes on as
-- simplified terrain, coarser the farther off it is. None of that mod's code or files is
-- here. The land is built and drawn by the game, which `oxide.lod.set` tells how far and
-- how finely; this script only holds the two numbers.
--
-- Singleplayer only: the land the game has not yet loaded is worked out from the world's
-- seed, which is the player's own world's to use. On a server this mod does nothing.

-- How far the land is drawn, in blocks: from 128 to 4096. The game's own Far is 256.
local DISTANCE = 1024

-- How far each level of detail reaches beside the default, from 0.5 to 2. Higher is
-- sharper land for more work: 2 is four times the faces.
local DETAIL = 1

local mod = {}

function mod.init()
	oxide.lod.set({ distance = DISTANCE, detail = DETAIL })
end

return mod
