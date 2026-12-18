--!strict
-- Better Night Sky: the real stars in the game's sky, and what moves among them.
--
-- The game's 1500 scattered squares give way to the five thousand stars a naked eye can
-- see, each where it is and in its own colour, so the constellations are the real ones
-- (a key draws their lines). The sun's path changes with the seasons of a year, the moon
-- goes through its phases a month long, five planets and four asteroids wander along the
-- sun's path, and now and then something happens: a shooting star, a meteor shower on its
-- night of the year, a comet, an eclipse of the sun or the moon. Or a visitor.
--
-- The script works out where everything is; the game draws it (`oxide.sky`). The light of
-- day is the game's own and is not touched: the sun this mod draws rises and sets when the
-- game's does, only somewhere else along the horizon.

local astro = require("astro")
local events = require("events")
local visitor = require("visitor")

-- Change these to taste.
local CONFIG = {
	-- How far north the sky is seen from, in degrees: the height of the pole star. At 0
	-- the sun passes overhead as the game's does; farther north it keeps to the south, the
	-- more so in winter. Below 0 is the southern sky.
	latitude = 30,
	-- The year, in the game's days: the seasons, and the stars of each. The world begins
	-- at the spring equinox.
	yearDays = 96,
	-- The sun rides high in summer and low in winter. Off, it keeps to the equator.
	seasons = true,
	-- From full moon to full moon, in days. The first night's moon is full.
	monthDays = 8,

	-- The stars' brightness beside the default, and how much they twinkle, from 0 to 1.
	starBrightness = 1,
	twinkle = 0.35,
	-- The faint band of the Milky Way.
	milkyWay = true,
	-- How many degrees across the smallest star is: the game's own are from 0.3 to 0.6.
	-- Stars are plain squares, as the game's are; the bright ones are larger.
	starSize = 0.28,
	-- Planets and asteroids.
	planets = true,

	-- Shooting stars: 1 is one every quarter of a minute or so, 0 none.
	meteors = 1,
	-- The meteor showers of the year.
	showers = true,
	-- The chance that a comet comes in any five weeks or so, from 0 to 1.
	comets = 0.55,
	-- The chance of an eclipse of the sun in a month, and of the moon.
	solarEclipses = 0.14,
	lunarEclipses = 0.2,
	-- The chance on any night of an asteroid passing close.
	flybys = 0.12,
	-- The chance on any night of a visitor.
	visitors = 0.03,

	-- A line of chat when something is worth looking up for.
	announce = true,
	-- The sizes of the sun and the moon beside the game's own.
	sunSize = 1,
	moonSize = 1,
}

-- The game's sun is 33 degrees across and its moon 23; in each picture the body itself
-- fills a quarter of that.
local SUN, MOON, BODY = 33.4, 22.6, 0.25

-- A star's colour from its colour index B-V: blue-white through yellow to orange-red.
local TINTS = {
	{ -0.4, 0.62, 0.72, 1.0 },
	{ 0.0, 0.82, 0.88, 1.0 },
	{ 0.4, 1.0, 0.98, 0.94 },
	{ 0.8, 1.0, 0.92, 0.76 },
	{ 1.4, 1.0, 0.76, 0.52 },
	{ 2.0, 1.0, 0.62, 0.42 },
}

