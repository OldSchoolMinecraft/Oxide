--!strict
-- The visitor: on a rare night a saucer comes down near the player, shines a beam on a
-- cow, draws it up inside and is gone faster than anything should be.
--
-- Nothing of it is in the world. The saucer and the cow are drawn by this mod alone
-- (`oxide.render.world`), for this player alone: nothing is sent to the server, no block
-- or creature is touched, and on a server each player has a visitor of their own.
--
-- Where it lands is found once, as the visit begins: a patch of flat open ground in front
-- of the player, a short walk away, with nothing over it up to the sky. After that every
-- frame is worked out from the time since it landed and that place, and nothing else.

local events = require("events")

local visitor = {}

local sin, cos, rad, deg, floor = math.sin, math.cos, math.rad, math.deg, math.floor
local clamp, sqrt, atan2, asin = math.clamp, math.sqrt, math.atan2, math.asin
local hash = events.hash

-- The visit, in ticks from the moment it is found a place.
local GLIDE = 80 -- it crosses the sky to over the place
local DROP = 170 -- and comes down to hang over it
local OPEN = 200 -- the hatch opens
local BEAM = 215 -- the beam reaches down
local HIT = 240 -- and lights the cow, which panics
local LIFT = 300 -- the cow rises
local TAKEN = 440 -- and is inside; the hatch shuts and the beam dies
local SHUT = 460
local RISE = 480 -- up and away
local DART = 510
local GONE = 560
visitor.length = GONE

-- How long, in ticks, it may take to find a place after the visit is due: past it, there
-- is no visit that night.
local SEARCH = 600
-- The places tried at most each tick, and in all.
local TRIES_A_TICK, TRIES = 4, 240

-- In blocks: the saucer hangs this far over the ground, comes from and goes this high,
-- and starts and ends this far off.
local HOVER, CRUISE, FROM_FAR, AWAY = 9, 150, 320, 700
-- Its reach from its middle, with room for its tilt: no block within this of its column.
local REACH = 4.5
-- The cow, the game's own (Beta's ModelCow, in the texture pack's picture): its body's
-- middle stands 17 pixels over its hooves, and nothing of it, legs kicking, is more than
-- 22 pixels from there.
local STAND, COW_REACH = 17 / 16, 22 / 16

export type Spot = {
	x: number, -- the middle of the cow's block
	y: number, -- the top of the ground there
	z: number,
	at: number, -- the world's time it was found, in ticks
	cow: number, -- the way the cow faces, in degrees
	from: number, -- the way the saucer comes from and goes to, in radians
	away: number,
	turn: number, -- which way the saucer turns, 1 or -1
}

--------------------------------------------------------------------------------------------
-- Turns, as 3 by 3 matrices row by row, in the world's axes.

type Mat = { number }

local function mul(a: Mat, b: Mat): Mat
	return {
		a[1] * b[1] + a[2] * b[4] + a[3] * b[7], a[1] * b[2] + a[2] * b[5] + a[3] * b[8], a[1] * b[3] + a[2] * b[6] + a[3] * b[9],
		a[4] * b[1] + a[5] * b[4] + a[6] * b[7], a[4] * b[2] + a[5] * b[5] + a[6] * b[8], a[4] * b[3] + a[5] * b[6] + a[6] * b[9],
		a[7] * b[1] + a[8] * b[4] + a[9] * b[7], a[7] * b[2] + a[8] * b[5] + a[9] * b[8], a[7] * b[3] + a[8] * b[6] + a[9] * b[9],
	}
end

-- Turns `degrees` about a line through the origin, which is of length 1.
local function about(x: number, y: number, z: number, degrees: number): Mat
	local c, s = cos(rad(degrees)), sin(rad(degrees))
	local t = 1 - c
	return {
		t * x * x + c, t * x * y - s * z, t * x * z + s * y,
		t * x * y + s * z, t * y * y + c, t * y * z - s * x,
		t * x * z - s * y, t * y * z + s * x, t * z * z + c,
	}
end

local function rotY(degrees: number): Mat
	return about(0, 1, 0, degrees)
end
local function rotX(degrees: number): Mat
	return about(1, 0, 0, degrees)
