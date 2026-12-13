-- Small things every part of the port uses: Java's integer habits, Minecraft's 0xAARRGGBB
-- colours, and Gui's drawRect / drawString / drawCenteredString on Oxide's canvas.

local util = {}

-- Java's (int) cast: towards zero.
function util.trunc(value: number): number
	if value >= 0 then
		return math.floor(value)
	end
	return math.ceil(value)
end

-- Java's >> 1 on an int.
function util.half(value: number): number
	return math.floor(value / 2)
end

-- 0xAARRGGBB as the canvas takes it: 0xRRGGBB and an alpha from 0 to 1.
function util.split(argb: number): (number, number)
	return bit32.band(argb, 0xFFFFFF), bit32.rshift(argb, 24) / 255
end

-- ReiMinimap.capitalize: "TOGGLE_ZOOM" is "Toggle Zoom".
function util.capitalize(text: string): string
	local out = {}
	local title = true
	for i = 1, #text do
		local c = string.sub(text, i, i)
		if c == "_" then
			c = " "
		end
		table.insert(out, if title then string.upper(c) else string.lower(c))
		title = c == " "
	end
	return table.concat(out)
end

-- Gui.drawRect(x1, y1, x2, y2, argb).
function util.rect(d: Canvas, x1: number, y1: number, x2: number, y2: number, argb: number)
	local rgb, alpha = util.split(argb)
	d:rect(x1, y1, x2 - x1, y2 - y1, rgb, alpha)
end

-- Gui.drawString: with its shadow. A screen draws text with blending off, so its alpha
-- byte does nothing there.
function util.text(d: Canvas, text: string, x: number, y: number, argb: number)
	d:text(x, y, text, bit32.band(argb, 0xFFFFFF))
end

-- Gui.drawCenteredString: half the width is a whole number.
function util.centered(d: Canvas, text: string, x: number, y: number, argb: number)
	d:text(x - math.floor(d:measure(text) / 2), y, text, bit32.band(argb, 0xFFFFFF))
end

-- drawCenteringRectangle: an image w by h about a point.
function util.image(d: Canvas, image: Image, cx: number, cy: number, w: number, h: number, rgb: number?, alpha: number?)
	d:image(image, cx - w * 0.5, cy - h * 0.5, w, h, { color = rgb, alpha = alpha })
end

function util.inside(mx: number, my: number, x: number, y: number, w: number, h: number): boolean
	return mx >= x and my >= y and mx < x + w and my < y + h
end

return util
