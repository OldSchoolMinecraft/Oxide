-- The original's four screens: GuiOptionScreen, GuiKeyConfigScreen, GuiWaypointScreen and
-- GuiWaypointEditorScreen, with GuiOptionButton, GuiKeyConfigButton and GuiWaypoint. Each
-- screen is a table with what GuiScreen had: initGui, drawScreen, actionPerformed and
-- keyTyped. Places, sizes, colours and words are the original's.

local S = require("state")
local gui = require("gui")
local keys = require("keys")
local options = require("options")
local util = require("util")
local waypoints = require("waypoints")

local screens = {}

local half, rect, text, centered = util.half, util.rect, util.text, util.centered
local WHITE, GREY, PANEL = 0xFFFFFFFF, 0xFFC0C0C0, 0xA0000000

local function chatInfo(line: string)
	oxide.chat.print("\u{00A7}E[Rei's Minimap] " .. line)
end

-- The screen that is open, and Minecraft.displayGuiScreen.
local current = nil

local function display(screen)
	if screen == nil then
		current = nil
		oxide.ui.close()
		return
	end
	-- initGui is run at the screen's next draw: only a draw can measure text.
	screen.stale = true
	screen.controlList = {}
	screen.selectedButton = nil
	local previous = current
	current = screen
	local opened = oxide.ui.open({
		draw = function(d, mx: number, my: number)
			if screen.stale or screen.width ~= d.width or screen.height ~= d.height then
				screen.stale = false
				screen.width, screen.height = d.width, d.height
				screen.controlList = {}
				screen.initGui(d)
			end
			screen.mouseX, screen.mouseY = mx, my
			if screen.updateScreen then
				screen.updateScreen()
			end
			screen.drawScreen(d, mx, my)
		end,
		-- GuiScreen.mouseClicked: the left button presses every control under it.
		mouse_pressed = function(mx: number, my: number, button: number)
			if button ~= 0 or screen.stale then
				return
			end
			for _, control in table.clone(screen.controlList) do
				if current ~= screen then
					break
				end
				if control.mousePressed(mx, my) then
					screen.selectedButton = control
					screen.actionPerformed(control)
				end
			end
		end,
		-- GuiScreen.mouseMovedOrUp.
		mouse_released = function(_mx: number, _my: number, button: number)
			local selected = screen.selectedButton
			if button == 0 and selected then
				if selected.mouseReleased then
					selected.mouseReleased()
				end
				screen.selectedButton = nil
			end
		end,
		mouse_scrolled = function(_mx: number, _my: number, notches: number)
			if screen.mouseScrolled then
				screen.mouseScrolled(notches)
			end
		end,
		key_pressed = function(key: string, typed: string?, shift: boolean)
			if screen.stale then
				return false
			end
			return screen.keyTyped(key, typed or "", shift)
		end,
		closed = function()
			if current == screen then
				current = nil
			end
			if screen.onGuiClosed then
				screen.onGuiClosed()
			end
		end,
	})
	if not opened then
		current = previous
	end
end

local function drawControls(screen, d, mx: number, my: number)
	for _, control in screen.controlList do
		control.draw(d, mx, my)
	end
end

-- The title in its own box above the panel.
local function drawTitle(d, title: string, width: number, top: number)
	local titleWidth = d:measure(title)
	local left = half(width - titleWidth)
	local right = half(width + titleWidth)
	rect(d, left - 2, top - 22, right + 2, top - 8, PANEL)
	centered(d, title, half(width), top - 19, WHITE)
end

--------------------------------------------------------------------------------------------
-- GuiOptionScreen

-- GuiOptionButton's widths are static: they only grow, as pages are opened.
local NAME_WIDTH, VALUE_WIDTH, BUTTON_WIDTH = 0, 0, 0

