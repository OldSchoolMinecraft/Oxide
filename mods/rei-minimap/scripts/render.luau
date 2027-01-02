-- ReiMinimap's drawing: renderRoundMap, renderSquareMap, renderFullMap and the text under
-- the map. Each follows the original's OpenGL calls in order; the canvas's transforms are
-- OpenGL's, and its mask stands in for the depth buffer the original cut the map out with.

local S = require("state")
local keys = require("keys")
local util = require("util")

local render = {}

local image = util.image
local trunc = util.trunc

-- The original's images. Those it loaded with "%blur%" are smoothed.
local art = {}
local map

function render.load()
	local function blur(name: string)
		return oxide.assets.image(name .. ".png", { filter = "linear" })
	end
	art.roundmapMask = oxide.assets.image("roundmap_mask.png")
	art.squaremapMask = oxide.assets.image("squaremap_mask.png")
	art.roundmap = blur("roundmap")
	art.squaremap = blur("squaremap")
	art.entity = blur("entity")
	art.entity2 = blur("entity2")
	art.mmarrow = blur("mmarrow")
	art.n, art.e, art.w, art.s = blur("n"), blur("e"), blur("w"), blur("s")
	-- Waypoint.FILE and Waypoint.MARKER, by type.
	art.waypoint = { [0] = blur("waypoint"), [1] = blur("waypoint2") }
	art.marker = { [0] = blur("marker"), [1] = blur("marker2") }
	-- GLTextureBufferedImage.create(256, 256).
	map = oxide.world.map(256)
	render.map = map
end

-- Mobs that are an EntityMob: the monster, creeper, skeleton, spider, giant, zombie and
-- zombie pigman. A ghast is not one, and the original never showed it.
local MOBS = { [49] = true, [50] = true, [51] = true, [52] = true, [53] = true, [54] = true, [57] = true }

-- getEntityColor: 0xRRGGBB, or nil for an entity that is not shown.
local function entityColor(entity): number?
	local kind = entity.kind
	if kind == "player" then
		return if S.visibleEntityPlayer then 0x00FFFF else nil
	elseif kind == "squid" then
		return if S.visibleEntitySquid then 0x004080 else nil
	elseif kind == "animal" then
		return if S.visibleEntityAnimal then 0xFFFFFF else nil
	elseif kind == "slime" then
		return if S.visibleEntitySlime then 0x60A060 else nil
	elseif kind == "mob" and MOBS[entity.species] then
		return if S.visibleEntityMob then 0xFF0000 else nil
	end
	return nil
end

-- What the radar may show: a world can hold thousands of arrows besides.
local LIVING = { "player", "animal", "mob", "slime", "squid" }

local function pointColor(pt): number
	local function byte(v: number): number
		return math.clamp(math.floor(v * 255 + 0.5), 0, 255)
	end
	return byte(pt.red) * 65536 + byte(pt.green) * 256 + byte(pt.blue)
end

local corners = table.create(16, 0)

-- The map's picture over the square from (x1, y1) to (x2, y2). The original's four
-- vertices: the texture lies on its side, east at the top of the screen.
local function drawMap(d, x1: number, y1: number, x2: number, y2: number, u1: number, v1: number, u2: number, v2: number)
	map:set_filter(if S.filtering then "linear" else "nearest")
	corners[1], corners[2], corners[3], corners[4] = x1, y2, u2, v2
	corners[5], corners[6], corners[7], corners[8] = x2, y2, u2, v1
	corners[9], corners[10], corners[11], corners[12] = x2, y1, u1, v1
	corners[13], corners[14], corners[15], corners[16] = x1, y1, u1, v2
	d:quad(map, corners, 0xFFFFFF, if S.mapTransparency then 0.7 else 1.0)
end

-- How far the player has walked from the middle of the picture, in its texels' share.
local function slide(): (number, number)
	local lastX, lastZ = map:drawn()
	return (S.posX - lastX) * (1.0 / 256.0), (S.posZ - lastZ) * (1.0 / 256.0)
end

