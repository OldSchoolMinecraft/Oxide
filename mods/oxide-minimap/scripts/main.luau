--!strict
-- Oxide's minimap. It was built into the client until this mod took its place, and goes on
-- from the options, keys and waypoints it left (`oxide.client.old_minimap`).

local access = require("access")
local keys = require("keys")
local map = require("map")
local screens = require("screens")
local settings = require("settings")
local waypoints = require("waypoints")

local now = settings.now
local health = 0
local bound = false

local function adoptKeys()
	local old = oxide.client.old_minimap()
	if bound and old then
		keys.adopt(old.keys)
	end
end

local function enter(midway: boolean?)
	local old = oxide.client.old_minimap()
	if old then
		settings.adopt(old.options)
	end
	adoptKeys()
	access.join(midway)
	waypoints.join(old and old.waypoints)
	map.forget()
	health = oxide.player.health() or 0
end

local function bindKeys()
	bound = true
	local actions = {
		menu = screens.openSettings,
		zoom = function()
			settings.change(settings.find("zoom"))
			map.showZoom()
		end,
		large = map.toggleLarge,
		waypoint = screens.openAdd,
	}
	for _, key in keys.list do
		oxide.input.bind({ id = key.id, name = key.name, default = key.start }, function()
			-- With the map off only its menu is left, to switch it on again.
			if not map.aside and (now.enabled or key.id == "menu") then
				actions[key.id]()
			end
		end)
	end
	adoptKeys()
end

-- Rei's Minimap is another map for the same corner, on the same keys: while it runs, both are
-- left to it.
local function look()
	local reis = false
	for _, other in oxide.mods.list() do
		reis = reis or other.id == "rei-minimap"
	end
	map.aside = reis
	if not reis and not bound then
		bindKeys()
	end
end

local mod = {}

function mod.init()
	settings.load()
	oxide.events.on("join", function()
		enter()
	end)
	oxide.events.on("leave", function()
		waypoints.leave()
		map.forget()
	end)
	oxide.events.on("chat", access.chat)
	oxide.events.on("tick", function()
		local left = oxide.player.health() or 0
		if health > 0 and left <= 0 and now.deathPoint and not map.aside then
			local x, y, z = oxide.player.position()
			if x and y and z then
				waypoints.death(math.floor(x), math.floor(y), math.floor(z), oxide.player.dimension() or 0)
			end
		end
		health = left
	end)
	oxide.ui.hud("minimap", map.draw)
	if oxide.client.in_world() then
		enter(true)
	end
	-- The mods that start after this one are running by the first turn.
	oxide.timer.after(0, look)
	oxide.timer.every(1, look)
end

return mod
