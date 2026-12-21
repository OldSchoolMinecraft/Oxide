//! RetroMCP TextureFlamesFX / TexturePortalFX, updated at the original 20 Hz.
use crate::biome::JavaRandom;
use std::sync::OnceLock;

pub struct Fire {
    cells: [f32; 320],
    next: [f32; 320],
    random: JavaRandom,
}
impl Fire {
    fn new(seed: i64) -> Self {
        Self {
            cells: [0.; 320],
            next: [0.; 320],
            random: JavaRandom::new(seed),
        }
    }
    fn advance(&mut self) {
        for x in 0..16_i32 {
            for y in 0..20_i32 {
                let mut count = 18;
                let mut sum = self.cells[x as usize + ((y + 1) % 20) as usize * 16] * count as f32;
                for dx in x - 1..=x + 1 {
                    for dy in y..=y + 1 {
                        if (0..16).contains(&dx) && (0..20).contains(&dy) {
                            sum += self.cells[dx as usize + dy as usize * 16];
                        }
                        count += 1;
                    }
                }
                self.next[x as usize + y as usize * 16] = sum / (count as f32 * 1.06);
                if y == 19 {
                    self.next[x as usize + y as usize * 16] =
                        (self.random.double() * self.random.double() * self.random.double() * 4.
                            + self.random.double() * f64::from(0.1_f32)
                            + f64::from(0.2_f32)) as f32;
                }
            }
        }
        std::mem::swap(&mut self.cells, &mut self.next);
    }
    fn pixels(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(1024);
        for &value in &self.cells[..256] {
            let n = (value * 1.8).clamp(0., 1.);
            let tenth = (0..9).fold(n, |value, _| value * n);
            bytes.extend([
                (n * 155. + 100.) as u8,
                (n * n * 255.) as u8,
                (tenth * 255.) as u8,
                if n < 0.5 { 0 } else { 255 },
            ]);
        }
        bytes
    }
}
fn portal_frames() -> &'static [Vec<u8>; 32] {
    static DATA: OnceLock<[Vec<u8>; 32]> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut random = JavaRandom::new(100);
        std::array::from_fn(|frame| {
            let mut bytes = vec![0; 1024];
            for x in 0..16 {
                for y in 0..16 {
                    let mut value = 0.;
                    for center in 0..2 {
                        let mut dx = (x as f32 - (center * 8) as f32) / 16. * 2.;
                        let mut dy = (y as f32 - (center * 8) as f32) / 16. * 2.;
                        if dx < -1. {
                            dx += 2.;
                        }
                        if dx >= 1. {
                            dx -= 2.;
                        }
                        if dy < -1. {
                            dy += 2.;
                        }
                        if dy >= 1. {
                            dy -= 2.;
                        }
                        let radius = dx * dx + dy * dy;
                        let angle = f64::from(dy).atan2(f64::from(dx)) as f32
                            + (frame as f32 / 32. * std::f32::consts::PI * 2. - radius * 10.
                                + (center * 2) as f32)
                                * (center * 2 - 1) as f32;
                        let swirl = (crate::entities::animation_sin(angle) + 1.) / 2.;
                        value += swirl / (radius + 1.) * 0.5;
                    }
                    value += random.float() * 0.1;
                    let pixel = [
                        (value * value * 200. + 55.) as u8,
                        (value * value * value * value * 255.) as u8,
                        (value * 100. + 155.) as u8,
                        (value * 100. + 155.) as u8,
                    ];
                    bytes[(y * 16 + x) * 4..(y * 16 + x) * 4 + 4].copy_from_slice(&pixel);
                }
            }
            bytes
        })
    })
}
pub struct Animated {
    fire: [Fire; 2],
    tick: usize,
}
impl Default for Animated {
    fn default() -> Self {
        let mut result = Self {
            fire: [Fire::new(173), Fire::new(174)],
            tick: 0,
        };
        // Seed the bottom rows before the first visible frame; no placeholder text.
        for fire in &mut result.fire {
            for _ in 0..64 {
                fire.advance();
            }
        }
        result
    }
}
impl Animated {
    pub fn advance(&mut self) {
        for fire in &mut self.fire {
            fire.advance();
        }
        self.tick = self.tick.wrapping_add(1);
    }
    pub fn pixels(&self, tile: u32, size: u32) -> Vec<u8> {
        let source = match tile {
            31 => self.fire[0].pixels(),
            47 => self.fire[1].pixels(),
            14 => portal_frames()[self.tick & 31].clone(),
            _ => unreachable!(),
        };
        let mut result = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size {
            for x in 0..size {
                let i = ((x * 16 / size) + (y * 16 / size) * 16) as usize * 4;
                result.extend_from_slice(&source[i..i + 4]);
            }
        }
        result
    }
}