local function renderRoundMap(d, x: number, y: number)
	local yaw = S.yaw
	local zoom = S.currentZoom
	d:push()
	d:translate(x, y)
	d:rotate(90.0 - yaw)
	d:translate(-x, -y)
	d:mask(art.roundmapMask, x - 32, y - 32, 64, 64)
	local a = 0.25 / zoom
	local slideX, slideY = slide()
	drawMap(d, x - 32, y - 32, x + 32, y + 32, 0.5 - a + slideX, 0.5 - a + slideY, 0.5 + a + slideX, 0.5 + a + slideY)
	d:pop()
	if S.visibleEntitiesRadar then
		for _, entity in oxide.entities.list(LIVING) do
			local color = entityColor(entity)
			if color then
				local wayX = S.posX - entity.x
				local wayZ = S.posZ - entity.z
				local locate = math.deg(math.atan2(wayX, wayZ))
				local distance = math.sqrt(wayX * wayX + wayZ * wayZ) * zoom * 0.5
				if distance < 29.0 then
					local alpha = math.max(0.2, 1.0 - math.abs(S.posY - entity.y) * 0.04)
					local turn = -locate - yaw + 180.0
					d:push()
					d:translate(x, y)
					d:rotate(turn)
					d:translate(0.0, -distance)
					d:rotate(-turn)
					d:translate(0.0, distance)
					d:translate(-x, -y)
					d:translate(0.0, -distance)
					if S.configEntityDirection then
						d:translate(x, y)
						d:rotate(entity.yaw - yaw)
						d:translate(-x, -y)
						image(d, art.entity2, x, y, 8.0, 8.0, color, alpha)
					else
						image(d, art.entity, x, y, 8.0, 8.0, color, alpha)
					end
					d:pop()
				end
			end
		end
	end
	d:unmask()
	image(d, art.roundmap, x, y, 64.0, 64.0, 0xFFFFFF, if S.mapTransparency then 0.7 else 1.0)
	if S.visibleWaypoints then
		for _, pt in S.wayPts do
			if pt.enable then
				local wayX = S.posX - pt.x - 0.5
				local wayZ = S.posZ - pt.z - 0.5
				local locate = math.deg(math.atan2(wayX, wayZ))
				local distance = math.sqrt(wayX * wayX + wayZ * wayZ) * zoom * 0.5
				local turn = -locate - yaw + 180.0
				d:push()
				if distance < 31.0 then
					local alpha = math.min(1.0, math.max(0.4, (distance - 1.0) * 0.5))
					d:translate(x, y)
					d:rotate(turn)
					d:translate(0.0, -distance)
					d:rotate(-turn)
					d:translate(0.0, distance)
					d:translate(-x, -y)
					d:translate(0.0, -distance)
					image(d, art.waypoint[pt.type], x, y, 8.0, 8.0, pointColor(pt), alpha)
				else
					d:translate(x, y)
					d:rotate(turn)
					d:translate(-x, -y)
					d:translate(0.0, -34.0)
					image(d, art.marker[pt.type], x, y, 8.0, 8.0, pointColor(pt), 1.0)
				end
				d:pop()
			end
		end
	end
	local s = math.sin(math.rad(yaw)) * 28.0
	local c = math.cos(math.rad(yaw)) * 28.0
	image(d, art.n, x + c, y - s, 8.0, 8.0)
	image(d, art.w, x - s, y - c, 8.0, 8.0)
	image(d, art.s, x - c, y + s, 8.0, 8.0)
	image(d, art.e, x + s, y + c, 8.0, 8.0)
end

local function renderSquareMap(d, x: number, y: number)
	local zoom = S.currentZoom
	d:mask(art.squaremapMask, x - 32, y - 32, 64, 64)
	local a = 0.25 / zoom
	local slideX, slideY = slide()
	drawMap(d, x - 32, y - 32, x + 32, y + 32, 0.5 - a + slideX, 0.5 - a + slideY, 0.5 + a + slideX, 0.5 + a + slideY)
	if S.visibleEntitiesRadar then
		for _, entity in oxide.entities.list(LIVING) do
			local color = entityColor(entity)
			if color then
				local wayX = (S.posX - entity.x) * zoom * 0.5
				local wayZ = (S.posZ - entity.z) * zoom * 0.5
				if math.max(math.abs(wayX), math.abs(wayZ)) < 31.0 then
					local alpha = math.max(0.2, 1.0 - math.abs(S.posY - entity.y) * 0.04)
					if S.configEntityDirection then
						d:push()
						d:translate(x + wayZ, y - wayX)
						d:rotate(entity.yaw - 90.0)
						d:translate(-x - wayZ, -y + wayX)
						image(d, art.entity2, x + wayZ, y - wayX, 8.0, 8.0, color, alpha)
						d:pop()
					else
						image(d, art.entity, x + wayZ, y - wayX, 8.0, 8.0, color, alpha)
					end
				end
			end
		end
	end
	d:unmask()
	image(d, art.squaremap, x, y, 64.0, 64.0, 0xFFFFFF, if S.mapTransparency then 0.7 else 1.0)
	if S.visibleWaypoints then
		for _, pt in S.wayPts do
			if pt.enable then
				local wayX = (S.posX - pt.x - 0.5) * zoom * 0.5
				local wayZ = (S.posZ - pt.z - 0.5) * zoom * 0.5
				local locate = math.deg(math.atan2(wayX, wayZ))
				local reach = math.max(math.abs(wayX), math.abs(wayZ))
				if reach < 31.0 then
					local alpha = math.min(1.0, math.max(0.4, (reach - 1.0) * 0.5))
					image(d, art.waypoint[pt.type], x + wayZ, y - wayX, 8.0, 8.0, pointColor(pt), alpha)
				else
					local t = 34.0 / reach
					wayX *= t
					wayZ *= t
					local hypot = math.sqrt(wayX * wayX + wayZ * wayZ)
					d:push()
					d:translate(x, y)
					d:rotate(-locate + 90.0)
					d:translate(-x, -y)
					d:translate(0.0, -hypot)
					image(d, art.marker[pt.type], x, y, 8.0, 8.0, pointColor(pt), 1.0)
					d:pop()
				end
			end
		end
	end
	image(d, art.n, x, y - 28, 8.0, 8.0)
	image(d, art.s, x, y + 28, 8.0, 8.0)
	image(d, art.w, x - 28, y, 8.0, 8.0)
	image(d, art.e, x + 28, y, 8.0, 8.0)
	d:push()
	d:translate(x, y)
	d:rotate(S.yaw - 90.0)
	d:translate(-x, -y)
	image(d, art.mmarrow, x, y, 4.0, 4.0)
	d:pop()
