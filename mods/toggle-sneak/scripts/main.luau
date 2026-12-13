--!strict
-- ToggleSneak for Oxide, after Melanchrom's ToggleSneak 1.1.1 for Beta 1.7.3
-- (mod_ToggleSneak, a ModLoader mod).
--
-- The original had a key of its own that switched sneaking on and off. Here the sneak key
-- itself is the switch, whatever key the player has given it: press it and you sneak until
-- you press it again. There is nothing to bind.

-- SneakToggled. It starts off each time the client starts, as it did.
local toggled = false
-- The sneak key as it was a frame ago: a press is the frame it goes down.
local was_down = false

local mod = {}

function mod.init()
	-- A key already held when the mod starts is not a press.
	was_down = oxide.input.is_down("sneak")

	-- Every frame, not every tick: a quick tap can be over within a twentieth of a second.
	oxide.events.on("frame", function()
		-- The sneak key, by the player's own binding. The game lets go of it while a screen
		-- is open, so typing in chat neither toggles nor stands the player up: as in the
		-- original, an open screen leaves the player sneaking.
		local down = oxide.input.is_down("sneak")
		if down and not was_down then
			toggled = not toggled
		end
		was_down = down
		if toggled then
			oxide.player.set_sneaking(true)
		elseif down then
			-- The press that switched it off: stand up now, not when the key comes up.
			oxide.player.set_sneaking(false)
		else
			-- Off and the key up: the control is the game's again.
			oxide.player.set_sneaking(nil)
		end
	end)

	-- A new world starts standing.
	oxide.events.on("join", function()
		toggled = false
	end)
end

return mod
