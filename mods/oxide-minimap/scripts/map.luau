--!strict
-- The map on the HUD: the land's picture, its frame, the waypoints, the radar and the player's
-- marker, and the waypoints' marks in the world. All of it is measured in units of the map's
-- own scale, which need not be the GUI's.

local access = require("access")
local keys = require("keys")
local settings = require("settings")
local waypoints = require("waypoints")

local now = settings.now

local map = {
	-- Another map has this one's place.
	aside = false,
}

local BACKGROUND = 0x09141A
local EYES = 1.62
-- The frame's pictures are 2 units wider than the map on each side.
local RIM = 2

local large = false
-- The zoom as it glides to the one chosen, and until when it is written over the map.
local zoom: number? = nil
local zoomAt = 0
local zoomUntil = 0

------------------------------------------------------------------------------------------
-- The picture of the land

type Picture = { map: Map, side: number, mode: string, dimension: number, count: number }

-- The game draws a map 256 blocks across, or one of 512 for the widest views.
local maps: { [number]: Map } = {}
local shown: Picture? = nil
local coming: Picture? = nil
local askedAt = 0

function map.forget()
	shown, coming = nil, nil
	zoom = nil
end

local function count(of: Map): number
	local _, _, pictures = of:drawn()
	return pictures or 0
end

-- Has the land about the player drawn again when it must be: `extent` blocks out from them
-- are seen.
local function survey(x: number, y: number, z: number, dimension: number, extent: number)
	if coming and not coming.map:busy() then
		if count(coming.map) ~= coming.count then
			shown = coming
		end
		coming = nil
	end
	if coming then
		return
	end
	local cave = now.cave and access.allows("cave")
	-- The cave view is of the player's level, and the Nether is read from it down.
	local level = if cave then math.floor(y + EYES) elseif dimension == -1 then math.floor(y) else 64
	local mode = `{cave}/{level}/{now.relief}/{now.biome}/{now.depth}/{now.lighting}/{now.snow}/{now.slime}`
	local side = math.clamp(math.ceil((math.ceil(extent * 2) + 24) / 16) * 16, 48, 384)
	if shown and shown.dimension == dimension and shown.mode == mode then
		local cx, cz = shown.map:drawn()
		local walked = math.max(math.abs((cx or 0) - math.floor(x)), math.abs((cz or 0) - math.floor(z)))
		local covered = walked + extent + 3 <= shown.side / 2
		if covered and (not shown.map:stale() or oxide.timer.now() - askedAt < 0.3) then
			return
		end
	end
	if shown and shown.dimension ~= dimension then
		shown = nil
	end
	local texels = if side <= 256 then 256 else 512
	local target = maps[texels]
	if not target then
		target = oxide.world.map(texels)
		maps[texels] = target
	end
	local before = count(target)
	if
		target:render({
			x = x,
			y = level,
			z = z,
			radius = math.ceil(side / 32),
			style = "pack",
			background = BACKGROUND,
			mode = if cave then "cave" else "surface",
			lighting = if now.lighting then "dynamic" else "none",
			undulate = now.relief,
			transparency = now.depth,
			environment = now.biome,
			hide_snow = not now.snow,
			slime = now.slime,
		})
	then
		askedAt = oxide.timer.now()
		coming = { map = target, side = side, mode = mode, dimension = dimension, count = before }
	end
end

------------------------------------------------------------------------------------------
-- Drawing

local function rotate(x: number, y: number, angle: number): (number, number)
	local sin, cos = math.sin(angle), math.cos(angle)
	return cos * x - sin * y, sin * x + cos * y
end

local corners = table.create(16, 0)

