-- The original's own controls: GuiSimpleButton, GuiScrollbar and GuiTextField. Each is a
-- table with `draw(d, mx, my)` and `mousePressed(mx, my)`, as GuiButton had drawButton and
-- mousePressed; a screen keeps them in its controlList.

local util = require("util")

local gui = {}

-- GuiSimpleButton.
function gui.simpleButton(x: number, y: number, w: number, h: number, text: string)
	local button = { x = x, y = y, w = w, h = h, text = text, enabled = true, enabled2 = true }

	function button.draw(d, mx: number, my: number)
		if not button.enabled2 then
			return
		end
		local hover = util.inside(mx, my, button.x, button.y, button.w, button.h)
		util.rect(d, button.x, button.y, button.x + button.w, button.y + button.h, if hover then 0xC8666666 else 0xA0000000)
		util.centered(d, button.text, button.x + util.half(button.w), button.y + util.half(button.h - 8), 0xFFFFFFFF)
	end

	function button.mousePressed(mx: number, my: number): boolean
		return button.enabled and util.inside(mx, my, button.x, button.y, button.w, button.h)
	end

	return button
end

gui.VERTICAL = 0
gui.HORIZONTAL = 1

-- A triangle or a bar of the scrollbar: white, dim until the pointer is on it.
local shape = table.create(16, 0)
local function fill(d, lit: boolean, x1, y1, x2, y2, x3, y3, x4, y4)
	shape[1], shape[2] = x1, y1
	shape[5], shape[6] = x2, y2
	shape[9], shape[10] = x3, y3
	shape[13], shape[14] = x4, y4
	d:quad(nil, shape, 0xFFFFFF, if lit then 0.6 else 0.3)
end