end
local function rotZ(degrees: number): Mat
	return about(0, 0, 1, degrees)
end

local function apply(m: Mat, x: number, y: number, z: number): (number, number, number)
	return m[1] * x + m[2] * y + m[3] * z, m[4] * x + m[5] * y + m[6] * z, m[7] * x + m[8] * y + m[9] * z
end

-- The yaw, pitch and roll `w:model` takes for a turn: it turns a model by Y(-yaw), then
-- X(pitch), then Z(roll), the last applied first.
local function angles(m: Mat): (number, number, number)
	local sx = clamp(-m[6], -1, 1)
	if math.abs(sx) > 0.99999 then
		return -deg(atan2(-m[7], m[1])), deg(asin(sx)), 0
	end
	return -deg(atan2(m[3], m[9])), deg(asin(sx)), deg(atan2(m[4], m[5]))
end
visitor.angles = angles

--------------------------------------------------------------------------------------------
-- Easing

local function ramp(edge0: number, edge1: number, x: number): number
	return clamp((x - edge0) / (edge1 - edge0), 0, 1)
end
local function smooth(edge0: number, edge1: number, x: number): number
	local t = ramp(edge0, edge1, x)
	return t * t * (3 - 2 * t)
end
local function smoother(t: number): number
	return t * t * t * (t * (t * 6 - 15) + 10)
end

--------------------------------------------------------------------------------------------
-- The pieces, loaded as the mod starts.

type Parts = {
	hull: any,
	rim: any,
	dome: any,
	hatch: any,
	body: any,
	head: any,
	leg: any,
	glow: any,
	beam: any,
}
local parts: Parts? = nil

function visitor.load()
	local cow = "game:mob/cow.png"
	parts = {
		hull = oxide.assets.model("visitor/hull.geo.json"),
		rim = oxide.assets.model("visitor/rim.geo.json"),
		dome = oxide.assets.model("visitor/dome.geo.json"),
		hatch = oxide.assets.model("visitor/hatch.geo.json"),
		body = oxide.assets.model("visitor/cow_body.geo.json", cow),
		head = oxide.assets.model("visitor/cow_head.geo.json", cow),
		leg = oxide.assets.model("visitor/cow_leg.geo.json", cow),
		glow = oxide.assets.image("visitor/glow.png", { filter = "linear" }),
		beam = oxide.assets.image("visitor/beam.png", { filter = "linear" }),
	}
end

--------------------------------------------------------------------------------------------
-- Finding a place

-- Ground a cow can stand on: whole blocks of the land.
local GROUND = {
	[1] = true, -- stone
	[2] = true, -- grass
	[3] = true, -- dirt
	[4] = true, -- cobblestone
	[12] = true, -- sand
	[13] = true, -- gravel
	[24] = true, -- sandstone
	[48] = true, -- mossy cobblestone
	[80] = true, -- snow
	[82] = true, -- clay
}
-- What may stand on that ground beside the cow: air, grass, flowers, a dusting of snow.
local LOW = { [0] = true, [31] = true, [32] = true, [37] = true, [38] = true, [78] = true }

-- Whether a box touches nothing, chunks loaded: up to the top of the world in steps of 16,
-- as `collides` takes them.
local function clear(x0: number, y0: number, z0: number, x1: number, y1: number, z1: number): boolean
	local y = y0
	while y < y1 do
		local top = math.min(y + 16, y1)
		if oxide.world.collides(x0, y, z0, x1, top, z1) ~= false then
			return false
		end
		y = top
	end
	return true
end

