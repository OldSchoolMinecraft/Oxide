//! Beta 1.8's ravines: MapGenRavine over MapGenBase, as Beta 1.9 pre6 has them, for the
//! terrain of a world whose rules ask for them. They are carved after the caves, from random
//! numbers of their own, so nothing else of a chunk moves.
use crate::{
    biome::JavaRandom,
    block,
    generation::{CAVE_RANGE, cos, floor, sin},
};

const PI: f32 = std::f32::consts::PI;
/// World.field_35472_c: the world's height.
const HEIGHT: i32 = 128;

/// MapGenBase.generate with MapGenRavine.recursiveGenerate: carves into `blocks` every ravine
/// that starts within 8 chunks of `(cx, cz)`. `rarity` is recursiveGenerate's 50: one chunk in
/// so many starts one. `top` is BiomeGenBase.topBlock at a block of this chunk.
///
/// Beta 1.9's MapGenBase mixes the seed its own way, not Beta 1.7.3's: the two nextLongs as
/// they come, each times a chunk coordinate, and the three XORed.
pub(crate) fn ravines(
    seed: i64,
    cx: i32,
    cz: i32,
    blocks: &mut [u8],
    rarity: i32,
    top: &dyn Fn(i32, i32) -> u8,
) {
    let mut random = JavaRandom::new(seed);
    let salt_x = random.long();
    let salt_z = random.long();
    let mut ravines = Ravines {
        cx,
        cz,
        blocks,
        top,
    };
    for ox in cx.wrapping_sub(CAVE_RANGE)..=cx.wrapping_add(CAVE_RANGE) {
        for oz in cz.wrapping_sub(CAVE_RANGE)..=cz.wrapping_add(CAVE_RANGE) {
            let a = i64::from(ox).wrapping_mul(salt_x);
            let b = i64::from(oz).wrapping_mul(salt_z);
            let mut random = JavaRandom::new(a ^ b ^ seed);
            ravines.start(&mut random, ox, oz, rarity.max(1));
        }
    }
}

struct Ravines<'a> {
    cx: i32,
    cz: i32,
    blocks: &'a mut [u8],
    top: &'a dyn Fn(i32, i32) -> u8,
}

fn int(random: &mut JavaRandom, bound: i32) -> i32 {
    random.int(bound as u32) as i32
}

