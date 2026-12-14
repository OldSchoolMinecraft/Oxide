--!strict
-- BetterWeather: clouds with depth, and rain that falls only under the clouds that bring it.
--
-- A port of mod_BetterWeather 0.1.0-mlport-1 for Beta 1.7.3, itself a port to ModLoader of
-- paulevs' StationAPI mod. The weather is read from the mod's own maps (assets/textures),
-- which are the original's, by the original's arithmetic; the game does that reading and
-- the drawing natively (`oxide.weather.set`), because a script could not fill thousands of
-- cloud cells a frame. What is left for the script is what the original's config and its
-- sound code did.

-- The original's config/better_weather.cfg, with its defaults. Change them here.
local CONFIG = {
	-- Use the game's own cloud map as the base of the clouds: flat ones, as vanilla's.
	useVanillaClouds = false,
	-- How fast the clouds drift, in 32-block chunks a tick.
	cloudsSpeed = 0.001,
	-- Rain over the whole world.
	eternalRain = false,
	-- Larger and more common rain fronts.
	frequentRain = false,
}

local mod = {}

function mod.init()
	-- A cloud cell's picture, and the six frames of the ring a raindrop makes on water.
	local cloud = oxide.assets.tile("textures/cloud.png")
	local circles: { number } = {}
	for frame = 0, 5 do
		circles[frame + 1] = oxide.assets.tile("textures/water_circles.png", {
			x = 0,
			y = frame * 16,
			width = 16,
			height = 16,
		})
	end

	oxide.weather.set({
		main_shape = "textures/main_shape.png",
		large_details = "textures/large_details.png",
		variation = "textures/variation.png",
		fronts = "textures/rain_fronts.png",
		rain_density = "textures/rain_density.png",
		vanilla_clouds = if CONFIG.useVanillaClouds then "textures/vanilla_clouds.png" else nil,
		cloud = cloud,
		circles = circles,
		clouds_speed = CONFIG.cloudsSpeed,
		eternal_rain = CONFIG.eternalRain,
		frequent_rain = CONFIG.frequentRain,
	})

	-- WeatherSounds.updateSound: the rain is heard as loud as there is rain about, at half
	-- the sound volume at most, and dull and low under a roof.
	local rain = oxide.audio.loop("sounds/rain.ogg")
	oxide.events.on("tick", function()
		local density, roof = oxide.weather.here()
		if density and density > 0 then
			rain:set(density * 0.5, if roof then 0.25 else 1)
		else
			rain:set(0)
		end
	end)
	oxide.events.on("leave", function()
		rain:set(0)
	end)
end

return mod
