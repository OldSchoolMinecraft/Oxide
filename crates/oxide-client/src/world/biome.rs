//! Beta climate sampling: Java's 48-bit RNG and the original 2D simplex octaves.
//! Kept separate from terrain generation; protocol 14 supplies the world seed.
use image::RgbaImage;

#[derive(Clone, Default)]
pub struct ColorMaps {
    pub grass: Option<RgbaImage>,
    pub foliage: Option<RgbaImage>,
}

pub fn rgb(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((color >> shift) & 255) as f32 / 255.)
}

impl ColorMaps {
    pub fn color(&self, foliage: bool, temperature: f64, humidity: f64) -> [f32; 3] {
        let image = if foliage { &self.foliage } else { &self.grass };
        let x = ((1. - temperature) * 255.) as u32;
        let y = ((1. - humidity * temperature) * 255.) as u32;
        image.as_ref().map_or_else(
            || rgb(if foliage { 0x48b518 } else { 0x7cbd6b }),
            |image| {
                let pixel = image.get_pixel(x.min(255), y.min(255));
                [pixel[0], pixel[1], pixel[2]].map(|c| f32::from(c) / 255.)
            },
        )
    }
}

pub(crate) struct JavaRandom(u64, Option<f64>);
impl JavaRandom {
    pub(crate) fn new(seed: i64) -> Self {
        Self((seed as u64 ^ 0x5deece66d) & ((1 << 48) - 1), None)
    }
    /// Random.nextGaussian: the polar method, keeping the second value for the next call.
    pub(crate) fn gaussian(&mut self) -> f64 {
        if let Some(next) = self.1.take() {
            return next;
        }
        loop {
            let v1 = 2. * self.double() - 1.;
            let v2 = 2. * self.double() - 1.;
            let s = v1 * v1 + v2 * v2;
            if s < 1. && s != 0. {
                let multiplier = (-2. * s.ln() / s).sqrt();
                self.1 = Some(v2 * multiplier);
                return v1 * multiplier;
            }
        }
    }
    pub(crate) fn bits(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(0x5deece66d).wrapping_add(11) & ((1 << 48) - 1);
        (self.0 >> (48 - n)) as u32
    }
    pub(crate) fn double(&mut self) -> f64 {
        let value = (u64::from(self.bits(26)) << 27) + u64::from(self.bits(27));
        value as f64 / (1_u64 << 53) as f64
    }
    pub(crate) fn float(&mut self) -> f32 {
        self.bits(24) as f32 / (1_u32 << 24) as f32
    }
    pub(crate) fn boolean(&mut self) -> bool {
        self.bits(1) != 0
    }
    pub(crate) fn long(&mut self) -> i64 {
        ((self.bits(32) as i32 as i64) << 32).wrapping_add(self.bits(32) as i32 as i64)
    }
    pub(crate) fn int(&mut self, bound: u32) -> usize {
        if bound.is_power_of_two() {
            return ((u64::from(bound) * u64::from(self.bits(31))) >> 31) as usize;
        }
        loop {
            let bits = self.bits(31);
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(bound - 1) < (1 << 31) {
                return value as usize;
            }
        }
    }
}

#[derive(Debug)]
struct Simplex {
    offset: [f64; 2],
    permutation: [usize; 512],
}
impl Simplex {
    fn new(random: &mut JavaRandom) -> Self {
        let offset = [random.double() * 256., random.double() * 256.];
        random.double(); // The unused third offset still advances Java's RNG.
        let mut permutation = std::array::from_fn(|i| i & 255);
        for i in 0..256 {
            let j = i + random.int((256 - i) as u32);
            permutation.swap(i, j);
            permutation[i + 256] = permutation[i];
        }
        Self {
            offset,
            permutation,
        }
    }
    fn sample(&self, x: f64, z: f64) -> f64 {
        const GRADIENTS: [[f64; 2]; 12] = [
            [1., 1.],
            [-1., 1.],
            [1., -1.],
            [-1., -1.],
            [1., 0.],
            [-1., 0.],
            [1., 0.],
            [-1., 0.],
            [0., 1.],
            [0., -1.],
            [0., 1.],
            [0., -1.],
        ];
        let skew = 0.5 * (3_f64.sqrt() - 1.);
        let unskew = (3. - 3_f64.sqrt()) / 6.;
        let x = x + self.offset[0];
        let z = z + self.offset[1];
        let s = (x + z) * skew;
        // The original wrap deliberately rounds zero and negative integers down.
        let wrap = |v: f64| if v > 0. { v as i32 } else { v as i32 - 1 };
        let i = wrap(x + s);
        let j = wrap(z + s);
        let t = f64::from(i + j) * unskew;
        let a = x - (f64::from(i) - t);
        let b = z - (f64::from(j) - t);
        let (di, dj) = if a > b { (1, 0) } else { (0, 1) };
        let p = &self.permutation;
        let i = (i & 255) as usize;
        let j = (j & 255) as usize;
        let contribution = |a: f64, b: f64, gradient: usize| {
            let mut weight = 0.5 - a * a - b * b;
            if weight < 0. {
                return 0.;
            }
            weight *= weight;
            let g = GRADIENTS[gradient % 12];
            weight * weight * (g[0] * a + g[1] * b)
        };
        70. * (contribution(a, b, p[i + p[j]])
            + contribution(
                a - di as f64 + unskew,
                b - dj as f64 + unskew,
                p[i + di + p[j + dj]],
            )
            + contribution(
                a - 1. + 2. * unskew,
                b - 1. + 2. * unskew,
                p[i + 1 + p[j + 1]],
            ))
    }
}

