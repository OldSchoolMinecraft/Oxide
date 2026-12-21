--!strict
-- BuildCraft|Transport's waterproof pipes: PipeTransportFluids (a section by each side and
-- one in the middle, PipeSection's flow per time slot, the input, output and cooldown
-- counters of each side) and what each pipe of PipeFluids* changes of it. `pipes.luau`
-- keeps the pipes; this works the liquid in one for a tick.

local ids = require("ids")
local power = require("power")
local liquids = require("liquids")
local SIDES, opposite = ids.SIDES, ids.opposite

local fluidpipes = {}

-- PipeTransportFluids.LIQUID_IN_PIPE, INPUT_TTL, OUTPUT_TTL and OUTPUT_COOLDOWN.
local CAPACITY = 250
local INPUT_TTL = 60
local OUTPUT_TTL = 80
local OUTPUT_COOLDOWN = 30
-- The middle section's number (ForgeDirection.UNKNOWN).
local CENTER = 6
-- TransferState.
local NONE, INPUT, OUTPUT = 0, 1, 2

-- The kinds, by the block's metadata.
fluidpipes.WOOD, fluidpipes.COBBLESTONE, fluidpipes.STONE, fluidpipes.IRON = 0, 1, 2, 3
fluidpipes.GOLD, fluidpipes.VOID, fluidpipes.SANDSTONE, fluidpipes.EMERALD = 4, 5, 6, 7
local WOOD, IRON, GOLD, VOID, SANDSTONE, EMERALD = 0, 3, 4, 5, 6, 7

-- A PipeSection: a tank of CAPACITY, and what came into it in each of the last time slots.
export type Section = { liquid: string?, amount: number, incoming: { [number]: number } }

export type State = {
	sections: { [number]: Section },
	transfer: { [number]: number },
	input_ttl: { [number]: number },
	output_ttl: { [number]: number },
	cooldown: { [number]: number },
	flow: number,
	delay: number,
	-- The time slot of this tick.
	slot: number,
	-- PipeFluidsWood: what it is still to draw out, and its PowerHandler.
	extract: number,
	handler: power.Handler,
}

-- What `pipes.luau` lends: whether a pipe joins a side, its way out, and what takes
-- liquids beside it.
export type Net = {
	joined: (pipe: any, side: number) -> boolean,
	output_open: (pipe: any, side: number) -> boolean,
	-- The IFluidHandler through a side: another pipe's fill, or a machine's handler.
	handler: (pipe: any, side: number) -> liquids.Handler?,
}

local function section(): Section
	return { liquid = nil, amount = 0, incoming = {} }
end

function fluidpipes.make(kind: number, data: any): State
	local fast = kind == GOLD or kind == EMERALD
	local state: State = {
		sections = {},
		transfer = {},
		input_ttl = {},
		output_ttl = {},
		cooldown = {},
		-- PipeFluidsGold and PipeFluidsEmerald: 40 a tick, over 4 slots; the others 10
		-- over 12.
		flow = if fast then 40 else 10,
		delay = if fast then 4 else 12,
		slot = 0,
		extract = 0,
		-- PipeFluidsWood's PowerHandler: 1 to 100 at once, 1 to work, 250 at most.
		handler = power.handler(1, 100, 1, 250, 0),
	}
	for side = 0, CENTER do
		state.sections[side] = section()
		state.transfer[side] = NONE
		state.input_ttl[side] = 0
		state.output_ttl[side] = OUTPUT_TTL
		state.cooldown[side] = 0
	end
	if type(data) == "table" then
		for side = 0, CENTER do
			local row = data.sections and data.sections[side + 1]
			if type(row) == "table" and type(row[1]) == "string" then
				local s = state.sections[side]
				s.liquid = row[1]
				s.amount = math.clamp(tonumber(row[2]) or 0, 0, CAPACITY)
			end
			local transfer = data.transfer and data.transfer[side + 1]
			if side < CENTER and type(transfer) == "number" then
				state.transfer[side] = transfer
			end
		end
		state.extract = tonumber(data.extract) or 0
		state.handler.stored = tonumber(data.stored) or 0
	end
	return state
end

function fluidpipes.save(state: State): any
	local sections, transfer = {}, {}
	for side = 0, CENTER do
		local s = state.sections[side]
		sections[side + 1] = { s.liquid or false, s.amount }
		transfer[side + 1] = state.transfer[side] or NONE
	end
	return { sections = sections, transfer = transfer, extract = state.extract, stored = state.handler.stored }
end

