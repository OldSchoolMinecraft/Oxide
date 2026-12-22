//! MapGenBase, MapGenCaves and MapGenRavine of Beta 1.9 pre6, copied from the port that was
//! checked block for block against the Java classes. They are not `generation`'s caves (Beta
//! 1.7.3's): the seed is mixed another way, the draws come in another order, and a tunnel in
//! ten is widened. The order of every expression is the one that was checked.
use crate::{
    biome::JavaRandom,
    generation::{cos, sin},
};

/// MathHelper.floor_double: Java `(int)` (saturating, NaN to 0), then one down if that rounded up.
/// Below `i32::MIN` the cast saturates and Java's `- 1` wraps to `i32::MAX`; kept.
fn floor_double(value: f64) -> i32 {
    let i = value as i32;
    if value < f64::from(i) {
        i.wrapping_sub(1)
    } else {
        i
    }
}

/// java.util.Random.nextInt(int) as the carvers call it: an int bound, an int back. Java
/// throws for a bound below 1; this panics.
trait Below {
    fn below(&mut self, bound: i32) -> i32;
}
impl Below for JavaRandom {
    fn below(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "Random.nextInt: bound must be positive");
        self.int(bound as u32) as i32
    }
}

/// MapGenBase.field_1306_a: how many chunks away a carver may start and still reach this chunk.
pub(crate) const RANGE: i32 = 8;
/// World.field_35472_c: the world height.
pub(crate) const HEIGHT: i32 = 128;
/// MapGenCaves.recursiveGenerate: a chunk starts caves when `nextInt(15) == 0`.
pub(crate) const CAVE_RARITY: i32 = 15;

const STONE: u8 = 1;
const GRASS: u8 = 2;
const DIRT: u8 = 3;
const WATER_MOVING: u8 = 8;
const WATER_STILL: u8 = 9;
const LAVA_MOVING: u8 = 10;
const PI: f32 = std::f32::consts::PI;

/// MapGenBase.generate with MapGenCaves.recursiveGenerate: carves into `blocks` every cave that
/// starts within 8 chunks of `(cx, cz)`. `most` and `rarity` replace Java's literals 40 and 15
/// (both must be at least 1, as Random.nextInt requires).
pub(crate) fn caves(
    seed: i64,
    cx: i32,
    cz: i32,
    blocks: &mut [u8],
    most: i32,
    rarity: i32,
    top_block: &dyn Fn(i32, i32) -> u8,
) {
    assert_eq!(blocks.len(), 16 * 16 * HEIGHT as usize);
    generate(seed, cx, cz, |random, ox, oz| {
        cave_start(random, ox, oz, cx, cz, blocks, most, rarity, top_block);
    });
}

/// MapGenBase.generate with MapGenRavine.recursiveGenerate: carves into `blocks` every ravine that
/// starts within 8 chunks of `(cx, cz)`. `rarity` replaces Java's literal 50 (at least 1).
pub(crate) fn ravines(
    seed: i64,
    cx: i32,
    cz: i32,
    blocks: &mut [u8],
    rarity: i32,
    top_block: &dyn Fn(i32, i32) -> u8,
) {
    assert_eq!(blocks.len(), 16 * 16 * HEIGHT as usize);
    generate(seed, cx, cz, |random, ox, oz| {
        ravine_start(random, ox, oz, cx, cz, blocks, rarity, top_block);
    });
}

/// MapGenBase.generate: reseeds the random for every origin chunk within `RANGE` and calls
/// `start(random, origin_x, origin_z)` (recursiveGenerate). Beta 1.9's mix is
/// `(ox * a) ^ (oz * b) ^ seed` with the two raw nextLong values: no `/ 2 * 2 + 1`, no sum.
pub(crate) fn generate(seed: i64, cx: i32, cz: i32, mut start: impl FnMut(&mut JavaRandom, i32, i32)) {
    let mut random = JavaRandom::new(seed);
    let salt_x = random.long();
    let salt_z = random.long();
    for ox in cx.wrapping_sub(RANGE)..=cx.wrapping_add(RANGE) {
        for oz in cz.wrapping_sub(RANGE)..=cz.wrapping_add(RANGE) {
            let a = i64::from(ox).wrapping_mul(salt_x);
            let b = i64::from(oz).wrapping_mul(salt_z);
            random = JavaRandom::new(a ^ b ^ seed);
            start(&mut random, ox, oz);
        }
    }
}

