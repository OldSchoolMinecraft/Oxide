--!strict
-- What happens in the sky: the moon and its eclipses, shooting stars and meteor showers,
-- comets, an asteroid passing close, and now and then something that is none of these.
--
-- Nothing here is rolled as the game runs. Every event is worked out from the world's
-- time and a seed made from the world's name, so the sky is the same each time the world
-- is opened, and two players on one server look up at the same shooting star.

local astro = require("astro")

local events = {}

local sin, cos, asin = math.sin, math.cos, math.asin
local rad, deg, floor, clamp = math.rad, math.deg, math.floor, math.clamp

export type Vec = astro.Vec
export type Sprite = { [string]: any }

-- What the scripts share for one frame.
export type Context = {
	time: number, -- the world's time, in ticks
	day: number, -- and in days, with the part of a day
	seed: number,
	sun: astro.Sun,
	tilt: number, -- of the ecliptic to the equator
	latitude: number,
	yearDays: number,
	monthDays: number,
	dark: number, -- how well the night's faint lights show, from 0 to 1
}

-- a * b in 32 bits, which a plain multiplication would round.
local function mul32(a: number, b: number): number
	local low = bit32.band(a, 0xFFFF)
	local high = bit32.rshift(a, 16)
	return bit32.band(low * b + bit32.lshift(bit32.band(high * b, 0xFFFF), 16), 0xFFFFFFFF)
end

-- A number from 0 up to 1 that depends on three whole numbers and nothing else.
local function hash(a: number, b: number, c: number): number
	local h = bit32.bxor(
		mul32(floor(a) % 4294967296, 0x9E3779B1),
		mul32(floor(b) % 4294967296, 0x85EBCA6B),
		mul32(floor(c) % 4294967296, 0xC2B2AE35)
	)
	h = mul32(bit32.bxor(h, bit32.rshift(h, 15)), 0x2C1B3C6D)
	h = mul32(bit32.bxor(h, bit32.rshift(h, 12)), 0x297A2D39)
	return bit32.bxor(h, bit32.rshift(h, 15)) / 4294967296
end
events.hash = hash

-- A seed from a name: the world's folder, or the server's address.
function events.seed(name: string): number
	local seed = 5381
	for index = 1, #name do
		seed = (seed * 33 + string.byte(name, index)) % 4294967296
	end
	return seed
end

-- A hill: 1 at the top, 0 from `width` away on.
local function hill(distance: number, width: number): number
	local x = distance / width
	if math.abs(x) >= 1 then
		return 0
	end
	return (1 - x * x) ^ 2
end

--------------------------------------------------------------------------------------------
-- The moon and its eclipses

export type Eclipse = {
	solar: boolean,
	at: number, -- the day, with its part, of the middle of it
}

export type Moon = {
	ra: number,
	dec: number,
	longitude: number,
	elongation: number, -- degrees round from the sun: 0 new, 180 full
	lit: number, -- the share of its face that is lit
	eclipse: Eclipse?,
}

-- An eclipse is days in the making: the moon is eased onto the sun's path and into line.
local EASE_DAYS = 1.25
local LEVEL_DAYS = 0.8

-- The eclipse of a month, if it has one: of the sun at the noon nearest its new moon, or
-- of the moon at the midnight nearest its full one, give or take a couple of hours.
local function eclipseOf(month: number, solar: boolean, context: Context, chance: number): Eclipse?
	if hash(context.seed, month, if solar then 101 else 202) >= chance then
		return nil
	end
	local shift = hash(context.seed, month, if solar then 103 else 204) - 0.5
	if solar then
		local new = 0.75 + (month + 0.5) * context.monthDays
		return { solar = true, at = floor(new - 0.25 + 0.5) + 0.25 + shift * 0.2 }
	end
	local full = 0.75 + month * context.monthDays
	return { solar = false, at = floor(full - 0.75 + 0.5) + 0.75 + shift * 0.2 }
end

-- The eclipse now in the making or just past, if there is one.
function events.eclipse(context: Context, solarChance: number, lunarChance: number): Eclipse?
	local month = floor((context.day - 0.75) / context.monthDays)
	for near = month - 1, month + 1 do
		for _, solar in { true, false } do
			local eclipse = eclipseOf(near, solar, context, if solar then solarChance else lunarChance)
			if eclipse and math.abs(context.day - eclipse.at) < EASE_DAYS then
				return eclipse
			end
		end
	end
	return nil
end

-- The next eclipses after now, for those who would rather not wait and see.
function events.nextEclipse(context: Context, solar: boolean, chance: number): number?
	local month = floor((context.day - 0.75) / context.monthDays)
	for near = month, month + 400 do
		local eclipse = eclipseOf(near, solar, context, chance)
		if eclipse and eclipse.at > context.day then
			return eclipse.at
		end
	end
	return nil
