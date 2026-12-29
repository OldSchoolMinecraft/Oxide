//! World.tick's work besides scheduled ticks: the weather (World.updateWeather), the sky's
//! darkness (calculateSkylightSubtracted) and random block ticks
//! (updateBlocksAndPlayCaveSounds), with the blocks that tick randomly and fire.
use crate::{
    biome::JavaRandom,
    block,
    block_update::{Blocks, ChunkKey, Level, SIDES, key, normal, solid, water},
    decoration::Tree,
    generation::Biome,
    lighting,
};
use glam::{DVec3, IVec3};
use web_time::Instant;

/// How many chunks tick at random: those within 9 of a player's.
const RANDOM_CHUNKS: usize = 19 * 19;

/// EntityLightningBolt: where it struck, the seed of its own random (which the session's
/// strike replays for its flashes), that random, its flash countdown and the flashes left.
pub(crate) struct Bolt {
    pub(crate) at: IVec3,
    pub(crate) seed: i64,
    pub(crate) rand: JavaRandom,
    pub(crate) flash: i32,
    pub(crate) left: i32,
}

/// WorldInfo's rain and thunder timers, and World's rain and thunder strength.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Weather {
    pub rain_time: i32,
    pub raining: bool,
    pub thunder_time: i32,
    pub thundering: bool,
    /// World.rainingStrength, 0 to 1.
    pub rain: f32,
    /// World.thunderingStrength, 0 to 1.
    pub thunder: f32,
}

impl Weather {
    /// The saved weather. World.func_27163_E starts at full strength when it is raining.
    pub fn new(rain_time: i32, raining: bool, thunder_time: i32, thundering: bool) -> Self {
        Self {
            rain_time,
            raining,
            thunder_time,
            thundering,
            rain: if raining { 1. } else { 0. },
            thunder: if raining && thundering { 1. } else { 0. },
        }
    }
    /// World.updateWeather: count the timers down, flip rain or thunder when one runs out and
    /// draw its next length, then move each strength 0.01 toward its state.
    pub fn update(&mut self, random: &mut JavaRandom) {
        if self.thunder_time <= 0 {
            self.thunder_time = if self.thundering {
                random.int(12000) as i32 + 3600
            } else {
                random.int(168000) as i32 + 12000
            };
        } else {
            self.thunder_time -= 1;
            if self.thunder_time <= 0 {
                self.thundering = !self.thundering;
            }
        }
        if self.rain_time <= 0 {
            self.rain_time = if self.raining {
                random.int(12000) as i32 + 12000
            } else {
                random.int(168000) as i32 + 12000
            };
        } else {
            self.rain_time -= 1;
            if self.rain_time <= 0 {
                self.raining = !self.raining;
            }
        }
        let step = |strength: f32, on: bool| {
            ((f64::from(strength) + if on { 0.01 } else { -0.01 }) as f32).clamp(0., 1.)
        };
        self.rain = step(self.rain, self.raining);
        self.thunder = step(self.thunder, self.thundering);
    }
    /// World.func_27161_C: rain strength above 0.2. The server tells clients when this changes.
    pub fn wet(&self) -> bool {
        f64::from(self.rain) > 0.2
    }
    /// World.func_27160_B: thunder strength times rain strength above 0.9.
    pub fn stormy(&self) -> bool {
        f64::from(self.thunder * self.rain) > 0.9
    }
}

/// World.calculateSkylightSubtracted(1.0): how far sky light is dimmed at this time and weather.
pub fn sky_subtracted(time: i64, weather: &Weather) -> i32 {
    // WorldProvider.calculateCelestialAngle with a partial tick of 1.
    let mut phase = ((time % 24000) as f32 + 1.) / 24000. - 0.25;
    if phase < 0. {
        phase += 1.;
    }
    if phase > 1. {
        phase -= 1.;
    }
    let eased = 1. - (((f64::from(phase) * std::f64::consts::PI).cos() + 1.) / 2.) as f32;
    let angle = phase + (eased - phase) / 3.;
    let darkness =
        (1. - (lighting::java_cos(angle * std::f32::consts::PI * 2.) * 2. + 0.5)).clamp(0., 1.);
    let mut light = 1. - darkness;
    light = (f64::from(light) * (1. - f64::from(weather.rain * 5.) / 16.)) as f32;
    light = (f64::from(light) * (1. - f64::from(weather.thunder * weather.rain * 5.) / 16.)) as f32;
    ((1. - light) * 11.) as i32
}

