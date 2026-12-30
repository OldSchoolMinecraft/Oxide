-- Makes the rows `oxide.entities.list` gives, from the numbers `entity_rows.rs` packs: a row has
-- up to two dozen keys, and setting each from outside the VM took microseconds a row.
local kinds: { string } = ...
local read, test = buffer.readf64, bit32.btest

return function(data: buffer, count: number, names: { string })
	local list = table.create(count)
	local at, named = 0, 0
	for index = 1, count do
		local flags = read(data, at + 56)
		local species: number? = read(data, at + 16)
		if species == 0 then
			species = nil
		end
		local name = nil
		if test(flags, 2) then
			named += 1
			name = names[named]
		end
		local row: any
		if test(flags, 4) then
			local dying: number? = read(data, at + 112)
			if dying == -1 then
				dying = nil
			end
			row = {
				id = read(data, at),
				kind = kinds[read(data, at + 8)],
				species = species,
				name = name,
				x = read(data, at + 24),
				y = read(data, at + 32),
				z = read(data, at + 40),
				yaw = read(data, at + 48),
				invisible = if test(flags, 1) then true else nil,
				body_yaw = read(data, at + 64),
				head_turn = read(data, at + 72),
				pitch = read(data, at + 80),
				limb_phase = read(data, at + 88),
				limb_amount = read(data, at + 96),
				hurt = read(data, at + 104),
				dying = dying,
				health = read(data, at + 120),
				flags = read(data, at + 128),
				burning = read(data, at + 136) ~= 0,
				partial = read(data, at + 144),
				shown = nil,
				shown_before = nil,
			}
			at += 152
			if test(flags, 8) then
				local before, now = table.create(8), table.create(8)
				for slot = 1, 8 do
					before[slot] = read(data, at + slot * 8 - 8)
					now[slot] = read(data, at + slot * 8 + 56)
				end
				row.shown_before, row.shown = before, now
				at += 128
			end
		else
			row = {
				id = read(data, at),
				kind = kinds[read(data, at + 8)],
				species = species,
				name = name,
				x = read(data, at + 24),
				y = read(data, at + 32),
				z = read(data, at + 40),
				yaw = read(data, at + 48),
				invisible = if test(flags, 1) then true else nil,
			}
			at += 64
		end
		list[index] = row
	end
	return list
end