-- The place `x`, `z` if the visit can come down there: flat open ground under the open
-- sky, which the player at `eye` can see.
local function fits(cx: number, cz: number, ex: number, ey: number, ez: number): number?
	local ground = oxide.world.height(cx, cz, true)
	if not ground or ground < 2 or ground + HOVER + 3 > 128 then
		return nil
	end
	-- The cow stands on one block of ground, with nothing on it but grass or flowers.
	-- Its body and head, three quarters of a block up and more, reach over the blocks
	-- about it, which may be lower but not higher.
	local under, on = oxide.world.block(cx, ground - 1, cz), oxide.world.block(cx, ground, cz)
	if not under or not GROUND[under] or not on or not LOW[on] then
		return nil
	end
	for dx = -1, 1 do
		for dz = -1, 1 do
			local x, z = cx + dx, cz + dz
			local height = oxide.world.height(x, z, true)
			if not height or height > ground then
				return nil
			end
			for y = ground, ground + 2 do
				local id = oxide.world.block(x, y, z)
				if not id or not LOW[id] or y > ground and id ~= 0 then
					return nil
				end
			end
		end
	end
	local mx, mz = cx + 0.5, cz + 0.5
	-- The beam's column, and the saucer's up to the sky.
	if not clear(mx - 2, ground + 0.01, mz - 2, mx + 2, ground + HOVER - 1, mz + 2) then
		return nil
	end
	if not clear(mx - REACH, ground + HOVER - 3, mz - REACH, mx + REACH, 128, mz + REACH) then
		return nil
	end
	-- And the player sees the cow.
	local tx, ty, tz = mx - ex, ground + 0.8 - ey, mz - ez
	local far = sqrt(tx * tx + ty * ty + tz * tz)
	local hit = oxide.world.raycast(ex, ey, ez, tx / far, ty / far, tz / far, far)
	if hit and hit.distance < far - 1.2 then
		return nil
	end
	return ground
end

-- Tries the `index`th place of a visit's own list about the player: in front of them, 10
-- to 24 blocks off.
local function try(seed: number, key: number, index: number): Spot?
	local px, py, pz = oxide.player.position()
	local yaw = oxide.player.look()
	if not px or not py or not pz or not yaw then
		return nil
	end
	local function roll(n: number): number
		return hash(seed, key, n * 1000 + index)
	end
	local facing = rad(yaw) + math.pi / 2
	local way = facing + (roll(1) - 0.5) * 2.4
	local reach = 10 + 14 * roll(2)
	local cx, cz = floor(px + cos(way) * reach), floor(pz + sin(way) * reach)
	local ground = fits(cx, cz, px, py + 1.62, pz)
	if not ground then
		return nil
	end
	return {
		x = cx + 0.5,
		y = ground,
		z = cz + 0.5,
		at = 0,
		cow = roll(3) * 360,
		from = roll(4) * 2 * math.pi,
		away = roll(5) * 2 * math.pi,
		turn = if roll(6) < 0.5 then 1 else -1,
	}
end

--------------------------------------------------------------------------------------------
-- When

-- `asked` when the player called it, who is told if it finds nowhere to come down.
type Search = { seed: number, key: number, due: number, tries: number, asked: boolean }

local search: Search? = nil
local spot: Spot? = nil
local seen = { seed = -1, night = -1 }
-- What became of the visits looked for, for those who ask (`oxide.mods.call`).
local tally = { found = 0, missed = 0 }

-- The visit due on a night, if there is one: the time it begins looking for a place.
local function due(seed: number, night: number, chance: number): number?
	if hash(seed, night, 700) >= chance then
		return nil
	end
	return (night + 0.6 + 0.25 * hash(seed, night, 701)) * 24000
end

-- Starts looking for a place now, for a visit of its own. False outside the overworld.
-- With `asked`, the player is told if there is nowhere for it to come down.
function visitor.summon(seed: number, asked: boolean?): boolean
	local time = oxide.world.time()
	if not time or oxide.player.dimension() ~= 0 then
		return false
	end
	spot = nil
	search = { seed = seed, key = 100000 + floor(time), due = time, tries = 0, asked = asked == true }
	return true
end

