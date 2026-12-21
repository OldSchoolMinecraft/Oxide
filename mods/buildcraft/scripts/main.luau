--!strict
-- BuildCraft 4.2.2 (for Minecraft 1.6.4), for Oxide's singleplayer. README.md says what is
-- here and what is not.

local core = require("core")
local liquids = require("liquids")
local power = require("power")
local pipes = require("pipes")
local engines = require("engines")
local factory = require("factory")
local workshop = require("workshop")
local quarry = require("quarry")
local silicon = require("silicon")
local draw = require("draw")
local screens = require("screens")

local mod = {}

function mod.init()
	core.add()
	liquids.add()
	pipes.add()
	engines.add()
	factory.add()
	workshop.add()
	quarry.add()
	silicon.add()
	power.start()
	liquids.start()
	pipes.start()
	engines.start()
	factory.start()
	workshop.start()
	quarry.start()
	silicon.start()
	draw.start()
	screens.start()
end

return mod