/// BiomeGenBase.enableSnow.
fn snowy(biome: Biome) -> bool {
    matches!(biome, Biome::Taiga | Biome::Tundra)
}
/// Material.getBurning: wood, leaves, wool and TNT.
fn burns(id: u8) -> bool {
    matches!(
        id,
        block::WOOD
            | block::LOG
            | block::LEAVES
            | block::NOTE_BLOCK
            | block::BED
            | block::WOOL
            | block::TNT
            | block::BOOKSHELF
            | block::WOOD_STAIR
            | block::CHEST
            | block::CRAFTING_TABLE
            | block::SIGN
            | block::WOOD_DOOR
            | block::WALL_SIGN
            | block::WOOD_PRESSURE_PLATE
            | block::JUKEBOX
            | block::FENCE
            | block::LOCKED_CHEST
            | block::TRAPDOOR
    )
}
/// BlockFire.chanceToEncourageFire and abilityToCatchFire.
fn fire_chances(id: u8) -> (i32, i32) {
    match id {
        block::WOOD | block::FENCE | block::WOOD_STAIR => (5, 20),
        block::LOG => (5, 5),
        block::LEAVES | block::WOOL => (30, 60),
        block::BOOKSHELF => (30, 20),
        block::TNT => (15, 100),
        block::TALL_GRASS => (60, 100),
        _ => (0, 0),
    }
}
fn opacity(id: u8) -> i32 {
    i32::from(lighting::properties(id).opacity)
}
/// World.updateLCG: the cheap generator that picks positions for random ticks.
fn next(lcg: &mut i32) -> i32 {
    *lcg = lcg.wrapping_mul(3).wrapping_add(1_013_904_223);
    *lcg >> 2
}

/// Block.tickOnLoad: the blocks `Blocks::random_tick` handles. Every other id
/// is left alone, so keep the two in step.
fn ticks_randomly(id: u8) -> bool {
    matches!(
        id,
        block::WATER_MOVING
            | block::LAVA_MOVING
            | block::LAVA_STILL
            | block::GRASS
            | block::LEAVES
            | block::WHEAT
            | block::SAPLING
            | block::DANDELION
            | block::POPPY
            | block::TALL_GRASS
            | block::DEAD_BUSH
            | block::BROWN_MUSHROOM
            | block::RED_MUSHROOM
            | block::SUGAR_CANES
            | block::CACTUS
            | block::FARMLAND
            | block::ICE
            | block::SNOW
            | block::SNOW_BLOCK
            | block::FIRE
            | block::REDSTONE_ORE_LIT
            | block::LOCKED_CHEST
            | block::TORCH
            | block::BUTTON
            | block::STONE_PRESSURE_PLATE
            | block::WOOD_PRESSURE_PLATE
            | block::REDSTONE_TORCH
            | block::REDSTONE_TORCH_LIT
            | block::DETECTOR_RAIL
    ) || crate::content::liquid(id).is_some_and(|(flowing, _)| flowing == id)
}

/// The six neighbours in BlockFire's order.
const AROUND: [IVec3; 6] = [
    IVec3::X,
    IVec3::NEG_X,
    IVec3::NEG_Y,
    IVec3::Y,
    IVec3::NEG_Z,
    IVec3::Z,
];

