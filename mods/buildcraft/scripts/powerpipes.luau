--!strict
-- BuildCraft|Transport's kinesis pipes: PipeTransportPower (power that came in by each side
-- this tick goes out the next, shared among the sides by what each asked for; requests go
-- back up the pipes; display power and overload) and PipePowerWood (it takes from engines,
-- and gives into its pipe what it holds). `pipes.luau` keeps the pipes.

local ids = require("ids")
local power = require("power")
local SIDES, opposite = ids.SIDES, ids.opposite

local powerpipes = {}

-- The kinds, by the block's metadata.
powerpipes.WOOD, powerpipes.COBBLESTONE, powerpipes.STONE, powerpipes.IRON = 0, 1, 2, 3
powerpipes.GOLD, powerpipes.DIAMOND, powerpipes.QUARTZ = 4, 5, 6
local WOOD, IRON = 0, 3

-- PipeTransportPower.powerCapacities, by kind.
local CAPACITIES = { [0] = 32, [1] = 8, [2] = 16, [3] = 128, [4] = 256, [5] = 1024, [6] = 64 }
-- PipePowerIron.PowerMode: its limits, its mode kept with it (the metadata, in BuildCraft).
powerpipes.MODES = { [0] = 2, 4, 8, 16, 32, 64, 128 }
local OVERLOAD_TICKS = 60

export type State = {
	internal: { [number]: number },
	next_internal: { [number]: number },
	query: { [number]: number },
	next_query: { [number]: number },
	display: { [number]: number },
	overload: number,
	max: number,
	date: number,
	-- PipePowerIron's mode, and PipePowerWood's handler, the sides power came in by and
	-- whether it is full.
	mode: number,
	handler: power.Handler,
	sources: { [number]: number },
	-- PipePowerWood.powerSources: the sides power has come in by, while they stay joined.
	from: { [number]: boolean },
	full: boolean,
}

-- What `pipes.luau` lends.
export type Net = {
	joined: (pipe: any, side: number) -> boolean,
	-- The kinesis pipe beside a pipe through a side, or nil.
	pipe: (pipe: any, side: number) -> any?,
}

local function zeros(): { [number]: number }
	return { [0] = 0, 0, 0, 0, 0, 0 }
end

function powerpipes.make(kind: number, data: any): State
	local state: State = {
		internal = zeros(),
		next_internal = zeros(),
		query = zeros(),
		next_query = zeros(),
		display = zeros(),
		overload = 0,
		max = CAPACITIES[kind] or 8,
		date = -1,
		mode = 6,
		-- PipePowerWood: 2 to 500 at once, 1 to work, 1500 at most, a joule lost each ten
		-- ticks.
		handler = power.handler(2, 500, 1, 1500, 0.1),
		sources = zeros(),
		from = {},
		full = false,
	}
	if type(data) == "table" then
		for side = 0, 5 do
			state.internal[side] = tonumber(data.internal and data.internal[side + 1]) or 0
			state.next_internal[side] = tonumber(data.next_internal and data.next_internal[side + 1]) or 0
			state.query[side] = tonumber(data.query and data.query[side + 1]) or 0
			state.next_query[side] = tonumber(data.next_query and data.next_query[side + 1]) or 0
		end
		state.mode = math.clamp(tonumber(data.mode) or 6, 0, 6)
		state.handler.stored = tonumber(data.stored) or 0
	end
	if kind == IRON then
		state.max = powerpipes.MODES[state.mode]
	end
	return state
end

function powerpipes.save(state: State): any
	local function list(values: { [number]: number }): { number }
		return { values[0], values[1], values[2], values[3], values[4], values[5] }
	end
	return {
		internal = list(state.internal),
		next_internal = list(state.next_internal),
		query = list(state.query),
		next_query = list(state.next_query),
		mode = state.mode,
		stored = state.handler.stored,
	}
end

-- PipeTransportPower.step: what came in last tick is what goes out this one.
local function step(state: State, time: number)
	if state.date ~= time then
		state.date = time
		state.query = state.next_query
		state.next_query = zeros()
		local was = state.internal
		state.internal = state.next_internal
		state.next_internal = was
	end
end

-- PipeTransportPower.receiveEnergy: power into the pipe by a side, no more than its most.
function powerpipes.receive(pipe: any, from: number, energy: number, time: number): number
	local state = pipe.power :: State
	step(state, time)
	if state.next_internal[from] > state.max then
		return 0
	end
	state.next_internal[from] += energy
	if state.next_internal[from] > state.max then
		energy -= state.next_internal[from] - state.max
		state.next_internal[from] = state.max
		energy = math.max(energy, 0)
	end
	return energy
end

-- PipeTransportPower.requestEnergy: what is asked for through a side; a wooden kinesis pipe
-- passes on only what pipes ask of it (requestEnergy hook).
function powerpipes.request(pipe: any, net: Net, from: number, amount: number, time: number)
	local state = pipe.power :: State
	step(state, time)
	if pipe.kind == WOOD and not net.pipe(pipe, from) then
		return
	end
	state.next_query[from] += math.floor(amount)
end