local function tint(bv: number, light: number): number
	local low, high = TINTS[1], TINTS[#TINTS]
	for index = 1, #TINTS - 1 do
		if bv <= TINTS[index + 1][1] then
			low, high = TINTS[index], TINTS[index + 1]
			break
		end
		low = TINTS[index + 1]
	end
	local t = math.clamp((bv - low[1]) / math.max(high[1] - low[1], 1e-6), 0, 1)
	local function channel(i: number): number
		return math.floor(math.clamp((low[i] + (high[i] - low[i]) * t) * light, 0, 1) * 255 + 0.5)
	end
	return channel(2) * 65536 + channel(3) * 256 + channel(4)
end

-- The stars as `oxide.sky.set` takes them: the catalogue's, sized and lit by magnitude;
-- and the Milky Way, as stars too faint to tell apart and the haze they make together.
local function stars(): ({ number }, { number })
	local catalogue = require("data/stars") :: { number }
	local out = table.create(#catalogue + 1200 * 4)
	local haze = {}
	local count = 0
	for index = 1, #catalogue, 4 do
		local magnitude = catalogue[index + 2]
		-- A square's area is its light: each magnitude brighter is a square three times
		-- the area. No square is smaller than the smallest, which a screen could not
		-- show; a star too faint for that is the smallest square, dimmed instead.
		local wanted = 2.35 * CONFIG.starSize * 3 ^ (-magnitude / 2)
		local size = math.max(wanted, CONFIG.starSize)
		local light = math.clamp(wanted / size, 0.12, 1) ^ 0.6
		out[count + 1] = catalogue[index]
		out[count + 2] = catalogue[index + 1]
		out[count + 3] = size
		-- A flat square of full colour is garish: the colours are paled a little.
		out[count + 4] = tint(catalogue[index + 3] * 0.8 + 0.1, light)
		count += 4
	end
	if CONFIG.milkyWay then
		-- The galaxy's own frame: its pole, and its centre in Sagittarius.
		local pole = astro.vector(192.86, 27.13)
		local centre = astro.vector(266.4, -28.94)
		local across = {
			x = pole.y * centre.z - pole.z * centre.y,
			y = pole.z * centre.x - pole.x * centre.z,
			z = pole.x * centre.y - pole.y * centre.x,
		}
		for index = 1, 1800 do
			local a, b, c = events.hash(index, 1, 900), events.hash(index, 2, 900), events.hash(index, 3, 900)
			-- More of them toward the centre, and a broader band there.
			local along = (a - 0.5) * 360
			if b < 0.4 then
				along *= 0.35
			end
			local bulge = 1 + 1.2 * math.exp(-(along / 40) ^ 2)
			-- The sum of three rolls is near enough a bell.
			local spread = (c + events.hash(index, 4, 900) + events.hash(index, 5, 900) - 1.5) * 9 * bulge
			local l, s = math.rad(along), math.rad(spread)
			local ra, dec = astro.angles({
				x = math.cos(s) * (math.cos(l) * centre.x + math.sin(l) * across.x) + math.sin(s) * pole.x,
				y = math.cos(s) * (math.cos(l) * centre.y + math.sin(l) * across.y) + math.sin(s) * pole.y,
				z = math.cos(s) * (math.cos(l) * centre.z + math.sin(l) * across.z) + math.sin(s) * pole.z,
			})
			if index <= 1200 then
				out[count + 1] = ra
				out[count + 2] = dec
				out[count + 3] = CONFIG.starSize
				out[count + 4] = tint(0.3 + 0.5 * a, 0.07 + 0.07 * c)
				count += 4
			else
				-- Broad, very faint squares: six hundred of them overlap into a band,
				-- brighter and knottier toward the centre.
				table.insert(haze, ra)
				table.insert(haze, dec)
				table.insert(haze, 4 + 6 * b)
				table.insert(haze, tint(0.2 + 0.5 * a, (0.012 + 0.014 * c) * (0.6 + 0.4 * bulge)))
			end
		end
	end
	return out, haze
end

-- Things said once: a line of chat for each event, the first time it is seen.
local said: { [string]: boolean } = {}
local function announce(key: string, text: string)
	if CONFIG.announce and not said[key] then
		said[key] = true
		oxide.chat.print("§9[Night Sky]§f " .. text)
	end
end

local showLines = false
-- How strongly the constellations' lines are drawn now: it eases toward on or off.
local lineLight = 0
local seed = 0

-- The planets and asteroids, as points of steady light along the sun's path.
local function planets(out: { events.Sprite }, context: events.Context)
	local function draw(body: astro.Body, glow: boolean)
		local longitude, latitude, distance, fromSun = astro.seen(body, context.time, context.yearDays, context.sun.longitude)
		local ra, dec = astro.fromEcliptic(longitude, latitude, context.tilt)
		-- Nearer is brighter; and a planet close to the sun shows in the twilight only if
		-- it is a bright one.
		local near = math.clamp(1.6 / (0.6 + distance / math.max(body.orbit, 1)), 0.6, 1.5)
		local light = body.light * near
		local shows = math.clamp(context.dark * (1 + 3 * body.light), 0, 1) * astro.smooth(4, 14, fromSun)
		if shows <= 0.01 then
			return
		end
		if glow then
			out[#out + 1] = { ra = ra, dec = dec, texture = "glow", size = body.size * 3.2, color = body.color, alpha = 0.3 * light * shows }
		end
		out[#out + 1] = {
			ra = ra,
			dec = dec,
			texture = "square",
			size = body.size * (0.8 + 0.2 * near),
			color = body.color,
			alpha = math.min(1.3, light * 1.4) * shows,
		}
		if body.name == "Saturn" then
			-- Its rings, as far as a point of light can have them.
			local toRa, toDec = astro.fromEcliptic(longitude + 10, latitude + 4, context.tilt)
			out[#out + 1] = {
				ra = ra,
				dec = dec,
				texture = "glow",
				width = body.size * 3.4,
				height = body.size * 0.9,
				toward = { ra = toRa, dec = toDec },
				color = 0xD8C090,
				alpha = 0.55 * shows,
			}
		elseif body.name == "Jupiter" then
			-- Io, Europa, Ganymede and Callisto, strung out along its equator and never
			-- twice in the same places.
			local days = context.day * 365.25 / context.yearDays
			for moon, orbit in { { 0.9, 1.769 }, { 1.4, 3.551 }, { 2.2, 7.155 }, { 3.6, 16.689 } } do
				local off = orbit[1] * math.sin(days / orbit[2] * 2 * math.pi + moon * 1.7)
				local moonRa, moonDec = astro.fromEcliptic(longitude + off, latitude, context.tilt)
				out[#out + 1] = { ra = moonRa, dec = moonDec, texture = "square", size = 0.24, color = 0xE8E0D0, alpha = 0.55 * shows }
			end
		end
	end
	for _, body in astro.planets do
		draw(body, true)
	end
	for _, body in astro.asteroids do
		draw(body, false)
	end
end

-- The whole sky for the frame being drawn.
local function sky(time: number, seconds: number): { [string]: any }
	local tilt = if CONFIG.seasons then 23.44 else 0
	local sun = astro.sun(time, CONFIG.yearDays, tilt, CONFIG.latitude)
	local context: events.Context = {
		time = time,
		day = time / 24000,
		seed = seed,
		sun = sun,
		tilt = tilt,
		latitude = CONFIG.latitude,
		yearDays = CONFIG.yearDays,
		monthDays = CONFIG.monthDays,
		dark = sun.night,
	}
	local sprites: { events.Sprite } = {}
	local darkness, starLight = 0, sun.night

	local eclipse = events.eclipse(context, CONFIG.solarEclipses, CONFIG.lunarEclipses)
	local moon = events.moon(context, eclipse)
	local sunAt, moonAt = astro.vector(sun.ra, sun.dec), astro.vector(moon.ra, moon.dec)
	local sunBody, moonBody = SUN * BODY * CONFIG.sunSize, MOON * BODY * CONFIG.moonSize

	-- The sun, with the moon's bite out of it when the moon comes before it. The moon that
	-- covers it is drawn a little larger than the sun's body, so that an eclipse is total.
	local sunSprite: events.Sprite = { ra = sun.ra, dec = sun.dec, texture = "sun", size = SUN * CONFIG.sunSize }
	if eclipse and eclipse.solar then
		local cover = sunBody * 1.15
		local apart = astro.separation(sunAt, moonAt)
		local covered = math.clamp(((sunBody + cover) / 2 - apart) / sunBody, 0, 1)
		if covered > 0 then
			sunSprite.mask = { ra = moon.ra, dec = moon.dec, size = cover }
			darkness = 0.85 * astro.smooth(0.5, 1, covered)
			starLight = math.max(starLight, 0.9 * astro.smooth(0.88, 1, covered))
			-- The corona, which only totality shows, round the black moon.
			local corona = astro.smooth(0.93, 1, covered)
			if corona > 0 then
				sprites[#sprites + 1] = {
					ra = sun.ra,
					dec = sun.dec,
					texture = "glow",
					size = sunBody * 4.5,
					color = 0xE8F0FF,
					alpha = 0.7 * corona,
					mask = sunSprite.mask,
				}
			end
			announce("solar" .. eclipse.at, if covered >= 1 then "The sun has gone out." else "The moon is crossing the sun.")
			if covered >= 1 then
				announce("total" .. eclipse.at, "Totality. Look up.")
			end
		end
	end
	sprites[#sprites + 1] = sunSprite

	-- The moon, lit from the sun's side: its sprite's right-hand side is the west, where
	-- the sun is while it waxes. The dark side shows a little by night, as the earth
	-- lights it, and not at all against the day's sky.
	local waxing = moon.elongation <= 180
	local moonSprite: events.Sprite = {
		ra = moon.ra,
		dec = moon.dec,
		texture = "moon",
		size = MOON * CONFIG.moonSize,
		phase = if waxing then moon.lit else 2 - moon.lit,
		body = BODY,
		dark = 0.07 * sun.night,
	}
	if eclipse and not eclipse.solar then
		-- The earth's shadow, opposite the sun: the moon goes copper red inside it.
		local shadowRa, shadowDec = astro.wrap(sun.ra + 180), -sun.dec
		local shadow = moonBody * 2.4
		local apart = astro.separation(astro.vector(shadowRa, shadowDec), moonAt)
		local inside = math.clamp(((shadow + moonBody) / 2 - apart) / moonBody, 0, 1)
		if inside > 0 then
			moonSprite.mask = { ra = shadowRa, dec = shadowDec, size = shadow, round = true }
			moonSprite.alpha = 1 - 0.25 * inside
			sprites[#sprites + 1] = {
				ra = moon.ra,
				dec = moon.dec,
				texture = "moon",
				size = MOON * CONFIG.moonSize,
				color = 0xD0482A,
				alpha = 0.6 * inside,
			}
			announce("lunar" .. eclipse.at, if inside >= 1 then "The moon has turned red." else "The earth's shadow is crossing the moon.")
		end
	end
	sprites[#sprites + 1] = moonSprite
	-- A bright moon washes the faint lights out a little.
	context.dark = starLight * (1 - 0.25 * moon.lit * astro.smooth(-0.1, 0.2, astro.toHorizon(moon.ra, moon.dec, CONFIG.latitude, sun.sidereal).y))

	if CONFIG.planets then
		planets(sprites, context)
	end
	local shower, strength = events.meteors(sprites, context, CONFIG.meteors, CONFIG.showers)
	if shower and strength > 0.5 and sun.night > 0.5 then
		local year = math.floor(context.day / CONFIG.yearDays)
		announce(shower.name .. year, if strength > 2 then `A storm of meteors: the {shower.name}.` else `The {shower.name} are falling tonight.`)
	end
	local comet = events.comet(sprites, context, CONFIG.comets)
	if comet and comet.light > 0.3 and sun.night > 0.5 then
		announce("comet" .. math.floor(comet.started), "There is a comet in the sky.")
	end
	events.flyby(sprites, context, CONFIG.flybys)

	-- The glow of sunrise and sunset, turned to where this sun comes up and goes down.
	local sunPlace = astro.toHorizon(sun.ra, sun.dec, CONFIG.latitude, sun.sidereal)
	local glow = if sun.angle < 0 then math.atan2(sunPlace.x, -sunPlace.z) else math.atan2(-sunPlace.x, sunPlace.z)

	lineLight += ((if showLines then 1 else 0) - lineLight) * math.min(1, seconds * 4)
	return {
		latitude = CONFIG.latitude,
		sidereal = sun.sidereal,
		stars = math.clamp(context.dark * CONFIG.starBrightness, 0, 1),
		twinkle = CONFIG.twinkle,
		lines = 0.5 * lineLight * math.max(starLight, 0.15),
		line_color = 0x5C82D8,
		sun = false,
		moon = false,
		darkness = darkness,
		glow = math.deg(glow),
		sprites = sprites,
	}
end

local mod = {}

function mod.init()
	local fixed, haze = stars()
	oxide.sky.set({
		stars = fixed,
		haze = haze,
		lines = require("data/lines") :: { number },
	})

	-- The visitor: the saucer and the cow, drawn among the blocks for this player alone.
	visitor.load()
	oxide.render.world("visitor", visitor.draw)
	oxide.events.on("tick", function()
		visitor.tick(seed, CONFIG.visitors)
	end)
	-- Calls one down now: `/visitor` or `/ufo` in chat, or a key the player gives it.
	-- Another mod may call one with `oxide.mods.call("better-night-sky", "visitor")`.
	local function called()
		if visitor.summon(seed, true) then
			oxide.chat.print("§9[Night Sky]§f Something is coming. Look up.")
		else
			oxide.chat.print("§9[Night Sky]§f Nothing comes down here: only in the overworld.")
		end
	end
	oxide.commands.add("visitor", called, "Calls the visitor down near you now")
	oxide.commands.add("ufo", called, "The same as /visitor")
	oxide.input.bind({ id = "visitor", name = "Summon a visitor" }, called)
	oxide.mods.export("visitor", function(): boolean
		return visitor.summon(seed)
	end)
	-- How many visits found a place and how many found none, whether one is on now, and
	-- where it came down and when: x, y, z and the world's time.
	oxide.mods.export("visits", function()
		local found, missed, on = visitor.tally()
		local spot = visitor.spot()
		if spot then
			return found, missed, on, spot.x, spot.y, spot.z, spot.at
		end
		return found, missed, on
	end)

	showLines = oxide.storage.get("lines") == true
	oxide.input.bind({ id = "lines", name = "Constellation lines", default = "L" }, function()
		showLines = not showLines
		oxide.storage.set("lines", showLines)
	end)

	oxide.events.on("join", function()
		-- Each world has a sky of its own, and everyone in it the same one. A visit begun
		-- in this world goes on if the player comes back to it while it lasts.
		local before = seed
		seed = events.seed(oxide.client.server() or oxide.client.world() or "")
		said = {}
		if seed ~= before then
			visitor.reset()
		end
	end)
	seed = events.seed(oxide.client.server() or oxide.client.world() or "")

	oxide.events.on("frame", function(seconds: number)
		local time = oxide.world.time()
		if not time or oxide.player.dimension() ~= 0 then
			-- No world, or no sky: the stars stay, turned as the game turns its own.
			oxide.sky.draw(nil)
			return
		end
		oxide.sky.draw(sky(time, seconds))
	end)
end

return mod
