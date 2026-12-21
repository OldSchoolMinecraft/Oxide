--!strict
-- BuildCraft's screens, drawn from its own GUI sheets: the diamond pipe's filters
-- (GuiDiamondPipe), the steam engine (GuiStoneEngine) and the combustion engine
-- (GuiCombustionEngine), each over the player's bag as Beta's containers show it. A mod's
-- screen is no container: a click on a slot of the bag picks its item (for a filter) or
-- moves it in (fuel), and a click on the machine's slot gives back what it holds. The tank
-- and the refinery, which have no screen of their own, tell what they hold in the chat.

local ids = require("ids")
local pipes = require("pipes")
local engines = require("engines")
local factory = require("factory")
local liquids = require("liquids")
local gates = require("gates")
local workshop = require("workshop")
local silicon = require("silicon")
local inventories = require("inventories")
local B = ids.block

local screens = {}

local images: any = {}

-- Each liquid's colour in a gauge.
local COLORS: { [string]: number } = { water = 0x2F44F0, lava = 0xD04000, oil = 0x202020, fuel = 0xD8D000 }
local NAMES: { [string]: string } = { water = "Water", lava = "Lava", oil = "Oil", fuel = "Fuel" }

-- Where a screen's sheet sits: the middle of the window.
local function origin(d: any, width: number, height: number): (number, number)
	return math.floor((d.width - width) / 2), math.floor((d.height - height) / 2)
end

-- The player's bag and hotbar as Beta's containers lay them out from `top`: Beta's slot
-- numbers and where each is drawn.
local function bag(top: number): { { number } }
	local slots = {}
	for row = 0, 2 do
		for column = 0, 8 do
			table.insert(slots, { 9 + row * 9 + column, 8 + column * 18, top + row * 18 })
		end
	end
	for column = 0, 8 do
		table.insert(slots, { 36 + column, 8 + column * 18, top + 58 })
	end
	return slots
end

local function inside(mx: number, my: number, x: number, y: number): boolean
	return mx >= x - 1 and mx < x + 17 and my >= y - 1 and my < y + 17
end

local function draw_bag(d: any, ox: number, oy: number, top: number, mx: number, my: number)
	local held = oxide.inventory.slots() or {}
	for _, slot in bag(top) do
		local stack = held[slot[1]]
		if stack then
			d:item(stack, ox + slot[2], oy + slot[3])
		end
		if inside(mx - ox, my - oy, slot[2], slot[3]) then
			d:rect(ox + slot[2], oy + slot[3], 16, 16, 0xFFFFFF, 0.5)
		end
	end
end

-- The bag's slot under the pointer, and what it holds.
local function bag_slot(top: number, x: number, y: number): (number?, any)
	for _, slot in bag(top) do
		if inside(x, y, slot[2], slot[3]) then
			local held = oxide.inventory.slots() or {}
			return slot[1], held[slot[1]]
		end
	end
	return nil, nil
end

-- GuiDiamondPipe: six rows of nine, a row a side, from down to east.
local function diamond(pipe: pipes.Pipe)
	local W, H = 175, 225
	local picked: any = nil
	oxide.ui.open({
		draw = function(d, mx, my)
			local ox, oy = origin(d, W, H)
			d:rect(0, 0, d.width, d.height, 0x101010, 0.75)
			d:image(images.filter, ox, oy, W, H, { u0 = 0, v0 = 0, u1 = W / 256, v1 = H / 256 })
			for side = 0, 5 do
				local row = pipe.filters[side] or {}
				for slot = 0, 8 do
					local x, y = ox + 8 + slot * 18, oy + 18 + side * 18
					local stack = row[slot]
					if stack then
						d:item({ id = stack.id, count = 1, damage = math.max(stack.damage, 0) }, x, y)
					end
					if inside(mx, my, x, y) then
						d:rect(x, y, 16, 16, 0xFFFFFF, 0.5)
					end
				end
			end
			draw_bag(d, ox, oy, 140, mx, my)
			if picked then
				d:item(picked, mx - 8, my - 8)
			end
		end,
		mouse_pressed = function(x, y, button)
			local gw, gh = oxide.client.gui_size()
			local ox, oy = math.floor((gw - W) / 2), math.floor((gh - H) / 2)
			local lx, ly = x - ox, y - oy
			for side = 0, 5 do
				for slot = 0, 8 do
					if inside(lx, ly, 8 + slot * 18, 18 + side * 18) then
						pipe.filters[side] = pipe.filters[side] or {}
						if button == 1 or not picked then
							pipe.filters[side][slot] = nil
						else
							pipe.filters[side][slot] = { id = picked.id, count = 1, damage = picked.damage or 0 }
						end
						pipes.save(pipe)
						return
					end
				end
			end
			local _, stack = bag_slot(140, lx, ly)
			picked = if stack then { id = stack.id, count = 1, damage = stack.damage } else nil
		end,
	})
