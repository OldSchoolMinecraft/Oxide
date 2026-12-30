--!strict
-- The map's four keys. The game keeps them, and lists them on Options > Controls > Mod Keys
-- too; the map's own Minimap Controls page binds them in the same way.

local keys = {}

export type Key = { id: string, name: string, start: string }

keys.list = {
	{ id = "menu", name = "Minimap menu", start = "M" },
	{ id = "zoom", name = "Minimap zoom", start = "Z" },
	{ id = "large", name = "Large map", start = "X" },
	{ id = "waypoint", name = "Add waypoint", start = "C" },
} :: { Key }

-- A key's name as it is read: `LCONTROL` is "Lcontrol", and "None" is no key.
function keys.label(id: string): string
	local name = oxide.input.key(id) or "NONE"
	return string.sub(name, 1, 1) .. string.lower(string.sub(name, 2))
end

-- Gives an action a key; one of the map's own that has it already takes this one's.
function keys.set(id: string, name: string)
	local before = oxide.input.key(id)
	if before == name then
		return
	end
	local other = nil
	for _, key in keys.list do
		if key.id ~= id and oxide.input.key(key.id) == name then
			other = key.id
			oxide.input.set_key(key.id, nil)
		end
	end
	local taken, reason = oxide.input.set_key(id, name)
	if not taken then
		oxide.chat.print(tostring(reason))
	end
	if other then
		oxide.input.set_key(other, if taken then before else name)
	end
end

-- The keys the minimap that was built into the game had, where the player had changed them.
function keys.adopt(old: { [string]: string })
	if oxide.storage.get("keys-adopted") then
		return
	end
	oxide.storage.set("keys-adopted", true)
	local changed = {}
	for _, key in keys.list do
		local name = old[key.id]
		if name and name ~= key.start then
			table.insert(changed, { id = key.id, name = name })
		end
	end
	for _, change in changed do
		oxide.input.set_key(change.id, nil)
	end
	for _, change in changed do
		keys.set(change.id, change.name)
	end
end

return keys