/// MapGenCaves.recursiveGenerate for the origin chunk `(ox, oz)`, carving into chunk `(cx, cz)`.
#[allow(clippy::too_many_arguments)]
fn cave_start(
    random: &mut JavaRandom,
    ox: i32,
    oz: i32,
    cx: i32,
    cz: i32,
    blocks: &mut [u8],
    most: i32,
    rarity: i32,
    top_block: &dyn Fn(i32, i32) -> u8,
) {
    let a = random.below(most) + 1;
    let b = random.below(a) + 1;
    let mut count = random.below(b);
    if random.below(rarity) != 0 {
        count = 0;
    }
    for _ in 0..count {
        let x = f64::from(ox.wrapping_mul(16).wrapping_add(random.below(16)));
        let bound = random.below(HEIGHT - 8) + 8;
        let y = f64::from(random.below(bound));
        let z = f64::from(oz.wrapping_mul(16).wrapping_add(random.below(16)));
        let mut tunnels = 1;
        if random.below(4) == 0 {
            // generateLargeCaveNode: the seed argument is drawn before the radius inside it.
            let node_seed = random.long();
            let radius = 1. + random.float() * 6.;
            cave_node(node_seed, cx, cz, blocks, [x, y, z], radius, 0., 0., -1, -1, 0.5, top_block);
            tunnels += random.below(4);
        }
        for _ in 0..tunnels {
            let yaw = random.float() * PI * 2.;
            let pitch = (random.float() - 0.5) * 2. / 8.;
            let mut radius = random.float() * 2. + random.float();
            if random.below(10) == 0 {
                radius *= random.float() * random.float() * 3. + 1.;
            }
            let node_seed = random.long();
            cave_node(node_seed, cx, cz, blocks, [x, y, z], radius, yaw, pitch, 0, 0, 1., top_block);
        }
    }
}

/// MapGenCaves.generateCaveNode: one winding tunnel (or one round room when `step == -1`),
/// forking once into two narrower tunnels seeded from its own random.
#[allow(clippy::too_many_arguments)]
fn cave_node(
    seed: i64,
    cx: i32,
    cz: i32,
    blocks: &mut [u8],
    mut p: [f64; 3],
    radius: f32,
    mut yaw: f32,
    mut pitch: f32,
    mut step: i32,
    mut steps: i32,
    height_scale: f64,
    top_block: &dyn Fn(i32, i32) -> u8,
) {
    let centre_x = f64::from(cx.wrapping_mul(16).wrapping_add(8));
    let centre_z = f64::from(cz.wrapping_mul(16).wrapping_add(8));
    let mut yaw_delta = 0f32;
    let mut pitch_delta = 0f32;
    let mut random = JavaRandom::new(seed);
    if steps <= 0 {
        let limit = RANGE * 16 - 16;
        steps = limit - random.below(limit / 4);
    }
    let mut single = false;
    if step == -1 {
        step = steps / 2;
        single = true;
    }
    let branch = random.below(steps / 2) + steps / 4;
    let steep = random.below(6) == 0;
    while step < steps {
        let width = 1.5 + f64::from(sin(step as f32 * PI / steps as f32) * radius * 1.);
        let height = width * height_scale;
        let cos_pitch = cos(pitch);
        let sin_pitch = sin(pitch);
        p[0] += f64::from(cos(yaw) * cos_pitch);
        p[1] += f64::from(sin_pitch);
        p[2] += f64::from(sin(yaw) * cos_pitch);
        if steep {
            pitch *= 0.92;
        } else {
            pitch *= 0.7;
        }
        pitch += pitch_delta * 0.1;
        yaw += yaw_delta * 0.1;
        pitch_delta *= 0.9;
        yaw_delta *= 12.0 / 16.0;
        let (a, b, c) = (random.float(), random.float(), random.float());
        pitch_delta += (a - b) * c * 2.;
        let (a, b, c) = (random.float(), random.float(), random.float());
        yaw_delta += (a - b) * c * 4.;
        if !single && step == branch && radius > 1. && steps > 0 {
            // Each fork: seed first, then its radius, both from this tunnel's own random.
            let fork_seed = random.long();
            let fork_radius = random.float() * 0.5 + 0.5;
            cave_node(
                fork_seed, cx, cz, blocks, p, fork_radius, yaw - PI * 0.5, pitch / 3., step, steps, 1.,
                top_block,
            );
            let fork_seed = random.long();
            let fork_radius = random.float() * 0.5 + 0.5;
            cave_node(
                fork_seed, cx, cz, blocks, p, fork_radius, yaw + PI * 0.5, pitch / 3., step, steps, 1.,
                top_block,
            );
            return;
        }
        if single || random.below(4) != 0 {
            let dx = p[0] - centre_x;
            let dz = p[2] - centre_z;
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
                // The `break` for a single room sits inside `if(!water)`: a room refused for
                // water does not end the loop.
                if carve(blocks, cx, cz, p, width, height, None, top_block) && single {
                    break;
                }
            }
        }
        step += 1;
    }
}

