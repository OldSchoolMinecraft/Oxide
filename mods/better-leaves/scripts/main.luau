--!strict
-- Better Leaves: leaf blocks are drawn bushier, and leaves drift down from the trees.
--
-- A port of Falling Leaves, mod_FallingLeaves (net.skidcode.gh.fallingleaves) for Beta
-- 1.7.3. The numbers here are the original's: BlockLeavesBase.randomDisplayTick for when a
-- leaf falls, LeafParticle for how, and RenderUtils.renderBetterLeaves for the bushes.

local LEAVES = 18

-- ColorizerFoliage: the colours a leaf block has as an item, which the particle takes.
local PINE = 0x619961
local BIRCH = 0x80A755
local BASIC = 0x48B518

local mod = {}

-- SeasonsSupport.getLeafFreqBySeason without the Seasons mod: a leaf block's display tick
-- drops a leaf once in this many, more often in the rain.
local function frequency(): number
	local rain, thunder = oxide.world.weather()
	local boost = 0
	if rain and rain > 0.2 then
		boost = 1
	elseif thunder and thunder > 0.9 then
		boost = 2
	end
	return 128 - boost * 8
end

function mod.init()
	-- ModLoader.addOverride: the bushy textures take two of the terrain atlas's free tiles.
	-- ModLoader read them through the texture pack, so a pack made for the mod brings its
	-- own under the same paths: `pack` names them.
	local oak = oxide.assets.tile("blocks/better_leaves_oak.png", {
		pack = "betterleaves/blocks/better_leaves_oak.png",
	})
	local spruce = oxide.assets.tile("blocks/better_leaves_spruce.png", {
		pack = "betterleaves/blocks/better_leaves_spruce.png",
	})
	-- leaves.png is a sheet of sixteen by sixteen leaves, each 8 pixels a side; LeafParticle
	-- uses the first five.
	local leaves: { number } = {}
	for index = 0, 4 do
		leaves[index + 1] = oxide.assets.tile("particles/leaves.png", {
			x = index * 8,
			y = 0,
			width = 8,
			height = 8,
			pack = "betterleaves/particles/leaves.png",
		})
	end

	-- BlockLeaves.getBlockTextureFromSideAndMetadata: spruce where the kind (the low two
	-- bits) is 1, the oak texture for everything else, birch included. Unlike the
	-- original, only the crossed planes take them: the block's faces keep the game's.
	oxide.blocks.model(LEAVES, {
		rotate = true,
		cross = {
			tile = oak,
			tiles = { [1] = spruce, [5] = spruce, [9] = spruce, [13] = spruce },
			size = 0.77,
			jitter = { 0.45, 0.3, 0.45 },
			shade = 0.85,
		},
		hide_enclosed = true,
	})

	oxide.blocks.on_display_tick({ LEAVES }, function(x, y, z, _, metadata)
		if math.random(0, frequency() - 1) ~= 0 then
			return
		end
		-- Only into open air. Nothing comes back where the chunk is not loaded.
		if oxide.world.block(x, y - 1, z) ~= 0 then
			return
		end
		local color = BASIC
		if bit32.band(metadata, 1) == 1 then
			color = PINE
		elseif bit32.band(metadata, 2) == 2 then
			color = BIRCH
		end
		-- LeafParticle: it starts at the block's corner, drifts at up to a tenth of a block
		-- a tick, sinks at a twentieth, lasts fifteen seconds and shrinks away over the last
		-- one. EntityFX gives it its size.
		oxide.particles.spawn({
			x = x,
			y = y,
			z = z,
			vx = -0.1 + math.random() * 0.2,
			vz = -0.1 + math.random() * 0.2,
			-- The original sets the fall to a twentieth of a block every tick. Gravity is
			-- taken before a particle moves and drag after: from this speed, with these two,
			-- the fall is a twentieth of a block and stays there.
			vy = -0.049,
			gravity = 0.001,
			drag = 0.98,
			lifetime = 300,
			fade = 20,
			size = (math.random() * 0.5 + 0.5) * 2,
			tile = leaves[math.random(1, 5)],
			color = color,
			flip = math.random(0, 1) == 1,
		})
	end)
end

return mod