-- A flat shape about a point, turned by `angle`: a fan from its first corner, a quad at a time.
local function polygon(
	d: Canvas,
	points: { { number } },
	cx: number,
	cy: number,
	angle: number,
	size: number,
	rgb: number,
	alpha: number
)
	local function place(at: number, point: { number })
		local x, y = rotate(point[1] * size, point[2] * size, angle)
		corners[at * 4 + 1], corners[at * 4 + 2] = cx + x, cy + y
		corners[at * 4 + 3], corners[at * 4 + 4] = 0, 0
	end
	for second = 2, #points - 1, 2 do
		place(0, points[1])
		place(1, points[second])
		place(2, points[second + 1])
		place(3, points[math.min(second + 2, #points)])
		d:quad(nil, corners, rgb, alpha)
	end
end

local function ring(d: Canvas, cx: number, cy: number, size: number, rgb: number)
	local SIDES = 20
	for side = 0, SIDES - 1 do
		local from, to = math.pi * 2 * side / SIDES, math.pi * 2 * (side + 1) / SIDES
		for at, place in { { 4.1, from }, { 3.45, from }, { 3.45, to }, { 4.1, to } } do
			local base = (at - 1) * 4
			corners[base + 1] = cx + math.cos(place[2]) * place[1] * size
			corners[base + 2] = cy + math.sin(place[2]) * place[1] * size
			corners[base + 3], corners[base + 4] = 0, 0
		end
		d:quad(nil, corners, rgb)
	end
end

-- The player's marker as it is chosen, for the map and for the options' preview.
function map.marker(d: Canvas, cx: number, cy: number, heading: number, size: number)
	local rgb = settings.COLORS[now.color].rgb
	polygon(d, settings.SHAPES[now.shape].points, cx, cy, heading, size, rgb, 1)
	if now.shape == settings.HEAD_ARROW then
		ring(d, cx, cy, size, rgb)
		d:head(oxide.client.username(), cx, cy, 4.5 * size)
	end
end

-- Text about `x`, from `y` down, at `size` times the font's own. As the game's centred text it
-- starts on a whole unit.
local function centred(d: Canvas, text: string, x: number, y: number, size: number, rgb: number)
	d:push()
	d:translate(x, y)
	d:scale(size)
	d:translate(-x, -y)
	d:text(math.floor(x) - math.floor(d:measure(text) / 2), math.floor(y), text, rgb)
	d:pop()
end

local frames: { [string]: Image } = {}

local function frameImage(kind: string, scale: number): Image
	local name = `{kind}-{math.clamp(math.ceil(scale), 1, 8)}.png`
	local image = frames[name]
	if not image then
		image = oxide.assets.image(name)
		frames[name] = image
	end
	return image
end

-- The square frame from its picture: corners of 8 units with one between them, stretched.
local function squareFrame(d: Canvas, left: number, top: number, width: number, scale: number)
	local image = frameImage("square", scale)
	local low, high = 8 / 17, 9 / 17
	local x, y, span = left - RIM, top - RIM, width + RIM * 2 - 16
	local steps = { { 0, 8, 0, low }, { 8, span, low, high }, { 8 + span, 8, high, 1 } }
	for row, down in steps do
		for column, across in steps do
			if row ~= 2 or column ~= 2 then
				d:image(image, x + across[1], y + down[1], across[2], down[2], {
					u0 = across[3],
					v0 = down[3],
					u1 = across[4],
					v1 = down[4],
				})
			end
		end
	end
end

local MONSTERS = { [48] = true, [49] = true, [50] = true, [51] = true, [52] = true, [53] = true, [54] = true, [56] = true, [57] = true }
-- The option that shows each kind of entity, and the kind's colour.
local KINDS = {
	player = { "players", 0x00FFFF },
	animal = { "animals", 0xFFFFFF },
	mob = { "mobs", 0xFF0000 },
	slime = { "slimes", 0x5EA15E },
	squid = { "squid", 0x004080 },
} :: { [string]: { any } }

local function textScale(size: number, scale: number): number
	return math.max(({ 0.5, 0.75, 1 })[size], 0.625 / scale)
end

local function drawRadar(d: Canvas, cx: number, cy: number, radius: number, blocks: number, basis: number, round: boolean, px: number, py: number, pz: number)
	local headSize = ({ 4, 6, 8 })[now.playerSize]
	-- Only the kinds that are shown: a world can hold thousands of arrows.
	local shown = {}
	for name, kind in KINDS do
		if now[kind[1]] and access.allows(name) then
			table.insert(shown, name)
		end
	end
	for _, entity in oxide.entities.list(shown) do
		local kind = KINDS[entity.kind]
		if
			kind
			and not entity.invisible
			and not entity.dying
			and (entity.kind ~= "mob" or MONSTERS[entity.species or 0])
		then
			local player = entity.kind == "player"
			local x, y = rotate(entity.x - px, entity.z - pz, -basis)
			x *= blocks
			y *= blocks
			local margin = if player then headSize * (if round then math.sqrt(0.5) else 0.5) + 1.5 else 2
			local reach = if round then math.sqrt(x * x + y * y) else math.max(math.abs(x), math.abs(y))
			if reach < radius - margin then
				-- Fainter the further above or below the player it is.
				local alpha = math.max(1 - math.abs(entity.y - py) * 0.04, 0.2)
				if player then
					d:head(entity.name or "", cx + x, cy + y, headSize, alpha)
				elseif now.headings then
					local turn = math.rad(entity.yaw) + math.pi - basis
					polygon(d, settings.SHAPES[1].points, cx + x, cy + y, turn, 0.55, kind[2], alpha)
				else
					d:rect(cx + x - 1.5, cy + y - 1.5, 3, 3, kind[2], alpha)
				end
			end
		end
	end
end

local function drawWaypoints(d: Canvas, cx: number, cy: number, radius: number, blocks: number, basis: number, round: boolean, px: number, pz: number, dimension: number)
	for _, point in waypoints.list do
		if point.dimension == dimension then
			local x, y = rotate(point.x + 0.5 - px, point.z + 0.5 - pz, -basis)
			x *= blocks
			y *= blocks
			-- One off the map is held at its edge.
			local reach = if round then math.sqrt(x * x + y * y) else math.max(math.abs(x), math.abs(y))
			local held = (radius - 8) / math.max(reach, radius - 8)
			x, y = cx + x * held, cy + y * held
			d:rect(x - 2, y - 2, 4, 4, 0x211F33)
			d:rect(x - 1, y - 1, 2, 2, 0xEB85FF)
			if large and reach < radius - 8 then
				centred(d, point.name, x, y + 4, 1, 0xF5CCFF)
			end
		end
	end
end

-- The waypoints named where they are in the world, with how far off each is.
local function drawMarks(d: Canvas, dimension: number)
	for _, point in waypoints.list do
		if point.dimension == dimension then
			local x, y, distance = oxide.camera.project(point.x + 0.5, point.y + 1.25, point.z + 0.5)
			-- Not behind the player, nor at the very edge of the screen.
			if x and y and distance and math.abs(x / d.width * 2 - 1) <= 0.85 and math.abs(1 - y / d.height * 2) <= 0.82 then
				local label = `{point.name} ({math.floor(distance + 0.5)}m)`
				local width = d:measure(label) + 6
				d:rect(x - width / 2, y - 18, width, 11, 0x0F0A1A, 0.7)
				centred(d, label, x, y - 16, 1, 0xF5CCFF)
				d:rect(x - 1, y - 5, 2, 4, 0xEB85FF)
			end
		end
	end
end

-- The zoom on its way to the one chosen.
local function glide(): number
	local time = oxide.timer.now()
	local target = settings.ZOOMS[now.zoom]
	local at = zoom or target
	at += (target - at) * math.min(4 * math.max(time - zoomAt, 0), 1)
	if math.abs(at - target) < 0.0005 then
		at = target
	end
	zoom, zoomAt = at, time
	return at
end

local disc: Image? = nil

local function drawMap(d: Canvas, px: number, py: number, pz: number, dimension: number, scale: number)
	local pixelsX, pixelsY = oxide.client.window_size()
	local width, height = math.ceil(pixelsX / scale), math.ceil(pixelsY / scale)
	local round = now.round and not large
	local hint = now.menuHint and not large
	local coordinateScale = textScale(now.coordinateSize, scale)
	local hintScale = textScale(now.menuHintSize, scale)
	local coordinateHeight = if now.coordinates then 9 * coordinateScale else 0
	local captionHeight = coordinateHeight
		+ (if hint then 9 * hintScale else 0)
		+ (if now.coordinates or hint then 3 else 0)
	local side = if large
		then math.max(math.min(240, width - 8, height - 50), 1)
		else math.min(64, width - 8, height - 10 - captionHeight)
	if side < 20 then
		return
	end
	local radius = side / 2
	local left, top
	if large then
		left, top = (width - side) / 2, (height - side) / 2 - 8
	else
		left = if now.corner % 2 == 1 then 5 else width - side - 5
		top = if now.corner <= 2 then 5 else height - side - 5 - captionHeight
	end
	-- On a whole pixel, as the frame's picture is drawn for.
	left, top = math.floor(left * scale + 0.5) / scale, math.floor(top * scale + 0.5) / scale
	local cx, cy = left + radius, top + radius

	local factor = glide()
	local span = if large then 240 else 128 / factor
	local blocks = side / span
	local turning = now.headingUp and not large
	local yaw = oxide.player.look() or 0
	local basis = if turning then math.rad(yaw + 180) else 0
	survey(px, py, pz, dimension, span * 0.5 * (if turning and not round then math.sqrt(2) else 1))

	-- The land, in the map's shape; the frame lies over its edge.
	local opacity = if now.transparent then 0.7 else 1
	local reach = if round then radius + 0.75 else radius
	if round then
		disc = disc or oxide.assets.image("disc.png")
		d:mask(disc :: Image, cx - reach, cy - reach, reach * 2, reach * 2, "solid")
	end
	if shown then
		local picture = shown.map
		local centreX, centreZ = picture:drawn()
		local texels = picture.width
		local offsetX = px - (centreX or 0) + texels / 2
		local offsetZ = pz - (centreZ or 0) + texels / 2
		picture:set_filter(if now.filtering then "sharp" else "nearest")
		for at, corner in { { -1, 1 }, { 1, 1 }, { 1, -1 }, { -1, -1 } } do
			local x, y = corner[1] * reach, corner[2] * reach
			local u, v = rotate(x, y, basis)
			local base = (at - 1) * 4
			corners[base + 1], corners[base + 2] = cx + x, cy + y
			corners[base + 3] = (offsetX + u / blocks) / texels
			corners[base + 4] = (offsetZ + v / blocks) / texels
		end
		d:quad(picture, corners, 0xFFFFFF, opacity)
	else
		d:rect(cx - reach, cy - reach, reach * 2, reach * 2, BACKGROUND, opacity)
	end
	if round then
		d:unmask()
		local whole = side + RIM * 2
		d:image(frameImage("round", scale), left - RIM, top - RIM, whole, whole, {
			filter = if side == 64 then "nearest" else "linear",
		})
	else
		squareFrame(d, left, top, side, scale)
	end

	if now.waypoints then
		drawWaypoints(d, cx, cy, radius, blocks, basis, round, px, pz, dimension)
	end
	if now.radar and access.allows("radar") then
		drawRadar(d, cx, cy, radius, blocks, basis, round, px, py, pz)
	end
	map.marker(d, cx, cy, math.rad(yaw + 180) - basis, 1)

	local compass = textScale(now.compassSize, scale)
	for _, point in { { "N", 0, -1 }, { "E", 1, 0 }, { "S", 0, 1 }, { "W", -1, 0 } } :: { { any } } do
		local x, y = rotate(point[2], point[3], -basis)
		local rgb = if point[1] == "N" then 0xA6F0FF else 0xFFFFFF
		centred(d, point[1], cx + x * (radius - 5), cy + y * (radius - 5) - 4 * compass, compass, rgb)
	end

	-- A line under the map, held on the screen.
	local function caption(text: string, y: number, size: number, rgb: number)
		local textWidth = math.max(d:measure(text), 1)
		size = math.min(size, (width - 6) / textWidth)
		local padding = math.min(textWidth * size / 2 + 3, width / 2)
		centred(d, text, math.clamp(cx, padding, width - padding), y, size, rgb)
	end
	local below = top + side + 5
	if now.coordinates then
		local text = string.format("X %+d  Y %d  Z %+d", math.floor(px), math.floor(py), math.floor(pz))
		caption(text, below, coordinateScale, 0xFFFFFF)
	end
	if hint then
		caption(keys.label("menu") .. " / Map", below + coordinateHeight, hintScale, 0xB0D9E6)
	end
	if oxide.timer.now() < zoomUntil and not large then
		local text = string.format("%.2fx", factor)
		local textWidth = d:measure(text) + 6
		d:rect(cx - textWidth / 2, top + 14, textWidth, 11, 0x081C26, 0.83)
		caption(text, top + 16, 1, 0xFFFFFF)
	end
	if large and now.cave and access.allows("cave") then
		centred(d, `Cave level {math.floor(py + EYES)}`, cx, top - 11, 1, 0xCCFFCC)
	end
end

function map.draw(d: Canvas)
	local screen = oxide.client.screen()
	-- The pointer being free without a screen is not a screen. The F3 screen has the corners
	-- to itself.
	if map.aside or not now.enabled or (screen ~= nil and screen ~= "released") or oxide.client.debug_shown() then
		return
	end
	local x, y, z = oxide.player.position()
	if not x or not y or not z then
		return
	end
	local dimension = oxide.player.dimension() or 0
	if now.waypoints then
		drawMarks(d, dimension)
	end
	local gui = oxide.client.gui_scale()
	local scale = if now.scale == 1 then gui elseif now.scale == 2 then math.ceil(gui / 2) else now.scale - 1
	d:push()
	d:scale(scale / gui)
	drawMap(d, x, y, z, dimension, scale)
	d:pop()
end

function map.showZoom()
	zoomUntil = oxide.timer.now() + 3
end

function map.toggleLarge()
	large = not large
end

return map