/// MapGenRavine.recursiveGenerate for the origin chunk `(ox, oz)`, carving into chunk `(cx, cz)`.
#[allow(clippy::too_many_arguments)]
fn ravine_start(
    random: &mut JavaRandom,
    ox: i32,
    oz: i32,
    cx: i32,
    cz: i32,
    blocks: &mut [u8],
    rarity: i32,
    top_block: &dyn Fn(i32, i32) -> u8,
) {
    if random.below(rarity) != 0 {
        return;
    }
    let x = f64::from(ox.wrapping_mul(16).wrapping_add(random.below(16)));
    let bound = random.below(40) + 8;
    let y = f64::from(random.below(bound) + 20);
    let z = f64::from(oz.wrapping_mul(16).wrapping_add(random.below(16)));
    // Java loops over a count that is the constant 1.
    let yaw = random.float() * PI * 2.;
    let pitch = (random.float() - 0.5) * 2. / 8.;
    let radius = (random.float() * 2. + random.float()) * 2.;
    let node_seed = random.long();
    ravine_node(node_seed, cx, cz, blocks, [x, y, z], radius, yaw, pitch, 0, 0, 3., top_block);
}

/// MapGenRavine.func_35626_a: one ravine, a tunnel three times as tall as wide whose width
/// varies by height through a table of squared factors (field_35627_a).
#[allow(clippy::too_many_arguments)]
fn ravine_node(
    seed: i64,
    cx: i32,
    cz: i32,
    blocks: &mut [u8],
    mut p: [f64; 3],
    radius: f32,
    mut yaw: f32,
    mut pitch: f32,
    mut step: i32,
    mut steps: i32,
    height_scale: f64,
    top_block: &dyn Fn(i32, i32) -> u8,
) {
    let mut random = JavaRandom::new(seed);
    let centre_x = f64::from(cx.wrapping_mul(16).wrapping_add(8));
    let centre_z = f64::from(cz.wrapping_mul(16).wrapping_add(8));
    let mut yaw_delta = 0f32;
    let mut pitch_delta = 0f32;
    if steps <= 0 {
        let limit = RANGE * 16 - 16;
        steps = limit - random.below(limit / 4);
    }
    let mut single = false;
    if step == -1 {
        step = steps / 2;
        single = true;
    }
    let mut factor = 1f32;
    let mut squares = [0f32; HEIGHT as usize];
    for (y, square) in squares.iter_mut().enumerate() {
        if y == 0 || random.below(3) == 0 {
            factor = 1. + random.float() * random.float() * 1.;
        }
        *square = factor * factor;
    }
    while step < steps {
        let mut width = 1.5 + f64::from(sin(step as f32 * PI / steps as f32) * radius * 1.);
        let mut height = width * height_scale;
        width *= f64::from(random.float()) * 0.25 + 0.75;
        height *= f64::from(random.float()) * 0.25 + 0.75;
        let cos_pitch = cos(pitch);
        let sin_pitch = sin(pitch);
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
        if single || random.below(4) != 0 {
            let dx = p[0] - centre_x;
            let dz = p[2] - centre_z;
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
                if carve(blocks, cx, cz, p, width, height, Some(&squares), top_block) && single {
                    break;
                }
            }
        }
        step += 1;
    }
}

