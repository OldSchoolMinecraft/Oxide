--!strict
-- The arithmetic of the sky: where the sun, the moon and the planets are at a time of the
-- world's, and the turns between the frames a place may be given in.
--
-- Three frames. Ecliptic: longitude along the sun's yearly path and latitude from it.
-- Equatorial: right ascension and declination, which is what the stars are listed in and
-- what `oxide.sky` takes. Horizon: the world's own axes, y up; the game's sun rises at -Z
-- and sets at +Z, so "north", where the pole stands, is -X.

local astro = {}

local sin, cos, asin, acos, atan2 = math.sin, math.cos, math.asin, math.acos, math.atan2
local rad, deg, floor, clamp = math.rad, math.deg, math.floor, math.clamp

export type Vec = { x: number, y: number, z: number }

-- Degrees into [0, 360).
function astro.wrap(degrees: number): number
	return degrees % 360
end

-- Degrees into [-180, 180).
function astro.wrap180(degrees: number): number
	return (degrees + 180) % 360 - 180
end

function astro.smooth(edge0: number, edge1: number, x: number): number
	local t = clamp((x - edge0) / (edge1 - edge0), 0, 1)
	return t * t * (3 - 2 * t)
end

-- Beta's celestial angle (WorldProvider.calculateCelestialAngle) in degrees: 0 at noon,
-- -90 as the sun rises, 90 as it sets. The light of day follows this and nothing else, so
-- the sun this mod draws must cross the horizon when this does.
function astro.gameAngle(time: number): number
	local phase = (time % 24000) / 24000 - 0.25
	if phase < 0 then
		phase += 1
	end
	local eased = 1 - (cos(phase * math.pi) + 1) / 2
	return astro.wrap180((phase + (eased - phase) / 3) * 360)
end

-- The unit vector of a right ascension and a declination: x toward right ascension 0, z
-- toward the pole.
function astro.vector(ra: number, dec: number): Vec
	local r, d = rad(ra), rad(dec)
	return { x = cos(d) * cos(r), y = cos(d) * sin(r), z = sin(d) }
end

-- And back: right ascension and declination of a vector of any length.
function astro.angles(v: Vec): (number, number)
	local length = math.sqrt(v.x * v.x + v.y * v.y + v.z * v.z)
	return astro.wrap(deg(atan2(v.y, v.x))), deg(asin(clamp(v.z / length, -1, 1)))
end

-- The angle between two unit vectors, in degrees.
function astro.separation(a: Vec, b: Vec): number
	return deg(acos(clamp(a.x * b.x + a.y * b.y + a.z * b.z, -1, 1)))
end

-- From ecliptic longitude and latitude to right ascension and declination, for an
-- ecliptic tilted `tilt` degrees to the equator.
function astro.fromEcliptic(longitude: number, latitude: number, tilt: number): (number, number)
	local l, b, e = rad(longitude), rad(latitude), rad(tilt)
	local x = cos(b) * cos(l)
	local y = cos(b) * sin(l) * cos(e) - sin(b) * sin(e)
	local z = cos(b) * sin(l) * sin(e) + sin(b) * cos(e)
	return astro.wrap(deg(atan2(y, x))), deg(asin(clamp(z, -1, 1)))
end

-- From the stars' frame to the world's axes, as the game turns `oxide.sky`'s stars: the
-- pole `latitude` degrees above the horizon at -X, `sidereal` degrees of right ascension
-- on the meridian.
function astro.toHorizon(ra: number, dec: number, latitude: number, sidereal: number): Vec
	local e = astro.vector(ra, dec)
	local lat, turn = rad(latitude), rad(sidereal)
	local a = e.x * cos(turn) + e.y * sin(turn)
	return {
		x = sin(lat) * a - cos(lat) * e.z,
		y = cos(lat) * a + sin(lat) * e.z,
		z = e.x * sin(turn) - e.y * cos(turn),
	}
end

-- A place `distance` degrees from the unit vector `from`, in the direction `bearing`
-- degrees round it. The same bearing gives the same great circle for every distance.
function astro.offset(from: Vec, bearing: number, distance: number): Vec
	-- Two unit vectors square to `from` and to each other.
	local ax, ay, az = -from.y, from.x, 0
	if math.abs(from.z) > 0.9 then
		ax, ay, az = 0, -from.z, from.y
	end
	local length = math.sqrt(ax * ax + ay * ay + az * az)
	ax, ay, az = ax / length, ay / length, az / length
	local bx = from.y * az - from.z * ay
	local by = from.z * ax - from.x * az
	local bz = from.x * ay - from.y * ax
	local t, d = rad(bearing), rad(distance)
	local px = ax * cos(t) + bx * sin(t)
	local py = ay * cos(t) + by * sin(t)
	local pz = az * cos(t) + bz * sin(t)
	return {
		x = from.x * cos(d) + px * sin(d),
		y = from.y * cos(d) + py * sin(d),
		z = from.z * cos(d) + pz * sin(d),
	}
end

