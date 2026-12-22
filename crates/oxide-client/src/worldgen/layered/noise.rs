//! NoiseGeneratorPerlin and NoiseGeneratorOctaves as Beta 1.9 pre6 has them, copied from the
//! port that was checked value for value against the Java classes.
//!
//! They are not `generation`'s (Beta 1.7.3's): here the octaves wrap the whole part of the
//! scaled X and Z origin `% 16777216`, and the Perlin samples `origin + i * scale + offset`
//! where Beta 1.7.3 has `(origin + i) * scale + offset`. The doubles differ even at the origin.
use crate::biome::JavaRandom;

/// NoiseGeneratorPerlin.lerp.
fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

/// NoiseGeneratorPerlin.func_805_a: one axis, `(int)v` then the floor correction, the lattice
/// cell `& 255`, the fraction and its fade curve.
fn axis(v: f64) -> (usize, f64, f64) {
    let mut i = v as i32;
    if v < f64::from(i) {
        i = i.wrapping_sub(1);
    }
    let v = v - f64::from(i);
    ((i & 255) as usize, v, v * v * v * (v * (v * 6.0 - 15.0) + 10.0))
}

/// NoiseGeneratorPerlin: improved Perlin noise with a seeded offset and permutation.
#[derive(Clone, Debug)]
pub(crate) struct Perlin {
    /// xCoord, yCoord, zCoord.
    offset: [f64; 3],
    /// permutations.
    p: [usize; 512],
}
impl Perlin {
    /// NoiseGeneratorPerlin(Random).
    pub(crate) fn new(random: &mut JavaRandom) -> Self {
        let x = random.double() * 256.0;
        let y = random.double() * 256.0;
        let z = random.double() * 256.0;
        let mut p = [0_usize; 512];
        for (i, v) in p.iter_mut().take(256).enumerate() {
            *v = i;
        }
        for i in 0..256 {
            let j = random.int((256 - i) as u32) + i;
            p.swap(i, j);
            p[i + 256] = p[i];
        }
        Self { offset: [x, y, z], p }
    }
    /// NoiseGeneratorPerlin.func_4110_a: the 2D gradient, used for one corner of the flat path.
    fn grad2d(hash: usize, x: f64, z: f64) -> f64 {
        let h = hash & 15;
        let u = f64::from(1 - ((h as i32 & 8) >> 3)) * x;
        let v = if h < 4 {
            0.0
        } else if h != 12 && h != 14 {
            z
        } else {
            x
        };
        (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
    }
    /// NoiseGeneratorPerlin.grad.
    fn grad(hash: usize, x: f64, y: f64, z: f64) -> f64 {
        let h = hash & 15;
        let u = if h < 8 { x } else { y };
        let v = if h < 4 {
            y
        } else if h != 12 && h != 14 {
            z
        } else {
            x
        };
        (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
    }
    /// NoiseGeneratorPerlin.func_805_a: adds `noise / amplitude` into `out`, X outer, then Z,
    /// then Y innermost. `origin` is already scaled (and wrapped by the caller), unlike b1.7.3
    /// which multiplies `(origin + i) * scale`: here it is `origin + i * scale + offset`.
    pub(crate) fn add(
        &self,
        out: &mut [f64],
        origin: [f64; 3],
        size: [usize; 3],
        scale: [f64; 3],
        amplitude: f64,
    ) {
        let p = &self.p;
        let inverse = 1.0 / amplitude;
        let mut index = 0;
        if size[1] == 1 {
            for i in 0..size[0] {
                let (hx, x, u) = axis(origin[0] + i as f64 * scale[0] + self.offset[0]);
                for k in 0..size[2] {
                    let (hz, z, w) = axis(origin[2] + k as f64 * scale[2] + self.offset[2]);
                    let a = p[hx];
                    let aa = p[a] + hz;
                    let b = p[hx + 1];
                    let ba = p[b] + hz;
                    let n0 = lerp(
                        u,
                        Self::grad2d(p[aa], x, z),
                        Self::grad(p[ba], x - 1.0, 0.0, z),
                    );
                    let n1 = lerp(
                        u,
                        Self::grad(p[aa + 1], x, 0.0, z - 1.0),
                        Self::grad(p[ba + 1], x - 1.0, 0.0, z - 1.0),
                    );
                    out[index] += lerp(w, n0, n1) * inverse;
                    index += 1;
                }
            }
            return;
        }
        // Java's `var22`: set to -1 once, before all three loops.
        let mut last = usize::MAX;
        let mut n = [0.0_f64; 4];
        for i in 0..size[0] {
            let (hx, x, u) = axis(origin[0] + i as f64 * scale[0] + self.offset[0]);
            for k in 0..size[2] {
                let (hz, z, w) = axis(origin[2] + k as f64 * scale[2] + self.offset[2]);
                for j in 0..size[1] {
                    let (hy, y, v) = axis(origin[1] + j as f64 * scale[1] + self.offset[1]);
                    // The corner lerps are reused while the Y lattice cell is unchanged, with
                    // the Y fraction of the row that computed them.
                    if j == 0 || hy != last {
                        last = hy;
                        let a = p[hx] + hy;
                        let aa = p[a] + hz;
                        let ab = p[a + 1] + hz;
                        let b = p[hx + 1] + hy;
                        let ba = p[b] + hz;
                        let bb = p[b + 1] + hz;
                        n = [
                            lerp(
                                u,
                                Self::grad(p[aa], x, y, z),
                                Self::grad(p[ba], x - 1.0, y, z),
                            ),
                            lerp(
                                u,
                                Self::grad(p[ab], x, y - 1.0, z),
                                Self::grad(p[bb], x - 1.0, y - 1.0, z),
                            ),
                            lerp(
                                u,
                                Self::grad(p[aa + 1], x, y, z - 1.0),
                                Self::grad(p[ba + 1], x - 1.0, y, z - 1.0),
                            ),
                            lerp(
                                u,
                                Self::grad(p[ab + 1], x, y - 1.0, z - 1.0),
                                Self::grad(p[bb + 1], x - 1.0, y - 1.0, z - 1.0),
                            ),
                        ];
                    }
                    let n0 = lerp(v, n[0], n[1]);
                    let n1 = lerp(v, n[2], n[3]);
                    out[index] += lerp(w, n0, n1) * inverse;
                    index += 1;
                }
            }
        }
    }
}

/// MathHelper.floor_double_long.
fn floor_long(v: f64) -> i64 {
    let i = v as i64;
    if v < i as f64 {
        i - 1
    } else {
        i
    }
}

/// NoiseGeneratorOctaves: each octave doubles the wavelength and the weight.
#[derive(Clone, Debug)]
pub(crate) struct Octaves(Vec<Perlin>);
impl Octaves {
    /// NoiseGeneratorOctaves(Random, int).
    pub(crate) fn new(random: &mut JavaRandom, count: usize) -> Self {
        Self((0..count).map(|_| Perlin::new(random)).collect())
    }
    /// NoiseGeneratorOctaves.generateNoiseOctaves: integer origin, sizes and scales as (x, y, z).
    /// The result is indexed `(ix * size_z + iz) * size_y + iy`. The scaled X and Z origins have
    /// their integer part wrapped `% 16777216` (Java's sign-keeping remainder); Y is not wrapped.
    pub(crate) fn generate(&self, origin: [i32; 3], size: [usize; 3], scale: [f64; 3]) -> Vec<f64> {
        let mut out = vec![0.0; size[0] * size[1] * size[2]];
        let mut amplitude = 1.0_f64;
        for octave in &self.0 {
            let mut x = f64::from(origin[0]) * amplitude * scale[0];
            let y = f64::from(origin[1]) * amplitude * scale[1];
            let mut z = f64::from(origin[2]) * amplitude * scale[2];
            let mut whole_x = floor_long(x);
            let mut whole_z = floor_long(z);
            x -= whole_x as f64;
            z -= whole_z as f64;
            whole_x %= 16777216;
            whole_z %= 16777216;
            x += whole_x as f64;
            z += whole_z as f64;
            octave.add(
                &mut out,
                [x, y, z],
                size,
                [scale[0] * amplitude, scale[1] * amplitude, scale[2] * amplitude],
                amplitude,
            );
            amplitude /= 2.0;
        }
        out
    }
    /// NoiseGeneratorOctaves.func_4109_a: the flat form, at y 10 with a Y scale of 1. The result
    /// is indexed `ix * size_z + iz`.
    pub(crate) fn generate_flat(
        &self,
        x: i32,
        z: i32,
        size_x: usize,
        size_z: usize,
        scale_x: f64,
        scale_z: f64,
    ) -> Vec<f64> {
        self.generate([x, 10, z], [size_x, 1, size_z], [scale_x, 1.0, scale_z])
    }
}