#[derive(Debug)]
struct Octaves(Vec<Simplex>);
impl Octaves {
    fn new(seed: i64, count: usize) -> Self {
        let mut random = JavaRandom::new(seed);
        Self((0..count).map(|_| Simplex::new(&mut random)).collect())
    }
    fn sample(&self, x: i32, z: i32, scale: f64, frequency: f64) -> f64 {
        let (mut f, mut amplitude, mut value) = (1., 1., 0.);
        for octave in &self.0 {
            value += octave.sample(
                f64::from(x) * (scale / 1.5 * f),
                f64::from(z) * (scale / 1.5 * f),
            ) * (0.55 / amplitude);
            f *= frequency;
            amplitude *= 0.5;
        }
        value
    }
}

/// Where a world's biomes come from: WorldChunkManager. For Alpha and Beta's terrain it is the
/// simplex climate; for a local world of layered terrain (Beta 1.8's) it is that world's
/// biome layers, which answer in its place wherever a biome is asked for. A server's world is
/// always the first.
#[derive(Debug)]
pub struct Climate {
    temperature: Octaves,
    humidity: Octaves,
    detail: Octaves,
    /// The layers of a world of layered terrain, which then answer everything.
    layered: Option<std::sync::Arc<crate::layered::Land>>,
}
impl Climate {
    pub fn new(seed: i64) -> Self {
        Self {
            temperature: Octaves::new(seed.wrapping_mul(9871), 4),
            humidity: Octaves::new(seed.wrapping_mul(39811), 4),
            detail: Octaves::new(seed.wrapping_mul(543321), 2),
            layered: None,
        }
    }
    /// The biome source of a world whose terrain is `land`'s.
    pub fn layered(seed: i64, land: std::sync::Arc<crate::layered::Land>) -> Self {
        Self {
            layered: Some(land),
            ..Self::new(seed)
        }
    }
    /// The temperature and the humidity (rainfall, of layered terrain) of a column: what
    /// tints its grass and leaves.
    pub fn at(&self, x: i32, z: i32) -> (f64, f64) {
        if let Some(land) = &self.layered {
            return land.climate_at(x, z);
        }
        let detail = self.detail.sample(x, z, 0.25, 0.5882352941176471) * 1.1 + 0.5;
        let t = (self.temperature.sample(x, z, f64::from(0.025_f32), 0.25) * 0.15 + 0.7) * 0.99
            + detail * 0.01;
        let h = (self.humidity.sample(x, z, f64::from(0.05_f32), 1. / 3.) * 0.15 + 0.5) * 0.998
            + detail * 0.002;
        ((1. - (1. - t) * (1. - t)).clamp(0., 1.), h.clamp(0., 1.))
    }
    pub fn sky_temperature(&self, x: i32, z: i32) -> f32 {
        if let Some(land) = &self.layered {
            // World.getSkyColor: getSkyColorByTemp of the column's temperature.
            return land.temperature_at(x, z);
        }
        // World.getSkyColor calls getTemperature before biome lookup overwrites it.
        self.temperature.sample(x, z, f64::from(0.025_f32), 0.5) as f32
    }
    /// WorldChunkManager.getBiomeGenAt in Beta 1.7.3's terms. A biome of layered terrain is
    /// the Beta biome nearest it (`layered::beta`).
    pub fn biome(&self, x: i32, z: i32) -> crate::generation::Biome {
        if let Some(land) = &self.layered {
            return crate::layered::beta(land.biome_at(x, z));
        }
        let (t, h) = self.at(x, z);
        crate::generation::Biome::at(t, h)
    }
    /// BiomeGenBase.biomeName of a column, with its temperature and humidity as `at` gives
    /// them. A biome of layered terrain has its own name.
    pub fn described(&self, x: i32, z: i32) -> (&'static str, f64, f64) {
        let (t, h) = self.at(x, z);
        let name = match &self.layered {
            Some(land) => crate::layered::name(land.biome_at(x, z)),
            None => crate::generation::Biome::at(t, h).name(),
        };
        (name, t, h)
    }
    /// What falls on a column when the weather is wet: whether it is snow, and whether
    /// rain falls there at all (EntityRenderer.renderRainSnow). Where both are false the
    /// column is dry, unless it is snow.
    pub fn falls(&self, x: i32, z: i32) -> (bool, bool) {
        if let Some(land) = &self.layered {
            return (land.snows(x, z), land.rains(x, z));
        }
        let (t, h) = self.at(x, z);
        // BiomeGenBase.getEnableSnow by the quantized lookup, and its rain.
        (
            (t * 63.) as i32 as f32 / 63. < 0.5,
            crate::weather::rains(t, h),
        )
    }
}
