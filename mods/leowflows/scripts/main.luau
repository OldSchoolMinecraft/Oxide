--!strict
-- LeowFlows: Creative flight in any game mode, and sprinting.
--
-- Press jump twice quickly to fly: jump rises, sneak sinks, and landing or two more presses
-- end it. To sprint, tap forward twice and keep holding it, or hold the sprint key (left Alt
-- until you change it on the Controls screen). Sprinting in the air flies twice as fast.
--
-- The flight and the sprinting are the game's own, asked for through the mod API: any mod
-- can ask for the same. On a server it is the server that decides whether you may fly.

-- The second tap must follow the first this soon: release 1.6.4's seven ticks.
local TAP = 0.35
-- The view widens a little while running, as it does there.
local WIDER = 1.15

local mod = {}

local running = false -- sprinting by two taps, for as long as forward is held
local was_forward = false
local last_tap = -math.huge
local was_sprinting = false

-- What the player may do, which is only said again when sprinting starts or stops.
local function tell(sprinting: boolean)
	oxide.player.set_movement({ fly = true, fly_speed = if sprinting then 2 else 1 })
	oxide.camera.set({ fov = if sprinting then WIDER else 1, smooth = true })
end

function mod.init()
	oxide.input.bind({ id = "sprint", name = "Sprint", default = "LMENU" }, function() end)
	tell(false)

	-- Every frame, not every tick: a tap can be over within a twentieth of a second.
	oxide.events.on("frame", function()
		local forward = oxide.input.is_down("forward")
		if forward and not was_forward then
			local now = oxide.timer.now()
			running = now - last_tap <= TAP
			last_tap = now
		elseif not forward then
			running = false
		end
		was_forward = forward
		oxide.player.set_sprinting(running or oxide.input.is_down("sprint"))

		-- The game says whether the player really sprints: not into a wall, nor sneaking.
		local sprinting = oxide.player.sprinting() == true
		if sprinting ~= was_sprinting then
			was_sprinting = sprinting
			tell(sprinting)
		end
	end)
end

return mod