-- Each tick: whether a visit is due, and if one is, a few more places tried.
function visitor.tick(seed: number, chance: number)
	local time = oxide.world.time()
	if not time or oxide.player.dimension() ~= 0 then
		return
	end
	local night = floor(time / 24000)
	-- Each night's visit is looked for once, if the world is open when it is due.
	if seed ~= seen.seed or night ~= seen.night then
		local at = due(seed, night, chance)
		if at and time >= at and time < at + SEARCH and not spot then
			seen.seed, seen.night = seed, night
			spot = nil
			search = { seed = seed, key = night, due = at, tries = 0, asked = false }
		elseif not at or time >= at + SEARCH then
			seen.seed, seen.night = seed, night
		end
	end
	local looking = search
	if not looking then
		return
	end
	if time >= looking.due + SEARCH or looking.tries >= TRIES then
		search = nil
		tally.missed += 1
		if looking.asked then
			oxide.chat.print("§9[Night Sky]§f The visitor found nowhere to come down: try open ground under the sky.")
		end
		return
	end
	for _ = 1, TRIES_A_TICK do
		looking.tries += 1
		local found = try(looking.seed, looking.key, looking.tries)
		if found then
			found.at = time
			spot = found
			search = nil
			tally.found += 1
			return
		end
	end
end

-- A world left for another: what was of the last one is forgotten.
function visitor.reset()
	spot, search = nil, nil
	seen.seed, seen.night = -1, -1
end

function visitor.tally(): (number, number, boolean)
	return tally.found, tally.missed, spot ~= nil or search ~= nil
end

function visitor.spot(): Spot?
	return spot
end

--------------------------------------------------------------------------------------------
-- The saucer's flight

-- Where the saucer's middle is (its foot: the underside of its rim) `age` ticks into the
-- visit, and how it is turned.
local function saucer(s: Spot, age: number): (number, number, number, Mat)
	local hover = s.y + HOVER
	local heading = deg(s.from) + s.turn * age * 0.6
	local x, y, z = s.x, hover, s.z
	local tilt: Mat? = nil
	if age < GLIDE then
		-- Across the sky from far off, leaning into the turn of its speed.
		local u = age / GLIDE
		local along = smoother(u)
		local fx, fz = s.x + cos(s.from) * FROM_FAR, s.z + sin(s.from) * FROM_FAR
		x, y, z = fx + (s.x - fx) * along, CRUISE + 10 - 10 * along, fz + (s.z - fz) * along
		local dx, dz = -cos(s.from), -sin(s.from)
		local push = 60 * u * (2 * u - 1) * (u - 1) / 5.77
		tilt = about(dz, 0, -dx, 16 * push)
	elseif age < DROP then
		-- Straight down, slowing.
		local left = 1 - (age - GLIDE) / (DROP - GLIDE)
		y = hover + (CRUISE - hover) * left * left * left
	elseif age < RISE then
		-- It hangs there, bobbing and rocking a little.
		local held = smooth(DROP, DROP + 30, age) * (1 - smooth(RISE - 20, RISE, age))
		y = hover + 0.12 * sin((age - DROP) * 0.13) * held
		tilt = mul(rotX(2.2 * sin(age * 0.07) * held), rotZ(2.2 * sin(age * 0.05 + 1) * held))
	elseif age < DART then
		-- Straight up, ever faster.
		local r = (age - RISE) / (DART - RISE)
		y = hover + (CRUISE + 20 - hover) * r * r
	else
		-- And away.
		local q = (age - DART) / (GONE - DART)
		local far = AWAY * q * q * q
		x, y, z = s.x + cos(s.away) * far, CRUISE + 20 + 60 * q * q * q, s.z + sin(s.away) * far
		local dx, dz = cos(s.away), sin(s.away)
		tilt = about(dz, 0, -dx, 20 * smooth(0, 0.3, q))
	end
	local turned = rotY(heading)
	return x, y, z, if tilt then mul(tilt, turned) else turned
end
visitor.saucer = saucer

-- How far the hatch is open, from 0 to 1, and how strongly the beam shines and how far
-- down it reaches, each from 0 to 1.
local function hatch(age: number): number
	return smooth(OPEN, BEAM, age) * (1 - smooth(TAKEN, TAKEN + 15, age))
end
local function beam(age: number): (number, number)
	local on = smooth(BEAM, BEAM + 6, age) * (1 - smooth(TAKEN, SHUT, age))
	local reach = smooth(BEAM, HIT, age) * (1 - smooth(TAKEN + 4, SHUT, age))
	return on, reach
end

--------------------------------------------------------------------------------------------
-- The cow

