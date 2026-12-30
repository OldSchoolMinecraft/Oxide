--!strict
-- FPS Counter: the frames drawn each second, in the top left corner.

-- How often the number changes, in seconds: the F3 screen's own pace.
local REFRESH = 0.5
local MARGIN = 2
local COLOR = 0xFFFFFF

local frames = 0
local elapsed = 0
local label: string? = nil

local mod = {}

function mod.init()
	-- Counted here and not in the HUD layer, which is called 250 times a second at most.
	oxide.events.on("frame", function(seconds)
		frames += 1
		elapsed += seconds
		if elapsed >= REFRESH then
			label = string.format("%.0f FPS", frames / elapsed)
			frames = 0
			elapsed = 0
		end
	end)

	oxide.ui.hud("fps", function(d)
		-- The F3 screen has the same corner, and the frame rate on its first line.
		if label and not oxide.client.debug_shown() then
			d:text(MARGIN, MARGIN, label, COLOR)
		end
	end)
end

return mod