export type Sun = {
	longitude: number, -- along the ecliptic: 0 at the spring equinox
	ra: number,
	dec: number,
	angle: number, -- the game's celestial angle
	sidereal: number, -- the right ascension on the meridian: what turns the stars
	night: number, -- 0 by day to 1 at dead of night, as Beta brings its stars out
}

-- The sun at a time of the world's. Its place among the stars is the year's doing; its
-- hour is the game's, stretched so that it rises and sets exactly when the game's own sun
-- does, however long the season makes its arc.
function astro.sun(time: number, yearDays: number, tilt: number, latitude: number): Sun
	local day = time / 24000
	local longitude = astro.wrap(day / yearDays * 360)
	local ra, dec = astro.fromEcliptic(longitude, 0, tilt)
	local angle = astro.gameAngle(time)
	-- The hour angle at which a sun of this declination is on the horizon.
	local rise = deg(acos(clamp(-math.tan(rad(latitude)) * math.tan(rad(dec)), -0.996, 0.996)))
	local hour
	if math.abs(angle) <= 90 then
		hour = angle * rise / 90
	else
		local past = (math.abs(angle) - 90) / 90
		hour = math.sign(angle) * (rise + past * (180 - rise))
	end
	local dark = clamp(1 - (cos(rad(angle)) * 2 + 0.75), 0, 1)
	return {
		longitude = longitude,
		ra = ra,
		dec = dec,
		angle = angle,
		sidereal = astro.wrap(hour + ra),
		night = dark * dark,
	}
end

export type Body = {
	name: string,
	-- The orbit: its size in Earth's, its year in Earth's, where the body was at time 0,
	-- how far the orbit is tilted to the ecliptic and where it crosses it going north.
	orbit: number,
	period: number,
	start: number,
	tilt: number,
	node: number,
	color: number,
	-- How large and how bright it is drawn when a unit from Earth and the sun.
	size: number,
	light: number,
}

-- The planets a naked eye finds, and the four largest of the asteroids. The orbits are
-- circles of the real sizes and periods; the year is the mod's.
astro.planets = {
	{ name = "Mercury", orbit = 0.387, period = 0.2408, start = 252, tilt = 7.0, node = 48, color = 0xE0D2BC, size = 0.7, light = 0.55 },
	{ name = "Venus", orbit = 0.723, period = 0.6152, start = 182, tilt = 3.4, node = 77, color = 0xFFF8E0, size = 1.25, light = 1.0 },
	{ name = "Mars", orbit = 1.524, period = 1.8808, start = 355, tilt = 1.85, node = 50, color = 0xFF8050, size = 0.95, light = 0.75 },
	{ name = "Jupiter", orbit = 5.203, period = 11.862, start = 34, tilt = 1.3, node = 100, color = 0xFFE6C4, size = 1.15, light = 0.95 },
	{ name = "Saturn", orbit = 9.537, period = 29.457, start = 50, tilt = 2.49, node = 114, color = 0xF4DCA0, size = 0.95, light = 0.7 },
} :: { Body }

astro.asteroids = {
	{ name = "Ceres", orbit = 2.77, period = 4.60, start = 95, tilt = 10.6, node = 80, color = 0xC8C8C8, size = 0.36, light = 0.3 },
	{ name = "Vesta", orbit = 2.36, period = 3.63, start = 20, tilt = 7.1, node = 104, color = 0xD8D0C0, size = 0.38, light = 0.34 },
	{ name = "Pallas", orbit = 2.77, period = 4.62, start = 250, tilt = 34.8, node = 173, color = 0xC0C4CC, size = 0.34, light = 0.26 },
	{ name = "Juno", orbit = 2.67, period = 4.36, start = 170, tilt = 13.0, node = 170, color = 0xCCC4B8, size = 0.34, light = 0.24 },
} :: { Body }

-- Where a body is seen from Earth: its ecliptic longitude and latitude, how far it is,
-- and how far it stands from the sun in the sky.
function astro.seen(body: Body, time: number, yearDays: number, sunLongitude: number): (number, number, number, number)
	local years = time / 24000 / yearDays
	local along = rad(body.start + years / body.period * 360)
	local x = body.orbit * cos(along)
	local y = body.orbit * sin(along)
	local z = body.orbit * sin(rad(body.tilt)) * sin(along - rad(body.node))
	-- Earth is opposite the sun.
	local earth = rad(sunLongitude + 180)
	x -= cos(earth)
	y -= sin(earth)
	local distance = math.sqrt(x * x + y * y + z * z)
	local longitude = astro.wrap(deg(atan2(y, x)))
	local latitude = deg(asin(clamp(z / distance, -1, 1)))
	return longitude, latitude, distance, math.abs(astro.wrap180(longitude - sunLongitude))
end

-- The moon's elongation: how far round from the sun it is, in degrees. 180, the full moon,
-- falls at midnight of day 0 and every `monthDays` after.
function astro.elongation(time: number, monthDays: number): number
	return astro.wrap((time / 24000 - 0.75) / monthDays * 360 + 180)
end

-- The whole number of days since the world began, and the count of months since the first
-- full moon.
function astro.day(time: number): number
	return floor(time / 24000)
end

return astro