-- GuiScrollbar. `dragging` is 0 for nothing, 1 and 2 the arrows, 3 and 4 the track on
-- either side of the bar, 5 the bar of an upright one and 6 the bar of a level one.
function gui.scrollbar(x: number, y: number, w: number, h: number)
	local bar = {
		x = x,
		y = y,
		w = w,
		h = h,
		enabled = true,
		orientation = gui.VERTICAL,
		value = 0.0,
		extent = 0.0,
		min = 0.0,
		max = 0.0,
		unit = 1.0,
		block = 9.0,
		dragging = 0,
		draggingPos = 0,
		draggingValue = 0.0,
		draggingTimer = 0.0,
	}
	local REPEAT_START, REPEAT_INTERVAL = 0.5, 0.04

	function bar.setValue(value: number)
		bar.value = math.min(math.max(value, bar.min), bar.max - bar.extent)
	end
	function bar.getValue(): number
		return bar.value
	end
	function bar.setMaximum(max: number)
		bar.max = max
		bar.value = math.min(bar.value, bar.max)
	end
	function bar.setMinimum(min: number)
		bar.min = min
		bar.value = math.max(bar.value, bar.min)
	end
	function bar.setVisibleAmount(extent: number)
		bar.extent = math.min(bar.max - bar.min, extent)
	end
	function bar.unitIncrement()
		bar.value = math.min(bar.max - bar.extent, bar.value + bar.unit)
	end
	function bar.unitDecrement()
		bar.value = math.max(bar.min, bar.value - bar.unit)
	end
	function bar.blockIncrement()
		bar.value = math.min(bar.max - bar.extent, bar.value + bar.block)
	end
	function bar.blockDecrement()
		bar.value = math.max(bar.min, bar.value - bar.block)
	end

	-- The bar's two ends along the track, for a track `length` long that starts at `start`.
	local function ends(start: number, length: number): (number, number)
		local box = length - 20
		local size = bar.extent / (bar.max - bar.min)
		if size * box < 3.0 then
			size = 3.0 / box
		end
		local low = bar.value / (bar.max - bar.min - bar.extent) * (1.0 - size)
		return start + low * box + 10.0, start + (low + size) * box + 10.0
	end

	-- The pointer along the track and across it, and the track's own start and length.
	local function along(mx: number, my: number): (number, number, number, number, number)
		if bar.orientation == gui.VERTICAL then
			return my, mx, bar.y, bar.h, bar.x + bar.w * 0.5
		end
		return mx, my, bar.x, bar.w, bar.y + bar.h * 0.5
	end

	local function mouseDragged(mx: number, my: number)
		local pointer, _, _, length = along(mx, my)
		if bar.dragging == 5 or bar.dragging == 6 then
			local box = length - 20
			local size = bar.extent / (bar.max - bar.min)
			if size * box < 3.0 then
				size = 3.0 / box
			end
			local value = bar.draggingValue
				+ (bar.max - bar.min - bar.extent) / (1.0 - size) * (pointer - bar.draggingPos) / box
			bar.value = math.max(bar.min, math.min(bar.max - bar.extent, value))
		end
		local now = oxide.timer.now()
		if bar.draggingTimer < now then
			bar.mousePressed(mx, my)
			bar.draggingTimer = now + REPEAT_INTERVAL
		end
	end

	function bar.draw(d, mx: number, my: number)
		if bar.value > bar.max - bar.extent then
			bar.value = bar.max - bar.extent
		end
		if bar.value < bar.min then
			bar.value = bar.min
		end
		if bar.dragging ~= 0 then
			mouseDragged(mx, my)
		end
		local pointer, across, start, length, centre = along(mx, my)
		local finish = start + length
		local on = across >= centre - 4.0 and across <= centre + 4.0
		local upright = bar.orientation == gui.VERTICAL
		-- A point along the track and across it, as the screen's x and y.
		local function at(a: number, c: number): (number, number)
			if upright then
				return c, a
			end
			return a, c
		end
		local function quad(lit: boolean, a1, c1, a2, c2, a3, c3, a4, c4)
			local x1, y1 = at(a1, c1)
			local x2, y2 = at(a2, c2)
			local x3, y3 = at(a3, c3)
			local x4, y4 = at(a4, c4)
			fill(d, lit, x1, y1, x2, y2, x3, y3, x4, y4)
		end
		local first = on and pointer >= start and pointer <= start + 8 and (bar.dragging == 0 or bar.dragging == 1)
		quad(first, start, centre, start, centre, start + 8, centre - 4.0, start + 8, centre + 4.0)
		local low, high
		if bar.min < bar.max - bar.extent then
			low, high = ends(start, length)
		else
			low, high = start + 10, finish - 10
		end
		local grip = if upright then 5 else 6
		local held = bar.dragging == grip or (on and pointer >= low and pointer <= high and bar.dragging == 0)
		quad(held, low, centre + 4.0, low, centre - 4.0, high, centre - 4.0, high, centre + 4.0)
		local last = on and pointer >= finish - 8 and pointer <= finish and (bar.dragging == 0 or bar.dragging == 2)
		quad(last, finish, centre, finish, centre, finish - 8, centre + 4.0, finish - 8, centre - 4.0)
	end

	function bar.mousePressed(mx: number, my: number): boolean
		if not (bar.enabled and util.inside(mx, my, bar.x, bar.y, bar.w, bar.h)) then
			return false
		end
		local pointer, across, start, length, centre = along(mx, my)
		local finish = start + length
		if not (across >= centre - 4.0 and across <= centre + 4.0) then
			return false
		end
		if bar.max == bar.min then
			return true
		end
		if bar.dragging == 0 then
			bar.draggingTimer = oxide.timer.now() + REPEAT_START
		end
		-- Nothing to scroll: the original's arithmetic made this a page up, which did nothing.
		if bar.max - bar.min - bar.extent <= 0 then
			if bar.dragging == 0 or bar.dragging == 3 then
				bar.dragging = 3
				bar.blockDecrement()
			end
			return true
		end
		if pointer >= start and pointer <= start + 8 and (bar.dragging == 0 or bar.dragging == 1) then
			bar.dragging = 1
			bar.unitDecrement()
		elseif pointer >= finish - 8 and pointer <= finish and (bar.dragging == 0 or bar.dragging == 2) then
			bar.dragging = 2
			bar.unitIncrement()
		else
			local low, high = ends(start, length)
			if pointer < low and (bar.dragging == 0 or bar.dragging == 3) then
				bar.dragging = 3
				bar.blockDecrement()
			elseif pointer > high and (bar.dragging == 0 or bar.dragging == 4) then
				bar.dragging = 4
				bar.blockIncrement()
			elseif bar.dragging == 0 then
				bar.dragging = if bar.orientation == gui.VERTICAL then 5 else 6
				bar.draggingPos = pointer
				bar.draggingValue = bar.value
			end
		end
		return true
	end

	function bar.mouseReleased()
		bar.dragging = 0
	end

	return bar
end