-- PipeSection.getAvailable: what it holds but what came in during the slots it remembers.
local function available(state: State, s: Section): number
	local all = s.amount
	for n = 0, state.delay - 1 do
		all -= s.incoming[n] or 0
	end
	return all
end

-- PipeSection.fill: no more than the flow comes in each time slot.
local function section_fill(state: State, s: Section, liquid: string, amount: number, really: boolean): number
	local most = math.min(amount, state.flow - (s.incoming[state.slot] or 0))
	if most <= 0 then
		return 0
	end
	if s.liquid and s.liquid ~= liquid and s.amount > 0 then
		return 0
	end
	local filled = math.min(most, CAPACITY - s.amount)
	if filled <= 0 then
		return 0
	end
	if really then
		s.liquid = liquid
		s.amount += filled
		s.incoming[state.slot] = (s.incoming[state.slot] or 0) + filled
	end
	return filled
end

-- PipeSection.drain: no more than the flow, and none of what just came in.
local function section_drain(state: State, s: Section, most: number, really: boolean): (string?, number)
	local cap = math.min(most, math.min(state.flow, available(state, s)))
	if cap < 0 or not s.liquid then
		return nil, 0
	end
	local liquid = s.liquid
	local taken = math.min(cap, s.amount)
	if really then
		s.amount -= taken
		if s.amount <= 0 then
			s.amount = 0
			s.liquid = nil
		end
	end
	return liquid, taken
end

-- PipeTransportFluids.fill through a side (or the middle): the sandstone pipe takes only
-- from pipes, and the void pipe takes it all and keeps none. The side then feeds in.
function fluidpipes.fill(pipe: any, from: number, liquid: string, amount: number, really: boolean, from_pipe: boolean): number
	local state = pipe.fluid :: State
	local filled
	if pipe.kind == VOID then
		filled = amount
	elseif pipe.kind == SANDSTONE and not from_pipe then
		filled = 0
	else
		filled = section_fill(state, state.sections[from], liquid, amount, really)
	end
	if filled > 0 and really and from ~= CENTER then
		state.transfer[from] = INPUT
		state.input_ttl[from] = INPUT_TTL
		pipe.dirty = true
	end
	return filled
end

-- PipeTransportFluids.canReceiveFluid: a side it joins with something that takes liquids.
local function can_receive(pipe: any, net: Net, side: number): boolean
	return net.joined(pipe, side) and net.handler(pipe, side) ~= nil
end

-- PipeTransportFluids.computeCurrentConnectionStatesAndTickFlows.
local function states(pipe: any, net: Net): number
	local state = pipe.fluid :: State
	local outputs = 0
	for side = 0, CENTER do
		state.sections[side].incoming[state.slot] = 0
		if side ~= CENTER then
			if state.transfer[side] == INPUT then
				state.input_ttl[side] -= 1
				if state.input_ttl[side] <= 0 then
					state.transfer[side] = NONE
				end
			elseif not net.output_open(pipe, side) then
				state.transfer[side] = NONE
			elseif state.cooldown[side] > 0 then
				state.cooldown[side] -= 1
			elseif state.output_ttl[side] <= 0 then
				state.transfer[side] = NONE
				state.cooldown[side] = OUTPUT_COOLDOWN
				state.output_ttl[side] = OUTPUT_TTL
			elseif can_receive(pipe, net, side) then
				state.transfer[side] = OUTPUT
				outputs += 1
			end
		end
	end
	return outputs
end

-- PipeTransportFluids.moveFromPipe: each side that gives out, into what is beside it.
local function move_from_pipe(pipe: any, net: Net, outputs: number)
	if outputs <= 0 then
		return
	end
	local state = pipe.fluid :: State
	for side = 0, 5 do
		if state.transfer[side] == OUTPUT then
			local target = net.handler(pipe, side)
			if target then
				local s = state.sections[side]
				local liquid, amount = section_drain(state, s, state.flow, false)
				if liquid and amount > 0 then
					local filled = target.fill(liquid, amount, true)
					section_drain(state, s, filled, true)
					if filled <= 0 then
						state.output_ttl[side] -= 1
					else
						pipe.dirty = true
					end
				end
			end
		end
	end
end