impl<L: Level> Blocks<'_, L> {
    /// `World.rand.nextInt(bound)`.
    fn rand(&mut self, bound: i32) -> i32 {
        self.world_random.int(bound as u32) as i32
    }
    /// World.getBlockLightValue: sky light less the darkness, or block light when brighter.
    /// Slabs, farmland and stairs take the brightest of the block above and the four sides.
    pub(crate) fn light(&mut self, p: IVec3) -> i32 {
        if matches!(
            self.id(p),
            block::SLAB | block::FARMLAND | block::COBBLESTONE_STAIR | block::WOOD_STAIR
        ) {
            return [IVec3::Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z]
                .into_iter()
                .map(|s| self.plain_light(p + s))
                .max()
                .unwrap_or(0);
        }
        self.plain_light(p)
    }
    fn plain_light(&mut self, p: IVec3) -> i32 {
        // EmptyChunk.getBlockLightValue is 0.
        if p.y < 0 || !self.level.loaded(key(p)) {
            return 0;
        }
        let p = IVec3::new(p.x, p.y.min(127), p.z);
        let subtracted = self.level.sky_subtracted();
        let chunk = self.level.chunk(key(p));
        (i32::from(chunk.get_sky_light(p)) - subtracted).max(i32::from(chunk.get_block_light(p)))
    }
    /// World.getSavedLightValue(Block).
    fn saved_block(&mut self, p: IVec3) -> i32 {
        let p = IVec3::new(p.x, p.y.clamp(0, 127), p.z);
        if !self.level.loaded(key(p)) {
            return 0;
        }
        i32::from(self.level.chunk(key(p)).get_block_light(p))
    }
    /// World.canBlockBeRainedOn: rain is falling, the block sees the sky with nothing solid
    /// above, and the biome has rain rather than snow (not desert, taiga or tundra).
    pub(crate) fn rained_on(&mut self, p: IVec3) -> bool {
        if !self.level.weather().wet() || !self.sees_sky(p) || self.top_solid(p.x, p.z) > p.y {
            return false;
        }
        let biome = self.level.biome(p.x, p.z);
        !snowy(biome) && biome != Biome::Desert
    }

    /// World.updateBlocksAndPlayCaveSounds for the chunks within 9 of `first` and, after
    /// those and each only once, of the `others`: a cave sound when `cave` (soundCounter) runs
    /// out, lightning in storms, snow and ice in snowy biomes, then 80 random block ticks per
    /// chunk. `listeners` are the players' posX, posY (the eyes) and posZ. Lightning sets fire
    /// when `ignite` is set; each bolt's random is seeded from `seeds`. Begins with the `from`th
    /// chunk and goes on until it is `until`. Returns the bolts and the chunk to go on with, or
    /// `None` when all are done.
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn random_ticks(
        &mut self,
        (first, others): (ChunkKey, &[ChunkKey]),
        lcg: &mut i32,
        ignite: bool,
        seeds: &mut JavaRandom,
        cave: &mut i32,
        listeners: &[DVec3],
        from: usize,
        until: Option<Instant>,
    ) -> (Vec<Bolt>, Option<usize>) {
        let mut strikes = Vec::new();
        if from == 0 && *cave > 0 {
            *cave -= 1;
        }
        for at in from..RANDOM_CHUNKS * (1 + others.len()) {
            if at > from && until.is_some_and(|until| Instant::now() >= until) {
                return (strikes, Some(at));
            }
            let (n, at) = (at / RANDOM_CHUNKS, at as i32 % RANDOM_CHUNKS as i32);
            let near = |c: &ChunkKey, chunk: ChunkKey| {
                (c.0 - chunk.0).abs().max((c.1 - chunk.1).abs()) <= 9
            };
            let centre = if n == 0 { first } else { others[n - 1] };
            let chunk = (centre.0 + at / 19 - 9, centre.1 + at % 19 - 9);
            // One near somebody before has had its turn.
            let mut before = std::iter::once(&first).chain(others).take(n);
            if before.any(|c| near(c, chunk)) || !self.level.loaded(chunk) {
                continue;
            }
            let base = IVec3::new(chunk.0 * 16, 0, chunk.1 * 16);
            // A dark, sky-less air block near (but not right by) a player sounds.
            if *cave == 0 {
                let v = next(lcg);
                let p = base + IVec3::new(v & 15, v >> 16 & 127, v >> 8 & 15);
                if self.id(p) == block::AIR
                    && i32::from(self.full_light(p)) <= self.rand(8)
                    && self.saved_sky(p) == 0
                {
                    let at = p.as_dvec3() + DVec3::splat(0.5);
                    // World.getClosestPlayer within 8 blocks.
                    let nearest = (listeners.iter())
                        .map(|l| l.distance_squared(at))
                        .fold(f64::INFINITY, f64::min);
                    if nearest < 64. && nearest > 4. {
                        let pitch = 0.8 + self.world_random.float() * 0.2;
                        self.level.play_sound("ambient.cave.cave", 0.7, pitch, at);
                        *cave = self.rand(12000) + 6000;
                    }
                }
            }
            let weather = self.level.weather();
            if self.rand(100_000) == 0 && weather.wet() && weather.stormy() {
                let v = next(lcg);
                let (x, z) = (base.x + (v & 15), base.z + (v >> 8 & 15));
                let p = IVec3::new(x, self.top_solid(x, z), z);
                if self.rained_on(p) {
                    let seed = seeds.long();
                    let mut rand = JavaRandom::new(seed);
                    rand.long();
                    let left = rand.int(3) as i32 + 1;
                    if ignite {
                        self.lightning(p, &mut rand);
                    }
                    strikes.push(Bolt {
                        at: p,
                        seed,
                        rand,
                        flash: 2,
                        left,
                    });
                }
            }
            if self.rand(16) == 0 {
                let v = next(lcg);
                let (x, z) = (base.x + (v & 15), base.z + (v >> 8 & 15));
                let p = IVec3::new(x, self.top_solid(x, z), z);
                if snowy(self.level.biome(x, z))
                    && !self.level.hell()
                    && (0..128).contains(&p.y)
                    && self.saved_block(p) < 10
                {
                    let below = self.id(p - IVec3::Y);
                    if weather.wet()
                        && self.air(p)
                        && self.can_stay(p, block::SNOW)
                        && below != block::ICE
                        && solid(below)
                    {
                        self.set_notify(p, block::SNOW);
                    }
                    if below == block::WATER_STILL && self.meta(p - IVec3::Y) == 0 {
                        self.set_notify(p - IVec3::Y, block::ICE);
                    }
                }
            }
            self.random_blocks(chunk, base, lcg);
        }
        (strikes, None)
    }
    /// The 80 random block ticks of one chunk. Ids are read from one borrow of
    /// the chunk until a block that ticks: nothing writes between those reads,
    /// so each id is the one Java reads, without a chunk lookup per block.
    fn random_blocks(&mut self, chunk: ChunkKey, base: IVec3, lcg: &mut i32) {
        let mut left = 80;
        while left > 0 {
            let blocks = self.level.chunk(chunk);
            let mut ticking = None;
            while left > 0 {
                left -= 1;
                let v = next(lcg);
                let p = base + IVec3::new(v & 15, v >> 16 & 127, v >> 8 & 15);
                let id = blocks.block_id(p);
                if ticks_randomly(id) {
                    ticking = Some((p, id));
                    break;
                }
            }
            if let Some((p, id)) = ticking {
                self.random_tick(p, id);
            }
        }
    }
    /// EntityLightningBolt's constructor at difficulty Normal or Hard: fire where it strikes and
    /// at four spots around it, drawn from the bolt's random, when the area 10 blocks around is
    /// loaded.
    fn lightning(&mut self, p: IVec3, rand: &mut JavaRandom) {
        if !self.chunks_exist(p - IVec3::splat(10), p + IVec3::splat(10)) {
            return;
        }
        let ignite = |w: &mut Self, q: IVec3| {
            if w.air(q) && w.fire_can_stay(q) {
                w.set_notify(q, block::FIRE);
            }
        };
        ignite(self, p);
        for _ in 0..4 {
            let x = p.x + rand.int(3) as i32 - 1;
            let y = p.y + rand.int(3) as i32 - 1;
            let z = p.z + rand.int(3) as i32 - 1;
            ignite(self, IVec3::new(x, y, z));
        }
    }

    /// A bolt's later flash in EntityLightningBolt.onUpdate: fire where it struck, at any
    /// difficulty, when the area 10 blocks around is loaded.
    pub(crate) fn reflash(&mut self, p: IVec3) {
        if self.chunks_exist(p - IVec3::splat(10), p + IVec3::splat(10))
            && self.air(p)
            && self.fire_can_stay(p)
        {
            self.set_notify(p, block::FIRE);
        }
    }

    /// Block.updateTick for the blocks with Block.tickOnLoad set.
    fn random_tick(&mut self, p: IVec3, id: u8) {
        match id {
            block::WATER_MOVING | block::LAVA_MOVING => self.flow(p, id, true),
            block::LAVA_STILL => self.lava_fire(p),
            // A mod's flowing liquid, as BlockFlowing.tickOnLoad has it.
            id if crate::content::liquid(id).is_some_and(|(flowing, _)| flowing == id) => {
                self.flow(p, id, true);
            }
            block::GRASS => self.grass_tick(p),
            block::LEAVES => self.leaves(p),
            block::WHEAT => self.crops(p),
            block::SAPLING => self.sapling(p),
            block::DANDELION | block::POPPY | block::TALL_GRASS | block::DEAD_BUSH => {
                self.stay_or_go(p, id);
            }
            block::BROWN_MUSHROOM | block::RED_MUSHROOM => self.mushroom(p, id),
            block::SUGAR_CANES | block::CACTUS => self.grow_up(p, id),
            block::FARMLAND => self.farmland(p),
            // BlockIce: melts in block light above 11 less its opacity.
            block::ICE if self.saved_block(p) > 11 - opacity(block::ICE) => {
                self.set_notify(p, block::WATER_STILL);
            }
            // BlockSnow and BlockSnowBlock melt in block light above 11; a snow block leaves
            // four snowballs.
            block::SNOW | block::SNOW_BLOCK if self.saved_block(p) > 11 => self.break_off(p),
            block::FIRE => self.fire(p),
            block::REDSTONE_ORE_LIT => self.set_notify(p, block::REDSTONE_ORE),
            // BlockLockedChest.updateTick.
            block::LOCKED_CHEST => self.set_notify(p, block::AIR),
            // BlockTorch.updateTick runs onBlockAdded for a torch without a facing.
            block::TORCH if self.meta(p) == 0 => self.face_torch(p),
            block::BUTTON
            | block::STONE_PRESSURE_PLATE
            | block::WOOD_PRESSURE_PLATE
            | block::REDSTONE_TORCH
            | block::REDSTONE_TORCH_LIT
            | block::DETECTOR_RAIL => self.tick(p, id, true),
            _ => {
                // A mod's block: it comes away where it cannot stand, and the mod is told
                // of the tick if it asked to be.
                if let Some(kind) = crate::content::kind(id)
                    && self.stay_or_go(p, id)
                    && kind.ticks
                {
                    let meta = self.meta(p);
                    self.level.mod_ticked(p, id, meta);
                }
            }
        }
    }
    /// BlockTorch.onBlockAdded: face the first full cube in -X, +X, -Z, +Z order, else the
    /// floor (a full cube or a fence), else drop.
    fn face_torch(&mut self, p: IVec3) {
        let walls = SIDES.map(|s| normal(self.id(p + s)));
        let below = self.id(p - IVec3::Y);
        let facing = match walls.iter().position(|&w| w) {
            Some(i) => Some(i as u8 + 1),
            None => (normal(below) || below == block::FENCE).then_some(5),
        };
        match facing {
            Some(meta) => self.set_meta_notify(p, meta),
            None => self.break_off(p),
        }
    }
    /// BlockFlower.checkFlowerChange. Returns whether the plant stayed.
    fn stay_or_go(&mut self, p: IVec3, id: u8) -> bool {
        let stays = self.can_stay(p, id);
        if !stays {
            self.break_off(p);
        }
        stays
    }
    /// BlockStationary.updateTick for lava: up to two steps up and around, setting fire to air
    /// next to something that burns, and stopping at a solid block.
    fn lava_fire(&mut self, mut p: IVec3) {
        let tries = self.rand(3);
        for _ in 0..tries {
            p.x += self.rand(3) - 1;
            p.y += 1;
            p.z += self.rand(3) - 1;
            let id = self.id(p);
            if id == block::AIR {
                if AROUND.iter().any(|&s| burns(self.id(p + s))) {
                    self.set_notify(p, block::FIRE);
                    return;
                }
            } else if solid(id) {
                return;
            }
        }
    }
    /// BlockGrass.updateTick: dies under a dark, light-blocking block, otherwise spreads to
    /// dirt nearby that has light and little above it.
    fn grass_tick(&mut self, p: IVec3) {
        let up = p + IVec3::Y;
        if self.light(up) < 4 && opacity(self.id(up)) > 2 {
            if self.rand(4) == 0 {
                self.set_notify(p, block::DIRT);
            }
        } else if self.light(up) >= 9 {
            let x = p.x + self.rand(3) - 1;
            let y = p.y + self.rand(5) - 3;
            let z = p.z + self.rand(3) - 1;
            let q = IVec3::new(x, y, z);
            let above = self.id(q + IVec3::Y);
            if self.id(q) == block::DIRT && self.light(q + IVec3::Y) >= 4 && opacity(above) <= 2 {
                self.set_notify(q, block::GRASS);
            }
        }
    }
    /// BlockLeaves.updateTick: leaves flagged for a check stay if a log is within four steps
    /// through leaves, and decay otherwise.
    fn leaves(&mut self, p: IVec3) {
        const R: i32 = 4;
        let meta = self.meta(p);
        if meta & 8 == 0 {
            return;
        }
        if !self.chunks_exist(p - IVec3::splat(R + 1), p + IVec3::splat(R + 1)) {
            // Java then reads the grid the previous check left behind; these wait instead.
            return;
        }
        if self.log_near(p) {
            self.set_meta(p, meta & !8);
        } else {
            self.break_off(p);
        }
    }
    /// Whether a log is within four steps of the leaves at `p` through leaves. Java marks the
    /// whole 9x9x9 cube with its distance from the logs and looks at the middle; the search
    /// here goes out from the middle instead and stops at the first log, for the same answer
    /// from a few of the reads: a path of four steps never leaves the cube.
    fn log_near(&mut self, p: IVec3) -> bool {
        const R: i32 = 4;
        let index = |d: IVec3| ((d.x + R) * 81 + (d.y + R) * 9 + d.z + R) as usize;
        // The places at most three steps away that leaves lead to, in the order found.
        let mut found = [IVec3::ZERO; 63];
        let (mut from, mut to) = (0, 1);
        let mut seen = [false; 729];
        seen[index(IVec3::ZERO)] = true;
        for step in 1..=R {
            let end = to;
            for at in from..end {
                for s in AROUND {
                    let n = found[at] + s;
                    if std::mem::replace(&mut seen[index(n)], true) {
                        continue;
                    }
                    match self.id(p + n) {
                        block::LOG => return true,
                        block::LEAVES if step < R => {
                            found[to] = n;
                            to += 1;
                        }
                        _ => {}
                    }
                }
            }
            from = end;
        }
        false
    }
    /// BlockCrops.updateTick: in light 9 or more, grow a stage with a chance that rises with
    /// farmland around, wet farmland most, and halves when crops crowd it.
    fn crops(&mut self, p: IVec3) {
        if !self.stay_or_go(p, block::WHEAT) {
            return;
        }
        let meta = self.meta(p);
        if self.light(p + IVec3::Y) >= 9 && meta < 7 {
            let rate = self.growth_rate(p);
            if self.rand((100. / rate) as i32) == 0 {
                self.set_meta_notify(p, meta + 1);
            }
        }
    }
    /// BlockCrops.getGrowthRate.
    fn growth_rate(&mut self, p: IVec3) -> f32 {
        let mut crop = |dx: i32, dz: i32| self.id(p + IVec3::new(dx, 0, dz)) == block::WHEAT;
        let row_x = crop(-1, 0) || crop(1, 0);
        let row_z = crop(0, -1) || crop(0, 1);
        let diagonal = crop(-1, -1) || crop(1, -1) || crop(1, 1) || crop(-1, 1);
        let mut rate = 1f32;
        for dx in -1..=1 {
            for dz in -1..=1 {
                let q = p + IVec3::new(dx, -1, dz);
                let mut bonus = 0f32;
                if self.id(q) == block::FARMLAND {
                    bonus = if self.meta(q) > 0 { 3. } else { 1. };
                }
                if dx != 0 || dz != 0 {
                    bonus /= 4.;
                }
                rate += bonus;
            }
        }
        if diagonal || row_x && row_z {
            rate /= 2.;
        }
        rate
    }
    /// BlockSapling.updateTick: in light 9 or more, one in 30 ticks the sapling first gets
    /// ready, then grows its tree.
    fn sapling(&mut self, p: IVec3) {
        if !self.stay_or_go(p, block::SAPLING) {
            return;
        }
        if self.light(p + IVec3::Y) >= 9 && self.rand(30) == 0 {
            let meta = self.meta(p);
            if meta & 8 == 0 {
                self.set_meta_notify(p, meta | 8);
            } else {
                self.grow_tree(p, meta & 3);
            }
        }
    }
    /// BlockSapling.growTree: spruce, birch, or oak with one big oak in ten, drawn from
    /// World.rand. The sapling comes back when the tree does not fit.
    pub(crate) fn grow_tree(&mut self, p: IVec3, kind: u8) {
        self.set(p, block::AIR);
        let tree = match kind {
            1 => Tree::Spruce,
            2 => Tree::Birch,
            _ if self.rand(10) == 0 => Tree::Big(4),
            _ => Tree::Oak,
        };
        std::mem::swap(&mut self.random, &mut self.world_random);
        let grew = self.tree(tree, p);
        std::mem::swap(&mut self.random, &mut self.world_random);
        if !grew {
            self.set_with_meta(p, block::SAPLING, kind);
        }
    }
    /// BlockMushroom.updateTick: one in 100 ticks, spread to a nearby spot it could stay on.
    fn mushroom(&mut self, p: IVec3, id: u8) {
        if self.rand(100) != 0 {
            return;
        }
        let x = p.x + self.rand(3) - 1;
        let y = p.y + self.rand(2) - self.rand(2);
        let z = p.z + self.rand(3) - 1;
        let q = IVec3::new(x, y, z);
        if self.air(q) && self.can_stay(q, id) {
            // Java draws two more offsets and drops them.
            self.rand(3);
            self.rand(3);
            if self.air(q) && self.can_stay(q, id) {
                self.set_notify(q, id);
            }
        }
    }
    /// BlockReed and BlockCactus.updateTick: below three high, count to 15, then grow a block.
    fn grow_up(&mut self, p: IVec3, id: u8) {
        if !self.air(p + IVec3::Y) {
            return;
        }
        let mut height = 1;
        while self.id(p - IVec3::Y * height) == id {
            height += 1;
        }
        if height < 3 {
            let meta = self.meta(p);
            if meta == 15 {
                self.set_notify(p + IVec3::Y, id);
                self.set_meta_notify(p, 0);
            } else {
                self.set_meta_notify(p, meta + 1);
            }
        }
    }
    /// BlockFarmland.updateTick: one in five ticks, wet from water within 4 or rain, or dry out
    /// and turn back into dirt when nothing grows on it.
    fn farmland(&mut self, p: IVec3) {
        if self.rand(5) != 0 {
            return;
        }
        let mut watered = false;
        for dx in -4..=4 {
            for dy in 0..=1 {
                for dz in -4..=4 {
                    watered |= water(self.id(p + IVec3::new(dx, dy, dz)));
                }
            }
        }
        if watered || self.rained_on(p + IVec3::Y) {
            self.set_meta_notify(p, 7);
            return;
        }
        let moisture = self.meta(p);
        if moisture > 0 {
            self.set_meta_notify(p, moisture - 1);
        } else if self.id(p + IVec3::Y) != block::WHEAT {
            self.set_notify(p, block::DIRT);
        }
    }

    /// BlockFire.canNeighborBurn.
    pub(crate) fn neighbour_can_burn(&mut self, p: IVec3) -> bool {
        AROUND.iter().any(|&s| fire_chances(self.id(p + s)).0 > 0)
    }
    /// BlockFire.canPlaceBlockAt.
    pub(crate) fn fire_can_stay(&mut self, p: IVec3) -> bool {
        normal(self.id(p - IVec3::Y)) || self.neighbour_can_burn(p)
    }
    /// BlockFire.updateTick: put out by rain, burning out without fuel, otherwise ageing,
    /// burning its neighbours away and spreading into air next to fuel. Burning TNT is lit.
    pub(crate) fn fire(&mut self, p: IVec3) {
        let below = self.id(p - IVec3::Y);
        let on_netherrack = below == block::NETHERRACK;
        if !self.fire_can_stay(p) {
            self.set_notify(p, block::AIR);
        }
        if !on_netherrack
            && self.level.weather().wet()
            && [IVec3::ZERO, IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z]
                .iter()
                .any(|&s| self.rained_on(p + s))
        {
            self.set_notify(p, block::AIR);
            return;
        }
        let age = i32::from(self.meta(p));
        if age < 15 {
            let next = age + self.rand(3) / 2;
            self.set_meta(p, next as u8);
        }
        self.schedule(p, block::FIRE);
        if !on_netherrack && !self.neighbour_can_burn(p) {
            if !normal(self.id(p - IVec3::Y)) || age > 3 {
                self.set_notify(p, block::AIR);
            }
            return;
        }
        if !on_netherrack
            && fire_chances(self.id(p - IVec3::Y)).0 == 0
            && age == 15
            && self.rand(4) == 0
        {
            self.set_notify(p, block::AIR);
            return;
        }
        for (s, chance) in AROUND.into_iter().zip([300, 300, 250, 250, 300, 300]) {
            self.catch_fire(p + s, chance, age);
        }
        for x in p.x - 1..=p.x + 1 {
            for z in p.z - 1..=p.z + 1 {
                for y in p.y - 1..=p.y + 4 {
                    let q = IVec3::new(x, y, z);
                    if q == p {
                        continue;
                    }
                    let chance = 100 + (y - (p.y + 1)).max(0) * 100;
                    let encouraged = self.encouragement(q);
                    if encouraged <= 0 {
                        continue;
                    }
                    let spread = (encouraged + 40) / (age + 30);
                    // Java tests (x - 1, y, p.z), not (x - 1, y, z), for the west side.
                    if spread > 0
                        && self.rand(chance) <= spread
                        && !(self.level.weather().wet() && self.rained_on(q))
                        && !self.rained_on(IVec3::new(x - 1, y, p.z))
                        && !self.rained_on(q + IVec3::X)
                        && !self.rained_on(q + IVec3::NEG_Z)
                        && !self.rained_on(q + IVec3::Z)
                    {
                        let next = (age + self.rand(5) / 4).min(15);
                        self.set_with_meta_notify(q, block::FIRE, next as u8);
                    }
                }
            }
        }
    }
    /// BlockFire.tryToCatchBlockOnFire.
    fn catch_fire(&mut self, p: IVec3, chance: i32, age: i32) {
        if self.rand(chance) >= fire_chances(self.id(p)).1 {
            return;
        }
        let tnt = self.id(p) == block::TNT;
        if self.rand(age + 10) < 5 && !self.rained_on(p) {
            let next = (age + self.rand(5) / 4).min(15);
            self.set_with_meta_notify(p, block::FIRE, next as u8);
        } else {
            self.set_notify(p, block::AIR);
        }
        // Burning TNT is lit.
        if tnt {
            self.level.prime_tnt(p);
        }
    }
    /// BlockFire.getChanceOfNeighborsEncouragingFire: for air, the most encouraging neighbour.
    fn encouragement(&mut self, p: IVec3) -> i32 {
        if !self.air(p) {
            return 0;
        }
        AROUND
            .iter()
            .map(|&s| fire_chances(self.id(p + s)).0)
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests;