-- The legs' places on the body, from its middle, in pixels, and the beat each kicks to.
-- As ModelCow has them: the hips 4 to each side, 6 behind the body's middle and 7 before,
-- the legs crosswise in step, as Beta's walk.
local LEGS = { { -4, -5, 6, 0 }, { 4, -5, -7, 0 }, { 4, -5, 6, math.pi }, { -4, -5, -7, math.pi } }

-- How far below its hip a leg swung `degrees` from hanging reaches, beside its length:
-- less as it swings out, a little more just off straight, where a corner of the hoof leads.
local function reach(degrees: number): number
	local a = rad(math.abs(degrees))
	return (12 * cos(a) + 2 * sin(a) - 12) / 16
end

type Cow = {
	x: number,
	y: number,
	z: number,
	body: Mat,
	head: Mat,
	legs: { number },
	scale: number,
	alpha: number,
}

-- Where the cow's body is `age` ticks into the visit and how it is turned, the head's turn,
-- each leg's swing, and its size: nil once it is inside.
local function cow(s: Spot, age: number): Cow?
	if age >= TAKEN then
		return nil
	end
	local panic = smooth(HIT, HIT + 8, age)
	-- It grazes, lifting its head now and then; looks up as the saucer comes over; and
	-- once the beam is on it, tosses its head and kicks.
	local graze = -48 * (0.55 + 0.45 * cos(age * 0.045))
	local look = smooth(DROP - 10, OPEN, age)
	local pitch = graze + (22 - graze) * look
	pitch += (12 - pitch) * panic
	local shake = 14 * sin(age * 0.6) * panic
	local kick = panic * (if age < LIFT then 38 else 55)
	local pace = if age < LIFT then 0.9 else 0.6
	-- The body rides up and down as the legs swing, so the hoof that reaches lowest is
	-- always on the ground.
	local legs = table.create(4, 0)
	local lift = -math.huge
	for index, leg in LEGS do
		local swing = kick * sin(age * pace + leg[4])
		legs[index] = swing
		lift = math.max(lift, reach(swing))
	end
	local yaw = s.cow + 4 * sin(age * 0.02) + 24 * sin((age - HIT) * 0.25) * panic
	local rise = 0
	local scale = 1
	local body = rotY(yaw)
	if age > LIFT then
		local _, top = saucer(s, age)
		local along = smoother(ramp(LIFT, TAKEN, age))
		rise = (top - 0.6 - (s.y + STAND + lift)) * along
		scale = 1 - 0.88 * smooth(0.6, 1, along)
		-- Turned over and over, once it is clear of the ground.
		local free = smooth(COW_REACH, COW_REACH + 0.8, STAND + lift + rise)
		local over = smooth(0, 1, along)
		body = mul(body, mul(rotX(free * 260 * over), rotZ(free * 35 * sin(age * 0.12))))
	end
	return {
		x = s.x,
		y = s.y + STAND + lift + rise,
		z = s.z,
		body = body,
		head = mul(body, mul(rotX(pitch), rotZ(shake))),
		legs = legs,
		scale = scale,
		alpha = smooth(0, 40, age),
	}
end
visitor.cow = cow

--------------------------------------------------------------------------------------------
-- Drawing

local look: { [string]: any } = {}
local corners: { number } = table.create(20, 0)

local function put(w: any, model: any, x: number, y: number, z: number, m: Mat, scale: number, light: number, alpha: number)
	look.yaw, look.pitch, look.roll = angles(m)
	look.scale, look.light, look.alpha = scale, light, alpha
	w:model(model, x, y, z, look)
end

local function corner(index: number, x: number, y: number, z: number, u: number, v: number)
	local at = (index - 1) * 5
	corners[at + 1], corners[at + 2], corners[at + 3], corners[at + 4], corners[at + 5] = x, y, z, u, v
end

local quad: { [string]: any } = {}
local LAMP_FLASH = 0xFFF8E0
local BEAM_COLOR = 0xB8FFD8

