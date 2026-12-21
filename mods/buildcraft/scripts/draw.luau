--!strict
-- What BuildCraft draws each frame rather than as blocks: the items in pipes (RenderPipe's
-- dummy EntityItems) and the engines (RenderEngine: a base, a moving plate, the bellows
-- between and a trunk coloured by its heat), from the model sheets of BuildCraft's own.

local ids = require("ids")
local pipes = require("pipes")
local engines = require("engines")
local factory = require("factory")
local quarry = require("quarry")
local silicon = require("silicon")
local fluidpipes = require("fluidpipes")
local B = ids.block

local draw = {}

-- DefaultProps.PIPE_CONTENTS_RENDER_DIST, and as far for engines.
local REACH = 24

-- When the world last ticked, so what moves is drawn between its ticks.
local ticked_at = 0

local images: any = {}

-- RenderEngine.angleMap's turn of the model: a model point, its y the engine's way, to the
-- world for each orientation.
local function turn(orientation: number, x: number, y: number, z: number): (number, number, number)
	if orientation == ids.DOWN then
		return x, -y, -z
	elseif orientation == ids.NORTH then
		return x, z, -y
	elseif orientation == ids.SOUTH then
		return x, -z, y
	elseif orientation == ids.EAST then
		return y, -x, z
	elseif orientation == ids.WEST then
		return -y, x, z
	end
	return x, y, z
end

-- A ModelBox of RenderEngine's: `size` pixels from `low`, in pixels from the block's middle,
-- its faces read from the sheet at `(u, v)` as ModelBox lays them out, shifted `lift`
-- pixels along the engine's way.
local function model_box(
	w: any,
	image: any,
	sheet: { number },
	engine: engines.Engine,
	low: { number },
	size: { number },
	u: number,
	v: number,
	lift: number,
	light: number
)
	local cx, cy, cz = engine.x + 0.5, engine.y + 0.5, engine.z + 0.5
	local function at(px: number, py: number, pz: number): (number, number, number)
		local x, y, z = turn(engine.orientation, px / 16, (py + lift) / 16, pz / 16)
		return cx + x, cy + y, cz + z
	end
	local x0, y0, z0 = low[1], low[2], low[3]
	local x1, y1, z1 = x0 + size[1], y0 + size[2], z0 + size[3]
	local dx, dy, dz = size[1], size[2], size[3]
	local W, H = sheet[1], sheet[2]
	-- Each face: four corners round it and the part of the sheet it shows.
	local faces = {
		-- +x and -x
		{ { x1, y0, z0 }, { x1, y0, z1 }, { x1, y1, z1 }, { x1, y1, z0 }, u + dz + dx, v + dz, dz, dy },
		{ { x0, y0, z1 }, { x0, y0, z0 }, { x0, y1, z0 }, { x0, y1, z1 }, u, v + dz, dz, dy },
		-- -y and +y
		{ { x0, y0, z0 }, { x1, y0, z0 }, { x1, y0, z1 }, { x0, y0, z1 }, u + dz, v, dx, dz },
		{ { x0, y1, z1 }, { x1, y1, z1 }, { x1, y1, z0 }, { x0, y1, z0 }, u + dz + dx, v, dx, dz },
		-- -z and +z
		{ { x0, y0, z0 }, { x0, y1, z0 }, { x1, y1, z0 }, { x1, y0, z0 }, u + dz, v + dz, dx, dy },
		{ { x1, y0, z1 }, { x1, y1, z1 }, { x0, y1, z1 }, { x0, y0, z1 }, u + dz + dx + dz, v + dz, dx, dy },
	}
	local look = { light = light }
	for _, face in faces do
		local fu, fv, fw, fh = face[5] / W, face[6] / H, face[7] / W, face[8] / H
		local uvs = { { fu, fv }, { fu + fw, fv }, { fu + fw, fv + fh }, { fu, fv + fh } }
		local corners = {}
		for n = 1, 4 do
			local p = face[n]
			local x, y, z = at(p[1], p[2], p[3])
			table.insert(corners, x)
			table.insert(corners, y)
			table.insert(corners, z)
			table.insert(corners, uvs[n][1])
			table.insert(corners, uvs[n][2])
		end
		w:quad(image, corners, look)
	end
end