impl Ravines<'_> {
    /// MapGenRavine.recursiveGenerate for the origin chunk `(ox, oz)`.
    fn start(&mut self, random: &mut JavaRandom, ox: i32, oz: i32, rarity: i32) {
        if int(random, rarity) != 0 {
            return;
        }
        let x = f64::from(ox.wrapping_mul(16).wrapping_add(int(random, 16)));
        let bound = int(random, 40) + 8;
        let y = f64::from(int(random, bound) + 20);
        let z = f64::from(oz.wrapping_mul(16).wrapping_add(int(random, 16)));
        // Java loops over a count that is the constant 1.
        let yaw = random.float() * PI * 2.;
        let pitch = (random.float() - 0.5) * 2. / 8.;
        let radius = (random.float() * 2. + random.float()) * 2.;
        let seed = random.long();
        self.ravine(seed, [x, y, z], radius, yaw, pitch, 3.);
    }

    /// MapGenRavine.func_35626_a as recursiveGenerate calls it: one ravine, a tunnel three
    /// times as tall as wide, whose width at each height is by a table of squared factors
    /// (field_35627_a).
    fn ravine(
        &mut self,
        seed: i64,
        mut p: [f64; 3],
        radius: f32,
        mut yaw: f32,
        mut pitch: f32,
        height_scale: f64,
    ) {
        let mut random = JavaRandom::new(seed);
        let centre_x = f64::from(self.cx.wrapping_mul(16).wrapping_add(8));
        let centre_z = f64::from(self.cz.wrapping_mul(16).wrapping_add(8));
        let (mut yaw_delta, mut pitch_delta) = (0f32, 0f32);
        let limit = CAVE_RANGE * 16 - 16;
        let steps = limit - int(&mut random, limit / 4);
        let mut factor = 1f32;
        let mut squares = [0f32; HEIGHT as usize];
        for (y, square) in squares.iter_mut().enumerate() {
            if y == 0 || int(&mut random, 3) == 0 {
                factor = 1. + random.float() * random.float() * 1.;
            }
            *square = factor * factor;
        }
        for step in 0..steps {
            let mut width = 1.5 + f64::from(sin(step as f32 * PI / steps as f32) * radius * 1.);
            let mut height = width * height_scale;
            width *= f64::from(random.float()) * 0.25 + 0.75;
            height *= f64::from(random.float()) * 0.25 + 0.75;
            let (cos_pitch, sin_pitch) = (cos(pitch), sin(pitch));
            p[0] += f64::from(cos(yaw) * cos_pitch);
            p[1] += f64::from(sin_pitch);
            p[2] += f64::from(sin(yaw) * cos_pitch);
            pitch *= 0.7;
            pitch += pitch_delta * 0.05;
            yaw += yaw_delta * 0.05;
            pitch_delta *= 0.8;
            yaw_delta *= 0.5;
            let (a, b, c) = (random.float(), random.float(), random.float());
            pitch_delta += (a - b) * c * 2.;
            let (a, b, c) = (random.float(), random.float(), random.float());
            yaw_delta += (a - b) * c * 4.;
            if int(&mut random, 4) == 0 {
                continue;
            }
            let (dx, dz) = (p[0] - centre_x, p[2] - centre_z);
            let left = f64::from(steps - step);
            let reach = f64::from(radius + 2. + 16.);
            if dx * dx + dz * dz - left * left > reach * reach {
                return;
            }
            if p[0] >= centre_x - 16. - width * 2.
                && p[2] >= centre_z - 16. - width * 2.
                && p[0] <= centre_x + 16. + width * 2.
                && p[2] <= centre_z + 16. + width * 2.
            {
                self.carve(p, width, height, &squares);
            }
        }
    }

    /// The carving half of func_35626_a: nothing where water is in the room's shell,
    /// otherwise the ravine's profile hollowed out. Java's index lags one block behind its
    /// y: the block read and written is the one above.
    fn carve(&mut self, p: [f64; 3], width: f64, height: f64, squares: &[f32; HEIGHT as usize]) {
        // Java's ints wrap, at the edge of what they count: so do these.
        let (bx, bz) = (self.cx.wrapping_mul(16), self.cz.wrapping_mul(16));
        let min_x = floor(p[0] - width).wrapping_sub(bx).wrapping_sub(1).max(0);
        let max_x = floor(p[0] + width).wrapping_sub(bx).wrapping_add(1).min(16);
        let min_y = (floor(p[1] - height) - 1).max(1);
        let max_y = (floor(p[1] + height) + 1).min(HEIGHT - 8);
        let min_z = floor(p[2] - width).wrapping_sub(bz).wrapping_sub(1).max(0);
        let max_z = floor(p[2] + width).wrapping_sub(bz).wrapping_add(1).min(16);
        let blocks = &mut *self.blocks;
        // Only the shell of the box is looked at: inside it, y jumps down to its floor.
        let mut water = false;
        let mut x = min_x;
        while !water && x < max_x {
            let mut z = min_z;
            while !water && z < max_z {
                let mut y = max_y + 1;
                while !water && y >= min_y - 1 {
                    if (0..HEIGHT).contains(&y) {
                        let id = blocks[((x * 16 + z) * HEIGHT + y) as usize];
                        if matches!(id, block::WATER_MOVING | block::WATER_STILL) {
                            water = true;
                        }
                        if y != min_y - 1
                            && x != min_x
                            && x != max_x - 1
                            && z != min_z
                            && z != max_z - 1
                        {
                            y = min_y;
                        }
                    }
                    y -= 1;
                }
                z += 1;
            }
            x += 1;
        }
        if water {
            return;
        }
        for x in min_x..max_x {
            let nx = (f64::from(x.wrapping_add(bx)) + 0.5 - p[0]) / width;
            for z in min_z..max_z {
                let nz = (f64::from(z.wrapping_add(bz)) + 0.5 - p[2]) / width;
                if nx * nx + nz * nz >= 1. {
                    continue;
                }
                let mut index = ((x * 16 + z) * HEIGHT + max_y) as usize;
                let mut grass = false;
                for y in (min_y..max_y).rev() {
                    let ny = (f64::from(y) + 0.5 - p[1]) / height;
                    if (nx * nx + nz * nz) * f64::from(squares[y as usize]) + ny * ny / 6. < 1. {
                        let id = blocks[index];
                        if id == block::GRASS {
                            grass = true;
                        }
                        if matches!(id, block::STONE | block::DIRT | block::GRASS) {
                            if y < 10 {
                                blocks[index] = block::LAVA_MOVING;
                            } else {
                                blocks[index] = block::AIR;
                                if grass && blocks[index - 1] == block::DIRT {
                                    blocks[index - 1] = (self.top)(x.wrapping_add(bx), z.wrapping_add(bz));
                                }
                            }
                        }
                    }
                    index -= 1;
                }
            }
        }
    }
}