end

-- The moon: a month round the sky from the sun and back, up to five degrees off the sun's
-- path. Left alone it would miss the sun and the earth's shadow every month, as the real
-- one all but does; for an eclipse it is brought into line.
function events.moon(context: Context, eclipse: Eclipse?): Moon
	local elongation = astro.elongation(context.time, context.monthDays)
	-- Where its orbit crosses the sun's path, which goes slowly backward round the sky.
	local node = -context.day / (context.yearDays * 18.6) * 360
	local level = 1
	if eclipse then
		local wanted = if eclipse.solar then 0 else 180
		local due = astro.elongation(eclipse.at * 24000, context.monthDays)
		elongation += -astro.wrap180(due - wanted) * hill(context.day - eclipse.at, EASE_DAYS)
		level = 1 - hill(context.day - eclipse.at, LEVEL_DAYS)
	end
	elongation = astro.wrap(elongation)
	local longitude = astro.wrap(context.sun.longitude + elongation)
	local latitude = 5.1 * sin(rad(longitude - node)) * level
	local ra, dec = astro.fromEcliptic(longitude, latitude, context.tilt)
	return {
		ra = ra,
		dec = dec,
		longitude = longitude,
		elongation = elongation,
		lit = (1 - cos(rad(elongation))) / 2,
		eclipse = eclipse,
	}
end

--------------------------------------------------------------------------------------------
-- Shooting stars

export type Shower = {
	name: string,
	at: number, -- the sun's longitude at its peak: the same night every year
	ra: number, -- its radiant, where its meteors seem to come from
	dec: number,
	rate: number, -- meteors a second over the whole sky at its peak
	color: number,
}

-- The year's great showers, each on the night the real one peaks, by the sun's place on
-- its path, and from the real radiant.
events.showers = {
	{ name = "Quadrantids", at = 283.2, ra = 230.1, dec = 48.5, rate = 0.5, color = 0xCFE4FF },
	{ name = "Lyrids", at = 32.3, ra = 271.4, dec = 33.6, rate = 0.3, color = 0xE8F0FF },
	{ name = "Eta Aquariids", at = 45.5, ra = 338.0, dec = -1.0, rate = 0.35, color = 0xFFF0C8 },
	{ name = "Perseids", at = 140.0, ra = 48.2, dec = 58.0, rate = 0.6, color = 0xFFFFFF },
	{ name = "Orionids", at = 208.0, ra = 95.5, dec = 15.8, rate = 0.3, color = 0xD8FFE0 },
	{ name = "Leonids", at = 235.3, ra = 152.3, dec = 21.6, rate = 0.3, color = 0xD0E8FF },
	{ name = "Geminids", at = 262.2, ra = 112.3, dec = 32.5, rate = 0.65, color = 0xFFF4B0 },
} :: { Shower }

-- How strong a shower is tonight, from 0 to 1: it lasts a night or two either side of its
-- peak. Once in a long while the Leonids come as a storm.
function events.showerStrength(shower: Shower, context: Context): number
	local width = 0.8 * 360 / context.yearDays
	local off = astro.wrap180(context.sun.longitude - shower.at) / width
	local strength = math.exp(-off * off)
	if strength < 0.05 then
		return 0
	end
	if shower.name == "Leonids" and hash(context.seed, floor(context.day / context.yearDays), 303) < 0.15 then
		strength *= 8
	end
	return strength
end

-- Time is cut into slots a fifth of a second long; each may start one meteor of a stream.
local SLOT = 4