local function optionButton(d, entry)
	local button = { x = 0, y = 0, option = entry, value = options.valueAt(entry, 0), enabled = true }
	for _, v in entry.values do
		VALUE_WIDTH = math.max(VALUE_WIDTH, d:measure(v.text) + 4)
	end
	NAME_WIDTH = math.max(NAME_WIDTH, d:measure(entry.text .. ": "))
	BUTTON_WIDTH = VALUE_WIDTH + 8 + NAME_WIDTH

	function button.draw(canvas, mx: number, my: number)
		local hover = util.inside(mx, my, button.x, button.y, BUTTON_WIDTH, 10)
		text(canvas, entry.text, button.x, button.y + 1, if hover then WHITE else GREY)
		local x1 = button.x + NAME_WIDTH + 8
		local x2 = x1 + VALUE_WIDTH
		rect(canvas, x1, button.y, x2, button.y + 10 - 1, if hover then 0x66FFFFFF else button.value.color)
		centered(canvas, button.value.text, x1 + half(VALUE_WIDTH), button.y + 1, WHITE)
	end

	function button.mousePressed(mx: number, my: number): boolean
		if button.enabled and util.inside(mx, my, button.x, button.y, BUTTON_WIDTH, 10) then
			-- nextValue.
			button.value = options.valueAt(entry, (options.indexOf(entry, button.value) + 1) % #entry.values)
			return true
		end
		return false
	end

	return button
end

local TITLES = {
	[0] = "Rei's Minimap v1.8 [Beta 1.7.3]",
	"Minimap Options",
	"SurfaceMap Options",
	"Entities Radar Options",
	"About Rei's Minimap",
}

function screens.option(page: number?)
	local screen = { page = page or 0 }
	local buttons = {}
	local exitMenu, waypoint, keyconfig
	local top, left, right, bottom, centerX = 0, 0, 0, 0, 0

	function screen.initGui(d)
		centerX = half(screen.width)
		buttons = {}
		for _, entry in options.list do
			-- A server that has not allowed the cave map or the radar does not show them.
			local allowed = not S.multiplayer
				or (
					(entry.id ~= "RENDER_TYPE" or S.allowCavemap)
					and (entry.id ~= "ENTITIES_RADAR_OPTION" or S.allowEntitiesRadar)
				)
			if entry.page == screen.page and allowed then
				local button = optionButton(d, entry)
				local value = options.get(entry)
				if options.indexOf(entry, value) ~= -1 then
					button.value = value
				end
				table.insert(screen.controlList, button)
				table.insert(buttons, button)
			end
		end
		left = half(screen.width - BUTTON_WIDTH)
		top = half(screen.height - #buttons * 10)
		right = half(screen.width + BUTTON_WIDTH)
		bottom = half(screen.height + #buttons * 10)
		for i, button in buttons do
			button.x = left
			button.y = top + (i - 1) * 10
		end
		waypoint, keyconfig = nil, nil
		if screen.page == 0 then
			exitMenu = gui.simpleButton(centerX - 95, bottom + 7, 60, 14, "Exit Menu")
			waypoint = gui.simpleButton(centerX - 30, bottom + 7, 60, 14, "Waypoints")
			keyconfig = gui.simpleButton(centerX + 35, bottom + 7, 60, 14, "Keyconfig")
			table.insert(screen.controlList, exitMenu)
			table.insert(screen.controlList, waypoint)
			table.insert(screen.controlList, keyconfig)
		else
			exitMenu = gui.simpleButton(centerX - 30, bottom + 7, 60, 14, "Back")
			table.insert(screen.controlList, exitMenu)
		end
	end

	function screen.drawScreen(d, mx: number, my: number)
		drawTitle(d, TITLES[screen.page], screen.width, top)
		rect(d, left - 2, top - 2, right + 2, bottom + 1, PANEL)
		drawControls(screen, d, mx, my)
	end

	function screen.actionPerformed(control)
		if control.option then
			local entry = control.option
			-- ReiMinimap.setOption: a sub-option opens its page, a forum its link.
			if options.PAGES[entry.id] then
				display(screens.option(options.PAGES[entry.id]))
			elseif options.LINKS[entry.id] then
				chatInfo(options.LINKS[entry.id])
			end
			options.set(entry, control.value)
			options.save()
		elseif control == exitMenu then
			display(if screen.page == 0 then nil else screens.option(0))
		elseif control == waypoint then
			display(screens.waypoint())
		elseif control == keyconfig then
			display(screens.keyConfig())
		end
	end

	-- GuiScreen.keyTyped: Escape closes the screen, which the game does itself.
	function screen.keyTyped(_key: string, _typed: string, _shift: boolean): boolean
		return false
	end

	return screen
end

--------------------------------------------------------------------------------------------
-- GuiKeyConfigScreen

function screens.keyConfig()
	local screen = {}
	local top, bottom, left, right = 0, 0, 0, 0
	local backButton, saveButton, defaultButton
	local edit = nil

	-- GuiKeyConfigButton.
	local function keyButton(x: number, y: number, label: number, button: number, input)
		local control = { x = x, y = y, w = label + 12 + button, h = 9, keyInput = input, buttonText = keys.getKeyName(input) }

		local function overKey(mx: number, my: number): boolean
			return mx >= control.x + control.w - button and mx < control.x + control.w and my >= control.y and my < control.y + control.h
		end

		function control.draw(d, mx: number, my: number)
			local hover = util.inside(mx, my, control.x, control.y, control.w, control.h)
			text(d, input.label, control.x, control.y + 1, if hover then WHITE else GREY)
			local shown = control.buttonText
			if control == edit then
				shown = ">" .. shown .. "<"
			end
			local unbound = keys.getKey(input) == nil
			local default = keys.isDefault(input)
			local color = if overKey(mx, my)
				then 0x66FFFFFF
				elseif unbound then (if default then 0xA00000FF else 0xA0FF8000)
				else (if default then 0xA000FF00 else 0xA0FF0000)
			rect(d, control.x + control.w - button, control.y, control.x + control.w, control.y + control.h, color)
			centered(d, shown, control.x + control.w - half(button), control.y + 1, WHITE)
		end

		control.mousePressed = overKey
		return control
	end

	function screen.initGui(d)
		-- calcLabelWidth measures the keys' enum names, not the labels shown.
		local label = -1
		local button = 30
		for _, input in keys.list do
			label = math.max(label, d:measure(input.name))
			button = math.max(button, d:measure(">" .. keys.getKeyName(input) .. "<"))
		end
		button += 2
		left = util.trunc((screen.width - label - button - 12) / 2)
		right = util.trunc((screen.width + label + button + 12) / 2)
		top = util.trunc((screen.height - #keys.list * 10) / 2)
		bottom = util.trunc((screen.height + #keys.list * 10) / 2)
		local y = top
		for _, input in keys.list do
			table.insert(screen.controlList, keyButton(left, y, label, button, input))
			y += 10
		end
		local centerX = util.trunc(screen.width / 2)
		backButton = gui.simpleButton(centerX - 74, bottom + 7, 46, 14, "Back")
		saveButton = gui.simpleButton(centerX - 23, bottom + 7, 46, 14, "Save")
		defaultButton = gui.simpleButton(centerX + 28, bottom + 7, 46, 14, "Default")
		table.insert(screen.controlList, backButton)
		table.insert(screen.controlList, saveButton)
		table.insert(screen.controlList, defaultButton)
	end

	function screen.drawScreen(d, mx: number, my: number)
		drawTitle(d, "Key Config", screen.width, top)
		rect(d, left - 2, top - 2, right + 2, bottom + 1, PANEL)
		drawControls(screen, d, mx, my)
	end

	function screen.actionPerformed(control)
		if control.keyInput then
			edit = control
		elseif control == saveButton then
			-- Oxide keeps each key as it is given; there is nothing left to write.
			chatInfo("Keyconfig Saved.")
		elseif control == defaultButton then
			keys.setDefaults()
			screen.stale = true
		elseif control == backButton then
			display(screens.option(0))
		end
	end

	function screen.keyTyped(key: string, _typed: string, _shift: boolean): boolean
		if edit then
			keys.setKey(edit.keyInput, key)
			edit = nil
			screen.stale = true
			return true
		end
		return false
	end

	return screen
end

--------------------------------------------------------------------------------------------
-- GuiWaypointScreen

local MAX_STRING_WIDTH, LIST_SIZE = 160, 9

function screens.waypoint()
	local screen = {}
	local wayPts = S.wayPts
	local guiWaypoints = {}
	local scrollbar = gui.scrollbar(0, 0, 12, 90)
	local backButton, addButton, removeButton, cancelButton
	local scroll = 0
	local removeMode = false
	local maxStringWidth = 64

	local function setWaypoints()
		for i, row in guiWaypoints do
			local number = i - 1 + scroll
			row.setWaypoint(number + 1, wayPts[number + 1])
		end
	end

	local function updateGui()
		local gwpWidth = math.min(MAX_STRING_WIDTH, maxStringWidth) + 16
		local top = half(screen.height - 90 - 4)
		local left = half(screen.width - gwpWidth - 45 - 12)
		local right = half(screen.width + gwpWidth + 45 + 12)
		for i, row in guiWaypoints do
			row.bounds(left + 2, top + 2 + 10 * (i - 1), gwpWidth + 45, 9)
		end
		scrollbar.x = right - 12
		scrollbar.y = top + 2
	end

	local function updateWaypoints(d)
		maxStringWidth = 64
		for i, pt in wayPts do
			maxStringWidth = math.max(maxStringWidth, d:measure(i .. ") " .. pt.name))
		end
		scrollbar.setMinimum(0)
		scrollbar.setMaximum(#wayPts)
		scrollbar.setVisibleAmount(math.min(LIST_SIZE, #wayPts))
		scroll = util.trunc(scrollbar.getValue())
		updateGui()
		setWaypoints()
	end

	local function setRemoveMode(mode: boolean)
		backButton.enabled, backButton.enabled2 = not mode, not mode
		addButton.enabled, addButton.enabled2 = not mode, not mode
		removeButton.enabled, removeButton.enabled2 = not mode, not mode
		cancelButton.enabled, cancelButton.enabled2 = mode, mode
		removeMode = mode
	end

	-- What the editor and the rows ask of the list. The list is laid out again at the next
	-- draw, which is when text can be measured.
	function screen.addWaypoint(pt)
		if not table.find(wayPts, pt) then
			table.insert(wayPts, pt)
			waypoints.save()
			screen.stale = true
			screen.toEnd = true
		end
	end

	local function removeWaypoint(pt)
		local at = table.find(wayPts, pt)
		if at then
			table.remove(wayPts, at)
			waypoints.save()
			screen.stale = true
		end
		removeMode = false
	end

	function screen.updateWaypoint(pt)
		if table.find(wayPts, pt) then
			waypoints.save()
			screen.stale = true
		end
	end

	-- GuiWaypoint: a row of the list, with its colour and its switch.
	local COLOR1 = { [0] = 0xFFFFFFFF, [1] = 0xFFFF0000 }
	local COLOR2 = { [0] = 0xFFC0C0C0, [1] = 0xFFC00000 }

	local function waypointRow()
		local row = { waypoint = nil, number = 0, name = nil :: string?, clickTime = oxide.timer.now() }
		local rowTop, rowBottom, rowLeft, rowRight = 0, 0, 0, 0
		local cleft, cright, bleft, bright = 0, 0, 0, 0

		function row.setWaypoint(number: number, pt)
			row.number = number
			row.waypoint = pt
			row.name = nil
		end

		function row.bounds(x: number, y: number, w: number, h: number)
			rowTop, rowBottom, rowLeft, rowRight = y, y + h, x, x + w
			cright = rowRight - 2 - 30 - 2
			cleft = cright - 9
			bright = rowRight - 2
			bleft = bright - 30
		end

		local function mouseIn(mx: number, my: number): boolean
			return my >= rowTop and my < rowBottom and mx >= rowLeft and mx < rowRight
		end
		local function colorIn(mx: number, my: number): boolean
			return my >= rowTop and my < rowBottom and mx >= cleft and mx < cright
		end
		local function buttonIn(mx: number, my: number): boolean
			return my >= rowTop and my < rowBottom and mx >= bleft and mx < bright
		end

		function row.draw(d, mx: number, my: number)
			local pt = row.waypoint
			if not pt then
				return
			end
			if not row.name then
				local name = row.number .. ") " .. pt.name
				while d:measure(name) > 160 do
					local last = utf8.offset(name, -1)
					name = string.sub(name, 1, (last or #name) - 1)
				end
				row.name = name
			end
			local hover = mouseIn(mx, my)
			text(d, row.name :: string, rowLeft + 1, rowTop + 1, (if hover then COLOR1 else COLOR2)[pt.type])
			local tooltip = hover and mx < cleft
			rect(d, cleft, rowTop, cright, rowBottom, 0xFF000000 + waypoints.rgb(pt))
			hover = buttonIn(mx, my)
			local label = if removeMode then "X" elseif pt.enable then "ON" else "OFF"
			local color = if hover
				then 0x80FFFFFF
				elseif removeMode then 0x50FFFFFF
				elseif pt.enable then 0xA000FF00
				else 0xA0FF0000
			rect(d, bleft, rowTop, bright, rowBottom, color)
			centered(d, label, half(bleft + bright), rowTop + 1, WHITE)
			if tooltip then
				local tip = string.format("X:%d, Y:%d, Z:%d", pt.x, pt.y, pt.z)
				local width = d:measure(tip)
				local drawLeft = mx - util.trunc(width / 2) - 1
				rect(d, drawLeft, my - 11, drawLeft + width + 2, my - 1, PANEL)
				centered(d, tip, mx, my - 10, WHITE)
			end
		end

		function row.mousePressed(mx: number, my: number): boolean
			local pt = row.waypoint
			if not pt or not mouseIn(mx, my) then
				return false
			end
			if colorIn(mx, my) then
				pt.red, pt.green, pt.blue = math.random(), math.random(), math.random()
				screen.updateWaypoint(pt)
				return true
			end
			if buttonIn(mx, my) then
				if removeMode then
					removeWaypoint(pt)
				else
					pt.enable = not pt.enable
					screen.updateWaypoint(pt)
				end
				return true
			end
			-- A second click within 0.3 seconds edits the waypoint.
			local now = oxide.timer.now()
			if now < row.clickTime + 0.3 then
				display(screens.waypointEditor(screen, pt))
				return true
			end
			row.clickTime = now
			return false
		end

		return row
	end

	for i = 1, LIST_SIZE do
		guiWaypoints[i] = waypointRow()
	end

	function screen.initGui(d)
		for _, row in guiWaypoints do
			table.insert(screen.controlList, row)
		end
		table.insert(screen.controlList, scrollbar)
		updateWaypoints(d)
		if screen.toEnd then
			screen.toEnd = false
			scrollbar.setValue(scrollbar.max)
			scroll = util.trunc(scrollbar.getValue())
			setWaypoints()
		end
		local centerX = util.trunc(screen.width / 2)
		local bottom = half(screen.height + 90)
		backButton = gui.simpleButton(centerX - 65, bottom + 7, 40, 14, "Back")
		addButton = gui.simpleButton(centerX - 20, bottom + 7, 40, 14, "Add")
		removeButton = gui.simpleButton(centerX + 25, bottom + 7, 40, 14, "Remove")
		cancelButton = gui.simpleButton(centerX - 20, bottom + 7, 40, 14, "Cancel")
		table.insert(screen.controlList, backButton)
		table.insert(screen.controlList, addButton)
		table.insert(screen.controlList, removeButton)
		table.insert(screen.controlList, cancelButton)
		setRemoveMode(removeMode)
	end

	function screen.updateScreen()
		local value = util.trunc(scrollbar.getValue())
		if scroll ~= value then
			scroll = value
			setWaypoints()
		end
	end

	function screen.drawScreen(d, mx: number, my: number)
		local gwpWidth = math.min(MAX_STRING_WIDTH, maxStringWidth) + 16
		local top = half(screen.height - 90)
		local bottom = half(screen.height + 90)
		local left = half(screen.width - gwpWidth - 45 - 10)
		local right = half(screen.width + gwpWidth + 45 + 10)
		rect(d, left - 2, top - 2, right + 2, bottom + 2, PANEL)
		drawControls(screen, d, mx, my)
		drawTitle(d, "Waypoints", screen.width, top)
	end

	function screen.keyTyped(key: string, _typed: string, _shift: boolean): boolean
		if key == "HOME" then
			scrollbar.setValue(scrollbar.min)
		elseif key == "UP" then
			scrollbar.unitDecrement()
		elseif key == "PRIOR" then
			scrollbar.blockDecrement()
		elseif key == "END" then
			scrollbar.setValue(scrollbar.max)
		elseif key == "DOWN" then
			scrollbar.unitIncrement()
		elseif key == "NEXT" then
			scrollbar.blockIncrement()
		end
		return false
	end

	-- Mouse.getDWheel: three rows a notch.
	function screen.mouseScrolled(notches: number)
		if notches ~= 0 then
			scrollbar.setValue(scrollbar.getValue() + (if notches < 0 then 3 else -3))
		end
	end

	function screen.actionPerformed(control)
		if control == backButton then
			display(screens.option(0))
		elseif control == removeButton then
			setRemoveMode(true)
		elseif control == cancelButton then
			setRemoveMode(false)
		elseif control == addButton then
			display(screens.waypointEditor(screen, nil))
		end
	end

	return screen
end

--------------------------------------------------------------------------------------------
-- GuiWaypointEditorScreen

local function parseInt(value: string): number
	if string.find(value, "^%-?%d+$") then
		return tonumber(value) or 0
	end
	return 0
end

function screens.waypointEditor(parent, waypoint)
	local screen = {}
	local backup = if waypoint then waypoints.copy(waypoint) else nil
	local name, x, y, z
	if waypoint then
		name, x, y, z = waypoint.name, waypoint.x, waypoint.y, waypoint.z
	else
		name, x, y, z = "", math.floor(S.posX), math.floor(S.posY), math.floor(S.posZ)
	end
	local nameField = gui.textField(name, 0)
	nameField.active()
	local xField = gui.textField(string.format("%d", x), 1)
	local yField = gui.textField(string.format("%d", y), 2)
	local zField = gui.textField(string.format("%d", z), 1)
	nameField.next, nameField.prev = xField, zField
	xField.next, xField.prev = yField, nameField
	yField.next, yField.prev = zField, xField
	zField.next, zField.prev = nameField, yField
	local rgb = {}
	for i = 1, 3 do
		local bar = gui.scrollbar(0, 0, 118, 10)
		bar.setMinimum(0)
		bar.setMaximum(255)
		bar.setVisibleAmount(0)
		bar.orientation = gui.HORIZONTAL
		rgb[i] = bar
	end
	rgb[1].setValue((if waypoint then waypoint.red else math.random()) * 255)
	rgb[2].setValue((if waypoint then waypoint.green else math.random()) * 255)
	rgb[3].setValue((if waypoint then waypoint.blue else math.random()) * 255)
	local okButton, cancelButton
	local measure = function(_: string): number
		return 0
	end

	function screen.initGui(d)
		measure = function(value: string): number
			return d:measure(value)
		end
		local width, height = screen.width, screen.height
		local middle = util.trunc(height / 2)
		for i, bar in rgb do
			bar.x = half(width - 150)
			bar.y = middle + 20 + (i - 1) * 10
			table.insert(screen.controlList, bar)
		end
		nameField.setBounds(half(width - 150), middle - 40, 150, 9)
		xField.setBounds(half(width - 150), middle - 20, 150, 9)
		yField.setBounds(half(width - 150), middle - 10, 150, 9)
		zField.setBounds(half(width - 150), middle, 150, 9)
		table.insert(screen.controlList, nameField)
		table.insert(screen.controlList, xField)
		table.insert(screen.controlList, yField)
		table.insert(screen.controlList, zField)
		okButton = gui.simpleButton(util.trunc(width / 2) - 65, middle + 58, 60, 14, "OK")
		cancelButton = gui.simpleButton(util.trunc(width / 2) + 5, middle + 58, 60, 14, "Cancel")
		table.insert(screen.controlList, okButton)
		table.insert(screen.controlList, cancelButton)
	end

	function screen.drawScreen(d, mx: number, my: number)
		local width, height = screen.width, screen.height
		local middle = util.trunc(height / 2)
		local centre = util.trunc(width / 2)
		local fieldLeft = util.trunc((width - 150) / 2)
		local title = "Waypoint Edit"
		local titleWidth = d:measure(title)
		rect(d, half(width - titleWidth) - 2, middle - 71, half(width + titleWidth) + 2, middle - 57, PANEL)
		centered(d, title, centre, middle - 68, WHITE)
		-- The labels are drawn before the panel, which dims them, as the original did.
		local function label(axis: string, field, here: number, at: number)
			local current = string.format("%d", math.floor(here)) == field.text
			text(d, if current then axis .. "Coord: (Current)" else axis .. "Coord:", fieldLeft + 1, at, WHITE)
		end
		label("x", xField, S.posX, middle - 19)
		label("y", yField, S.posY, middle - 9)
		label("z", zField, S.posZ, middle + 1)
		rect(d, fieldLeft - 2, middle - 50, util.trunc((width + 150) / 2) + 2, middle + 52, PANEL)
		centered(d, "Waypoint Name", half(width), middle - 49, WHITE)
		centered(d, "Coordinate", half(width), middle - 29, WHITE)
		centered(d, "Color", half(width), middle + 11, WHITE)
		-- A waypoint being edited takes the colour as the bars are moved.
		if waypoint then
			waypoint.red = rgb[1].getValue() / 255
			waypoint.green = rgb[2].getValue() / 255
			waypoint.blue = rgb[3].getValue() / 255
		end
		local r = bit32.band(util.trunc(rgb[1].getValue()), 255)
		local g = bit32.band(util.trunc(rgb[2].getValue()), 255)
		local b = bit32.band(util.trunc(rgb[3].getValue()), 255)
		centered(d, string.format("R:%03d", r), centre - 15, middle + 21, 0x80808080)
		centered(d, string.format("G:%03d", g), centre - 15, middle + 31, 0x80808080)
		centered(d, string.format("B:%03d", b), centre - 15, middle + 41, 0x80808080)
		rect(d, half(width + 90), middle + 20, half(width + 150), middle + 50, 0xFF000000 + r * 65536 + g * 256 + b)
		drawControls(screen, d, mx, my)
	end

	local function cancel()
		if waypoint and backup then
			waypoints.assign(waypoint, backup)
		end
		display(parent)
	end

	local function accept()
		local red, green, blue = rgb[1].getValue() / 255, rgb[2].getValue() / 255, rgb[3].getValue() / 255
		if waypoint then
			waypoint.name = nameField.text
			waypoint.x = parseInt(xField.text)
			waypoint.y = parseInt(yField.text)
			waypoint.z = parseInt(zField.text)
			waypoint.red, waypoint.green, waypoint.blue = red, green, blue
			if parent then
				parent.updateWaypoint(waypoint)
			end
		else
			waypoint = waypoints.new(
				nameField.text,
				parseInt(xField.text),
				parseInt(yField.text),
				parseInt(zField.text),
				true,
				red,
				green,
				blue
			)
			if parent then
				parent.addWaypoint(waypoint)
			else
				table.insert(S.wayPts, waypoint)
				waypoints.save()
			end
		end
		display(parent)
	end

	function screen.keyTyped(key: string, typed: string, shift: boolean): boolean
		if key == "ESCAPE" then
			cancel()
		elseif key == "RETURN" and gui.activeField == zField then
			accept()
		elseif gui.activeField then
			gui.activeField.keyTyped(key, typed, shift, measure)
		end
		return true
	end

	function screen.actionPerformed(control)
		if control == okButton then
			accept()
		elseif control == cancelButton then
			cancel()
		end
	end

	return screen
end

-- What the keys open: the menu, and the editor for a new waypoint.
function screens.openMenu()
	display(screens.option(0))
end

function screens.openEditor()
	display(screens.waypointEditor(nil, nil))
end

return screens
