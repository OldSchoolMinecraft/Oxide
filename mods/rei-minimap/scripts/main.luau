-- Rei's Minimap v1.8 for Beta 1.7.3, by ReiFNSK, as a mod for Oxide.
--
-- This is a port of the original, class for class, through Oxide's mod API:
--
--   ReiMinimap.onTickInGame (a ModLoader hook)  ->  the "frame" event and a HUD layer
--   ReiMinimap.surfaceCalc and caveCalc         ->  oxide.world.map, which draws the same
--                                                   picture natively, on a worker
--   Tessellator and OpenGL                      ->  the canvas: images, transforms, a mask
--   GuiScreen and its controls                  ->  oxide.ui.open (screens.luau, gui.luau)
--   KeyInput and keyconfig.txt                  ->  oxide.input (keys.luau)
--   option.txt and the .points files            ->  oxide.storage (options.luau,
--                                                   waypoints.luau)
--   the chat's welcome line                     ->  the "chat" event
--
-- What it draws, what it is called, where it is and what it does are the original's.

local S = require("state")
local keys = require("keys")
local options = require("options")
local render = require("render")
local screens = require("screens")
local waypoints = require("waypoints")

local ZOOM_LIST = { [0] = 0.5, 1.0, 1.5, 2.0, 4.0, 8.0 }
local ZOOMS = 6
-- updateFrequencys: the chunks drawn a frame, from Very Low to Very High.
local UPDATE_FREQUENCYS = { [0] = 2, 5, 10, 20, 40 }

local SECTION = "\u{00A7}"

local function chatInfo(line: string)
	oxide.chat.print(SECTION .. "E[Rei's Minimap] " .. line)
end

-- The world was entered: what the original did when theWorld changed to another level.
local function enterWorld()
	S.inWorld = true
	S.multiplayer = not oxide.client.singleplayer()
	S.currentLevelName = waypoints.levelName()
	S.currentDimension = oxide.player.dimension() or 0
	S.chatTime = oxide.timer.now()
	-- A server says what it allows in its welcome line; a world of one's own allows it all.
	local own = not S.multiplayer
	S.chatWelcomed = own
	S.allowCavemap = own
	S.allowEntitiesRadar = own
	S.allowEntityPlayer = own
	S.allowEntityAnimal = own
	S.allowEntityMob = own
	S.allowEntitySlime = own
	S.allowEntitySquid = own
	waypoints.load()
	S.stripCount = 0
	S.forceUpdate = true
	S.guiScreen = nil
end

