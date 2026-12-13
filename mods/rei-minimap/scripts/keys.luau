-- KeyInput: the mod's ten keys, with the original's names, order and defaults. Oxide keeps
-- each key and lets the player change it; this reads them every frame, as KeyInput.update
-- did, so that a press, a hold and a release can be told apart.

local util = require("util")

local keys = {}

local function key(id: string, name: string, default: string?)
	return {
		id = id,
		-- The enum's name: the key config screen measures its labels by it.
		name = name,
		label = util.capitalize(name),
		default = default,
		keyDown = false,
		oldKeyDown = false,
	}
end

keys.MENU_KEY = key("menu-key", "MENU_KEY", "M")
keys.TOGGLE_ENABLE = key("toggle-enable", "TOGGLE_ENABLE")
keys.TOGGLE_ZOOM = key("toggle-zoom", "TOGGLE_ZOOM", "Z")
keys.TOGGLE_LARGE_MAP = key("toggle-large-map", "TOGGLE_LARGE_MAP", "X")
keys.TOGGLE_WAYPOINTS = key("toggle-waypoints", "TOGGLE_WAYPOINTS")
keys.TOGGLE_CAVE_MAP = key("toggle-cave-map", "TOGGLE_CAVE_MAP")
keys.TOGGLE_ENTITIES_RADAR = key("toggle-entities-radar", "TOGGLE_ENTITIES_RADAR")
keys.SET_WAYPOINT = key("set-waypoint", "SET_WAYPOINT", "C")
keys.ZOOM_IN = key("zoom-in", "ZOOM_IN")
keys.ZOOM_OUT = key("zoom-out", "ZOOM_OUT")

-- KeyInput.values().
keys.list = {
	keys.MENU_KEY,
	keys.TOGGLE_ENABLE,
	keys.TOGGLE_ZOOM,
	keys.TOGGLE_LARGE_MAP,
	keys.TOGGLE_WAYPOINTS,
	keys.TOGGLE_CAVE_MAP,
	keys.TOGGLE_ENTITIES_RADAR,
	keys.SET_WAYPOINT,
	keys.ZOOM_IN,
	keys.ZOOM_OUT,
}

local function nothing() end

function keys.register()
	for _, input in keys.list do
		oxide.input.bind({ id = input.id, name = input.label, default = input.default }, nothing)
	end
end

-- KeyInput.update.
function keys.update()
	for _, input in keys.list do
		input.oldKeyDown = input.keyDown
		input.keyDown = oxide.input.is_down(input.id)
	end
end

function keys.isKeyDown(input): boolean
	return input.keyDown
end

function keys.isKeyPush(input): boolean
	return input.keyDown and not input.oldKeyDown
end

function keys.isKeyPushUp(input): boolean
	return not input.keyDown and input.oldKeyDown
end

-- The key's name as Beta's keyboard has it (`M`, `LCONTROL`), or nil for none.
function keys.getKey(input): string?
	return oxide.input.key(input.id)
end

-- KeyInput.getKeyName: "None" for no key.
function keys.getKeyName(input): string
	return util.capitalize(oxide.input.key(input.id) or "NONE")
end

function keys.isDefault(input): boolean
	return oxide.input.key(input.id) == input.default
end

local function report(reason: string?)
	if reason then
		oxide.chat.print("\u{00A7}E[Rei's Minimap] " .. reason .. ".")
	end
end

-- KeyInput.setKey: Escape means no key; the menu key cannot be left without one; and a key
-- another of these has is swapped with it.
function keys.setKey(input, name: string?)
	if name == "ESCAPE" then
		name = nil
	end
	if name == nil and input == keys.MENU_KEY then
		return
	end
	local old = oxide.input.key(input.id)
	if name ~= nil then
		for _, other in keys.list do
			if other ~= input and oxide.input.key(other.id) == name then
				if other == keys.MENU_KEY and old == nil then
					return
				end
				-- The other key is let go first, so that neither is refused as taken.
				oxide.input.set_key(other.id, nil)
				local ok, reason = oxide.input.set_key(input.id, name)
				if not ok then
					report(reason)
					oxide.input.set_key(other.id, name)
					return
				end
				oxide.input.set_key(other.id, old)
				other.keyDown, other.oldKeyDown = false, false
				input.keyDown, input.oldKeyDown = false, false
				return
			end
		end
	end
	local ok, reason = oxide.input.set_key(input.id, name)
	if not ok then
		report(reason)
		return
	end
	input.keyDown, input.oldKeyDown = false, false
end

-- The Default button: every key as the original had it.
function keys.setDefaults()
	for _, input in keys.list do
		oxide.input.set_key(input.id, nil)
	end
	for _, input in keys.list do
		if input.default then
			local _, reason = oxide.input.set_key(input.id, input.default)
			report(reason)
		end
	end
end

return keys
