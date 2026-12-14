--!strict
-- Distant Lands: the land drawn far beyond the render distance.
--
-- The idea is Distant Horizons': past the chunks the game draws, the land goes on as
-- simplified terrain, coarser the farther off it is. None of that mod's code or files is
-- here. The land is built and drawn by the game, which `oxide.lod.set` tells how far and
-- how finely; this script only holds the two numbers.
--
-- Singleplayer only: the land the game has not yet loaded is generated from the world's
-- seed in the background, which is the player's own world's to do. On a server this mod
-- does nothing.

-- How far the land is drawn, in blocks: from 128 to 4096. The game's own Far is 256.
local DISTANCE = 1024

-- How far each level of detail reaches beside the default, from 0.25 to 2. At 1 the land
-- is drawn block by block out to 512 blocks and in cells of two blocks out to 1024, which
-- on a 1080p screen is as fine as can be told. Lower it on a weaker computer: 0.5 halves
-- each reach, for a quarter of the faces.
local DETAIL = 1

local mod = {}

function mod.init()
	oxide.lod.set({ distance = DISTANCE, detail = DETAIL })
end

return mod
