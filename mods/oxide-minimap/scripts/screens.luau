--!strict
-- The map's own screens: its settings and their pages, the list of waypoints and the one that
-- names a new one.

local access = require("access")
local keys = require("keys")
local map = require("map")
local settings = require("settings")
local waypoints = require("waypoints")

local screens = {}

type Button = {
	x: number,
	y: number,
	w: number,
	h: number,
	label: string,
	-- What the option is now, at the row's right end.
	value: string?,
	enabled: boolean,
	press: () -> (),
}

type Page = {
	-- The page's buttons for a window of this size, and what it draws under them.
	buttons: (w: number, h: number) -> { Button },
	draw: (d: Canvas, w: number, h: number) -> (),
	key: ((key: string, text: string?) -> boolean?)?,
	-- Buttons as the game's own, not the panel's flat rows.
	stone: boolean?,
	back: () -> (),
}

local function inside(mx: number, my: number, b: Button): boolean
	return mx >= b.x and my >= b.y and mx < b.x + b.w and my < b.y + b.h
end

local function fit(d: Canvas, text: string, width: number): string
	if d:measure(text) <= width then
		return text
	end
	local available = width - d:measure("...")
	local shown = ""
	for _, code in utf8.codes(text) do
		local longer = shown .. utf8.char(code)
		if d:measure(longer) > available then
			break
		end
		shown = longer
	end
	return shown .. "..."
end

-- The game's centred text: whole numbers, so an odd width leans right.
local function centred(d: Canvas, text: string, x: number, y: number, rgb: number)
	d:text(math.floor(x) - math.floor(d:measure(text) / 2), y, text, rgb)
end

local function drawFlat(d: Canvas, b: Button, mx: number, my: number)
	local ground, rgb = 0x173038, 0xCFE8EB
	if not b.enabled then
		ground, rgb = 0x142126, 0x8FA1A6
	elseif inside(mx, my, b) then
		ground, rgb = 0x29575C, 0xEBFFFF
	end
	d:rect(b.x, b.y, b.w, b.h, ground)
	local y = math.floor(b.y + (b.h - 8) / 2)
	if b.value then
		local width = d:measure(b.value)
		d:text(b.x + 7, y, fit(d, b.label, b.w - width - 22), rgb)
		d:text(b.x + b.w - width - 7, y, b.value, rgb)
	else
		centred(d, fit(d, b.label, b.w - (if b.w < 20 then 0 else 14)), b.x + b.w / 2, y, rgb)
	end
end

-- GuiButton: two halves of gui.png's row for how the button is.
local function drawStone(d: Canvas, b: Button, mx: number, my: number)
	local sheet = oxide.assets.game("gui")
	local over = b.enabled and inside(mx, my, b)
	local v = if not b.enabled then 46 elseif over then 86 else 66
	local half = b.w / 2
	for _, part in { { b.x, 0 }, { b.x + half, 200 - half } } do
		d:image(sheet, part[1], b.y, half, b.h, {
			u0 = part[2] / 256,
			v0 = v / 256,
			u1 = (part[2] + half) / 256,
			v1 = (v + 20) / 256,
		})
	end
	local rgb = if not b.enabled then 0xA0A0A0 elseif over then 0xFFFFA0 else 0xE0E0E0
	centred(d, b.label, b.x + half, b.y + (b.h - 8) / 2, rgb)
end

local open: Page? = nil

local function close()
	open = nil
	oxide.ui.close()
end

local function show(page: Page)
	local buttons: { Button } = {}
	open = page
	local opened = oxide.ui.open({
		draw = function(d, mx, my)
			local w, h = d.width, d.height
			-- GuiScreen.drawDefaultBackground's shade, darker toward the bottom.
			for strip = 0, 7 do
				d:rect(0, h * strip / 8, w, h / 8, 0x101010, (192 + 16 * (strip + 0.5) / 8) / 255)
			end
			page.draw(d, w, h)
			buttons = page.buttons(w, h)
			for _, button in buttons do
				(if page.stone then drawStone else drawFlat)(d, button, mx, my)
			end
		end,
		mouse_pressed = function(mx, my, which)
			if which ~= 0 then
				return
			end
			for _, button in buttons do
				if button.enabled and inside(mx, my, button) then
					oxide.audio.play("random.click")
					button.press()
					return
				end
			end
		end,
		key_pressed = function(key, text)
			if page.key and page.key(key, text) then
				return true
			end
			if key == "ESCAPE" then
				page.back()
				-- The page behind this one is open now, unless there was none.
				return open ~= nil
			end
			return false
		end,
		closed = function()
			if open == page then
				open = nil
			end
		end,
	})
	if not opened then
		open = nil
	end
end

------------------------------------------------------------------------------------------
-- The settings

local ROW = 14

-- The panel's place for rows `tall` units in all: its left, top, width and height.
local function panel(w: number, h: number, tall: number): (number, number, number, number)
	local width = math.min(w - 16, 226)
	local height = tall + 48
	return math.floor((w - width) / 2), math.floor((h - height) / 2), width, height
end