-- Draws the visit `age` ticks in, the saucer lit by `light` and the cow by `cowLight`.
local function draw(w: any, s: Spot, age: number, light: number, cowLight: number)
	local p = parts :: Parts
	local fx, fy, fz, hull = saucer(s, age)
	put(w, p.hull, fx, fy, fz, hull, 1, light, 1)
	local spin = mul(hull, rotY(s.turn * age * 10))
	put(w, p.rim, fx, fy, fz, spin, 1, light, 1)
	put(w, p.dome, fx, fy, fz, hull, 1, math.max(light, 0.6), 0.5)

	-- The hatch: two doors under the belly, sliding apart over a light.
	local open = hatch(age)
	local slide = open * 12 / 16
	for side = -1, 1, 2 do
		local ox, oy, oz = apply(hull, side * slide, -5 / 16, 0)
		put(w, p.hatch, fx + ox, fy + oy, fz + oz, if side < 0 then hull else mul(hull, rotY(180)), 1, light, 1)
	end
	if open > 0 then
		local h = 12 / 16
		for slot = 1, 4 do
			local u, v = if slot == 2 or slot == 3 then 1 else 0, if slot >= 3 then 1 else 0
			local x, y, z = apply(hull, (u * 2 - 1) * h, -5 / 16 - 0.01, (v * 2 - 1) * h)
			corner(slot, fx + x, fy + y, fz + z, u, v)
		end
		quad.color, quad.alpha, quad.light = BEAM_COLOR, open, 1
		w:quad(p.glow, corners, quad)
	end

	-- The lamps round the rim, which are the rim's own: a flash runs round them, the
	-- brightest with a halo.
	for index = 0, 15 do
		local bright = cos(index * math.pi / 8 - age * 0.3)
		if bright > 0.75 then
			local a = rad(index * 22.5)
			local ox, oz = cos(a), sin(a)
			local r, half, up = 49.3 / 16, 0.11, 2.5 / 16
			for slot = 1, 4 do
				local along = if slot == 1 or slot == 4 then -half else half
				local high = if slot <= 2 then half else -half
				local x, y, z = apply(spin, ox * r - oz * along, up + high, oz * r + ox * along)
				corner(slot, fx + x, fy + y, fz + z, 0, 0)
			end
			quad.color, quad.alpha, quad.light = LAMP_FLASH, (bright - 0.75) * 4, 1
			w:quad(nil, corners, quad)
			if bright > 0.92 then
				local x, y, z = apply(spin, ox * (r + 0.1), up, oz * (r + 0.1))
				quad.alpha = 0.7 * (bright - 0.92) / 0.08
				w:image(p.glow, fx + x, fy + y, fz + z, 0.9, 0.9, quad)
			end
		end
	end

	-- The beam, from the hatch to the ground, and its light there.
	local on, reach = beam(age)
	if on > 0 and reach > 0 then
		local tx, ty, tz = apply(hull, 0, -6.5 / 16, 0)
		local top = fy + ty
		local foot = top - (top - (s.y + 0.02)) * reach
		-- Its picture is brightest down the middle of each side.
		do
			local sides = 8
			local r0, r1 = 0.4, 0.4 + (1.4 - 0.4) * reach
			for index = 0, sides - 1 do
				local a0, a1 = index / sides * 2 * math.pi, (index + 1) / sides * 2 * math.pi
				corner(1, fx + tx + cos(a0) * r0, top, fz + tz + sin(a0) * r0, 0, 0)
				corner(2, fx + tx + cos(a1) * r0, top, fz + tz + sin(a1) * r0, 1, 0)
				corner(3, s.x + cos(a1) * r1, foot, s.z + sin(a1) * r1, 1, 1)
				corner(4, s.x + cos(a0) * r1, foot, s.z + sin(a0) * r1, 0, 1)
				quad.color, quad.alpha, quad.light = BEAM_COLOR, 0.34 * on, 1
				w:quad(p.beam, corners, quad)
			end
		end
		-- A ring of light climbing it.
		do
			local f = (age * 0.025) % 1
			local y = foot + 0.06 + (top - foot - 0.12) * f
			local r = (1.4 + (0.4 - 1.4) * f) * 1.02
			local fade = on * sin(f * math.pi) * reach
			for index = 0, 5 do
				local a0, a1 = index / 6 * 2 * math.pi, (index + 1) / 6 * 2 * math.pi
				local cx, cz = s.x + (fx + tx - s.x) * f, s.z + (fz + tz - s.z) * f
				corner(1, cx + cos(a0) * r, y + 0.05, cz + sin(a0) * r, 0, 0)
				corner(2, cx + cos(a1) * r, y + 0.05, cz + sin(a1) * r, 1, 0)
				corner(3, cx + cos(a1) * r, y - 0.05, cz + sin(a1) * r, 1, 1)
				corner(4, cx + cos(a0) * r, y - 0.05, cz + sin(a0) * r, 0, 1)
				quad.color, quad.alpha, quad.light = BEAM_COLOR, 0.5 * fade, 1
				w:quad(nil, corners, quad)
			end
		end
		if reach >= 1 then
			local g, size = s.y + 0.03, 1.4
			corner(1, s.x - size, g, s.z - size, 0, 0)
			corner(2, s.x + size, g, s.z - size, 1, 0)
			corner(3, s.x + size, g, s.z + size, 1, 1)
			corner(4, s.x - size, g, s.z + size, 0, 1)
			quad.color, quad.alpha, quad.light = BEAM_COLOR, 0.55 * on, 1
			w:quad(p.glow, corners, quad)
		end
	end

	-- The cow, bathed in the beam's light while it is on it.
	local c = cow(s, age)
	if c then
		local lit = cowLight + (1 - cowLight) * on
		local k = c.scale / 16
		-- Each part turns on its own point, given from the body's middle as ModelCow's are.
		local bx, by, bz = apply(c.body, 0, 2 * k, 1 * k)
		put(w, p.body, c.x + bx, c.y + by, c.z + bz, c.body, c.scale, lit, c.alpha)
		local hx, hy, hz = apply(c.body, 0, 3 * k, -9 * k)
		put(w, p.head, c.x + hx, c.y + hy, c.z + hz, c.head, c.scale, lit, c.alpha)
		for index, leg in LEGS do
			local lx, ly, lz = apply(c.body, leg[1] * k, leg[2] * k, leg[3] * k)
			put(w, p.leg, c.x + lx, c.y + ly, c.z + lz, mul(c.body, rotX(c.legs[index])), c.scale, lit, c.alpha)
		end
	end
