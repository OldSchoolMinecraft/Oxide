--!strict
-- BuildCraft|Transport's gates and pipe wires: Gate and GateVanilla (a gate's kind, its
-- trigger and action pairs, the autarchic gate's EnergyPulser), the triggers and actions of
-- buildcraft.core.triggers, transport.triggers and TriggerEngineHeat, and Pipe's wire
-- signals (signalStrength, read from the pipes about and passed on one weaker each pipe).
-- `pipes.luau` keeps a pipe's gate and wires with it and asks this module each tick.

local ids = require("ids")
local power = require("power")
local liquids = require("liquids")
local inventories = require("inventories")
local machines = require("machines")
local SIDES, opposite = ids.SIDES, ids.opposite

local gates = {}

-- GateKind, by the gate item's damage + 1: Single, AND_2, OR_2, AND_3, OR_3, AND_4, OR_4.
gates.SINGLE, gates.AND_2, gates.OR_2, gates.AND_3, gates.OR_3, gates.AND_4, gates.OR_4 = 1, 2, 3, 4, 5, 6, 7
-- How many trigger and action pairs each kind has (GuiGateInterface's nbEntries).
gates.ENTRIES = { [1] = 1, [2] = 2, [3] = 2, [4] = 4, [5] = 4, [6] = 8, [7] = 8 }
-- The kinds' names (item.pipeGate.N) and their pictures' names.
gates.NAMES = {
	[1] = "Basic Gate",
	[2] = "Iron AND Gate",
	[3] = "Iron OR Gate",
	[4] = "Gold AND Gate",
	[5] = "Gold OR Gate",
	[6] = "Diamond AND Gate",
	[7] = "Diamond OR Gate",
}
gates.LOOKS = { [1] = "", [2] = "iron_and", [3] = "iron_or", [4] = "gold_and", [5] = "gold_or", [6] = "diamond_and", [7] = "diamond_or" }

-- WireColor: red, blue, green and yellow, by the number a pipe keeps them under.
gates.WIRES = { [0] = "red", "blue", "green", "yellow" }
-- The least kind of gate that reads and drives each wire (GateVanilla.addTrigger).
local WIRE_KIND = { [0] = gates.AND_2, gates.AND_3, gates.AND_4, gates.AND_4 }
-- EnumColor's numbers for the wires' colours (ActionExtractionPreset).
gates.WIRE_COLORS = { [0] = 1, 4, 2, 11 }

export type Pulser = { active: boolean, single: boolean, pulsed: boolean, count: number, tick: number }

export type Gate = {
	kind: number,
	autarchic: boolean,
	triggers: { [number]: string },
	params: { [number]: inventories.Stack },
	actions: { [number]: string },
	-- What it gives out: a signal on each wire, and redstone (broadcastSignal,
	-- broadcastRedstone).
	signals: { [number]: boolean },
	redstone: boolean,
	pulser: Pulser?,
}

-- What a pipe holds that the gates read and set; `pipes.luau` makes them.
export type Pipe = {
	x: number,
	y: number,
	z: number,
	block: number,
	kind: number,
	transport: string,
	gate: Gate?,
	wires: { [number]: boolean },
	signal: { [number]: number },
	signal_dirty: boolean,
	dirty: boolean,
	[string]: any,
}

-- What `pipes.luau` lends: the pipe beside a pipe, whether two pipes join, and the pipes'
-- own trigger readings and receptors.
export type Net = {
	at: (x: number, y: number, z: number) -> Pipe?,
	joined: (pipe: Pipe, side: number) -> boolean,
	contents: (pipe: Pipe, trigger: string, param: inventories.Stack?) -> boolean,
	receptor: (pipe: Pipe) -> power.Receiver?,
}

function gates.make(kind: number, autarchic: boolean): Gate
	return {
		kind = kind,
		autarchic = autarchic,
		triggers = {},
		params = {},
		actions = {},
		signals = { [0] = false, false, false, false },
		redstone = false,
		pulser = if autarchic then { active = false, single = false, pulsed = false, count = 0, tick = 0 } else nil,
	}
end

-- The gate item that a gate is, and back (GateVanilla.getGateItem).
function gates.item(gate: Gate, gate_item: number, autarchic_item: number): { number }
	return { if gate.autarchic then autarchic_item else gate_item, 1, gate.kind - 1 }
end

-- Gate.writeToNBT and readFromNBT, as a table kept with the pipe.
function gates.save(gate: Gate?): any
	if not gate then
		return false
	end
	local rows = {}
	for n = 0, 7 do
		local param = gate.params[n]
		rows[n + 1] = {
			gate.triggers[n] or false,
			gate.actions[n] or false,
			if param then { param.id, param.damage } else false,
		}
	end
	local pulser = gate.pulser
	return {
		kind = gate.kind,
		autarchic = gate.autarchic,
		slots = rows,
		signals = { gate.signals[0], gate.signals[1], gate.signals[2], gate.signals[3] },
		redstone = gate.redstone,
		pulser = if pulser then { pulser.active, pulser.single, pulser.pulsed, pulser.count, pulser.tick } else false,
	}
end

function gates.load(data: any): Gate?
	if type(data) ~= "table" or type(data.kind) ~= "number" then
		return nil
	end
	local gate = gates.make(math.clamp(data.kind, 1, 7), data.autarchic == true)
	for n = 0, 7 do
		local row = if type(data.slots) == "table" then data.slots[n + 1] else nil
		if type(row) == "table" then
			if type(row[1]) == "string" then
				gate.triggers[n] = row[1]
			end
			if type(row[2]) == "string" then
				gate.actions[n] = row[2]
			end
			if type(row[3]) == "table" then
				gate.params[n] = { id = row[3][1], count = 1, damage = row[3][2] or 0 }
			end
		end
	end
	if type(data.signals) == "table" then
		for c = 0, 3 do
			gate.signals[c] = data.signals[c + 1] == true
		end
	end
	gate.redstone = data.redstone == true
	if gate.pulser and type(data.pulser) == "table" then
		local p = data.pulser
		gate.pulser = { active = p[1] == true, single = p[2] == true, pulsed = p[3] == true, count = p[4] or 0, tick = p[5] or 0 }
	end
	return gate
end

-- Gate.getConditional: AND or OR, by the kind; nothing for a basic gate.
local function conditional(gate: Gate): string
	if gate.kind == gates.AND_2 or gate.kind == gates.AND_3 or gate.kind == gates.AND_4 then
		return "and"
	elseif gate.kind == gates.OR_2 or gate.kind == gates.OR_3 or gate.kind == gates.OR_4 then
		return "or"
	end
	return "none"
end

-- Whether a gate is lit (GateVanilla.getTextureIconIndex: a signal or redstone given out,
-- or its pulser at work).
function gates.lit(gate: Gate): boolean
	for c = 0, 3 do
		if gate.signals[c] then
			return true
		end
	end
	return gate.redstone or (gate.pulser ~= nil and gate.pulser.active)
end

---------------------------------------------------------------------------------------
-- Triggers and actions, by BuildCraft's unique tags.

export type Info = { name: string, icon: string, pipe: boolean?, parameter: boolean?, needs: boolean? }

local TRIGGERS: { [string]: Info } = {
	["buildcraft.redtone.input.active"] = { name = "Redstone Signal On", icon = "trigger_redstoneinput_active", pipe = true },
	["buildcraft.redtone.input.inactive"] = { name = "Redstone Signal Off", icon = "trigger_redstoneinput_inactive", pipe = true },
	["buildcraft.pipe.contents.empty"] = { name = "Pipe Empty", icon = "trigger_pipecontents_empty", pipe = true },
	["buildcraft.pipe.contents.containsItems"] = { name = "Items Traversing", icon = "trigger_pipecontents_containsitems", pipe = true, parameter = true },
	["buildcraft.pipe.contents.containsFluids"] = { name = "Fluid Traversing", icon = "trigger_pipecontents_containsliquid", pipe = true, parameter = true },
	["buildcraft.pipe.contents.containsEnergy"] = { name = "Power Traversing", icon = "trigger_pipecontents_containsenergy", pipe = true },
	["buildcraft.pipe.contents.requestsEnergy"] = { name = "Power Requested", icon = "trigger_pipecontents_requestsenergy", pipe = true },
	["buildcraft.pipe.contents.tooMuchEnergy"] = { name = "Power Overloading", icon = "trigger_pipecontents_toomuchenergy", pipe = true },
	["buildcraft.inventory.empty"] = { name = "Inventory Empty", icon = "trigger_inventory_empty" },
	["buildcraft.inventory.contains"] = { name = "Items in Inventory", icon = "trigger_inventory_contains", parameter = true },
	["buildcraft.inventory.space"] = { name = "Space in Inventory", icon = "trigger_inventory_space", parameter = true },
	["buildcraft.inventory.full"] = { name = "Inventory Full", icon = "trigger_inventory_full" },
	["buildcraft.inventorylevel.below_25"] = { name = "Contains < 25%", icon = "trigger_inventory_below25", parameter = true, needs = true },
	["buildcraft.inventorylevel.below_50"] = { name = "Contains < 50%", icon = "trigger_inventory_below50", parameter = true, needs = true },
	["buildcraft.inventorylevel.below_75"] = { name = "Contains < 75%", icon = "trigger_inventory_below75", parameter = true, needs = true },
	["buildcraft.fluid.empty"] = { name = "Tank Empty", icon = "trigger_liquidcontainer_empty" },
	["buildcraft.fluid.contains"] = { name = "Fluid in Tank", icon = "trigger_liquidcontainer_contains", parameter = true },
	["buildcraft.fluid.space"] = { name = "Space for Fluid", icon = "trigger_liquidcontainer_space", parameter = true },
	["buildcraft.fluid.full"] = { name = "Tank Full", icon = "trigger_liquidcontainer_full" },
	["buildcraft.work.scheduled"] = { name = "Work Scheduled", icon = "trigger_machine_active" },
	["buildcraft.work.done"] = { name = "Work Done", icon = "trigger_machine_inactive" },
	["buildcraft.engine.stage.blue"] = { name = "Engine Blue", icon = "trigger_engineheat_blue" },
	["buildcraft.engine.stage.green"] = { name = "Engine Green", icon = "trigger_engineheat_green" },
	["buildcraft.engine.stage.yellow"] = { name = "Engine Yellow", icon = "trigger_engineheat_yellow" },
	["buildcraft.engine.stage.red"] = { name = "Engine Red", icon = "trigger_engineheat_red" },
}
for c = 0, 3 do
	local color = gates.WIRES[c]
	local Name = color:sub(1, 1):upper() .. color:sub(2)
	TRIGGERS[`buildcraft.pipe.wire.input.{color}.active`] = { name = `{Name} Pipe Signal On`, icon = `trigger_pipesignal_{color}_active`, pipe = true }
	TRIGGERS[`buildcraft.pipe.wire.input.{color}.inactive`] = { name = `{Name} Pipe Signal Off`, icon = `trigger_pipesignal_{color}_inactive`, pipe = true }
end
gates.TRIGGERS = TRIGGERS

local ACTIONS: { [string]: Info } = {
	["buildcraft.redstone.output"] = { name = "Redstone Signal", icon = "trigger_redstoneinput_active" },
	["buildcraft.pulser.constant"] = { name = "Energy Pulser", icon = "action_machinecontrol_loop" },
	["buildcraft.pulser.single"] = { name = "Single Energy Pulse", icon = "action_machinecontrol_on" },
	["buildcraft.machine.on"] = { name = "On", icon = "action_machinecontrol_on" },
	["buildcraft.machine.off"] = { name = "Off", icon = "action_machinecontrol_off" },
	["buildcraft.machine.loop"] = { name = "Loop", icon = "action_machinecontrol_loop" },
}
-- EnumColor, by number: the tags, names and icons of the colour actions.
local COLOR_TAGS = {
	[0] = "black", "red", "green", "brown", "blue", "purple", "cyan", "light_gray",
	"gray", "pink", "lime", "yellow", "light_blue", "magenta", "orange", "white",
}
gates.COLOR_TAGS = COLOR_TAGS
local function title(tag: string): string
	local words = {}
	for word in tag:gmatch("[^_]+") do
		table.insert(words, word:sub(1, 1):upper() .. word:sub(2))
	end
	return table.concat(words, " ")
end
for c = 0, 3 do
	local color = gates.WIRES[c]
	ACTIONS[`buildcraft.pipe.wire.output.{color}`] = { name = `{title(color)} Pipe Signal`, icon = `trigger_pipesignal_{color}_active` }
end
for n, tag in COLOR_TAGS do
	ACTIONS[`buildcraft.pipe.{tag}`] = { name = `Paint {title(tag)}`, icon = `color_{tag}` }
end
for _, color in { "red", "blue", "green", "yellow" } do
	ACTIONS[`buildcraft.extraction.preset.{color}`] = { name = `{title(color)} Extraction Preset`, icon = `extraction_preset_{color}` }
end
local DIRECTIONS = { [0] = "down", "up", "north", "south", "west", "east" }
for side, name in DIRECTIONS do
	ACTIONS[`buildcraft.pipe.dir.{name}`] = { name = `Direction {title(name)}`, icon = `trigger_dir_{name}` }
end
-- PipePowerIron.PowerMode.
gates.LIMITS = { [0] = 2, 4, 8, 16, 32, 64, 128 }
for n, limit in gates.LIMITS do
	ACTIONS[`buildcraft.power.limiter.m{limit}`] = { name = `{limit} MJ/t Limit`, icon = `trigger_limiter_m{limit}` }
end
gates.ACTIONS = ACTIONS
gates.DIRECTIONS = DIRECTIONS

-- What is beside a pipe through a side that is not a pipe of the mod's.
local function neighbor(pipe: Pipe, net: Net, side: number): (number, number, number, boolean)
	local d = SIDES[side]
	local x, y, z = pipe.x + d[1], pipe.y + d[2], pipe.z + d[3]
	return x, y, z, net.at(x, y, z) ~= nil
end

-- The liquid a filled bucket given as a trigger's parameter is (FluidContainerRegistry).
local function param_liquid(param: inventories.Stack?): string?
	return if param then liquids.of_bucket(param.id) else nil
end

-- StackHelper.canStacksMerge: the same item and damage.
local function same(a: inventories.Stack?, b: inventories.Stack?): boolean
	return a ~= nil and b ~= nil and a.id == b.id and a.damage == b.damage
end

-- A neighbour trigger on the thing at a place, seen through `face` (side.getOpposite()).
local function neighbor_active(tag: string, x: number, y: number, z: number, face: number, param: inventories.Stack?): boolean
	local group = tag:match("^buildcraft%.([%a]+)%.")
	if group == "inventory" then
		-- TriggerInventory.isTriggerActive.
		local views = inventories.view(x, y, z, face)
		if not views or #views == 0 then
			return false
		end
		local found_items, found_space = false, false
		for _, view in views do
			local stack = view.stack
			found_items = found_items or (stack ~= nil and (param == nil or same(stack, param)))
			local mergeable = stack == nil
				or (param ~= nil and same(stack, param) and stack.count < inventories.max_stack(stack.id))
			found_space = found_space or (mergeable and (param == nil or view.fits(param)))
		end
		local state = tag:sub(#"buildcraft.inventory." + 1)
		if state == "empty" then
			return not found_items
		elseif state == "contains" then
			return found_items
		elseif state == "space" then
			return found_space
		end
		return not found_space
	elseif group == "inventorylevel" then
		-- TriggerInventoryLevel.isTriggerActive.
		if not param then
			return false
		end
		local views = inventories.view(x, y, z, face)
		if not views then
			return false
		end
		local space, found = 0, 0
		for _, view in views do
			if view.fits(param) and (view.stack == nil or same(view.stack, param)) then
				space += 1
				found += if view.stack then (view.stack :: inventories.Stack).count else 0
			end
		end
		if space <= 0 then
			return false
		end
		local fraction = found / (space * inventories.max_stack(param.id))
		local level = tonumber(tag:match("below_(%d+)")) or 75
		return fraction < level / 100
	elseif group == "fluid" then
		-- TriggerFluidContainer.isTriggerActive.
		local handler = liquids.handler(x, y, z)
		if not handler or not handler.tanks then
			return false
		end
		local tanks = (handler.tanks :: () -> { liquids.Tank })()
		if #tanks == 0 then
			return false
		end
		local searched = param_liquid(param)
		local state = tag:sub(#"buildcraft.fluid." + 1)
		if state == "empty" or state == "contains" then
			local any = false
			for _, tank in tanks do
				if tank.liquid and tank.amount > 0 and (searched == nil or searched == tank.liquid) then
					any = true
				end
			end
			return if state == "empty" then not any else any
		end
		if searched then
			local fits = handler.fill(searched :: string, 1, false) > 0
			return if state == "space" then fits else not fits
		end
		local room = false
		for _, tank in tanks do
			if not tank.liquid or tank.amount < tank.capacity then
				room = true
			end
		end
		return if state == "space" then room else not room
	elseif group == "work" then
		local machine = machines.at(x, y, z)
		if not machine or not machine.active then
			return false
		end
		local active = (machine.active :: () -> boolean)()
		return if tag == "buildcraft.work.scheduled" then active else not active
	elseif group == "engine" then
		local machine = machines.at(x, y, z)
		if not machine or not machine.stage then
			return false
		end
		local STAGES = { blue = 0, green = 1, yellow = 2, red = 3 }
		local stage = (machine.stage :: () -> number)()
		return stage == STAGES[tag:match("stage%.(%a+)$") or ""]
	end
	return false
end

-- Gate.isNearbyTriggerActive: a pipe trigger on the pipe itself; any other on anything
-- beside it that is not a pipe.
local function trigger_active(pipe: Pipe, net: Net, tag: string, param: inventories.Stack?): boolean
	local info = TRIGGERS[tag]
	if not info then
		return false
	end
	if info.pipe then
		if tag:find("^buildcraft%.redtone%.input") then
			-- TriggerRedstoneInput: the pipe's block is powered.
			local on = (oxide.world.powered(pipe.x, pipe.y, pipe.z)) == true
			return if tag:find("%.active$") then on else not on
		end
		local color = tag:match("^buildcraft%.pipe%.wire%.input%.(%a+)%.")
		if color then
			for c = 0, 3 do
				if gates.WIRES[c] == color then
					local on = (pipe.signal[c] or 0) > 0
					return if tag:find("%.active$") then on else not on
				end
			end
			return false
		end
		return net.contents(pipe, tag, param)
	end
	for side = 0, 5 do
		local x, y, z, is_pipe = neighbor(pipe, net, side)
		if not is_pipe and neighbor_active(tag, x, y, z, opposite(side), param) then
			return true
		end
	end
	return false
end

-- Whether the trigger in a gate's slot holds now (ContainerGateInterface.triggerState).
function gates.slot_active(pipe: Pipe, net: Net, n: number): boolean
	local gate = pipe.gate
	if not gate or not gate.triggers[n] then
		return false
	end
	return trigger_active(pipe, net, gate.triggers[n], gate.params[n])
end

-- The triggers a gate's screen offers (ContainerGateInterface: the pipe's own, then those
-- of what is beside it), in the order of their tags.
function gates.triggers(pipe: Pipe, net: Net): { string }
	local gate = pipe.gate
	if not gate then
		return {}
	end
	local set: { [string]: boolean } = {}
	-- GateVanilla.addTrigger: the wires it reads.
	for c = 0, 3 do
		if pipe.wires[c] and gate.kind >= WIRE_KIND[c] then
			set[`buildcraft.pipe.wire.input.{gates.WIRES[c]}.active`] = true
			set[`buildcraft.pipe.wire.input.{gates.WIRES[c]}.inactive`] = true
		end
	end
	-- PipeTriggerProvider, by its transport.
	set["buildcraft.pipe.contents.empty"] = true
	if pipe.transport == "items" then
		set["buildcraft.pipe.contents.containsItems"] = true
	elseif pipe.transport == "fluids" then
		set["buildcraft.pipe.contents.containsFluids"] = true
	else
		set["buildcraft.pipe.contents.containsEnergy"] = true
		set["buildcraft.pipe.contents.tooMuchEnergy"] = true
		if pipe.kind == 0 then
			set["buildcraft.pipe.contents.requestsEnergy"] = true
		end
	end
	-- TileGenericPipe.getTriggers.
	set["buildcraft.redtone.input.active"] = true
	set["buildcraft.redtone.input.inactive"] = true
	-- DefaultTriggerProvider and the engines', for what is beside it.
	for side = 0, 5 do
		local x, y, z, is_pipe = neighbor(pipe, net, side)
		if not is_pipe then
			local views = inventories.view(x, y, z, opposite(side))
			if views and #views > 0 then
				for tag in TRIGGERS do
					if tag:find("^buildcraft%.inventory") then
						set[tag] = true
					end
				end
			end
			local handler = liquids.handler(x, y, z)
			if handler and handler.tanks and #(handler.tanks :: () -> { liquids.Tank })() > 0 then
				for _, state in { "empty", "contains", "space", "full" } do
					set[`buildcraft.fluid.{state}`] = true
				end
			end
			local machine = machines.at(x, y, z)
			if machine then
				if machine.active then
					set["buildcraft.work.scheduled"] = true
					set["buildcraft.work.done"] = true
				end
				if machine.stage then
					for _, stage in { "blue", "green", "yellow", "red" } do
						set[`buildcraft.engine.stage.{stage}`] = true
					end
				end
			end
		end
	end
	local list = {}
	for tag in set do
		-- A gate with no parameter slots offers none that needs one.
		if gate.kind >= gates.AND_3 or not TRIGGERS[tag].needs then
			table.insert(list, tag)
		end
	end
	table.sort(list)
	return list
end

-- The actions a gate's screen offers: the gate's own (GateVanilla.addActions), the pipe's
-- (`extra`, from `pipes.luau`), and what those beside it take (DefaultActionProvider).
function gates.actions(pipe: Pipe, net: Net, extra: { string }): { string }
	local gate = pipe.gate
	if not gate then
		return {}
	end
	local set: { [string]: boolean } = {}
	for c = 0, 3 do
		if pipe.wires[c] and gate.kind >= WIRE_KIND[c] then
			set[`buildcraft.pipe.wire.output.{gates.WIRES[c]}`] = true
		end
	end
	if gate.pulser then
		set["buildcraft.pulser.constant"] = true
		set["buildcraft.pulser.single"] = true
	end
	for _, tag in extra do
		set[tag] = true
	end
	set["buildcraft.redstone.output"] = true
	for side = 0, 5 do
		local x, y, z, is_pipe = neighbor(pipe, net, side)
		if not is_pipe then
			local machine = machines.at(x, y, z)
			if machine and machine.allows then
				for action in machine.allows :: { [string]: boolean } do
					set[`buildcraft.machine.{action}`] = true
				end
			end
		end
	end
	local list = {}
	for tag in set do
		table.insert(list, tag)
	end
	table.sort(list)
	return list
end

-- EnergyPulser.update: every ten ticks, 1.01 MJ doubled for each other action that asked
-- for it, up to 64, into the pipe's own receptor; once for a single pulse.
local function pulse(pulser: Pulser, receptor: power.Receiver?)
	if not pulser.active and pulser.pulsed then
		pulser.pulsed = false
	end
	if not receptor or not pulser.active then
		return
	end
	local now = pulser.tick
	pulser.tick += 1
	if now % 10 ~= 0 then
		return
	end
	if not pulser.single or not pulser.pulsed then
		receptor.receive(math.min(bit32.lshift(1, math.max(pulser.count - 1, 0)), 64) * 1.01, true)
		pulser.pulsed = true
	end
end

-- Gate.resolveActions: works out which actions are active this tick and does the gate's
-- own. Returns those that are active, for the pipe's own (Pipe.actionsActivated), and
-- whether its redstone and its signals changed.
function gates.resolve(pipe: Pipe, net: Net): ({ [string]: boolean }, boolean, boolean)
	local gate = pipe.gate :: Gate
	local old_redstone = gate.redstone
	local old_signals = gate.signals
	gate.redstone = false
	gate.signals = { [0] = false, false, false, false }
	-- GateVanilla.startResolution.
	local pulser = gate.pulser
	if pulser and pulser.active then
		pulser.active = false
		pulser.count = 0
	end
	local active: { [string]: boolean } = {}
	local counts: { [string]: number } = {}
	local order: { string } = {}
	local mode = conditional(gate)
	for n = 0, 7 do
		local trigger, action = gate.triggers[n], gate.actions[n]
		if trigger and action then
			counts[action] = (counts[action] or 0) + 1
			if active[action] == nil then
				table.insert(order, action)
				active[action] = trigger_active(pipe, net, trigger, gate.params[n])
			elseif mode == "and" then
				active[action] = active[action] and trigger_active(pipe, net, trigger, gate.params[n])
			else
				active[action] = active[action] or trigger_active(pipe, net, trigger, gate.params[n])
			end
		end
	end
	for _, action in order do
		if active[action] then
			if action == "buildcraft.pulser.constant" and pulser then
				pulser.active, pulser.single, pulser.count = true, false, counts[action]
			elseif action == "buildcraft.pulser.single" and pulser then
				pulser.active, pulser.single, pulser.count = true, true, counts[action]
			elseif action == "buildcraft.redstone.output" then
				gate.redstone = true
			elseif action:find("^buildcraft%.pipe%.wire%.output%.") then
				for c = 0, 3 do
					if action == `buildcraft.pipe.wire.output.{gates.WIRES[c]}` then
						gate.signals[c] = true
					end
				end
			elseif action:find("^buildcraft%.machine%.") then
				-- IActionReceptor.actionActivated, on each machine beside it.
				local name = action:sub(#"buildcraft.machine." + 1)
				for side = 0, 5 do
					local x, y, z, is_pipe = neighbor(pipe, net, side)
					local machine = if is_pipe then nil else machines.at(x, y, z)
					if machine and machine.act and machine.allows and (machine.allows :: { [string]: boolean })[name] then
						(machine.act :: (string) -> ())(name)
					end
				end
			end
		end
	end
	-- GateVanilla.update.
	if pulser then
		pulse(pulser, net.receptor(pipe))
	end
	local signals_changed = false
	for c = 0, 3 do
		if old_signals[c] ~= gate.signals[c] then
			signals_changed = true
		end
	end
	return active, old_redstone ~= gate.redstone, signals_changed
end

---------------------------------------------------------------------------------------
-- Wire signals (Pipe.updateSignalState).

-- Pipe.isWireConnectedTo: the pipe beside it has the wire, and the two pipes join.
local function wired(pipe: Pipe, net: Net, side: number, c: number): Pipe?
	local d = SIDES[side]
	local other = net.at(pipe.x + d[1], pipe.y + d[2], pipe.z + d[3])
	if other and other.wires[c] and net.joined(pipe, side) and net.joined(other, opposite(side)) then
		return other
	end
	return nil
end

-- Pipe.receiveSignal.
local function receive(pipe: Pipe, signal: number, c: number): boolean
	local old = pipe.signal[c] or 0
	if signal >= old and signal ~= 0 then
		pipe.signal[c] = signal
		pipe.signal_dirty = true
		if old == 0 then
			pipe.dirty = true
		end
		return true
	end
	return false
end

-- Pipe.readNearbyPipesSignal.
local function read_nearby(pipe: Pipe, net: Net, c: number)
	local found = false
	for side = 0, 5 do
		local other = wired(pipe, net, side, c)
		if other then
			found = receive(pipe, (other.signal[c] or 0) - 1, c) or found
		end
	end
	if not found and (pipe.signal[c] or 0) ~= 0 then
		pipe.signal[c] = 0
		pipe.dirty = true
		for side = 0, 5 do
			local d = SIDES[side]
			local other = net.at(pipe.x + d[1], pipe.y + d[2], pipe.z + d[3])
			if other then
				other.signal_dirty = true
			end
		end
	end
end

-- Pipe.updateSignalState: each wire it has, from its gate or the pipes about, and on to
-- them one weaker.
function gates.update_signals(pipe: Pipe, net: Net)
	for c = 0, 3 do
		if pipe.wires[c] then
			if pipe.gate and (pipe.gate :: Gate).signals[c] then
				receive(pipe, 255, c)
			else
				read_nearby(pipe, net, c)
			end
			local strength = pipe.signal[c] or 0
			if strength > 1 then
				for side = 0, 5 do
					local other = wired(pipe, net, side, c)
					if other then
						receive(other, strength - 1, c)
					end
				end
			end
		end
	end
end

return gates
