--!strict
-- Distant Lands: the land drawn far beyond the render distance.
--
-- The idea is Distant Horizons': past the chunks the game draws, the land goes on as
-- simplified terrain, coarser the farther off it is. None of that mod's code or files is
-- here. The land is built and drawn by the game, which `oxide.lod.set` tells how far and
-- how finely; this script holds the numbers and says how far along the building is.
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

-- Whether to say in the corner of the screen how far along the land is, while it is being
-- drawn and generated. Nothing is shown once it is done.
local SHOW_PROGRESS = true

-- The most squares of chunks there have been left to generate since the land was last
-- whole: what the share done is counted against.
local most = 0

local function progress(d: Canvas)
	local built, wanted, left = oxide.lod.progress()
	if wanted == 0 or (left == 0 and built >= wanted) then
		most = 0
		return
	end
	most = math.max(most, left)
	local text
	if built < wanted then
		text = string.format("Distant Lands: drawing %d%%", math.floor(built / wanted * 100))
	else
		text = string.format("Distant Lands: generating %d%%", math.floor((1 - left / most) * 100))
	end
	-- Top middle: clear of the minimap, the debug screen's text and the chat.
	local width = oxide.client.gui_size()
	d:text((width - d:measure(text)) / 2, 2, text, 0xE0E0E0)
end

local mod = {}

function mod.init()
	oxide.lod.set({ distance = DISTANCE, detail = DETAIL })
	if SHOW_PROGRESS then
		oxide.ui.hud("progress", progress)
	end
end

return mod