/// Legacy MCPatcher strips. Pixel storage is shared with renderer reloads.
#[derive(Clone)]
pub struct PackAnimation {
    pub tiles: Vec<u32>,
    pub items: bool,
    pixels: std::sync::Arc<image::RgbaImage>,
    size: u32,
    /// The frames in the order they show, as a `.mcmeta`'s `frames`; each in turn if empty.
    order: Vec<u32>,
    /// Ticks each frame shows: a `.mcmeta`'s `frametime`.
    time: u32,
    /// A mod's tile's, taken away with the mods' pictures.
    pub own: bool,
}
impl PackAnimation {
    /// A mod's animated tile: `pixels` is its frames, each `size` square, one under another.
    pub fn of_mod(
        tile: u32,
        pixels: image::RgbaImage,
        size: u32,
        order: Vec<u32>,
        time: u32,
    ) -> Self {
        Self {
            tiles: vec![tile],
            items: false,
            pixels: std::sync::Arc::new(pixels),
            size,
            order,
            time: time.max(1),
            own: true,
        }
    }
    pub fn frame(&self, tick: u64) -> &[u8] {
        let count = (self.pixels.height() / self.size).max(1);
        let step = tick / u64::from(self.time.max(1));
        let index = if self.order.is_empty() {
            step % u64::from(count)
        } else {
            u64::from(self.order[(step % self.order.len() as u64) as usize].min(count - 1))
        };
        let offset = index as usize * (self.size * self.size * 4) as usize;
        &self.pixels.as_raw()[offset..offset + (self.size * self.size * 4) as usize]
    }
    pub fn size(&self) -> u32 {
        self.size
    }
    /// This animation for a terrain atlas enlarged `factor` times; the items' sheet is
    /// another, and keeps its size.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn enlarged(&self, factor: u32) -> Self {
        if self.items {
            return self.clone();
        }
        let pixels = image::imageops::resize(
            &*self.pixels,
            self.pixels.width() * factor,
            self.pixels.height() * factor,
            image::imageops::FilterType::Nearest,
        );
        Self {
            pixels: std::sync::Arc::new(pixels),
            size: self.size * factor,
            ..self.clone()
        }
    }
}

pub fn load_pack<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    terrain_size: u32,
    item_size: u32,
) -> anyhow::Result<Vec<PackAnimation>> {
    use anyhow::{Context, ensure};
    use std::io::Read;
    // Explicit tile animations take precedence over named fluid/fire animations.
    let mut specs: Vec<(String, Vec<u32>, bool)> = [
        ("water_still", vec![205]),
        ("water_flowing", vec![206, 207, 222, 223]),
        ("lava_still", vec![237]),
        ("lava_flowing", vec![238, 239, 254, 255]),
        ("fire_n_s", vec![31]),
        ("fire_e_w", vec![47]),
        ("portal", vec![14]),
    ]
    .into_iter()
    .map(|(name, tiles)| (format!("custom_{name}.png"), tiles, false))
    .collect();
    for items in [false, true] {
        for tile in 0..256 {
            specs.push((
                format!(
                    "custom_{}_{tile}.png",
                    if items { "item" } else { "terrain" }
                ),
                vec![tile],
                items,
            ));
        }
    }
    let mut animations = Vec::new();
    for (name, tiles, items) in specs {
        let path = [format!("anim/{name}"), name]
            .into_iter()
            .find(|name| archive.index_for_name(name).is_some());
        let Some(path) = path else {
            continue;
        };
        let mut entry = archive.by_name(&path)?;
        // Bound decoded memory too; strips can be taller than the GPU's 2D limit
        // because only individual square frames are uploaded.
        ensure!(
            entry.size() <= 64 * 1024 * 1024,
            "Animation is too large: {path}"
        );
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        let pixels = image::load_from_memory(&bytes)
            .with_context(|| format!("Invalid animation {path}"))?
            .to_rgba8();
        let (width, height) = pixels.dimensions();
        ensure!(
            width > 0
                && width <= 4096
                && height >= width
                && height % width == 0
                && height / width <= 1024,
            "Expected square frames stacked vertically: {path} ({width}x{height})"
        );
        let size = if items { item_size } else { terrain_size };
        let pixels = image::imageops::resize(
            &pixels,
            size,
            size * (height / width),
            image::imageops::FilterType::Nearest,
        );
        animations.push(PackAnimation {
            tiles,
            items,
            pixels: std::sync::Arc::new(pixels),
            size,
            order: Vec::new(),
            time: 1,
            own: false,
        });
    }
    Ok(animations)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pack_tests;