local function drawPanel(d: Canvas, title: string, x: number, y: number, width: number, height: number)
	d:rect(x, y, width, height, 0x0B141A)
	d:rect(x, y, 3, height, 0x40ADB3)
	d:text(x + 10, y + 8, title, 0xCCF0F2)
end

local function rowHeight(option: settings.Option, row: number): number
	return if option.arrows then 16 else row
end

-- The rows of a page's options, from `y` down; returns where they end.
local function optionRows(into: { Button }, options: { settings.Option }, x: number, y: number, width: number, row: number): number
	for _, option in options do
		local tall = rowHeight(option, row)
		local enabled = option.needs == nil or access.allows(option.needs)
		local across = width - 20 - (if option.arrows then 38 else 0)
		local function step(back: boolean): () -> ()
			return function()
				settings.change(option, back)
				if option.id == "zoom" then
					map.showZoom()
				end
			end
		end
		table.insert(into, {
			x = x + 10,
			y = y,
			w = across,
			h = tall - 1,
			label = option.label,
			value = if option.needs == "cave" and not enabled then "Surface only" else settings.text(option),
			enabled = enabled,
			press = step(false),
		})
		if option.arrows then
			for at, label in { "<", ">" } do
				table.insert(into, {
					x = x + 10 + across + 1 + (at - 1) * 19,
					y = y,
					w = 18,
					h = tall - 1,
					label = label,
					enabled = enabled,
					press = step(at == 1),
				})
			end
		end
		y += tall
	end
	return y
end

local function total(options: { settings.Option }, row: number): number
	local tall = 0
	for _, option in options do
		tall += rowHeight(option, row)
	end
	return tall
end

local openHub: () -> ()

-- A page of options, with Back under them.
local function openOptions(title: string, options: { settings.Option }, row: number, extra: ((d: Canvas, x: number, bottom: number) -> ())?)
	show({
		back = openHub,
		draw = function(d, w, h)
			local x, y, width, height = panel(w, h, total(options, row))
			drawPanel(d, title, x, y, width, height)
			if extra then
				extra(d, x, y + height)
			end
		end,
		buttons = function(w, h)
			local x, y, width = panel(w, h, total(options, row))
			local list: { Button } = {}
			local finish = optionRows(list, options, x, y + 22, width, row)
			table.insert(list, { x = x + width - 68, y = finish + 4, w = 58, h = 15, label = "Back", enabled = true, press = openHub })
			return list
		end,
	})
end

local function openDisplay()
	openOptions("Minimap Options", settings.PAGES.display, 12, function(d, x, bottom)
		local cx, cy = x + 73, bottom - 14
		d:text(x + 10, cy - 4, "Preview", 0xCCF0F2)
		d:rect(cx - 14, cy - 10, 28, 20, 0x173038)
		map.marker(d, cx, cy, 0, 1.25)
	end)
end

