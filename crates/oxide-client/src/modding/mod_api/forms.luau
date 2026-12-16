-- oxide.ui.form: a screen of the game's own kind of buttons, fields, sliders and lists.
--
-- It is written over the functions every mod has (a screen's callbacks and the canvas), runs
-- in the mod's own VM on the mod's own time, and can do nothing a mod could not.

return function(oxide)
	local WHITE, GREY, HOVER, DARK = 0xE0E0E0, 0xA0A0A0, 0xFFFFA0, 0x707070

	local function inside(w, x, y)
		return x >= w.x and y >= w.y and x < w.x + w.width and y < w.y + w.height
	end

	local function enabled(w)
		return w.enabled ~= false and w.visible ~= false
	end

	local function call(form, f, ...)
		if f then
			f(...)
		end
	end

	-- The game's button, its two halves from the two ends of the sheet's.
	local function button(form, d, w, text, state)
		local v = (46 + state * 20) / 256
		local half = w.width / 2
		local bottom = v + math.min(w.height, 20) / 256
		d:image(form.sheet, w.x, w.y, half, w.height, { u0 = 0, v0 = v, u1 = half / 256, v1 = bottom })
		d:image(form.sheet, w.x + half, w.y, half, w.height, { u0 = (200 - half) / 256, v0 = v, u1 = 200 / 256, v1 = bottom })
		local color = if state == 0 then GREY elseif state == 2 then HOVER else WHITE
		d:clip(w.x + 2, w.y, w.width - 4, w.height)
		d:text(math.floor(w.x + (w.width - d:measure(text)) / 2), math.floor(w.y + (w.height - 8) / 2), text, color)
		d:unclip()
	end

	local kinds = {}

	kinds.label = {
		size = function(w)
			return 0, 8
		end,
		draw = function(form, d, w)
			local x = if w.center then w.x - d:measure(w.text) / 2 else w.x
			d:text(math.floor(x), w.y, w.text, w.color or 0xFFFFFF)
		end,
	}

	kinds.button = {
		size = function()
			return 200, 20
		end,
		draw = function(form, d, w, over)
			button(form, d, w, w.text, if not enabled(w) then 0 elseif over then 2 else 1)
		end,
		press = function(form, w)
			oxide.audio.play("random.click")
			call(form, w.on_click, form, w)
		end,
	}

	kinds.checkbox = {
		size = function()
			return 150, 12
		end,
		draw = function(form, d, w, over)
			d:rect(w.x, w.y, 12, 12, GREY)
			d:rect(w.x + 1, w.y + 1, 10, 10, 0x000000)
			if w.value then
				d:rect(w.x + 3, w.y + 3, 6, 6, 0xFFFFFF)
			end
			d:text(w.x + 16, w.y + 2, w.text, if not enabled(w) then GREY elseif over then HOVER else WHITE)
		end,
		press = function(form, w)
			oxide.audio.play("random.click")
			w.value = not w.value
			call(form, w.on_change, w.value, form, w)
		end,
	}

	local function slide(form, w, x)
		local low, high = w.min or 0, w.max or 1
		local share = math.clamp((x - w.x - 4) / (w.width - 8), 0, 1)
		local value = low + (high - low) * share
		if w.step then
			value = math.clamp(low + math.round((value - low) / w.step) * w.step, low, high)
		end
		if value ~= w.value then
			w.value = value
			call(form, w.on_change, value, form, w)
		end
	end

	kinds.slider = {
		size = function()
			return 150, 20
		end,
		draw = function(form, d, w, over)
			if form.held == w then
				slide(form, w, form.mouse_x)
			end
			local low, high = w.min or 0, w.max or 1
			local share = if high > low then (w.value - low) / (high - low) else 0
			button(form, d, w, "", 0)
			local knob = { x = w.x + share * (w.width - 8), y = w.y, width = 8, height = w.height }
			button(form, d, knob, "", 1)
			local text = if w.format then w.format(w.value) else `{w.text}: {math.round(w.value * 100) / 100}`
			local color = if over or form.held == w then HOVER else WHITE
			d:text(math.floor(w.x + (w.width - d:measure(text)) / 2), w.y + 6, text, color)
		end,
		press = function(form, w, x)
			form.held = w
			slide(form, w, x)
		end,
	}

	-- A field shows the end of its text when it is too long for it.
	kinds.field = {
		size = function()
			return 200, 20
		end,
		draw = function(form, d, w)
			d:rect(w.x - 1, w.y - 1, w.width + 2, w.height + 2, GREY)
			d:rect(w.x, w.y, w.width, w.height, 0x000000)
			local focused = form.focus == w
			local text, color = w.value, if enabled(w) then WHITE else DARK
			if text == "" and not focused then
				text, color = w.placeholder or "", DARK
			end
			local over = d:measure(text) + 8 - w.width
			d:clip(w.x + 2, w.y, w.width - 4, w.height)
			local x = w.x + 4 - math.max(over, 0)
			d:text(x, w.y + (w.height - 8) / 2, text, color)
			if focused and oxide.timer.now() % 0.6 < 0.3 then
				d:text(x + d:measure(text), w.y + (w.height - 8) / 2, "_", color)
			end
			d:unclip()
		end,
		press = function(form, w)
			form.focus = w
		end,
		key = function(form, w, key, text)
			local before = w.value
			if key == "BACK" then
				local last = utf8.offset(w.value, -1)
				if last then
					w.value = string.sub(w.value, 1, last - 1)
				end
			elseif key == "RETURN" or key == "NUMPADENTER" then
				call(form, w.on_submit, w.value, form, w)
				return true
			elseif text then
				for _, code in utf8.codes(text) do
					if utf8.len(w.value) < (w.limit or 100) then
						w.value ..= utf8.char(code)
					end
				end
			else
				return false
			end
			if w.value ~= before then
				call(form, w.on_change, w.value, form, w)
			end
			return true
		end,
	}

	local function furthest(w)
		return math.max(#w.items * w.row - w.height, 0)
	end

	kinds.list = {
		size = function()
			return 200, 100
		end,
		draw = function(form, d, w, over)
			w.scroll = math.clamp(w.scroll, 0, furthest(w))
			d:rect(w.x, w.y, w.width, w.height, 0x000000, 0.5)
			d:clip(w.x, w.y, w.width, w.height)
			-- The rows in sight alone: a long list costs no more than a short one.
			local first = math.floor(w.scroll / w.row) + 1
			for n = first, math.min(first + math.ceil(w.height / w.row), #w.items) do
				local y = w.y + (n - 1) * w.row - w.scroll
				if n == w.selected then
					d:rect(w.x, y, w.width, w.row, 0x808080, 0.6)
				end
				d:text(w.x + 4, y + math.floor((w.row - 8) / 2), tostring(w.items[n]), WHITE)
			end
			local far = furthest(w)
			if far > 0 then
				local bar = math.max(w.height * w.height / (#w.items * w.row), 8)
				d:rect(w.x + w.width - 4, w.y + (w.height - bar) * w.scroll / far, 4, bar, GREY)
			end
			d:unclip()
		end,
		press = function(form, w, x, y)
			local n = math.floor((y - w.y + w.scroll) / w.row) + 1
			if w.items[n] ~= nil then
				w.selected = n
				call(form, w.on_select, n, w.items[n], form, w)
			end
		end,
		scroll = function(form, w, notches)
			w.scroll = math.clamp(w.scroll - notches * w.row * 2, 0, furthest(w))
		end,
	}

	local function build(widget, index)
		local kind = kinds[widget.type]
		if not kind then
			error(`widget {index} is a "{widget.type}"; there are button, checkbox, field, label, list and slider`, 4)
		end
		local w = table.clone(widget)
		local width, height = kind.size(w)
		w.left, w.top = w.x or 0, w.y or 0
		w.width, w.height = w.width or width, w.height or height
		w.text = tostring(w.text or "")
		if w.type == "field" then
			w.value = tostring(w.value or "")
		elseif w.type == "slider" then
			w.value = w.value or w.min or 0
		elseif w.type == "list" then
			w.items, w.row, w.scroll = w.items or {}, w.row or 12, 0
		end
		return w
	end

	return function(spec)
		if type(spec) ~= "table" then
			error("a form is made from a table", 2)
		end
		local form = {
			widgets = {},
			sheet = oxide.assets.game("gui"),
			mouse_x = 0,
			mouse_y = 0,
			focus = nil,
			held = nil,
		}
		for index, widget in spec.widgets or {} do
			table.insert(form.widgets, build(widget, index))
		end

		-- A widget by its id: change its `text`, `value`, `items`, `enabled` or `visible`.
		function form.get(self, id)
			for _, w in form.widgets do
				if w.id == id then
					return w
				end
			end
			return nil
		end

		function form.add(self, widget)
			local w = build(widget, #form.widgets + 1)
			table.insert(form.widgets, w)
			return w
		end

		function form.remove(self, id)
			for n, w in form.widgets do
				if w.id == id then
					table.remove(form.widgets, n)
					if form.focus == w then
						form.focus = nil
					end
					return true
				end
			end
			return false
		end

		function form.open(self)
			return oxide.ui.open(form)
		end

		-- The form stands in the middle of the window, or fills it if it has no size.
		local function place(d)
			local width, height = spec.width or d.width, spec.height or d.height
			local x, y = math.floor((d.width - width) / 2), math.floor((d.height - height) / 2)
			for _, w in form.widgets do
				w.x, w.y = x + w.left, y + w.top
			end
			return x, y, width, height
		end

		function form.draw(d, mouse_x, mouse_y)
			form.mouse_x, form.mouse_y = mouse_x, mouse_y
			local x, y, width, height = place(d)
			if spec.background ~= false then
				d:rect(0, 0, d.width, d.height, 0x101010, 0.75)
			end
			if spec.title then
				d:text(math.floor(x + (width - d:measure(spec.title)) / 2), y + 8, spec.title)
			end
			if spec.draw then
				spec.draw(d, mouse_x, mouse_y, x, y)
			end
			for _, w in form.widgets do
				if w.visible ~= false then
					kinds[w.type].draw(form, d, w, enabled(w) and inside(w, mouse_x, mouse_y))
				end
			end
		end

		function form.mouse_pressed(x, y, which)
			if which ~= 0 then
				return
			end
			form.focus = nil
			-- The last drawn is on top.
			for n = #form.widgets, 1, -1 do
				local w = form.widgets[n]
				local press = kinds[w.type].press
				if press and w.x and enabled(w) and inside(w, x, y) then
					press(form, w, x, y)
					return
				end
			end
		end

		function form.mouse_released()
			form.held = nil
		end

		function form.mouse_scrolled(x, y, notches)
			for _, w in form.widgets do
				local scroll = kinds[w.type].scroll
				if scroll and w.x and enabled(w) and inside(w, x, y) then
					scroll(form, w, notches)
				end
			end
		end

		function form.key_pressed(key, text, shift)
			if key == "TAB" then
				-- To the next field, or with Shift the one before.
				local fields, at = {}, 0
				for _, w in form.widgets do
					if w.type == "field" and enabled(w) then
						table.insert(fields, w)
						if w == form.focus then
							at = #fields
						end
					end
				end
				if #fields > 0 then
					form.focus = fields[if shift then (at - 2) % #fields + 1 else at % #fields + 1]
				end
				return true
			end
			local w = form.focus
			if w and kinds[w.type].key and kinds[w.type].key(form, w, key, text) then
				return true
			end
			if spec.key_pressed then
				return spec.key_pressed(key, text, shift, form)
			end
			return false
		end

		function form.closed(reason)
			form.held, form.focus = nil, nil
			if spec.closed then
				spec.closed(reason, form)
			end
		end

		return form
	end
end