-- PipeTransportFluids.moveFromCenter: the middle shares out among the sides that give out.
local function move_from_center(pipe: any, outputs: number)
	local state = pipe.fluid :: State
	local center = state.sections[CENTER]
	local total = available(state, center)
	if total < 1 or not center.liquid then
		return
	end
	local liquid = center.liquid :: string
	for side = 0, 5 do
		if state.transfer[side] == OUTPUT then
			local room = section_fill(state, state.sections[side], liquid, state.flow, false)
			local push = math.floor(room / state.flow / outputs * math.min(state.flow, total))
			if push < 1 then
				push += 1
			end
			local got, amount = section_drain(state, center, push, false)
			if got then
				local filled = section_fill(state, state.sections[side], got, amount, true)
				section_drain(state, center, filled, true)
			end
		end
	end
end

-- PipeTransportFluids.moveToCenter: the sides that do not give out feed the middle.
local function move_to_center(pipe: any)
	local state = pipe.fluid :: State
	local center = state.sections[CENTER]
	local in_center, held = section_drain(state, center, state.flow, false)
	local space = CAPACITY - (if in_center then held else 0)
	local inputs = 0
	local per: { [number]: number } = {}
	for side = 0, 5 do
		per[side] = 0
		if state.transfer[side] ~= OUTPUT then
			local liquid, amount = section_drain(state, state.sections[side], state.flow, false)
			if liquid and (not in_center or in_center == liquid or center.amount <= 0) then
				per[side] = amount
				inputs += 1
			end
		end
	end
	for side = 0, 5 do
		if state.transfer[side] ~= OUTPUT and per[side] > 0 then
			local take = math.floor(per[side] / state.flow / inputs * math.min(state.flow, space))
			if take < 1 then
				take += 1
			end
			local s = state.sections[side]
			local liquid, amount = section_drain(state, s, take, false)
			if liquid then
				local filled = section_fill(state, center, liquid, amount, true)
				section_drain(state, s, filled, true)
			end
		end
	end
end

-- PipeFluidsWood.updateEntity: what its power paid for, drawn out of what it faces into
-- the section by it.
local function wood_extract(pipe: any, net: Net)
	local state = pipe.fluid :: State
	-- PipeFluidsWood.doWork: each tick it holds a joule, a bucket more for two.
	if state.handler.stored >= state.handler.activation and state.extract <= 1000 then
		state.extract += power.use(state.handler, 1, 1, true) * 1000
		pipe.dirty = true
	end
	local facing = pipe.facing
	if state.extract <= 0 or facing == nil or facing > 5 then
		return
	end
	local d = SIDES[facing]
	local source = liquids.handler(pipe.x + d[1], pipe.y + d[2], pipe.z + d[3])
	if not source or not source.drain or source.pipe then
		return
	end
	local drain = source.drain :: (number, boolean) -> (string?, number)
	local liquid, amount = drain(math.min(state.flow, state.extract), false)
	if liquid and amount > 0 then
		local inserted = fluidpipes.fill(pipe, facing, liquid, amount, true, false)
		drain(inserted, true)
		state.extract -= inserted
	end
end

-- PipeTransportFluids.moveFluids, and the wooden and emerald pipes' extraction.
function fluidpipes.tick(pipe: any, net: Net, time: number)
	local state = pipe.fluid :: State
	state.slot = time % state.delay
	if pipe.kind == WOOD or pipe.kind == EMERALD then
		wood_extract(pipe, net)
	end
	local outputs = states(pipe, net)
	move_from_pipe(pipe, net, outputs)
	move_from_center(pipe, outputs)
	move_to_center(pipe)
end

-- PipeTransportFluids.onNeighborBlockChange: a side it no longer joins is emptied.
function fluidpipes.neighbor_changed(pipe: any, net: Net)
	local state = pipe.fluid :: State
	for side = 0, 5 do
		if not net.joined(pipe, side) then
			state.sections[side] = section()
			state.transfer[side] = NONE
		end
	end
end

-- The wooden and emerald pipes' receptor (a MACHINE handler, so kinesis pipes feed them).
function fluidpipes.receptor(pipe: any): power.Receiver?
	if pipe.kind ~= WOOD and pipe.kind ~= EMERALD then
		return nil
	end
	local state = pipe.fluid :: State
	local receiver = power.receiver(state.handler)
	receiver.pipe = true
	return receiver
end

-- The tanks a gate reads (getTankInfo(UNKNOWN)): the middle section.
function fluidpipes.center(pipe: any): Section
	return (pipe.fluid :: State).sections[CENTER]
end

function fluidpipes.sections(pipe: any): { [number]: Section }
	return (pipe.fluid :: State).sections
end

fluidpipes.CAPACITY = CAPACITY
fluidpipes.CENTER = CENTER

return fluidpipes