end

-- A picture of BuildCraft's for a trigger or an action, by its icon's name.
local function icon(name: string): any
	local found = images[name]
	if not found then
		found = oxide.assets.image(`items/triggers/{name}.png`)
		images[name] = found
	end
	return found
end

local function sheet_part(d: any, image: any, x: number, y: number, u: number, v: number, w: number, h: number)
	d:image(image, x, y, w, h, { u0 = u / 256, v0 = v / 256, u1 = (u + w) / 256, v1 = (v + h) / 256 })
end

local function centered(d: any, ox: number, width: number, y: number, text: string)
	d:text(ox + math.floor((width - d:measure(text)) / 2), y, text, 0x404040, { shadow = false })
end

-- What the pointer is over, told beside it (GuiAdvancedInterface.drawForegroundSelection).
local function tip(d: any, mx: number, my: number, text: string)
	local w = d:measure(text)
	d:rect(mx + 10, my - 14, w + 6, 12, 0x100010, 0.9)
	d:text(mx + 13, my - 12, text, 0xFFFFFF)
end

-- GuiGateInterface: the gate's trigger and action slots (and the gold and diamond gates'
-- parameter slots), from the gate's sheet. A click on a trigger or an action shows the
-- next one offered, a right click the one before; a click on a parameter slot puts there
-- what was picked from the bag.
local function gate(pipe: pipes.Pipe)
	local g = pipe.gate :: gates.Gate
	local net = pipes.gate_net
	local W = 176
	local H = if g.kind == gates.SINGLE then 146 elseif g.kind <= gates.OR_2 then 164 else 200
	local sheet_number = if g.kind == gates.SINGLE then 1 elseif g.kind <= gates.OR_2 then 2 elseif g.kind <= gates.OR_3 then 3 else 4
	local sheet = images[`gate{sheet_number}`]
	-- The slots: { kind, x, y, number }.
	local slots: { { any } } = {}
	if g.kind == gates.SINGLE then
		slots = { { "trigger", 62, 26, 0 }, { "action", 98, 26, 0 } }
	elseif g.kind <= gates.OR_2 then
		slots = { { "trigger", 62, 26, 0 }, { "trigger", 62, 44, 1 }, { "action", 98, 26, 0 }, { "action", 98, 44, 1 } }
	elseif g.kind <= gates.OR_3 then
		for k = 0, 3 do
			table.insert(slots, { "trigger", 53, 26 + 18 * k, k })
			table.insert(slots, { "action", 107, 26 + 18 * k, k })
			table.insert(slots, { "param", 71, 26 + 18 * k, k })
		end
	else
		for k = 0, 3 do
			table.insert(slots, { "trigger", 8, 26 + 18 * k, k * 2 })
			table.insert(slots, { "trigger", 98, 26 + 18 * k, k * 2 + 1 })
			table.insert(slots, { "action", 62, 26 + 18 * k, k * 2 })
			table.insert(slots, { "action", 152, 26 + 18 * k, k * 2 + 1 })
			table.insert(slots, { "param", 26, 26 + 18 * k, k * 2 })
			table.insert(slots, { "param", 116, 26 + 18 * k, k * 2 + 1 })
		end
	end
	local top = H - 84
	local picked: any = nil
	-- The next in a list after `current`, or before it; nil after the last.
	local function step(list: { string }, current: string?, back: boolean): string?
		if #list == 0 then
			return nil
		end
		if current == nil then
			return if back then list[#list] else list[1]
		end
		for n, tag in list do
			if tag == current then
				return list[if back then n - 1 else n + 1]
			end
		end
		return if back then list[#list] else list[1]
	end
	oxide.ui.open({
		draw = function(d, mx, my)
			if pipe.gate ~= g then
				oxide.ui.close()
				return
			end
			local ox, oy = origin(d, W, H)
			d:rect(0, 0, d.width, d.height, 0x101010, 0.75)
			sheet_part(d, sheet, ox, oy, 0, 0, W, H)
			centered(d, ox, W, oy + 10, gates.NAMES[g.kind])
			d:text(ox + 8, oy + H - 97, "Inventory", 0x404040, { shadow = false })
			local over: string? = nil
			for _, slot in slots do
				local kind, x, y, n = slot[1], ox + slot[2], oy + slot[3], slot[4]
				if kind == "trigger" then
					local tag = g.triggers[n]
					local on = gates.slot_active(pipe, net, n)
					if g.kind >= gates.AND_3 then
						if on then
							sheet_part(d, sheet, x + 35, y + 6, 176, 18, 18, 4)
						end
						if not tag or not gates.TRIGGERS[tag :: string].parameter then
							sheet_part(d, sheet, x + 17, y - 1, 176, 0, 18, 18)
						end
					elseif on then
						sheet_part(d, sheet, x + 17, y + 6, 176, 18, 18, 4)
					end
					if tag and gates.TRIGGERS[tag :: string] then
						d:image(icon(gates.TRIGGERS[tag :: string].icon), x, y, 16, 16)
						if inside(mx, my, x, y) then
							over = gates.TRIGGERS[tag :: string].name
						end
					end
				elseif kind == "action" then
					local tag = g.actions[n]
					if tag and gates.ACTIONS[tag :: string] then
						d:image(icon(gates.ACTIONS[tag :: string].icon), x, y, 16, 16)
						if inside(mx, my, x, y) then
							over = gates.ACTIONS[tag :: string].name
						end
					end
				else
					local param = g.params[n]
					if param then
						d:item({ id = param.id, count = 1, damage = param.damage }, x, y)
					end
				end
				if inside(mx, my, x, y) then
					d:rect(x, y, 16, 16, 0xFFFFFF, 0.3)
				end
			end
			draw_bag(d, ox, oy, top, mx, my)
			if picked then
				d:item(picked, mx - 8, my - 8)
			end
			if over then
				tip(d, mx, my, over :: string)
			end
		end,
		mouse_pressed = function(x, y, button)
			local gw, gh = oxide.client.gui_size()
			local ox, oy = math.floor((gw - W) / 2), math.floor((gh - H) / 2)
			local lx, ly = x - ox, y - oy
			local back = button == 1
			for _, slot in slots do
				if inside(lx, ly, slot[2], slot[3]) then
					local kind, n = slot[1], slot[4]
					if kind == "trigger" then
						g.triggers[n] = step(gates.triggers(pipe, net), g.triggers[n], back)
						g.params[n] = nil
					elseif kind == "action" then
						g.actions[n] = step(gates.actions(pipe, net, pipes.actions(pipe)), g.actions[n], back)
					else
						local tag = g.triggers[n]
						if tag and gates.TRIGGERS[tag :: string].parameter then
							g.params[n] = if picked and not back
								then { id = picked.id, count = 1, damage = picked.damage or 0 }
								else nil
						end
					end
					pipes.save(pipe)
					return
				end
			end
			local _, stack = bag_slot(top, lx, ly)
			picked = if stack then { id = stack.id, count = 1, damage = stack.damage } else nil
		end,
	})
end

-- GuiEmeraldPipe: nine filters in a row, and the button between blocking and not.
local function emerald(pipe: pipes.Pipe)
	local W, H = 175, 132
	local picked: any = nil
	local filters = function(): { [number]: any }
		pipe.filters[0] = pipe.filters[0] or {}
		return pipe.filters[0]
	end
	oxide.ui.open({
		draw = function(d, mx, my)
			local ox, oy = origin(d, W, H)
			d:rect(0, 0, d.width, d.height, 0x101010, 0.75)
			sheet_part(d, images.emerald, ox, oy, 0, 0, W, H)
			centered(d, ox, W, oy + 6, "Filters")
			d:text(ox + 8, oy + H - 93, "Inventory", 0x404040, { shadow = false })
			local list = filters()
			for slot = 0, 8 do
				local x, y = ox + 8 + slot * 18, oy + 18
				local stack = list[slot]
				if stack then
					d:item({ id = stack.id, count = 1, damage = math.max(stack.damage, 0) }, x, y)
				end
				if inside(mx, my, x, y) then
					d:rect(x, y, 16, 16, 0xFFFFFF, 0.5)
				end
			end
			-- GuiMultiButton, 80 wide, at the right.
			local bx, by = ox + W - 86, oy + 34
			local hover = mx >= bx and mx < bx + 80 and my >= by and my < by + 20
			d:rect(bx, by, 80, 20, if hover then 0x7080B0 else 0x6F6F6F)
			d:rect(bx, by, 80, 1, 0xA0A0A0)
			d:rect(bx, by + 19, 80, 1, 0x202020)
			centered(d, bx, 80, by + 6, if pipe.blocking then "Blocking" else "Non-blocking")
			draw_bag(d, ox, oy, 50, mx, my)
			if picked then
				d:item(picked, mx - 8, my - 8)
			end
		end,
		mouse_pressed = function(x, y, button)
			local gw, gh = oxide.client.gui_size()
			local ox, oy = math.floor((gw - W) / 2), math.floor((gh - H) / 2)
			local lx, ly = x - ox, y - oy
			if lx >= W - 86 and lx < W - 6 and ly >= 34 and ly < 54 then
				pipe.blocking = not pipe.blocking
				pipes.save(pipe)
				return
			end
			for slot = 0, 8 do
				if inside(lx, ly, 8 + slot * 18, 18) then
					filters()[slot] = if button == 1 or not picked
						then nil
						else { id = picked.id, count = 1, damage = picked.damage or 0 }
					pipes.save(pipe)
					return
				end
			end
			local _, stack = bag_slot(50, lx, ly)
			picked = if stack then { id = stack.id, count = 1, damage = stack.damage } else nil
		end,
	})
end

-- GuiEmzuliPipe: four filters, each with its paint (ContainerEmzuliPipe's PaintWidget: a
-- click goes on to the next colour, a right click back, a middle click to none).
local function emzuli(pipe: pipes.Pipe)
	local W, H = 176, 166
	local picked: any = nil
	local FILTERS = { [0] = { 25, 21 }, { 134, 21 }, { 25, 49 }, { 134, 49 } }
	local PAINTS = { [0] = { 51, 19 }, { 104, 19 }, { 51, 47 }, { 104, 47 } }
	local filters = function(): { [number]: any }
		pipe.filters[0] = pipe.filters[0] or {}
		return pipe.filters[0]
	end
	oxide.ui.open({
		draw = function(d, mx, my)
			local ox, oy = origin(d, W, H)
			d:rect(0, 0, d.width, d.height, 0x101010, 0.75)
			sheet_part(d, images.emzuli, ox, oy, 0, 0, W, H)
			centered(d, ox, W, oy + 6, "Extraction Presets")
			d:text(ox + 8, oy + H - 93, "Inventory", 0x404040, { shadow = false })
			local list = filters()
			for n = 0, 3 do
				local x, y = ox + FILTERS[n][1], oy + FILTERS[n][2]
				local stack = list[n]
				if stack then
					d:item({ id = stack.id, count = 1, damage = math.max(stack.damage, 0) }, x, y)
				end
				if inside(mx, my, x, y) then
					d:rect(x, y, 16, 16, 0xFFFFFF, 0.5)
				end
				local px, py = ox + PAINTS[n][1], oy + PAINTS[n][2]
				local hover = mx >= px and mx < px + 20 and my >= py and my < py + 20
				sheet_part(d, images.emzuli, px, py, 176, if hover then 20 else 0, 20, 20)
				local paint = pipe.paints[n] or 0
				if paint > 0 then
					d:image(icon(`color_{gates.COLOR_TAGS[paint - 1]}`), px + 2, py + 2, 16, 16)
				else
					sheet_part(d, images.emzuli, px + 2, py + 2, 176, 40, 16, 16)
				end
			end
			draw_bag(d, ox, oy, 84, mx, my)
			if picked then
				d:item(picked, mx - 8, my - 8)
			end
		end,
		mouse_pressed = function(x, y, button)
			local gw, gh = oxide.client.gui_size()
			local ox, oy = math.floor((gw - W) / 2), math.floor((gh - H) / 2)
			local lx, ly = x - ox, y - oy
			for n = 0, 3 do
				local px, py = PAINTS[n][1], PAINTS[n][2]
				if lx >= px and lx < px + 20 and ly >= py and ly < py + 20 then
					local paint = pipe.paints[n] or 0
					if button == 2 then
						paint = 0
					else
						paint = (paint + (if button == 1 then 16 else 1)) % 17
					end
					pipe.paints[n] = paint
					pipes.save(pipe)
					return
				end
				if inside(lx, ly, FILTERS[n][1], FILTERS[n][2]) then
					filters()[n] = if button == 1 or not picked
						then nil
						else { id = picked.id, count = 1, damage = picked.damage or 0 }
					pipes.save(pipe)
					return
				end
			end
			local _, stack = bag_slot(84, lx, ly)
			picked = if stack then { id = stack.id, count = 1, damage = stack.damage } else nil
		end,
	})
end

-- A machine's slots as a screen shows them, and what a click on one does: `get` and `set`
-- what it holds, `fits` whether a stack may go in.
type MachineSlot = {
	x: number,
	y: number,
	get: () -> inventories.Stack?,
	set: ((inventories.Stack?) -> ())?,
	fits: ((inventories.Stack) -> boolean)?,
}

-- A screen over a machine's slots and the player's bag, as a container is used: a click
-- on the bag picks a stack, a click on a slot then moves it in (one of it with a right
-- click); a click on a slot with nothing picked gives what is in it back.
local function slot_screen(W: number, H: number, sheet: any, title: string, top: number, slots: { MachineSlot }, extra: any, done: () -> ())
	local picked: number? = nil
	oxide.ui.open({
		draw = function(d, mx, my)
			local ox, oy = origin(d, W, H)
			d:rect(0, 0, d.width, d.height, 0x101010, 0.75)
			sheet_part(d, sheet, ox, oy, 0, 0, W, H)
			centered(d, ox, W, oy + 6, title)
			d:text(ox + 8, oy + top - 11, "Inventory", 0x404040, { shadow = false })
			for _, slot in slots do
				local x, y = ox + slot.x, oy + slot.y
				local stack = slot.get()
				if stack then
					d:item(stack, x, y)
				end
				if inside(mx, my, x, y) then
					d:rect(x, y, 16, 16, 0xFFFFFF, 0.5)
				end
			end
			if extra and extra.draw then
				extra.draw(d, ox, oy, mx, my)
			end
			draw_bag(d, ox, oy, top, mx, my)
			if picked then
				local held = (oxide.inventory.slots() or {})[picked :: number]
				if held then
					d:item(held, mx - 8, my - 8)
				else
					picked = nil
				end
			end
		end,
		mouse_pressed = function(x, y, button)
			local gw, gh = oxide.client.gui_size()
			local ox, oy = math.floor((gw - W) / 2), math.floor((gh - H) / 2)
			local lx, ly = x - ox, y - oy
			if extra and extra.click and extra.click(lx, ly, button) then
				done()
				return
			end
			for _, slot in slots do
				if inside(lx, ly, slot.x, slot.y) then
					local there = slot.get()
					local held = if picked then (oxide.inventory.slots() or {})[picked :: number] else nil
					if held and slot.set then
						local stack = { id = held.id, count = held.count, damage = held.damage or 0 }
						if slot.fits and not slot.fits(stack) then
							return
						end
						local most = inventories.max_stack(stack.id)
						local room = if there == nil then most elseif there.id == stack.id and there.damage == stack.damage then most - there.count else 0
						local moving = math.min(if button == 1 then 1 else stack.count, room)
						if moving > 0 then
							slot.set({ id = stack.id, count = (if there then there.count else 0) + moving, damage = stack.damage })
							local rest = stack.count - moving
							oxide.inventory.set(picked :: number, if rest > 0 then { stack.id, rest, stack.damage } else nil)
							if rest <= 0 then
								picked = nil
							end
							done()
						end
					elseif there and slot.set then
						oxide.inventory.give({ there.id, there.count, there.damage })
						slot.set(nil)
						done()
					elseif there then
						-- An output: what is in it, given back.
						oxide.inventory.give({ there.id, there.count, there.damage })
						done()
					end
					return
				end
			end
			local number = bag_slot(top, lx, ly)
			picked = number
		end,
	})
end

-- GuiAutoCrafting: the grid, what it would make, what it made, and its progress.
local function workbench(bench: workshop.Machine)
	local slots: { MachineSlot } = {}
	for row = 0, 2 do
		for column = 0, 2 do
			local n = row * 3 + column + 1
			table.insert(slots, {
				x = 30 + column * 18,
				y = 17 + row * 18,
				get = function()
					return bench.slots[n]
				end,
				set = function(stack)
					bench.slots[n] = stack
				end,
				-- SlotWorkbench: what stacks, and no container.
				fits = function(stack)
					return inventories.max_stack(stack.id) > 1 and liquids.of_bucket(stack.id) == nil
				end,
			})
		end
	end
	-- SlotOutput: what it made, which only comes out.
	table.insert(slots, {
		x = 124,
		y = 35,
		get = function()
			return bench.result
		end,
		set = function(stack)
			bench.result = stack
		end,
		fits = function()
			return false
		end,
	})
	local extra = {
		draw = function(d: any, ox: number, oy: number, mx: number, my: number)
			-- What the grid makes (SlotUntouchable), and the progress arrow.
			local made = workshop.recipe_output(bench)
			if made then
				d:item(made, ox + 93, oy + 27)
			end
			if bench.progress > 0 then
				local progress = math.floor(bench.progress * 23 / workshop.CRAFT_TIME)
				sheet_part(d, images.autobench, ox + 89, oy + 45, 176, 0, progress + 1, 12)
			end
		end,
		click = function(lx: number, ly: number): boolean
			-- A click on what the grid makes lets it use the last of each stack, once.
			if inside(lx, ly, 93, 27) then
				bench.use_last = true
				return true
			end
			return false
		end,
	}
	slot_screen(176, 166, images.autobench, "Autocrafting Table", 84, slots, extra, function()
		workshop.save(bench)
	end)
end

-- GuiHopper: its four slots.
local function hopper(h: workshop.Machine)
	local PLACES = { { 62, 18 }, { 80, 18 }, { 98, 18 }, { 80, 36 } }
	local slots: { MachineSlot } = {}
	for n, place in PLACES do
		table.insert(slots, {
			x = place[1],
			y = place[2],
			get = function()
				return h.slots[n]
			end,
			set = function(stack)
				h.slots[n] = stack
			end,
		})
	end
	slot_screen(176, 153, images.hopper, "Hopper", 71, slots, nil, function()
		workshop.save(h)
	end)
end

-- GuiAssemblyTable: twelve slots, the recipes it may make (a click plans one or no longer),
-- and how far it is with the one it is making.
local function assembly(t: silicon.Table)
	local slots: { MachineSlot } = {}
	for row = 0, 3 do
		for column = 0, 2 do
			local n = row * 3 + column + 1
			table.insert(slots, {
				x = 8 + column * 18,
				y = 36 + row * 18,
				get = function()
					return t.slots[n]
				end,
				set = function(stack)
					t.slots[n] = stack
				end,
			})
		end
	end
	-- The recipes shown: those planned and those it could make now, in their order.
	local function shown(): { number }
		local list = {}
		for n in silicon.RECIPES do
			if silicon.planned(t, n) or silicon.can_be_done(t, silicon.RECIPES[n]) then
				table.insert(list, n)
			end
			if #list >= 8 then
				break
			end
		end
		return list
	end
	local function recipe_place(k: number): (number, number)
		local i, j = (k - 1) // 2, (k - 1) % 2
		return 134 + 18 * j, 36 + 18 * i
	end
	local extra = {
		draw = function(d: any, ox: number, oy: number, mx: number, my: number)
			local over: string? = nil
			for k, n in shown() do
				local x, y = recipe_place(k)
				if t.current == n then
					sheet_part(d, images.assembly, ox + x, oy + y, 177, 1, 16, 16)
				elseif silicon.planned(t, n) then
					sheet_part(d, images.assembly, ox + x, oy + y, 196, 1, 16, 16)
				end
				local out = silicon.RECIPES[n].output
				d:item({ id = out[1], count = out[2], damage = out[3] }, ox + x, oy + y)
				if inside(mx - ox, my - oy, x, y) then
					local kind = oxide.inventory.item(out[1])
					over = if kind and kind.name then kind.name else nil
				end
			end
			local height = math.floor(silicon.completion(t) * 70)
			if height > 0 then
				sheet_part(d, images.assembly, ox + 95, oy + 36 + 70 - height, 176, 18, 4, height)
			end
			if over then
				tip(d, mx, my, over :: string)
			end
		end,
		click = function(lx: number, ly: number): boolean
			for k, n in shown() do
				local x, y = recipe_place(k)
				if inside(lx, ly, x, y) then
					silicon.toggle(t, n)
					return true
				end
			end
			return false
		end,
	}
	slot_screen(176, 207, images.assembly, "Assembly Table", 123, slots, extra, function()
		t.dirty = true
		silicon.save_table(t)
	end)
end

-- The engines' screens: the steam engine's slot and flame, the combustion engine's gauges.
local function engine(e: engines.Engine)
	local W, H = 176, 166
	local iron = e.kind == engines.IRON
	local sheet = if iron then images.combustion else images.steam
	local slot = if iron then { 52, 41 } else { 80, 41 }
	oxide.ui.open({
		draw = function(d, mx, my)
			local ox, oy = origin(d, W, H)
			d:rect(0, 0, d.width, d.height, 0x101010, 0.75)
			d:image(sheet, ox, oy, W, H, { u0 = 0, v0 = 0, u1 = W / 256, v1 = H / 256 })
			d:text(ox + 8, oy + 6, engines.KINDS[e.kind].name, 0x404040, { shadow = false })
			d:text(ox + 8, oy + 72, "Inventory", 0x404040, { shadow = false })
			d:text(ox + 8, oy + 18, `{math.floor(e.energy * 10) / 10} MJ`, 0x404040, { shadow = false })
			d:text(ox + 8, oy + 28, `{math.floor(e.output * 100) / 100} MJ/t`, 0x404040, { shadow = false })
			if iron then
				-- Each tank's level, under the gauge's marks (176, 0).
				for n, tank in { e.tank, e.coolant } do
					local x = ox + (if n == 1 then 104 else 122)
					if tank.liquid and tank.amount > 0 then
						local h = math.floor(58 * tank.amount / tank.capacity)
						d:rect(x, oy + 19 + 58 - h, 16, h, COLORS[tank.liquid :: string] or 0xFFFFFF)
					end
					d:image(sheet, x, oy + 19, 16, 60, { u0 = 176 / 256, v0 = 0, u1 = 192 / 256, v1 = 60 / 256 })
				end
				d:text(ox + 8, oy + 38, `{math.floor(e.heat)} C`, 0x404040, { shadow = false })
			else
				if e.burn > 0 and e.total > 0 then
					-- The flame, as much of it as is left (176, 0, 14 by 14).
					local h = math.ceil(12 * e.burn / e.total) + 1
					d:image(sheet, ox + 81, oy + 25 + 14 - h, 14, h, {
						u0 = 176 / 256,
						v0 = (14 - h) / 256,
						u1 = 190 / 256,
						v1 = 14 / 256,
					})
				end
				if e.fuel then
					d:item(e.fuel, ox + slot[1], oy + slot[2])
				end
			end
			draw_bag(d, ox, oy, 84, mx, my)
		end,
		mouse_pressed = function(x, y)
			local gw, gh = oxide.client.gui_size()
			local ox, oy = math.floor((gw - W) / 2), math.floor((gh - H) / 2)
			local lx, ly = x - ox, y - oy
			if not iron and inside(lx, ly, slot[1], slot[2]) then
				if e.fuel then
					oxide.inventory.give({ e.fuel.id, e.fuel.count, e.fuel.damage })
					e.fuel = nil
					engines.save(e)
				end
				return
			end
			local number, stack = bag_slot(84, lx, ly)
			if not number or not stack then
				return
			end
			if iron then
				-- A bucket from the bag: poured in as a click on the engine pours it.
				local liquid = liquids.of_bucket(stack.id)
				if liquid and engines.fill(e, liquid, liquids.BUCKET, false) == liquids.BUCKET then
					engines.fill(e, liquid, liquids.BUCKET, true)
					oxide.inventory.set(number, { ids.beta.BUCKET, 1, 0 })
					engines.save(e)
				end
				return
			end
			local moved = engines.slot_add(e, { id = stack.id, count = stack.count, damage = stack.damage }, true)
			if moved > 0 then
				local rest = stack.count - moved
				oxide.inventory.set(number, if rest > 0 then { stack.id, rest, stack.damage } else nil)
				engines.save(e)
			end
		end,
	})
end

local function amount(tank: liquids.Tank): string
	if not tank.liquid or tank.amount <= 0 then
		return "empty"
	end
	return `{tank.amount} mB of {NAMES[tank.liquid :: string] or tank.liquid}`
end

local function machine(m: factory.Machine)
	if m.id == B.TANK then
		local liquid, held, capacity = factory.stack(m)
		local what = if liquid and held > 0 then `{held} / {capacity} mB of {NAMES[liquid :: string] or liquid}` else "empty"
		oxide.chat.print(`§7Tank: {what}`)
	elseif m.id == B.REFINERY then
		oxide.chat.print(
			`§7Refinery: {amount(m.tank)}, {amount(m.tank2)}; made {amount(m.result)}; {math.floor(m.handler.stored)} MJ`
		)
	end
end

function screens.start()
	images.filter = oxide.assets.image("gui/filter.png")
	images.steam = oxide.assets.image("gui/steam_engine_gui.png")
	images.combustion = oxide.assets.image("gui/combustion_engine_gui.png")
	images.emerald = oxide.assets.image("gui/logemerald_pipe_gui.png")
	images.emzuli = oxide.assets.image("gui/pipe_emzuli.png")
	for n = 1, 4 do
		images[`gate{n}`] = oxide.assets.image(`gui/gate_interface_{n}.png`)
	end
	engines.open = engine
	factory.open = machine
	pipes.screens.diamond = diamond
	pipes.screens.emerald = emerald
	pipes.screens.emzuli = emzuli
	pipes.screens.gate = gate
	images.autobench = oxide.assets.image("gui/autobench.png")
	images.hopper = oxide.assets.image("gui/hopper_gui.png")
	images.assembly = oxide.assets.image("gui/assembly_table.png")
	workshop.open = function(machine)
		if machine.id == B.AUTO_WORKBENCH then
			workbench(machine)
		elseif machine.id == B.HOPPER then
			hopper(machine)
		end
	end
	silicon.open = assembly
end

return screens