end

-- What is heard, by the tick it is heard at.
local SOUNDS = {
	{ at = BEAM, sound = "portal.trigger", pitch = 1.8, volume = 0.5, cow = false },
	{ at = HIT + 4, sound = "mob.cowhurt", pitch = 1, volume = 1, cow = true },
	{ at = LIFT + 20, sound = "mob.cowhurt", pitch = 1.2, volume = 0.8, cow = true },
	{ at = TAKEN, sound = "random.pop", pitch = 0.5, volume = 1, cow = false },
	{ at = RISE, sound = "random.fizz", pitch = 0.6, volume = 0.6, cow = false },
}
local heard = { spot = nil :: Spot?, age = -1 }

-- Draws the visit there is, if any, as the frame being drawn sees it.
function visitor.draw(w: any)
	local s = spot
	local time = oxide.world.time()
	if not s or not time or not parts or oxide.player.dimension() ~= 0 then
		return
	end
	local age = time - s.at
	if age < 0 then
		return
	end
	if age >= GONE then
		spot = nil
		return
	end
	local fx, fy, fz = saucer(s, age)
	-- Its own lamps keep it from going quite dark.
	local light = math.max(oxide.world.brightness(fx, math.min(fy, 127), fz) or 0.5, 0.7)
	local cowLight = oxide.world.brightness(s.x, s.y + 1, s.z) or 0.5
	draw(w, s, age, light, cowLight)

	if heard.spot ~= s then
		heard.spot, heard.age = s, age
	end
	for _, sound in SOUNDS do
		if heard.age < sound.at and age >= sound.at then
			local x, y, z = fx, fy, fz
			if sound.cow then
				local c = cow(s, age)
				if c then
					x, y, z = c.x, c.y, c.z
				end
			end
			oxide.audio.play(sound.sound, { x = x, y = y, z = z, volume = sound.volume, pitch = sound.pitch })
		end
	end
	heard.age = age
end

return visitor