end

local function renderFullMap(d)
	local centerX = d.width * 0.5
	local centerY = d.height * 0.5
	local slideX, slideY = slide()
	drawMap(
		d,
		centerX - 120.0,
		centerY - 120.0,
		centerX + 120.0,
		centerY + 120.0,
		1.0 / 32.0 + slideX,
		1.0 / 32.0 + slideY,
		0.96875 + slideX,
		0.96875 + slideY
	)
	if S.visibleEntitiesRadar then
		for _, entity in oxide.entities.list(LIVING) do
			local color = entityColor(entity)
			if color then
				local wayX = S.posX - entity.x
				local wayZ = S.posZ - entity.z
				if math.max(math.abs(wayX), math.abs(wayZ)) < 114.0 then
					local alpha = math.max(0.2, 1.0 - math.abs(S.posY - entity.y) * 0.04)
					if S.configEntityDirection then
						d:push()
						d:translate(centerX + wayZ, centerY - wayX)
						d:rotate(entity.yaw - 90.0)
						d:translate(-centerX - wayZ, -centerY + wayX)
						image(d, art.entity2, centerX + wayZ, centerY - wayX, 8.0, 8.0, color, alpha)
						d:pop()
					else
						image(d, art.entity, centerX + wayZ, centerY - wayX, 8.0, 8.0, color, alpha)
					end
				end
			end
		end
	end
	image(d, art.n, centerX, centerY - 104.0, 16.0, 16.0)
	image(d, art.s, centerX, centerY + 104.0, 16.0, 16.0)
	image(d, art.w, centerX - 104.0, centerY, 16.0, 16.0)
	image(d, art.e, centerX + 104.0, centerY, 16.0, 16.0)
	d:push()
	d:translate(centerX, centerY)
	d:rotate(S.yaw - 90.0)
	d:translate(-centerX, -centerY)
	image(d, art.mmarrow, centerX, centerY, 8.0, 8.0)
	d:pop()
	if S.visibleWaypoints then
		for _, pt in S.wayPts do
			if pt.enable then
				local wayX = S.posX - pt.x - 0.5
				local wayZ = S.posZ - pt.z - 0.5
				local locate = math.deg(math.atan2(wayX, wayZ))
				local reach = math.max(math.abs(wayX), math.abs(wayZ))
				if reach < 114.0 then
					local alpha = math.min(1.0, math.max(0.4, (reach - 1.0) * 0.5))
					image(d, art.waypoint[pt.type], centerX + wayZ, centerY - wayX, 8.0, 8.0, pointColor(pt), alpha)
					-- Holding the zoom key names the waypoints.
					if keys.isKeyDown(keys.TOGGLE_ZOOM) and pt.name ~= "" then
						local width = d:measure(pt.name)
						local px = trunc(centerX + wayZ)
						local py = trunc(centerY - wayX)
						local x1 = px - util.half(width)
						local x2 = x1 + width
						local y1 = py - 15
						local y2 = py - 5
						d:rect(x1 - 1, y1, x2 + 1 - (x1 - 1), y2 - y1, 0x000000, 0.627451)
						d:text(x1, y1 + 1, pt.name, if pt.type == 0 then 0xFFFFFF else 0xFF0000)
					end
				else
					local t = 117.0 / reach
					wayX *= t
					wayZ *= t
					local hypot = math.sqrt(wayX * wayX + wayZ * wayZ)
					d:push()
					d:translate(centerX, centerY)
					d:rotate(-locate + 90.0)
					d:translate(-centerX, -centerY)
					d:translate(0.0, -hypot)
					image(d, art.marker[pt.type], centerX, centerY, 8.0, 8.0, pointColor(pt), 1.0)
					d:pop()
				end
			end
		end
	end
