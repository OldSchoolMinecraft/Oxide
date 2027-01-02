-- Makes the rows `oxide.entities.mine` and `near` give, from the numbers `creatures.rs` packs, as
-- `entity_rows.luau` does those of `entities.list`.
local read, test = buffer.readf64, bit32.btest

return function(data: buffer, count: number, names: { string }, held: { [number]: any })
	local list = table.create(count)
	local at = 0
	for index = 1, count do
		local flags = read(data, at + 8)
		local target: number?, rider: number?, riding: number? = nil, nil, nil
		if test(flags, 32) then
			target = read(data, at + 144)
		end
		if test(flags, 64) then
			rider = read(data, at + 152)
		end
		if test(flags, 128) then
			riding = read(data, at + 160)
		end
		local shown = table.create(8)
		for slot = 1, 8 do
			shown[slot] = read(data, at + 192 + slot * 8)
		end
		list[index] = {
			id = read(data, at),
			name = names[flags // 256],
			mod = test(flags, 1),
			x = read(data, at + 16),
			y = read(data, at + 24),
			z = read(data, at + 32),
			vx = read(data, at + 40),
			vy = read(data, at + 48),
			vz = read(data, at + 56),
			yaw = read(data, at + 64),
			pitch = read(data, at + 72),
			width = read(data, at + 80),
			height = read(data, at + 88),
			health = read(data, at + 96),
			hurt = read(data, at + 104),
			dying = read(data, at + 112),
			on_ground = test(flags, 2),
			in_water = test(flags, 4),
			collided = test(flags, 8),
			fire = read(data, at + 120),
			ticks = read(data, at + 128),
			fall = read(data, at + 136),
			target = target,
			rider = rider,
			riding = riding,
			flags = read(data, at + 168),
			data = held[index],
			shown = shown,
			has_path = test(flags, 16),
			strafe = read(data, at + 176),
			forward = read(data, at + 184),
			jumping = read(data, at + 192) ~= 0,
		}
		at += 264
	end
	return list
end