-- The meteors of one stream that are in the air: `rate` a second over the whole sky, from
-- `radiant` or, without one, from anywhere.
local function stream(out: { Sprite }, context: Context, salt: number, rate: number, radiant: Vec?, color: number)
	local slot = floor(context.time / SLOT)
	local chance = rate * SLOT / 20
	for started = slot - 9, slot do
		if hash(context.seed, started, salt) < chance then
			local function roll(n: number): number
				return hash(context.seed + n, started, salt)
			end
			local life = 9 + roll(2) * 24
			local age = (context.time - (started + roll(1)) * SLOT) / life
			if age > 0 and age < 1 then
				local from = radiant or astro.vector(roll(3) * 360, deg(asin(roll(4) * 2 - 1)))
				local bearing = roll(5) * 360
				local distance = 10 + roll(6) * 60
				-- One in twenty-five is a fireball.
				local fireball = roll(7) < 0.04
				local light = if fireball then 1.8 else 0.3 + 0.7 * roll(8) ^ 2
				-- A meteor near the radiant comes almost straight at the eye, and is short.
				local length = (6 + 16 * roll(9)) * (0.4 + 0.6 * sin(rad(distance)))
				if fireball then
					length *= 1.6
				end
				local ra, dec = astro.angles(astro.offset(from, bearing, distance + length * age))
				local toRa, toDec = astro.angles(astro.offset(from, bearing, distance + length * age + 8))
				local alpha = context.dark * light * math.min(1, age * 5) * (1 - age) ^ 0.5
				out[#out + 1] = {
					ra = ra,
					dec = dec,
					texture = "streak",
					width = math.min(length * age, 4 + 6 * light) + 0.8,
					height = 0.45 + 0.4 * light,
					toward = { ra = toRa, dec = toDec },
					color = color,
					alpha = alpha,
				}
				out[#out + 1] = { ra = ra, dec = dec, texture = "square", size = 0.4 + 0.35 * light, alpha = alpha }
				if fireball then
					out[#out + 1] = {
						ra = ra,
						dec = dec,
						texture = "glow",
						size = 5,
						color = 0xB8FFD0,
						alpha = alpha * 0.5,
					}
				end
			end
		end
	end
end

-- Every shooting star in the air: the odd one any night, and the showers of the season.
-- Returns the shower at its strongest tonight, if there is one, and how strong.
function events.meteors(out: { Sprite }, context: Context, rate: number, showers: boolean): (Shower?, number)
	if context.dark <= 0.02 then
		return nil, 0
	end
	stream(out, context, 400, 0.07 * rate, nil, 0xFFFFFF)
	local best: Shower?, most = nil, 0
	if showers then
		for index, shower in events.showers do
			local strength = events.showerStrength(shower, context)
			if strength > 0 then
				stream(out, context, 410 + index, shower.rate * strength * rate, astro.vector(shower.ra, shower.dec), shower.color)
				if strength > most then
					best, most = shower, strength
				end
			end
		end
	end
	return best, most
end

--------------------------------------------------------------------------------------------
-- Comets

-- Every so many days a comet may come: one in the sky at a time.
local COMET_EVERY = 36

export type Comet = { started: number, days: number, light: number }

-- The comet in the sky now, if there is one, drawn with its two tails: the broad pale one
-- of dust and the thin blue one of gas, both blown away from the sun.
function events.comet(out: { Sprite }, context: Context, chance: number): Comet?
	local turn = floor(context.day / COMET_EVERY)
	if hash(context.seed, turn, 500) >= chance then
		return nil
	end
	local function roll(n: number): number
		return hash(context.seed, turn, 500 + n)
	end
	local days = 9 + 7 * roll(1)
	local started = turn * COMET_EVERY + roll(2) * (COMET_EVERY - days)
	local progress = (context.day - started) / days
	if progress <= 0 or progress >= 1 then
		return nil
	end
	-- It rounds the sun: seen after dusk or before dawn, nearer the sun or farther as the
	-- days go by, and brightest in the middle of its stay.
	local side = if roll(3) < 0.5 then 1 else -1
	local far, near = 68, 24
	if roll(4) < 0.5 then
		far, near = near, far
	end
	local elongation = side * (far + (near - far) * progress)
	local latitude = (roll(5) - 0.5) * 70 + (roll(6) - 0.5) * 50 * progress
	local light = sin(math.pi * progress) ^ 1.2 * (0.6 + 0.4 * roll(7))
	local ra, dec = astro.fromEcliptic(context.sun.longitude + elongation, latitude, context.tilt)
	local alpha = context.dark * light
	if alpha > 0.01 then
		local tail = 5 + 20 * light
		-- The dust lags behind in the comet's orbit, so its tail leans off the sun's line.
		local dustRa, dustDec = astro.fromEcliptic(context.sun.longitude, -side * 14, context.tilt)
		out[#out + 1] = {
			ra = ra,
			dec = dec,
			texture = "streak",
			width = tail,
			height = tail * 0.3,
			toward = { ra = dustRa, dec = dustDec },
			color = 0xFFE9C0,
			alpha = alpha * 0.5,
		}
		out[#out + 1] = {
			ra = ra,
			dec = dec,
			texture = "streak",
			width = tail * 1.25,
			height = tail * 0.1,
			toward = { ra = context.sun.ra, dec = context.sun.dec },
			color = 0x8FB8FF,
			alpha = alpha * 0.55,
		}
		out[#out + 1] = { ra = ra, dec = dec, texture = "glow", size = 3, color = 0xBFFFE0, alpha = alpha * 0.8 }
		out[#out + 1] = { ra = ra, dec = dec, texture = "square", size = 0.6, alpha = alpha }
	end
	return { started = started, days = days, light = light }
end

--------------------------------------------------------------------------------------------
-- An asteroid passing close

-- Some nights a small asteroid passes near enough to be seen crossing the sky in a couple
-- of minutes: a faint point that flickers as it tumbles.
function events.flyby(out: { Sprite }, context: Context, chance: number): boolean
	local night = floor(context.day)
	if hash(context.seed, night, 600) >= chance then
		return false
	end
	local function roll(n: number): number
		return hash(context.seed, night, 600 + n)
	end
	local started = (night + 0.58 + 0.3 * roll(1)) * 24000
	local age = (context.time - started) / 2400
	if age <= 0 or age >= 1 then
		return false
	end
	local from = astro.vector(roll(2) * 360, deg(asin(roll(3) * 2 - 1)))
	local ra, dec = astro.angles(astro.offset(from, roll(4) * 360, 50 + 80 * age))
	local flicker = 0.7 + 0.3 * sin(context.time * 0.9)
	out[#out + 1] = {
		ra = ra,
		dec = dec,
		texture = "square",
		size = 0.4,
		color = 0xE8E0D0,
		alpha = context.dark * 0.8 * flicker * math.min(1, age * 10, (1 - age) * 10),
	}
	return true
end

--------------------------------------------------------------------------------------------
-- Something else

-- A place a little off another, by the world's axes: `right` and `up` in degrees as the
-- eye sees them.
local function beside(at: Vec, right: number, up: number): Vec
	local length = math.sqrt(at.x * at.x + at.z * at.z)
	if length < 1e-4 then
		return at
	end
	-- Right of a place is across it and level; up is square to both.
	local rx, rz = -at.z / length, at.x / length
	local ux, uy, uz = -at.y * at.x / length, length, -at.y * at.z / length
	local r, u = math.tan(rad(right)), math.tan(rad(up))
	return { x = at.x + rx * r + ux * u, y = at.y + uy * u, z = at.z + rz * r + uz * u }
end

-- The atlas tiles its picture's frames are in, which the mod fills as it starts.
events.visitorFrames = {} :: { number }

-- On a rare night something comes down out of the sky, darts from place to place, hangs
-- there a while each time, and leaves faster than anything should.
function events.visitor(out: { Sprite }, context: Context, chance: number): boolean
	local night = floor(context.day)
	if hash(context.seed, night, 700) >= chance then
		return false
	end
	local function roll(n: number): number
		return hash(context.seed, night, 700 + n)
	end
	local started = (night + 0.6 + 0.25 * roll(1)) * 24000
	local STOPS, STAY, COME, GO = 6, 170, 60, 50
	local age = context.time - started
	if age <= 0 or age >= COME + STOPS * STAY + GO then
		return false
	end
	-- Where it hangs: a few places well above the horizon.
	local function stop(index: number): Vec
		local around = rad(roll(10 + index) * 360)
		local high = rad(18 + 45 * roll(30 + index))
		return { x = cos(high) * cos(around), y = sin(high), z = cos(high) * sin(around) }
	end
	local at: Vec, scale, leaving = stop(0), 1, 0
	if age < COME then
		-- It comes down from overhead, growing.
		local t = astro.smooth(0, 1, age / COME)
		local first = stop(0)
		at = { x = first.x * t, y = first.y * t + (1 - t), z = first.z * t }
		scale = 0.15 + 0.85 * t
	elseif age < COME + STOPS * STAY then
		local along = (age - COME) / STAY
		local index = floor(along)
		-- A quarter of each stay is the dart to the next place; the rest it hovers.
		local t = astro.smooth(0, 0.25, along - index)
		local from, to = stop(index), stop(index + 1)
		at = { x = from.x + (to.x - from.x) * t, y = from.y + (to.y - from.y) * t, z = from.z + (to.z - from.z) * t }
		at = beside(at, 0.25 * sin(age * 0.21), 0.2 * sin(age * 0.33))
	else
		leaving = (age - COME - STOPS * STAY) / GO
		local last = stop(STOPS)
		local t = leaving * leaving
		at = { x = last.x * (1 - t), y = last.y + (1 - last.y) * t + t * 0.4, z = last.z * (1 - t) }
		scale = 1 - 0.85 * t
	end
	-- It is a picture from the mod's pack, assets/textures/ufo.png: four frames, one over
	-- the other, shown in turn so that its lights run round the rim.
	local frames = events.visitorFrames
	if #frames == 0 then
		return false
	end
	local size = 13 * scale
	-- The trail it leaves as it goes: squares, as everything in this world is.
	for step = 1, floor(18 * leaving) do
		local place = beside(at, 0, -size * (0.1 + step / 16))
		out[#out + 1] = {
			x = place.x,
			y = place.y,
			z = place.z,
			texture = "square",
			size = size / 16,
			color = 0xA0FFD0,
			alpha = 0.6 * (1 - step / (18 * leaving + 1)),
		}
	end
	out[#out + 1] = {
		x = at.x,
		y = at.y,
		z = at.z,
		texture = frames[floor(context.time / 5) % #frames + 1],
		size = size,
		solid = true,
	}
	return true
end

return events