/// The carving block shared by MapGenCaves.generateCaveNode and MapGenRavine.func_35626_a:
/// refuses a room with water in its shell, otherwise hollows the ellipsoid (cave, `squares`
/// None) or the ravine profile (`squares` = field_35627_a). Returns whether it carved.
/// Java's index lags one block behind its y: the block read and written is at `y + 1`.
#[allow(clippy::too_many_arguments)]
fn carve(
    blocks: &mut [u8],
    cx: i32,
    cz: i32,
    p: [f64; 3],
    width: f64,
    height: f64,
    squares: Option<&[f32; HEIGHT as usize]>,
    top_block: &dyn Fn(i32, i32) -> u8,
) -> bool {
    let bx = cx.wrapping_mul(16);
    let bz = cz.wrapping_mul(16);
    let mut min_x = floor_double(p[0] - width).wrapping_sub(bx).wrapping_sub(1);
    let mut max_x = floor_double(p[0] + width).wrapping_sub(bx).wrapping_add(1);
    let mut min_y = floor_double(p[1] - height).wrapping_sub(1);
    let mut max_y = floor_double(p[1] + height).wrapping_add(1);
    let mut min_z = floor_double(p[2] - width).wrapping_sub(bz).wrapping_sub(1);
    let mut max_z = floor_double(p[2] + width).wrapping_sub(bz).wrapping_add(1);
    if min_x < 0 {
        min_x = 0;
    }
    if max_x > 16 {
        max_x = 16;
    }
    if min_y < 1 {
        min_y = 1;
    }
    if max_y > HEIGHT - 8 {
        max_y = HEIGHT - 8;
    }
    if min_z < 0 {
        min_z = 0;
    }
    if max_z > 16 {
        max_z = 16;
    }

    // Water check: only the shell of the box is scanned (inside it, y jumps down to min_y).
    let mut water = false;
    let mut x = min_x;
    while !water && x < max_x {
        let mut z = min_z;
        while !water && z < max_z {
            let mut y = max_y + 1;
            while !water && y >= min_y - 1 {
                if y >= 0 && y < HEIGHT {
                    let id = blocks[((x * 16 + z) * HEIGHT + y) as usize];
                    if id == WATER_MOVING || id == WATER_STILL {
                        water = true;
                    }
                    if y != min_y - 1 && x != min_x && x != max_x - 1 && z != min_z && z != max_z - 1 {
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
        return false;
    }

    for x in min_x..max_x {
        let nx = (f64::from(x.wrapping_add(bx)) + 0.5 - p[0]) / width;
        for z in min_z..max_z {
            let nz = (f64::from(z.wrapping_add(bz)) + 0.5 - p[2]) / width;
            let mut index = (x * 16 + z) * HEIGHT + max_y;
            let mut grass = false;
            if nx * nx + nz * nz < 1. {
                let mut y = max_y - 1;
                while y >= min_y {
                    let ny = (f64::from(y) + 0.5 - p[1]) / height;
                    let inside = match squares {
                        None => ny > -0.7 && nx * nx + ny * ny + nz * nz < 1.,
                        Some(squares) => {
                            (nx * nx + nz * nz) * f64::from(squares[y as usize]) + ny * ny / 6. < 1.
                        }
                    };
                    if inside {
                        let id = blocks[index as usize];
                        if id == GRASS {
                            grass = true;
                        }
                        if id == STONE || id == DIRT || id == GRASS {
                            if y < 10 {
                                blocks[index as usize] = LAVA_MOVING;
                            } else {
                                blocks[index as usize] = 0;
                                if grass && blocks[(index - 1) as usize] == DIRT {
                                    blocks[(index - 1) as usize] =
                                        top_block(x.wrapping_add(bx), z.wrapping_add(bz));
                                }
                            }
                        }
                    }
                    index -= 1;
                    y -= 1;
                }
            }
        }
    }
    true
}