-- PipePowerWood.updateEntity: what it holds goes into its pipe, by the sides it came from.
local function wood_update(pipe: any, net: Net, time: number)
	local state = pipe.power :: State
	-- PowerHandler.update: how long ago each side gave power.
	local recent = {}
	for side = 0, 5 do
		recent[side] = state.sources[side] > 0
		if state.sources[side] > 0 then
			state.sources[side] -= 1
		end
	end
	if state.handler.stored <= 0 then
		return
	end
	local sources = 0
	for side = 0, 5 do
		if not net.joined(pipe, side) then
			state.from[side] = false
		else
			if recent[side] then
				state.from[side] = true
			end
			if state.from[side] then
				sources += 1
			end
		end
	end
	if sources <= 0 then
		power.use(state.handler, 5, 5, true)
		return
	end
	local stored = state.handler.stored
	local remove
	if stored > 40 then
		remove = stored / 40 + 4
	elseif stored > 10 then
		remove = stored / 10
	else
		remove = 1
	end
	remove /= sources
	for side = 0, 5 do
		if state.from[side] then
			local usable = power.use(state.handler, 0, remove, false)
			local sent = powerpipes.receive(pipe, side, usable, time)
			if sent > 0 then
				power.use(state.handler, 0, sent, true)
			end
		end
	end
end

-- PipeTransportPower.updateEntity. What is beside it is looked up once a side for the tick.
function powerpipes.tick(pipe: any, net: Net, time: number)
	local state = pipe.power :: State
	if pipe.kind == WOOD then
		wood_update(pipe, net, time)
		power.tick(state.handler)
	end
	step(state, time)
	if pipe.kind == IRON then
		state.max = powerpipes.MODES[state.mode]
	end
	local others: { [number]: any } = {}
	local machines: { [number]: power.Receiver } = {}
	for side = 0, 5 do
		if net.joined(pipe, side) then
			local other = net.pipe(pipe, side)
			if other then
				others[side] = other
			else
				local d = SIDES[side]
				local found = power.at(pipe.x + d[1], pipe.y + d[2], pipe.z + d[3])
				if found and found.machine and not found.pipe then
					machines[side] = found
				end
			end
		end
	end
	local previous = state.display
	local display = zeros()
	local internal, query = state.internal, state.query
	for i = 0, 5 do
		if internal[i] > 0 then
			local total = 0
			for j = 0, 5 do
				if j ~= i and query[j] > 0 and (others[j] or machines[j]) then
					total += query[j]
				end
			end
			for j = 0, 5 do
				if j ~= i and query[j] > 0 then
					local watts = 0
					local machine = machines[j]
					local other = others[j]
					if machine and machine.request() > 0 then
						watts = internal[i] / total * query[j]
						watts = machine.receive(watts, true)
						internal[i] -= watts
					elseif other then
						watts = internal[i] / total * query[j]
						watts = powerpipes.receive(other, opposite(j), watts, time)
						internal[i] -= watts
					end
					display[j] += watts
					display[i] += watts
				end
			end
		end
	end
	local highest = 0
	for k = 0, 5 do
		display[k] = (previous[k] * 9 + display[k]) / 10
		highest = math.max(highest, display[k])
	end
	state.display = display
	state.overload += if highest > state.max * 0.95 then 1 else -1
	state.overload = math.clamp(state.overload, 0, OVERLOAD_TICKS)
	-- Machines beside it ask; the pipe asks the pipes beside it for what is asked of it.
	for k, machine in machines do
		local request = machine.request()
		if request > 0 then
			powerpipes.request(pipe, net, k, request, time)
		end
	end
	local asked = 0
	for m = 0, 5 do
		asked += state.query[m]
	end
	for l, other in others do
		local wanted = math.min(asked - state.query[l], state.max)
		if wanted ~= 0 then
			powerpipes.request(other, net, opposite(l), wanted, time)
		end
	end
end

-- PipeTransportPower.isOverloaded.
function powerpipes.overloaded(pipe: any): boolean
	return (pipe.power :: State).overload >= OVERLOAD_TICKS
end

-- Whether power goes through it (TriggerPipeContents' ContainsEnergy).
function powerpipes.carries(pipe: any): boolean
	for _, shown in (pipe.power :: State).display do
		if shown > 1e-4 then
			return true
		end
	end
	return false
end

-- PipePowerWood.requestsPower.
function powerpipes.requests(pipe: any): boolean
	local state = pipe.power :: State
	local h = state.handler
	if state.full then
		local request = h.stored < h.capacity / 2
		if request then
			state.full = false
		end
		return request
	end
	state.full = h.stored >= h.capacity - 10
	return not state.full
end

-- The wooden kinesis pipe's receptor: a PIPE handler, which only engines feed. `side` is
-- where the power came in, which it then gives into its pipe by.
function powerpipes.receptor(pipe: any): power.Receiver?
	if pipe.kind ~= WOOD then
		return nil
	end
	local state = pipe.power :: State
	local h = state.handler
	return {
		min = h.min,
		max = h.max,
		pipe = true,
		machine = false,
		receive = function(energy: number, from_pipe: boolean?, side: number?): number
			local used = energy
			if not from_pipe then
				if used < h.min then
					return 0
				end
				used = math.min(used, h.max)
			end
			if side then
				-- PowerHandler.updateSources.
				state.sources[side] = 10
			end
			-- A PIPE handler keeps what fits and gives back the rest.
			local added = math.min(used, h.capacity - h.stored)
			h.stored += added
			return added
		end,
		request = function(): number
			return power.request(h)
		end,
	}
end

-- PipePowerIron, with a wrench: the next mode, or the one before while sneaking.
function powerpipes.switch_mode(pipe: any, back: boolean)
	local state = pipe.power :: State
	state.mode = (state.mode + (if back then 6 else 1)) % 7
	state.max = powerpipes.MODES[state.mode]
	pipe.dirty = true
	oxide.chat.print(`Switched to {state.max} MJ/t limit`)
end

-- ActionPowerLimiter.
function powerpipes.set_mode(pipe: any, mode: number)
	local state = pipe.power :: State
	if state.mode ~= mode then
		state.mode = mode
		state.max = powerpipes.MODES[mode]
		pipe.dirty = true
		pipe.look = nil
	end
end

return powerpipes
