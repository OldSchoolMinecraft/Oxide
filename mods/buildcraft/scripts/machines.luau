--!strict
-- BuildCraft's IMachine and IActionReceptor, as the gates and the pipes see the mod's
-- machines: whether one is at work (TriggerMachine), whether item pipes join it
-- (manageSolids), an engine's heat (TriggerEngineHeat), and the gate actions it takes
-- (allowAction, actionActivated). Each part of the mod with machines says how to find them.

local machines = {}

export type Machine = {
	active: (() -> boolean)?,
	-- IMachine.manageSolids: an item pipe joins it, though it holds no items.
	solids: boolean?,
	-- TileEngine.getEnergyStage.
	stage: (() -> number)?,
	-- The gate actions it takes (ActionMachineControl's "on", "off", "loop") and what it does
	-- when one is active this tick.
	allows: { [string]: boolean }?,
	act: ((action: string) -> ())?,
}

local finders: { (x: number, y: number, z: number) -> Machine? } = {}

function machines.register(find: (x: number, y: number, z: number) -> Machine?)
	table.insert(finders, find)
end

function machines.at(x: number, y: number, z: number): Machine?
	for _, find in finders do
		local found = find(x, y, z)
		if found then
			return found
		end
	end
	return nil
end

return machines