local function openKeys()
	local waiting: string? = nil
	show({
		back = openHub,
		draw = function(d, w, h)
			local x, y, width, height = panel(w, h, ROW * #keys.list)
			drawPanel(d, "Minimap Controls", x, y, width, height)
		end,
		buttons = function(w, h)
			local x, y, width = panel(w, h, ROW * #keys.list)
			local list: { Button } = {}
			y += 22
			for _, key in keys.list do
				local label = keys.label(key.id)
				table.insert(list, {
					x = x + 10,
					y = y,
					w = width - 20,
					h = ROW - 1,
					label = key.name,
					value = if waiting == key.id then `> {label} <` else label,
					enabled = true,
					press = function()
						waiting = key.id
					end,
				})
				y += ROW
			end
			table.insert(list, { x = x + width - 68, y = y + 4, w = 58, h = 15, label = "Back", enabled = true, press = openHub })
			return list
		end,
		key = function(key)
			local id = waiting
			if not id then
				return false
			end
			waiting = nil
			if key ~= "ESCAPE" then
				keys.set(id, key)
			end
			return true
		end,
	})
end

local openWaypoints: () -> ()

function openHub()
	local hub = settings.PAGES.hub
	local pages = {
		{ "Minimap Options", openDisplay },
		{ "Surface Map Options", function()
			openOptions("Surface Map Options", settings.PAGES.surface, ROW)
		end },
		{ "Entity Radar Options", function()
			openOptions("Entity Radar Options", settings.PAGES.radar, ROW)
		end },
		{ "Minimap Controls", openKeys },
	} :: { { any } }
	local tall = total(hub, ROW) + ROW * #pages + 16
	show({
		back = close,
		draw = function(d, w, h)
			local x, y, width, height = panel(w, h, tall)
			drawPanel(d, "Oxide Minimap", x, y, width, height)
			local shortcuts = `{keys.label("zoom")} Zoom   {keys.label("large")} Large map   {keys.label("waypoint")} Waypoint`
			d:text(x + 10, y + height - 14, fit(d, shortcuts, width - 20), 0xABC9CF)
		end,
		buttons = function(w, h)
			local x, y, width = panel(w, h, tall)
			local list: { Button } = {}
			y = optionRows(list, hub, x, y + 22, width, ROW)
			for _, page in pages do
				table.insert(list, {
					x = x + 10,
					y = y,
					w = width - 20,
					h = ROW - 1,
					label = page[1],
					enabled = page[1] ~= "Entity Radar Options" or access.allows("radar"),
					press = page[2],
				})
				y += ROW
			end
			local half = (width - 24) / 2
			table.insert(list, { x = x + 10, y = y + 4, w = half, h = 15, label = "Waypoints", enabled = true, press = openWaypoints })
			table.insert(list, { x = x + 14 + half, y = y + 4, w = half, h = 15, label = "Done", enabled = true, press = close })
			return list
		end,
		-- The key that opened it closes it.
		key = function(key)
			if key == oxide.input.key("menu") then
				close()
				return true
			end
			return false
		end,
	})
end
screens.openSettings = openHub

------------------------------------------------------------------------------------------
-- The waypoints

local PER_PAGE = 5

-- Names the place the player is at; `back` is where Add and Cancel lead.
local function openAdd(back: () -> ())
	local x, y, z = oxide.player.position()
	if not x or not y or not z then
		return
	end
	local px, py, pz = math.floor(x), math.floor(y), math.floor(z)
	local dimension = oxide.player.dimension() or 0
	local name = ""
	local opened = oxide.timer.now()
	local function ready(): boolean
		return string.match(name, "%S") ~= nil
	end
	local function add()
		waypoints.add({ name = string.match(name, "^%s*(.-)%s*$") or name, x = px, y = py, z = pz, dimension = dimension })
		back()
	end
	show({
		stone = true,
		back = back,
		draw = function(d, w)
			centred(d, "Add Waypoint", w / 2, 48, 0xFFFFFF)
			d:text(w / 2 - 100, 88, "Name this location", 0xBFBFBF)
			d:rect(w / 2 - 101, 103, 202, 22, 0xA0A0A0)
			d:rect(w / 2 - 100, 104, 200, 20, 0x000000)
			local blink = math.floor((oxide.timer.now() - opened) / 0.3) % 2 == 0
			d:text(w / 2 - 96, 110, name .. (if blink then "_" else ""), 0xE0E0E0)
			centred(d, `{px}, {py}, {pz}`, w / 2, 132, 0xBFBFBF)
		end,
		buttons = function(w, h)
			local left = w / 2 - 100
			return {
				{ x = left, y = h - 52, w = 98, h = 20, label = "Add", enabled = ready(), press = add },
				{ x = left + 102, y = h - 52, w = 98, h = 20, label = "Cancel", enabled = true, press = back },
			}
		end,
		key = function(key, text)
			if key == "ESCAPE" then
				return false
			elseif key == "RETURN" or key == "NUMPADENTER" then
				if ready() then
					add()
				end
			elseif key == "BACK" then
				local last = utf8.offset(name, -1)
				if last then
					name = string.sub(name, 1, last - 1)
				end
			elseif text and text ~= "" and not string.find(text, "[%c\u{00A7}]") then
				if (utf8.len(name .. text) or math.huge) <= waypoints.NAME_LENGTH then
					name ..= text
				end
			end
			return true
		end,
	})
end

function screens.openAdd()
	openAdd(close)
end

function openWaypoints()
	local page = 0
	show({
		stone = true,
		back = openHub,
		draw = function(d, w)
			centred(d, "Waypoints", w / 2, 20, 0xFFFFFF)
			if #waypoints.list == 0 then
				centred(d, "No waypoints yet", w / 2, 72, 0xBFBFBF)
			end
			for row = 1, PER_PAGE do
				local point = waypoints.list[page * PER_PAGE + row]
				if point then
					local label = `{point.name} ({point.x}, {point.y}, {point.z})`
					d:text(w / 2 - 142, 48 + (row - 1) * 23, fit(d, label, 212), 0xFFFFFF)
				end
			end
		end,
		buttons = function(w, h)
			local list: { Button } = {}
			for row = 1, PER_PAGE do
				local index = page * PER_PAGE + row
				if waypoints.list[index] then
					table.insert(list, {
						x = w / 2 + 78,
						y = 42 + (row - 1) * 23,
						w = 64,
						h = 20,
						label = "Delete",
						enabled = true,
						press = function()
							waypoints.remove(index)
							page = math.min(page, math.max(#waypoints.list - 1, 0) // PER_PAGE)
						end,
					})
				end
			end
			local left = w / 2 - 100
			local function turn(by: number): () -> ()
				return function()
					page += by
				end
			end
			table.insert(list, { x = left, y = h - 68, w = 48, h = 20, label = "<", enabled = page > 0, press = turn(-1) })
			table.insert(list, { x = left + 52, y = h - 68, w = 96, h = 20, label = "Add...", enabled = true, press = function()
				openAdd(openWaypoints)
			end })
			table.insert(list, {
				x = left + 152,
				y = h - 68,
				w = 48,
				h = 20,
				label = ">",
				enabled = (page + 1) * PER_PAGE < #waypoints.list,
				press = turn(1),
			})
			table.insert(list, { x = left, y = h - 40, w = 200, h = 20, label = "Done", enabled = true, press = openHub })
			return list
		end,
	})
end

return screens