-- The welcome line: "§0§0", then one or more of "§1" to "§9" and "§a" to "§d", then "§e§f".
-- §1 allows the cave map, §2 players on the radar, §3 animals, §4 mobs, §5 slimes and
-- §6 squid.
local function readWelcome(line: string): boolean
	local found = false
	local at = 1
	local open, close = SECTION .. "0" .. SECTION .. "0", SECTION .. "e" .. SECTION .. "f"
	while true do
		local first, last = string.find(line, open, at, true)
		if not first then
			break
		end
		local cursor = last + 1
		local codes = {}
		while string.sub(line, cursor, cursor + #SECTION - 1) == SECTION do
			local code = string.sub(line, cursor + #SECTION, cursor + #SECTION)
			if not string.find(code, "^[1-9a-d]$") then
				break
			end
			table.insert(codes, code)
			cursor += #SECTION + 1
		end
		if #codes > 0 and string.sub(line, cursor, cursor + #close - 1) == close then
			found = true
			for _, code in codes do
				if code == "1" then
					S.allowCavemap = true
				elseif code == "2" then
					S.allowEntityPlayer = true
				elseif code == "3" then
					S.allowEntityAnimal = true
				elseif code == "4" then
					S.allowEntityMob = true
				elseif code == "5" then
					S.allowEntitySlime = true
				elseif code == "6" then
					S.allowEntitySquid = true
				end
			end
			at = cursor + #close
		else
			at = first + #SECTION + 1
		end
	end
	return found
end

local function onChat(line: string)
	if S.chatWelcomed or not S.inWorld or oxide.timer.now() >= S.chatTime + 10 then
		return
	end
	if not readWelcome(line) then
		return
	end
	S.chatWelcomed = true
	S.allowEntitiesRadar = S.allowEntityPlayer
		or S.allowEntityAnimal
		or S.allowEntityMob
		or S.allowEntitySlime
		or S.allowEntitySquid
	if S.allowCavemap then
		chatInfo("enabled: cavemapping.")
	end
	if S.allowEntitiesRadar then
		local kinds = {}
		if S.allowEntityPlayer then
			table.insert(kinds, "Player")
		end
		if S.allowEntityAnimal then
			table.insert(kinds, "Animal")
		end
		if S.allowEntityMob then
			table.insert(kinds, "Mob")
		end
		if S.allowEntitySlime then
			table.insert(kinds, "Slime")
		end
		if S.allowEntitySquid then
			table.insert(kinds, "Squid")
		end
		chatInfo("enabled: entities radar (" .. table.concat(kinds, ", ") .. ")")
	end
end

-- checkGuiScreen: the map is drawn with no screen open, and over the chat, the death
-- screen and the mod's own screens.
local function checkGuiScreen(screen: string?): boolean
	return screen == nil or screen == "chat" or screen == "death" or (screen == "mod" and oxide.ui.is_open())
end

-- How many chunks out the picture reaches for a zoom: the original drew a square of
-- (ceil(4 / zoom) * 2 + 1) chunks a side, and one of 17 for the large map.
local function reach(zoom: number): number
	return math.ceil(4.0 / zoom)
end

-- mapCalc: asks for the map's picture as often as the original finished one. It drew a
-- few chunks a frame (Update Frequency) until the picture was whole, or, with Threading
-- on, a whole picture at a time on a thread of its own with a rest between them.
local function mapCalc()
	local map = render.map
	local radius = if S.fullmap then 8 else math.max(reach(S.currentZoom), reach(S.targetZoom))
	local due
	if S.forceUpdate then
		due = true
	elseif S.threading then
		local rest = UPDATE_FREQUENCYS[4 - S.updateFrequencySetting] * 2 / 1000
		due = oxide.timer.now() - S.lastRequest >= rest
	else
		local side = radius * 2 + 1
		S.stripCount += UPDATE_FREQUENCYS[S.updateFrequencySetting]
		due = S.stripCount >= side * side
	end
	if not due or map:busy() then
		return
	end
	local cave = S.renderType == 1 and S.allowCavemap
	local started = map:render({
		x = S.posX,
		y = S.posY,
		z = S.posZ,
		radius = radius,
		mode = if cave then "cave" else "surface",
		lighting = ({ [0] = "dynamic", "day", "night", "none" })[S.lightmap] or "dynamic",
		undulate = S.undulate,
		depth = S.heightmap,
		transparency = S.transparency,
		environment = S.environmentColor,
		omit_height = S.omitHeightCalc,
		hide_snow = S.hideSnow,
		slime = S.showSlimeChunk,
		-- The slopes are lit from the top left of the map as it lies on the screen.
		light_angle = if S.roundmap and not S.fullmap then 45.0 - S.yaw else -45.0,
	})
	if started then
		S.forceUpdate = false
		S.stripCount = 0
		S.lastRequest = oxide.timer.now()
	end
end

-- onTickInGame, up to the drawing: once a frame while the player is in a world.
local function onFrame()
	S.drawn = false
	if not oxide.client.in_world() then
		S.inWorld = false
		return
	end
	local x, feet, z = oxide.player.position()
	if not x then
		return
	end
	if not S.inWorld then
		enterWorld()
	end
	S.posX, S.feetY, S.posZ = x, feet, z
	-- The player's own posY is at the eyes.
	S.posY = feet + 1.62
	S.yaw = oxide.player.look() or 0.0
	local dimension = oxide.player.dimension() or 0
	if dimension ~= S.currentDimension then
		S.currentDimension = dimension
		waypoints.select(dimension)
		S.stripCount = 0
		S.forceUpdate = true
	end
	if not S.chatWelcomed and oxide.timer.now() >= S.chatTime + 10 then
		S.chatWelcomed = true
	end
	S.visibleEntitiesRadar = S.allowEntitiesRadar and S.configEntitiesRadar
	S.visibleEntityPlayer = S.allowEntityPlayer and S.configEntityPlayer
	S.visibleEntityAnimal = S.allowEntityAnimal and S.configEntityAnimal
	S.visibleEntityMob = S.allowEntityMob and S.configEntityMob
	S.visibleEntitySlime = S.allowEntitySlime and S.configEntitySlime
	S.visibleEntitySquid = S.allowEntitySquid and S.configEntitySquid

	local screen = oxide.client.screen()
	-- The pointer being free without a screen is not a screen.
	if screen == "released" then
		screen = nil
	end
	keys.update()
	if screen ~= nil then
		if S.fullmap then
			S.fullmap = false
			S.forceUpdate = true
			S.stripCount = 0
		end
	else
		if not S.fullmap then
			if keys.isKeyPush(keys.TOGGLE_ZOOM) then
				if oxide.input.is_down("sneak") then
					S.flagZoom = (if S.flagZoom == 0 then ZOOMS else S.flagZoom) - 1
				else
					S.flagZoom = (S.flagZoom + 1) % ZOOMS
				end
			elseif keys.isKeyPush(keys.ZOOM_IN) and S.flagZoom < ZOOMS - 1 then
				S.flagZoom += 1
			elseif keys.isKeyPush(keys.ZOOM_OUT) and S.flagZoom > 0 then
				S.flagZoom -= 1
			end
			S.targetZoom = ZOOM_LIST[S.flagZoom]
		end
		if keys.isKeyPush(keys.TOGGLE_ENABLE) then
			S.enable = not S.enable
			S.stripCount = 0
			S.forceUpdate = true
		end
		if S.allowCavemap and keys.isKeyPush(keys.TOGGLE_CAVE_MAP) then
			S.renderType = (S.renderType + 1) % 2
			S.stripCount = 0
			S.forceUpdate = true
		end
		if keys.isKeyPush(keys.TOGGLE_WAYPOINTS) then
			S.visibleWaypoints = not S.visibleWaypoints
		end
		if keys.isKeyPush(keys.TOGGLE_LARGE_MAP) then
			S.fullmap = not S.fullmap
			S.forceUpdate = true
			S.stripCount = 0
		end
		if S.allowEntitiesRadar and keys.isKeyPush(keys.TOGGLE_ENTITIES_RADAR) then
			S.configEntitiesRadar = not S.configEntitiesRadar
		end
		if keys.isKeyPushUp(keys.SET_WAYPOINT) then
			screens.openEditor()
		end
		if keys.isKeyPush(keys.MENU_KEY) then
			screens.openMenu()
		end
	end

	-- The death point: where the player was when the death screen came up.
	if S.deathPoint and screen == "death" and S.guiScreen ~= "death" then
		local px, py, pz = math.floor(S.posX), math.floor(S.posY), math.floor(S.posZ)
		local red, green, blue = math.random(), math.random(), math.random()
		local there = false
		for _, pt in S.wayPts do
			if pt.type == 1 and pt.x == px and pt.y == py and pt.z == pz and pt.enable then
				there = true
				break
			end
		end
		if not there then
			table.insert(S.wayPts, waypoints.new("Death Point", px, py, pz, true, red, green, blue, 1))
			waypoints.save()
		end
	end
	S.guiScreen = screen

	if S.enable and checkGuiScreen(screen) then
		mapCalc()
		local now = oxide.timer.now()
		local elapsed = now - S.previousTime
		S.zoomVisible -= elapsed
		if S.currentZoom ~= S.targetZoom then
			local step = math.max(0.0, math.min(1.0, elapsed * 4.0))
			S.currentZoom += (S.targetZoom - S.currentZoom) * step
			if math.abs(S.currentZoom - S.targetZoom) < 5.0E-4 then
				S.currentZoom = S.targetZoom
			end
			S.zoomVisible = 3.0
		end
		S.previousTime = now
		S.drawn = true
	end
end

local mod = {}

function mod.init()
	options.load()
	keys.register()
	render.load()
	oxide.events.on("frame", onFrame)
	oxide.events.on("chat", onChat)
	oxide.events.on("leave", function()
		S.inWorld = false
	end)
	oxide.ui.hud("minimap", render.draw)
end

return mod