end

-- Not the original's: the waypoints named where they are in the world, with how far off
-- each is, as Oxide's own minimap marked them. The label's place, size and colours are
-- that minimap's (`ui/minimap.rs`, append_world_markers). They follow the waypoints on
-- the map: the Toggle Waypoints key hides both, and a waypoint switched off has neither.
local function drawWorldMarkers(d)
	if not S.visibleWaypoints or S.guiScreen ~= nil or not oxide.has("camera.project") then
		return
	end
	for _, pt in S.wayPts do
		if pt.enable then
			-- A waypoint's y is where the eyes were: the mark sits a little over the head.
			local x, y, distance = oxide.camera.project(pt.x + 0.5, pt.y + 0.25, pt.z + 0.5)
			-- Not behind the player, and not at the very edge of the screen.
			if x and math.abs(x / d.width * 2 - 1) <= 0.85 and math.abs(1 - y / d.height * 2) <= 0.82 then
				local label = string.format("%s (%dm)", pt.name, math.floor(distance + 0.5))
				local width = d:measure(label)
				d:rect(x - (width + 6) / 2, y - 18, width + 6, 11, 0x0F0A1A, 0.7)
				d:text(math.floor(x) - math.floor(width / 2), y - 16, label, 0xF5CCFF)
				d:rect(x - 1, y - 5, 2, 4, 0xEB85FF)
			end
		end
	end
end

-- The HUD layer: what onTickInGame drew once the map's picture was there.
function render.draw(d)
	if not S.drawn then
		return
	end
	-- Not the original's: the F3 screen is left clear to be read. Its text fills the top
	-- corners, where the map is, and the performance panel the right side.
	if oxide.has("client.debug_shown") and oxide.client.debug_shown() then
		return
	end
	drawWorldMarkers(d)
	if map:drawn() == nil then
		return
	end
	local scWidth, scHeight = d.width, d.height
	local scaleFactor = oxide.client.gui_scale()
	-- The text is drawn at half the GUI's scale, rounded up.
	local scale = math.floor((scaleFactor + 1) / 2)
	-- The lines under a map at the bottom of the screen lift it clear of them.
	local lift = math.floor(
		scale
			* ((if S.showMenuKey or S.showCoordinate then 2 else 0) + (if S.showMenuKey then 9 else 0) + (if S.showCoordinate then 18 else 0))
			/ scaleFactor
	)
	local x, y
	if S.mapPosition == 0 then
		x, y = 37, 37
	elseif S.mapPosition == 1 then
		x, y = 37, scHeight - 37 - lift
	elseif S.mapPosition == 3 then
		x, y = scWidth - 37, scHeight - 37 - lift
	else
		x, y = scWidth - 37, 37
	end
	if S.fullmap then
		renderFullMap(d)
	elseif S.roundmap then
		renderRoundMap(d, x, y)
	else
		renderSquareMap(d, x, y)
	end
	local scalef = 1.0 / scaleFactor * scale
	d:push()
	d:scale(scalef, scalef)
	local alpha = math.floor(S.zoomVisible * 255.0)
	if not S.fullmap and alpha > 0 then
		local text = string.format("%2.2fx", S.currentZoom)
		local width = d:measure(text)
		d:text(trunc((x + 30) / scalef - width), trunc((y + 26) / scalef), text, 0xFFFFFF, { alpha = math.min(alpha, 255) / 255 })
	end
	if S.showCoordinate then
		local posX = math.floor(S.posX)
		local posY = math.floor(S.feetY)
		local posZ = math.floor(S.posZ)
		local cx = (if S.fullmap then scWidth * 0.5 else x) / scalef
		local cy = (if S.fullmap then scHeight * 0.5 + 16.0 else y + 32) / scalef
		local text = string.format("%+d, %+d", posX, posZ)
		d:text(trunc(cx - d:measure(text) * 0.5), trunc(cy + 2.0), text, 0xFFFFFF)
		text = string.format("%d", posY)
		d:text(trunc(cx - d:measure(text) * 0.5), trunc(cy + 11.0), text, 0xFFFFFF)
	end
	if S.showMenuKey and not S.fullmap then
		local text = string.format("Menu: %s key", keys.getKeyName(keys.MENU_KEY))
		local width = d:measure(text)
		d:text(trunc((x + 32) / scalef - width), trunc((y + 32) / scalef) + (if S.showCoordinate then 20 else 2), text, 0xFFFFFF)
	end
	d:pop()
end

return render