-- RenderEngine.render for one engine, `progress` through its stroke.
local function engine(w: any, e: engines.Engine, progress: number, light: number)
	local sheet = { 64, 32 }
	local step = if progress > 0.5 then 7.99 - (progress - 0.5) * 2 * 7.99 else progress * 2 * 7.99
	local base = images.bases[e.kind]
	model_box(w, base, sheet, e, { -8, -8, -8 }, { 16, 4, 16 }, 0, 1, 0, light)
	model_box(w, base, sheet, e, { -8, -4, -8 }, { 16, 4, 16 }, 0, 1, step, light)
	-- The bellows: a ring every two pixels the plate has risen.
	local ring = 0
	while ring <= step + 2 do
		model_box(w, images.chamber, sheet, e, { -5, -4, -5 }, { 10, 2, 10 }, 1, 1, ring, light)
		ring += 2
	end
	local trunk = images.trunks[math.min(engines.stage(e), engines.RED)]
	model_box(w, trunk, sheet, e, { -4, -4, -4 }, { 8, 12, 8 }, 1, 1, 0, light)
end

-- The picture of a liquid's still surface, and the part of it that is its first frame.
local function liquid_look(liquid: string, light: number): any
	local still = images.liquids[liquid]
	if still then
		return { image = still, look = { light = light, u0 = 0, v0 = 0, u1 = 1, v1 = 1 / 32 } }
	end
	-- Beta's water and lava, from terrain.png (tiles 205 and 237).
	local tile = if liquid == "lava" then 237 else 205
	local u, v = (tile % 16) / 16, (tile // 16) / 16
	return { image = images.terrain, look = { light = light, u0 = u, v0 = v, u1 = u + 1 / 16, v1 = v + 1 / 16 } }
end

-- A box's top and four sides, from `x0, y0, z0` to `x1, y1, z1`, of one picture.
local function solid_box(w: any, image: any, look: any, x0: number, y0: number, z0: number, x1: number, y1: number, z1: number)
	local u0, v0, u1, v1 = look.u0 or 0, look.v0 or 0, look.u1 or 1, look.v1 or 1
	-- How far up the picture the sides go: their height of a block.
	local vh = v1 - (v1 - v0) * (y1 - y0)
	local faces = {
		{ { x0, y1, z0 }, { x0, y1, z1 }, { x1, y1, z1 }, { x1, y1, z0 }, v0 },
		{ { x0, y0, z0 }, { x0, y1, z0 }, { x1, y1, z0 }, { x1, y0, z0 }, vh },
		{ { x1, y0, z1 }, { x1, y1, z1 }, { x0, y1, z1 }, { x0, y0, z1 }, vh },
		{ { x0, y0, z1 }, { x0, y1, z1 }, { x0, y1, z0 }, { x0, y0, z0 }, vh },
		{ { x1, y0, z0 }, { x1, y1, z0 }, { x1, y1, z1 }, { x1, y0, z1 }, vh },
	}
	local plain = { light = look.light }
	for n, face in faces do
		local top = if n == 1 then v0 else face[5]
		local uvs = if n == 1
			then { { u0, v0 }, { u0, v1 }, { u1, v1 }, { u1, v0 } }
			else { { u0, v1 }, { u0, top }, { u1, top }, { u1, v1 } }
		local corners = {}
		for k = 1, 4 do
			local p = face[k]
			table.insert(corners, p[1])
			table.insert(corners, p[2])
			table.insert(corners, p[3])
			table.insert(corners, uvs[k][1])
			table.insert(corners, uvs[k][2])
		end
		w:quad(image, corners, plain)
	end
end

-- RenderTank: the liquid in a tank, as high as it is full.
local function tank(w: any, m: factory.Machine)
	local liquid = m.tank.liquid
	if not liquid or m.tank.amount <= 0 then
		return
	end
	local light = oxide.world.brightness(m.x, m.y, m.z) or 1
	local found = liquid_look(liquid, light)
	local height = math.max(m.tank.amount / m.tank.capacity * 0.999, 0.01)
	local inset = 0.13
	solid_box(w, found.image, found.look, m.x + inset, m.y + 0.001, m.z + inset, m.x + 1 - inset, m.y + height, m.z + 1 - inset)
end

-- The pump's tube (EntityBlock), from the pump down to where it has got.
local function tube(w: any, m: factory.Machine)
	if m.tube >= m.y then
		return
	end
	local light = oxide.world.brightness(m.x, m.y, m.z) or 1
	local look = { light = light }
	local y = m.y
	while y > m.tube do
		local low = math.max(y - 1, m.tube)
		solid_box(w, images.tube, look, m.x + 0.25, low, m.z + 0.25, m.x + 0.75, y, m.z + 0.75)
		y = low
	end
end

-- PipeRendererTESR's liquids: in each section of a waterproof pipe, as high as it is full.
local function pipe_liquid(w: any, pipe: pipes.Pipe)
	local sections = fluidpipes.sections(pipe)
	local light = oxide.world.brightness(pipe.x, pipe.y, pipe.z) or 1
	local MIN, MAX = 0.26, 0.74
	for side = 0, 6 do
		local section = sections[side]
		if section.liquid and section.amount > 0 and (side == 6 or pipe.joined[side]) then
			local found = liquid_look(section.liquid :: string, light)
			local fill = math.min(section.amount / fluidpipes.CAPACITY, 1)
			local low, high = { MIN, MIN, MIN }, { MAX, MAX, MAX }
			if side < 6 then
				local d = ids.SIDES[side]
				for axis = 1, 3 do
					if d[axis] < 0 then
						low[axis], high[axis] = 0, MIN
					elseif d[axis] > 0 then
						low[axis], high[axis] = MAX, 1
					end
				end
			end
			-- Up and down, it fills the arm's width; across, it lies at the bottom.
			if side > 1 or side == 6 then
				high[2] = low[2] + (high[2] - low[2]) * math.max(fill, 0.05)
			else
				local width = (MAX - MIN) * math.sqrt(math.max(fill, 0.05))
				low[1], high[1] = 0.5 - width / 2, 0.5 + width / 2
				low[3], high[3] = 0.5 - width / 2, 0.5 + width / 2
			end
			solid_box(w, found.image, found.look, pipe.x + low[1], pipe.y + low[2], pipe.z + low[3], pipe.x + high[1], pipe.y + high[2], pipe.z + high[3])
		end
	end
end

-- A box of one picture on all six faces, the picture once a block along each.
local function textured_box(w: any, image: any, light: number, x0: number, y0: number, z0: number, x1: number, y1: number, z1: number)
	local look = { light = light }
	local function face(a: { number }, b: { number }, c: { number }, d: { number }, uw: number, vh: number)
		w:quad(image, {
			a[1], a[2], a[3], 0, vh,
			b[1], b[2], b[3], uw, vh,
			c[1], c[2], c[3], uw, 0,
			d[1], d[2], d[3], 0, 0,
		}, look)
	end
	local dx, dy, dz = x1 - x0, y1 - y0, z1 - z0
	face({ x0, y0, z0 }, { x1, y0, z0 }, { x1, y1, z0 }, { x0, y1, z0 }, dx, dy)
	face({ x1, y0, z1 }, { x0, y0, z1 }, { x0, y1, z1 }, { x1, y1, z1 }, dx, dy)
	face({ x0, y0, z1 }, { x0, y0, z0 }, { x0, y1, z0 }, { x0, y1, z1 }, dz, dy)
	face({ x1, y0, z0 }, { x1, y0, z1 }, { x1, y1, z1 }, { x1, y1, z0 }, dz, dy)
	face({ x0, y1, z0 }, { x1, y1, z0 }, { x1, y1, z1 }, { x0, y1, z1 }, dx, dz)
	face({ x0, y0, z1 }, { x1, y0, z1 }, { x1, y0, z0 }, { x0, y0, z0 }, dx, dz)
end

-- A beam along one axis, in pieces a block long so its picture is not stretched.
local function beam(w: any, image: any, light: number, axis: number, from: number, to: number, a: number, b: number, half: number)
	local at = from
	while at < to - 1e-6 do
		local nxt = math.min(at + 1, to)
		if axis == 1 then
			textured_box(w, image, light, at, a - half, b - half, nxt, a + half, b + half)
		elseif axis == 2 then
			textured_box(w, image, light, a - half, at, b - half, a + half, nxt, b + half)
		else
			textured_box(w, image, light, a - half, b - half, at, a + half, b + half, nxt)
		end
		at = nxt
	end
end

-- The quarry: the builder's outline of its box while it frames it (Box.createLasers of
-- LaserKind.Stripes), then its arm (EntityMechanicalArm): a beam across x and one across z
-- at the frame's top, meeting over the head, and the drill down to the head.
local function quarry_arm(w: any, q: quarry.Quarry, partial: number)
	local box = q.box
	if not q.built then
		if q.digging then
			w:box(box[1] + 0.5, box[2] + 0.5, box[3] + 0.5, box[4] + 0.5, box[5] + 0.5, box[6] + 0.5, { edges = true, color = 0xFFD200, width = 0.06 })
		end
		local robot = q.robot
		if robot then
			-- RenderRobot: an eight-pixel cube of robot.png, unlit; and its EntityEnergyLaser.
			local x = robot.before[1] + (robot.at[1] - robot.before[1]) * partial
			local y = robot.before[2] + (robot.at[2] - robot.before[2]) * partial
			local z = robot.before[3] + (robot.at[3] - robot.before[3]) * partial
			local place: any = { x = x - 0.5, y = y - 0.5, z = z - 0.5, orientation = ids.UP }
			model_box(w, images.robot, { 64, 32 }, place, { -4, -4, -4 }, { 8, 8, 8 }, 0, 0, 0, 1)
			local laser = robot.laser
			if laser then
				w:line(x, y, z, laser[1] + 0.5, laser[2] + 0.5, laser[3] + 0.5, { color = 0xFF3030, width = 0.08, light = 1 })
			end
		end
		return
	end
	local hx = q.before[1] + (q.head[1] - q.before[1]) * partial + 0.5
	local hy = q.before[2] + (q.head[2] - q.before[2]) * partial
	local hz = q.before[3] + (q.head[3] - q.before[3]) * partial + 0.5
	local top = box[5] + 0.5
	local light = oxide.world.brightness(q.x, q.y + 1, q.z) or 1
	beam(w, images.frame, light, 1, box[1] + 0.75, box[4] + 0.25, top, hz, 0.25)
	beam(w, images.frame, light, 3, box[3] + 0.75, box[6] + 0.25, hx, top, 0.25)
	if hy + 1 < top then
		beam(w, images.drill, light, 2, hy + 1, top, hx, hz, 0.125)
	end
	textured_box(w, images.drill_head, light, hx - 0.25, hy, hz - 0.25, hx + 0.25, hy + 1, hz + 0.25)