-- GuiTextField.checkInput's characters for a name: what Beta's font can draw, less the
-- colon, which parted the fields of a line in the original's waypoint files.
local NAME_CHARACTERS =
	" !\"#$%&'()*+,-./0123456789;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_'abcdefghijklmnopqrstuvwxyz{|}~"
	.. "\u{2302}\u{C7}\u{FC}\u{E9}\u{E2}\u{E4}\u{E0}\u{E5}\u{E7}\u{EA}\u{EB}\u{E8}\u{EF}\u{EE}\u{EC}\u{C4}\u{C5}\u{C9}\u{E6}\u{C6}"
	.. "\u{F4}\u{F6}\u{F2}\u{FB}\u{F9}\u{FF}\u{D6}\u{DC}\u{F8}\u{A3}\u{D8}\u{D7}\u{192}\u{E1}\u{ED}\u{F3}\u{FA}\u{F1}\u{D1}\u{AA}"
	.. "\u{BA}\u{BF}\u{AE}\u{AC}\u{BD}\u{BC}\u{A1}\u{AB}\u{BB}"

-- The text field that has the keys: GuiTextField's static `active`.
gui.activeField = nil

-- GuiTextField. `inputType` is 0 for a name, 1 for an x or z and 2 for a y.
function gui.textField(text: string, inputType: number)
	local field = { x = 0, y = 0, w = 0, h = 0, text = text, inputType = inputType, enabled = true, prev = nil, next = nil }

	function field.setBounds(x: number, y: number, w: number, h: number)
		field.x, field.y, field.w, field.h = x, y, w, h
	end

	-- The numbers are kept inside the world: norm, and the same in kt.
	local function bounded(value: string): string?
		local number = tonumber(value)
		if not number or number ~= math.floor(number) or string.find(value, "[^%-%d]") then
			return nil
		end
		if field.inputType == 1 then
			return if number < -32000000 then "-32000000" elseif number >= 32000000 then "31999999" else string.format("%d", number)
		elseif field.inputType == 2 then
			return if number < 0 then "0" elseif number > 129 then "129" else string.format("%d", number)
		end
		return value
	end

	function field.norm()
		if field.inputType ~= 0 then
			field.text = bounded(field.text) or "0"
		end
	end

	function field.active()
		if gui.activeField then
			gui.activeField.norm()
		end
		gui.activeField = field
	end

	local function checkInput(c: string): boolean
		if c == "" then
			return false
		end
		if field.inputType == 0 then
			return string.find(NAME_CHARACTERS, c, 1, true) ~= nil
		elseif field.inputType == 1 then
			return string.find(if field.text == "" then "-0123456789" else "0123456789", c, 1, true) ~= nil
		end
		return string.find("0123456789", c, 1, true) ~= nil
	end

	-- GuiTextField.kt: a key typed into the field. `measure` gives a text's width.
	function field.keyTyped(key: string, c: string, shift: boolean, measure: (string) -> number)
		if key == "BACK" or key == "DELETE" then
			if field.text ~= "" then
				-- The last character, which may be more than a byte.
				local last = utf8.offset(field.text, -1)
				field.text = string.sub(field.text, 1, (last or #field.text) - 1)
			end
			return
		end
		if key == "TAB" then
			if shift then
				gui.prevField()
			else
				gui.nextField()
			end
		end
		if key == "RETURN" then
			gui.nextField()
		end
		if checkInput(c) then
			local new = field.text .. c
			if measure(new) < field.w - 2 then
				if field.inputType ~= 0 then
					new = bounded(new) or new
				end
				field.text = new
			end
		end
	end

	function field.draw(d, _mx: number, _my: number)
		util.rect(d, field.x, field.y, field.x + field.w, field.y + field.h, if gui.activeField == field then 0x80C0C0C0 else 0x80606060)
		if field.inputType == 0 then
			util.centered(d, field.text, field.x + util.half(field.w), field.y + 1, 0xFFFFFFFF)
		else
			util.text(d, field.text, field.x + field.w - d:measure(field.text) - 1, field.y + 1, 0xFFFFFFFF)
		end
	end

	-- A click on the field gives it the keys; it is never the button that was pressed.
	function field.mousePressed(mx: number, my: number): boolean
		if util.inside(mx, my, field.x, field.y, field.w, field.h) then
			field.active()
		end
		return false
	end

	return field
end

function gui.nextField()
	if gui.activeField then
		gui.activeField.norm()
		gui.activeField = gui.activeField.next
	end
end

function gui.prevField()
	if gui.activeField then
		gui.activeField.norm()
		gui.activeField = gui.activeField.prev
	end
end

return gui
