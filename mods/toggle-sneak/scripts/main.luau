--!strict
-- ToggleSneak for Oxide: a port of Melanchrom's ToggleSneak 1.1.1 for Beta 1.7.3
-- (mod_ToggleSneak, a ModLoader mod). It does what that mod did, through Oxide's mod API:
--
--   ModLoader.RegisterKey(this, ToggleSneak, false)  ->  oxide.input.bind
--   KeyboardEvent                                    ->  the binding's callback
--   ModLoader.SetInGameHook / OnTickInGame           ->  the "tick" event
--   Keyboard.isKeyDown(keyBindSneak.keyCode)         ->  oxide.input.is_down("sneak")
--   movementInput.checkKeyForMovementInput(sneak, f) ->  oxide.player.set_sneaking

-- SneakToggled. It starts off each time the client starts, as it did.
local toggled = false

local mod = {}

function mod.init()
	-- The original's key was LCONTROL, which is Oxide's Zoom, so this one starts on G.
	-- The player can give it any key: /mods bind toggle-sneak toggle <key>
	oxide.input.bind({ id = "toggle", name = "Toggle Sneak", default = "G" }, function()
		-- KeyboardEvent only acted with no screen open (the fix of 1.1.1). The game calls
		-- a binding only while the player has control of it, which is the same rule.
		toggled = not toggled
	end)

	oxide.events.on("tick", function()
		-- The sneak key, which the game lets go of while a screen is open.
		local key = oxide.input.is_down("sneak")
		if toggled then
			-- SneakKey ^ SneakToggled: toggled on, the key works the other way round, and
			-- an open screen leaves the player sneaking.
			oxide.player.set_sneaking(not key)
		else
			-- Toggled off, sneaking is the key's alone: the control goes back to the game.
			oxide.player.set_sneaking(nil)
		end
	end)
end

return mod
