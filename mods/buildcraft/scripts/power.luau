--!strict
-- BuildCraft's power (buildcraft.api.power): PowerHandler, which a machine keeps its
-- minimum joules in, and IPowerReceptor, what an engine or a kinesis pipe finds beside it to
-- give them to. Each part of the mod that has receptors says how to find them
-- (`power.register`), and each that gives power out how to find that (`power.emitters`).

local power = {}

-- A PowerHandler: what it takes at once, what it must hold to work, what it holds at most,
-- what it loses each tick (PerditionCalculator), and what it holds now.
export type Handler = {
	min: number,
	max: number,
	activation: number,
	capacity: number,
	loss: number,
	stored: number,
}

-- An IPowerReceptor as an engine or a pipe sees it: the least and most it takes from an
-- engine at once (PowerReceiver.getMinEnergyReceived and getMaxEnergyReceived), and
-- receiveEnergy, which gives back what it used. `from_pipe` is PowerHandler.Type.PIPE as
-- the source, which the least and most do not hold for.
export type Receiver = {
	min: number,
	max: number,
	-- A pipe's: engines turn to pipes first (switchOrientation(true)).
	pipe: boolean,
	-- A MACHINE or STORAGE handler's (Type.canReceiveFromPipes): kinesis pipes give to it.
	machine: boolean,
	receive: (energy: number, from_pipe: boolean?, side: number?) -> number,
	-- PowerReceiver.powerRequest: what it would take now.
	request: () -> number,
}

local finders: { (x: number, y: number, z: number) -> Receiver? } = {}
local emitters: { (x: number, y: number, z: number, side: number) -> boolean } = {}

-- PowerHandler.configure, with configurePowerPerdition's loss a tick.
function power.handler(min: number, max: number, activation: number, capacity: number, loss: number): Handler
	return { min = min, max = math.max(min, max), activation = activation, capacity = capacity, loss = loss, stored = 0 }
end

-- PowerHandler.applyPerdition, for one tick.
function power.tick(handler: Handler)
	if handler.stored > 0 then
		handler.stored = math.max(handler.stored - handler.loss, 0)
	end
end

-- PowerHandler.useEnergy: all it holds up to `most`, if it holds `least`; otherwise none.
function power.use(handler: Handler, least: number, most: number, really: boolean): number
	if handler.stored < least then
		return 0
	end
	local used = math.min(handler.stored, most)
	if really then
		handler.stored -= used
	end
	return used
end

-- PowerReceiver.receiveEnergy, for a machine: from an engine, what is between its least and
-- most (and it eats what an engine gives past what it can hold); from a pipe, what fits.
function power.receive(handler: Handler, energy: number, from_pipe: boolean?): number
	local used = energy
	if not from_pipe then
		if used < handler.min then
			return 0
		end
		used = math.min(used, handler.max)
	end
	local room = handler.capacity - handler.stored
	local added = math.min(used, room)
	handler.stored += added
	if not from_pipe then
		return math.min(energy, handler.max)
	end
	return added
end

-- PowerReceiver.powerRequest.
function power.request(handler: Handler): number
	return math.max(math.min(handler.max, handler.capacity - handler.stored), 0)
end

-- An engine's or pipe's receptor for a machine's handler.
function power.receiver(handler: Handler): Receiver
	return {
		min = handler.min,
		max = handler.max,
		pipe = false,
		machine = true,
		receive = function(energy: number, from_pipe: boolean?): number
			return power.receive(handler, energy, from_pipe)
		end,
		request = function(): number
			return power.request(handler)
		end,
	}
end

-- Has a part of the mod answer for the receptors at a place.
function power.register(find: (x: number, y: number, z: number) -> Receiver?)
	table.insert(finders, find)
end

-- Has a part of the mod answer for what gives power out of a side at a place
-- (IPowerEmitter.canEmitPowerFrom), which a wooden kinesis pipe joins.
function power.emitters(find: (x: number, y: number, z: number, side: number) -> boolean)
	table.insert(emitters, find)
end

-- The receptor at a place, if one is there.
function power.at(x: number, y: number, z: number): Receiver?
	for _, find in finders do
		local found = find(x, y, z)
		if found then
			return found
		end
	end
	return nil
end

-- Whether what is at a place gives power out of `side`.
function power.emits(x: number, y: number, z: number, side: number): boolean
	for _, find in emitters do
		if find(x, y, z, side) then
			return true
		end
	end
	return false
end

return power