end

function draw.start()
	images.bases = {
		[engines.WOOD] = oxide.assets.image("models/base_wood.png"),
		[engines.STONE] = oxide.assets.image("models/base_stone.png"),
		[engines.IRON] = oxide.assets.image("models/base_iron.png"),
	}
	images.liquids = {
		oil = oxide.assets.image("blocks/oil_still.png"),
		fuel = oxide.assets.image("blocks/fuel_still.png"),
	}
	images.terrain = oxide.assets.game("terrain")
	images.tube = oxide.assets.image("blocks/pump_tube.png")
	images.frame = oxide.assets.image("blocks/blockFrame.png")
	images.drill = oxide.assets.image("blocks/blockDrillTexture.png")
	images.drill_head = oxide.assets.image("blocks/blockDrillHeadTexture.png")
	images.chamber = oxide.assets.image("models/chamber.png")
	images.robot = oxide.assets.image("entities/robot.png")
	images.trunks = {
		[engines.BLUE] = oxide.assets.image("models/trunk_blue.png"),
		[engines.GREEN] = oxide.assets.image("models/trunk_green.png"),
		[engines.YELLOW] = oxide.assets.image("models/trunk_yellow.png"),
		[engines.RED] = oxide.assets.image("models/trunk_red.png"),
	}
	oxide.events.on("world_tick", function()
		ticked_at = oxide.timer.now()
	end)
	oxide.render.world("buildcraft", function(w)
		local px, py, pz = oxide.player.position()
		if not px then
			return
		end
		local partial = math.clamp((oxide.timer.now() - ticked_at) * 20, 0, 1)
		local function near(x: number, y: number, z: number): boolean
			return math.abs(x + 0.5 - px) < REACH and math.abs(y + 0.5 - py) < REACH and math.abs(z + 0.5 - pz) < REACH
		end
		for _, pipe in pipes.loaded do
			if pipe.fluid and near(pipe.x, pipe.y, pipe.z) then
				pipe_liquid(w, pipe)
			end
			if #pipe.items > 0 and near(pipe.x, pipe.y, pipe.z) then
				local light = oxide.world.brightness(pipe.x, pipe.y, pipe.z) or 1
				for _, item in pipe.items do
					local x = item.px + (item.x - item.px) * partial
					local y = item.py + (item.y - item.py) * partial
					local z = item.pz + (item.z - item.pz) * partial
					-- An EntityItem is drawn from its feet up: a quarter-block item sits on
					-- the pipe's floor.
					w:item(item.stack, x, y + 0.125, z, { light = light })
				end
			end
		end
		for _, e in engines.loaded do
			if near(e.x, e.y, e.z) then
				local light = oxide.world.brightness(e.x, e.y, e.z) or 1
				local progress = if e.part ~= 0 then e.before + (e.progress - e.before) * partial else e.progress
				engine(w, e, progress, light)
			end
		end
		for _, q in quarry.loaded do
			if math.abs(q.x - px) < 64 and math.abs(q.z - pz) < 64 then
				quarry_arm(w, q, partial)
			end
		end
		-- EntityEnergyLaser: the beam from a laser to its table while it gives power.
		for _, laser in silicon.lasers do
			local ends = silicon.beam(laser)
			if ends and near(laser.x, laser.y, laser.z) then
				w:line(ends[1], ends[2], ends[3], ends[4], ends[5], ends[6], { color = 0xFF3030, width = 0.08, light = 1 })
			end
		end
		for _, m in factory.loaded do
			if near(m.x, m.y, m.z) then
				if m.id == B.TANK then
					tank(w, m)
				elseif m.id == B.PUMP then
					tube(w, m)
				end
			end
		end
	end)
end

return draw
