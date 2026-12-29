--!strict
-- What BuildCraft has standing in the world rather than as blocks: the items in pipes
-- (RenderPipe's dummy EntityItems), the engines (RenderEngine: a base, a moving plate, the
-- bellows between and a trunk coloured by its heat, from BuildCraft's own model sheets),
-- the liquids in pipes and tanks, the pump's tube, the quarry's arm and the lasers. Each is
-- put down once (`oxide.render.place`) and told what has changed after a tick of the world;
-- between ticks the game moves it, and no script runs for a frame.

local ids = require("ids")
local pipes = require("pipes")
local engines = require("engines")
local factory = require("factory")
local quarry = require("quarry")
local silicon = require("silicon")
local fluidpipes = require("fluidpipes")
local B, key = ids.block, ids.key

local draw = {}

-- DefaultProps.PIPE_CONTENTS_RENDER_DIST, and as far for engines; and the quarry's arm.
local REACH, FAR = 24, 64
-- A tick of the world, which what moves takes to get to where it is.
local TICK = 0.05

local images: any = {}

-- A thing standing, or nil if the mod has as many as it may: it is tried again next tick.
local function stand(place: any, ...: any): any
	local ok, thing = pcall(place, ...)
	return if ok then thing else nil
end

-- A ModelBox of RenderEngine's: `size` pixels from `low`, in pixels from the block's middle,
-- its faces read from the sheet at `(u, v)` as ModelBox lays them out, `lift` pixels up.
local function model_box(low: { number }, size: { number }, u: number, v: number, lift: number): { { number } }
	local x0, y0, z0 = low[1], low[2] + lift, low[3]
	local dx, dy, dz = size[1], size[2], size[3]
	local x1, y1, z1 = x0 + dx, y0 + dy, z0 + dz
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
	local quads = {}
	for _, face in faces do
		-- The sheets are 64 by 32.
		local u0, v0 = face[5] / 64, face[6] / 32
		local u1, v1 = u0 + face[7] / 64, v0 + face[8] / 32
		local a, b, c, d = face[1], face[2], face[3], face[4]
		table.insert(quads, {
			a[1] / 16, a[2] / 16, a[3] / 16, u0, v0,
			b[1] / 16, b[2] / 16, b[3] / 16, u1, v0,
			c[1] / 16, c[2] / 16, c[3] / 16, u1, v1,
			d[1] / 16, d[2] / 16, d[3] / 16, u0, v1,
		})
	end
	return quads
end

-- RenderEngine.render: an engine's shape by its kind and the stage of its heat, its phase
-- how far it is through its stroke. The plate goes 7.99 pixels out and back.
local STROKE = 7.99
local engine_shapes: { [number]: any } = {}
local function engine_shape(kind: number, stage: number): any
	stage = math.min(stage, engines.RED)
	local known = engine_shapes[kind * 8 + stage]
	if known then
		return known
	end
	local base = images.bases[kind]
	local parts: { any } = {
		{ image = base, quads = model_box({ -8, -8, -8 }, { 16, 4, 16 }, 0, 1, 0) },
		{
			image = base,
			quads = model_box({ -8, -4, -8 }, { 16, 4, 16 }, 0, 1, 0),
			track = { { 0, 0, 0, 0 }, { 0.5, 0, STROKE / 16, 0 }, { 1, 0, 0, 0 } },
		},
	}
	-- The bellows: a ring every two pixels, each shown while the plate has risen that far.
	for ring = 0, 8, 2 do
		local from = (ring - 2) / (2 * STROKE)
		table.insert(parts, {
			image = images.chamber,
			quads = model_box({ -5, -4, -5 }, { 10, 2, 10 }, 1, 1, ring),
			shown = if ring > 2 then { from, 1 - from } else nil,
		})
	end
	table.insert(parts, { image = images.trunks[stage], quads = model_box({ -4, -4, -4 }, { 8, 12, 8 }, 1, 1, 0) })
	local shape = oxide.render.shape(parts)
	engine_shapes[kind * 8 + stage] = shape
	return shape
end

type Shown = { thing: any, kind: number, stage: number, orientation: number, from: number, to: number }
local shown_engines: { [string]: Shown } = {}

local function show_engine(k: string, e: engines.Engine)
	local shown = shown_engines[k]
	local stage = engines.stage(e)
	-- Between the last tick's progress and this one's while it is in a stroke.
	local to = e.progress
	local from = if e.part ~= 0 then e.before else to
	if not shown then
		local thing = stand(oxide.render.place, engine_shape(e.kind, stage), e.x + 0.5, e.y + 0.5, e.z + 0.5, {
			light = "world",
			facing = e.orientation,
			reach = REACH,
			phase = to,
		})
		if not thing then
			return
		end
		shown = { thing = thing, kind = e.kind, stage = stage, orientation = e.orientation, from = to, to = to }
		shown_engines[k] = shown
	end
	if shown.stage ~= stage or shown.kind ~= e.kind then
		shown.stage, shown.kind = stage, e.kind
		shown.thing:shape(engine_shape(e.kind, stage))
	end
	if shown.orientation ~= e.orientation then
		shown.orientation = e.orientation
		shown.thing:face(e.orientation)
	end
	if shown.from ~= from or shown.to ~= to then
		shown.from, shown.to = from, to
		shown.thing:phase(from, to, if from ~= to then TICK else nil)
	end
end

-- The picture of a liquid's still surface, and the part of it that is its first frame.
local function liquid_look(liquid: string): any
	local still = images.liquids[liquid]
	if still then
		return { image = still, uv = { 0, 0, 1, 1 / 32 } }
	end
	-- Beta's water and lava, from terrain.png (tiles 205 and 237).
	local tile = if liquid == "lava" then 237 else 205
	local u, v = (tile % 16) / 16, (tile // 16) / 16
	return { image = images.terrain, uv = { u, v, u + 1 / 16, v + 1 / 16 } }
end

-- A box's top and four sides of one part of a picture, between corners in the block, about
-- the block's middle.
local function solid_box(uv: { number }, x0: number, y0: number, z0: number, x1: number, y1: number, z1: number): { { number } }
	local u0, v0, u1, v1 = uv[1], uv[2], uv[3], uv[4]
	-- How far up the picture the sides go: their height of a block.
	local vh = v1 - (v1 - v0) * (y1 - y0)
	x0, y0, z0, x1, y1, z1 = x0 - 0.5, y0 - 0.5, z0 - 0.5, x1 - 0.5, y1 - 0.5, z1 - 0.5
	return {
		{ x0, y1, z0, u0, v0, x0, y1, z1, u0, v1, x1, y1, z1, u1, v1, x1, y1, z0, u1, v0 },
		{ x0, y0, z0, u0, v1, x0, y1, z0, u0, vh, x1, y1, z0, u1, vh, x1, y0, z0, u1, v1 },
		{ x1, y0, z1, u0, v1, x1, y1, z1, u0, vh, x0, y1, z1, u1, vh, x0, y0, z1, u1, v1 },
		{ x0, y0, z1, u0, v1, x0, y1, z1, u0, vh, x0, y1, z0, u1, vh, x0, y0, z0, u1, v1 },
		{ x1, y0, z0, u0, v1, x1, y1, z0, u0, vh, x1, y1, z1, u1, vh, x1, y0, z1, u1, v1 },
	}
end

-- Shapes that fill by their phase, by name: from what `make` gives for 0 to that for 1.
local filling: { [string]: any } = {}
local function fills(name: string, image: any, make: (part: number) -> { { number } }): any
	local known = filling[name]
	if not known then
		known = oxide.render.shape({ { image = image, quads = make(0), goals = make(1) } })
		filling[name] = known
	end
	return known
end

-- Parts of one block that fill: `held[slot]` is the thing there, its shape and its phase.
type Fill = { thing: any, shape: any, phase: number }
local function fill(held: { [any]: Fill }, slot: any, x: number, y: number, z: number, shape: any, phase: number)
	local there = held[slot]
	if not there then
		local thing = stand(oxide.render.place, shape, x + 0.5, y + 0.5, z + 0.5, { light = "world", reach = REACH, phase = phase })
		if thing then
			held[slot] = { thing = thing, shape = shape, phase = phase }
		end
		return
	end
	if there.shape ~= shape then
		there.shape = shape
		there.thing:shape(shape)
	end
	if there.phase ~= phase then
		there.phase = phase
		there.thing:phase(phase)
	end
end

local function empty(held: { [any]: Fill }, slot: any)
	local there = held[slot]
	if there then
		there.thing:remove()
		held[slot] = nil
	end
end

local function clear(held: { [any]: any }?)
	if held then
		for _, there in held do
			there.thing:remove()
		end
	end
end

-- The liquids of tanks and the tubes of pumps.
local shown_machines: { [string]: { [any]: Fill } } = {}

-- RenderTank: the liquid in a tank, as high as it is full.
local function show_tank(k: string, m: factory.Machine)
	local held = shown_machines[k]
	local liquid = m.tank.liquid
	if not liquid or m.tank.amount <= 0 then
		if held then
			empty(held, 0)
		end
		return
	end
	if not held then
		held = {}
		shown_machines[k] = held
	end
	local shape = filling["tank" .. liquid]
	if not shape then
		local found = liquid_look(liquid)
		local inset = 0.13
		shape = fills("tank" .. liquid, found.image, function(part)
			return solid_box(found.uv, inset, 0.001, inset, 1 - inset, part, 1 - inset)
		end)
	end
	fill(held, 0, m.x, m.y, m.z, shape, math.max(m.tank.amount / m.tank.capacity * 0.999, 0.01))
end

-- The pump's tube (EntityBlock), from the pump down to where it has got: a piece for each
-- block down, the last growing.
local function show_tube(k: string, m: factory.Machine)
	local held = shown_machines[k]
	local down = m.y - m.tube
	if not held then
		if down <= 0 then
			return
		end
		held = {}
		shown_machines[k] = held
	end
	local pieces = math.max(math.ceil(down), 0)
	for piece = 1, pieces do
		local shape = filling["tube" .. piece]
		if not shape then
			shape = fills("tube" .. piece, images.tube, function(part)
				local top = 1 - piece
				return solid_box({ 0, 0, 1, 1 }, 0.25, top - part, 0.25, 0.75, top, 0.75)
			end)
		end
		fill(held, piece, m.x, m.y, m.z, shape, math.min(down - piece + 1, 1))
	end
	local gone = pieces + 1
	while held[gone] do
		empty(held, gone)
		gone += 1
	end
end

-- PipeRendererTESR's liquids: in each section of a waterproof pipe, as high as it is full.
local shown_liquids: { [string]: { [any]: Fill } } = {}

local function section_shape(liquid: string, side: number): any
	local name = liquid .. side
	local known = filling[name]
	if known then
		return known
	end
	local MIN, MAX = 0.26, 0.74
	local found = liquid_look(liquid)
	return fills(name, found.image, function(part)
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
		if side > 1 then
			high[2] = low[2] + (high[2] - low[2]) * part
		else
			local width = (MAX - MIN) * part
			low[1], high[1] = 0.5 - width / 2, 0.5 + width / 2
			low[3], high[3] = 0.5 - width / 2, 0.5 + width / 2
		end
		return solid_box(found.uv, low[1], low[2], low[3], high[1], high[2], high[3])
	end)
end

local function show_liquid(k: string, pipe: pipes.Pipe)
	local held = shown_liquids[k]
	local sections = fluidpipes.sections(pipe)
	for side = 0, 6 do
		local section = sections[side]
		if section.liquid and section.amount > 0 and (side == 6 or pipe.joined[side]) then
			if not held then
				held = {}
				shown_liquids[k] = held
			end
			local part = math.max(math.min(section.amount / fluidpipes.CAPACITY, 1), 0.05)
			if side < 2 then
				part = math.sqrt(part)
			end
			fill(held, side, pipe.x, pipe.y, pipe.z, section_shape(section.liquid :: string, side), part)
		elseif held then
			empty(held, side)
		end
	end
end

-- The items in each pipe, by the item.
type Item = { thing: any, id: number, damage: number, x: number, y: number, z: number, tick: number }
local shown_items: { [string]: { [any]: Item } } = {}
local ticks = 0

local function show_items(k: string, pipe: pipes.Pipe)
	local held = shown_items[k]
	if #pipe.items == 0 then
		if held then
			clear(held)
			shown_items[k] = nil
		end
		return
	end
	if not held then
		held = {}
		shown_items[k] = held
	end
	for _, item in pipe.items do
		local there = held[item]
		local stack = item.stack
		if there and (there.id ~= stack.id or there.damage ~= stack.damage) then
			there.thing:remove()
			held[item] = nil
			there = nil :: any
		end
		-- An EntityItem is drawn from its feet up: a quarter-block item sits on the pipe's
		-- floor.
		if not there then
			local thing = stand(oxide.render.place_item, stack, item.px, item.py + 0.125, item.pz, {
				light = { pipe.x, pipe.y, pipe.z },
				reach = REACH,
			})
			if not thing then
				continue
			end
			there = { thing = thing, id = stack.id, damage = stack.damage, x = item.px, y = item.py, z = item.pz, tick = 0 }
			held[item] = there
		end
		if there.x ~= item.px or there.y ~= item.py or there.z ~= item.pz then
			there.thing:move(item.px, item.py + 0.125, item.pz)
			there.x, there.y, there.z = item.px, item.py, item.pz
		end
		if there.x ~= item.x or there.y ~= item.y or there.z ~= item.z then
			there.thing:move(item.x, item.y + 0.125, item.z, TICK)
			there.x, there.y, there.z = item.x, item.y, item.z
		end
		there.tick = ticks
	end
	for item, there in held do
		if there.tick ~= ticks then
			there.thing:remove()
			held[item] = nil
		end
	end
end

-- A quarry's things by their names, each with the corners it was last sent to; `was` is
-- where the tick before had them, which they glide from.
type Piece = { thing: any, at: { number } }
local shown_quarries: { [string]: { [any]: Piece } } = {}

local function same(a: { number }, b: { number }): boolean
	for n = 1, #a do
		if a[n] ~= b[n] then
			return false
		end
	end
	return true
end

local function send(piece: Piece, at: { number }, seconds: number?)
	if #at == 3 then
		piece.thing:move(at[1], at[2], at[3], seconds)
	else
		piece.thing:move(at[1], at[2], at[3], at[4], at[5], at[6], seconds)
	end
	piece.at = at
end

local function piece(held: { [any]: Piece }, name: string, was: { number }, at: { number }, make: (at: { number }) -> any)
	local there = held[name]
	if not there then
		local thing = stand(make, was)
		if not thing then
			return
		end
		there = { thing = thing, at = was }
		held[name] = there
	end
	if not same(there.at, was) then
		send(there, was)
	end
	if not same(there.at, at) then
		send(there, at, TICK)
	end
end

local function without(held: { [any]: Piece }, name: string)
	local there = held[name]
	if there then
		there.thing:remove()
		held[name] = nil
	end
end

local function boxed(image: any, look: any): (at: { number }) -> any
	return function(at)
		return oxide.render.place_box(image, at[1], at[2], at[3], at[4], at[5], at[6], look)
	end
end

local LASER = { color = 0xFF3030, width = 0.08, light = 1 }
local function lased(at: { number }): any
	return oxide.render.place_line(at[1], at[2], at[3], at[4], at[5], at[6], LASER)
end

-- The quarry: the builder's outline of its box while it frames it (Box.createLasers of
-- LaserKind.Stripes), then its arm (EntityMechanicalArm): a beam across x and one across z
-- at the frame's top, meeting over the head, and the drill down to the head.
local function show_quarry(k: string, q: quarry.Quarry, px: number?, pz: number?)
	local held = shown_quarries[k]
	if not px or not pz or math.abs(q.x - px) >= FAR or math.abs(q.z - pz) >= FAR then
		if held then
			clear(held)
			shown_quarries[k] = nil
		end
		return
	end
	if not held then
		held = {}
		shown_quarries[k] = held
	end
	local box = q.box
	if q.built then
		without(held, "outline")
		without(held, "robot")
		without(held, "laser")
		local top = box[5] + 0.5
		local look = { light = { q.x, q.y + 1, q.z } }
		-- The arm with its head at a place: along x, along z, the drill and its head.
		local function arm(head: { number }): ({ number }, { number }, { number }, { number })
			local x, y, z = head[1] + 0.5, head[2], head[3] + 0.5
			return { box[1] + 0.75, top - 0.25, z - 0.25, box[4] + 0.25, top + 0.25, z + 0.25 },
				{ x - 0.25, top - 0.25, box[3] + 0.75, x + 0.25, top + 0.25, box[6] + 0.25 },
				{ x - 0.125, y + 1, z - 0.125, x + 0.125, top, z + 0.125 },
				{ x - 0.25, y, z - 0.25, x + 0.25, y + 1, z + 0.25 }
		end
		local x0, z0, drill0, head0 = arm(q.before)
		local x1, z1, drill1, head1 = arm(q.head)
		piece(held, "x", x0, x1, boxed(images.frame, look))
		piece(held, "z", z0, z1, boxed(images.frame, look))
		piece(held, "drill", drill0, drill1, boxed(images.drill, look))
		piece(held, "head", head0, head1, boxed(images.drill_head, look))
		return
	end
	for _, name in { "x", "z", "drill", "head" } do
		without(held, name)
	end
	if q.digging then
		local around = { box[1] + 0.5, box[2] + 0.5, box[3] + 0.5, box[4] + 0.5, box[5] + 0.5, box[6] + 0.5 }
		piece(held, "outline", around, around, boxed(nil, { edges = true, color = 0xFFD200, width = 0.06 }))
	else
		without(held, "outline")
	end
	local robot = q.robot
	if not robot then
		without(held, "robot")
		without(held, "laser")
		return
	end
	-- RenderRobot: an eight-pixel cube of robot.png, unlit; and its EntityEnergyLaser.
	local was, at = table.clone(robot.before), table.clone(robot.at)
	piece(held, "robot", was, at, function(to)
		return oxide.render.place(images.robot_shape, to[1], to[2], to[3])
	end)
	local laser = robot.laser
	if laser then
		local x, y, z = laser[1] + 0.5, laser[2] + 0.5, laser[3] + 0.5
		piece(held, "laser", { was[1], was[2], was[3], x, y, z }, { at[1], at[2], at[3], x, y, z }, lased)
	else
		without(held, "laser")
	end
end

-- EntityEnergyLaser: the beam from a laser to its table while it gives power.
local shown_lasers: { [any]: { [any]: Piece } } = {}

local function show_laser(k: any, laser: any, px: number?, py: number?, pz: number?)
	local held = shown_lasers[k]
	local near = px
		and py
		and pz
		and math.abs(laser.x + 0.5 - px) < REACH
		and math.abs(laser.y + 0.5 - py) < REACH
		and math.abs(laser.z + 0.5 - pz) < REACH
	local ends = near and silicon.beam(laser)
	if ends then
		if not held then
			held = {}
			shown_lasers[k] = held
		end
		piece(held, "beam", ends, ends, lased)
	elseif held then
		clear(held)
		shown_lasers[k] = nil
	end
end

-- Every kind of thing shown, with what shows it: by the same keys as what it is shown for.
local function drop(shown: { [any]: any }, k: any)
	local held = shown[k]
	if held then
		if held.thing then
			held.thing:remove()
		else
			clear(held)
		end
		shown[k] = nil
	end
end

local function kept(shown: { [any]: any }, loaded: { [any]: any })
	for k in shown do
		if loaded[k] == nil then
			drop(shown, k)
		end
	end
end

local function show_machine(k: string, m: factory.Machine)
	if m.id == B.TANK then
		show_tank(k, m)
	elseif m.id == B.PUMP then
		show_tube(k, m)
	end
end

-- The tile at a place may have come, gone or turned: what is seen of it follows at once.
local function look_again(x: number?, y: number?, z: number?)
	if not x or not y or not z then
		return
	end
	local k = key(x, y, z)
	local engine, machine, pipe = engines.loaded[k], factory.loaded[k], pipes.loaded[k]
	if engine then
		show_engine(k, engine)
	else
		drop(shown_engines, k)
	end
	if machine then
		show_machine(k, machine)
	else
		drop(shown_machines, k)
	end
	if not pipe then
		drop(shown_liquids, k)
		drop(shown_items, k)
	end
	if not quarry.loaded[k] then
		drop(shown_quarries, k)
	end
	if not silicon.lasers[k] then
		drop(shown_lasers, k)
	end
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
	images.robot_shape = oxide.render.shape({
		{
			image = oxide.assets.image("entities/robot.png"),
			quads = model_box({ -4, -4, -4 }, { 8, 8, 8 }, 0, 0, 0),
		},
	})
	images.trunks = {
		[engines.BLUE] = oxide.assets.image("models/trunk_blue.png"),
		[engines.GREEN] = oxide.assets.image("models/trunk_green.png"),
		[engines.YELLOW] = oxide.assets.image("models/trunk_yellow.png"),
		[engines.RED] = oxide.assets.image("models/trunk_red.png"),
	}
	-- Shapes are drawn in the order they are made, and fuel is seen through. The liquids in
	-- pipes come first and tanks last, so an engine behind a tank of fuel shows. One behind a
	-- pipe of it does not, as before mods could place shapes.
	for _, liquid in { "lava", "water", "oil", "fuel" } do
		for side = 0, 6 do
			section_shape(liquid, side)
		end
	end
	for kind in images.bases do
		for stage in images.trunks do
			engine_shape(kind, stage)
		end
	end
	-- What stood in a world is gone with it: no tile of it is unloaded when the player leaves,
	-- and the next world has others in its places.
	oxide.events.on("leave", function()
		for _, shown in { shown_engines, shown_machines, shown_liquids, shown_items, shown_quarries, shown_lasers } :: { any } do
			for k in shown do
				drop(shown, k)
			end
		end
		for _, loaded in { engines.loaded, factory.loaded, pipes.loaded, quarry.loaded, silicon.lasers, silicon.tables } :: { any } do
			table.clear(loaded)
		end
	end)
	-- These are heard after the other scripts', which start first and keep what is loaded.
	for _, name in { "tile_loaded", "tile_unloaded", "tile_removed", "block_placed", "block_used" } do
		oxide.events.on(name, look_again)
	end
	oxide.events.on("item_used", function(_, x, y, z)
		look_again(x, y, z)
	end)
	oxide.events.on("world_tick", function()
		ticks += 1
		local px, py, pz = oxide.player.position()
		for k, engine in engines.loaded do
			show_engine(k, engine)
		end
		for k, pipe in pipes.loaded do
			if pipe.fluid then
				show_liquid(k, pipe)
			end
			if #pipe.items > 0 or shown_items[k] then
				show_items(k, pipe)
			end
		end
		for k, m in factory.loaded do
			show_machine(k, m)
		end
		for k, q in quarry.loaded do
			show_quarry(k, q, px, pz)
		end
		for k, laser in silicon.lasers do
			show_laser(k, laser, px, py, pz)
		end
		kept(shown_engines, engines.loaded)
		kept(shown_machines, factory.loaded)
		kept(shown_liquids, pipes.loaded)
		kept(shown_items, pipes.loaded)
		kept(shown_quarries, quarry.loaded)
		kept(shown_lasers, silicon.lasers)
	end)
end

return draw
