//! TextureCompassFX / TextureWatchFX. One shared item atlas drives every view.
use glam::{DVec3, IVec3};
use image::RgbaImage;
#[derive(Default)]
struct Spring {
    angle: f64,
    velocity: f64,
}
impl Spring {
    fn tick(&mut self, target: f64) {
        let delta = (target - self.angle + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        self.velocity = (self.velocity + delta.clamp(-1., 1.) * 0.1) * 0.8;
        self.angle += self.velocity;
    }
}
/// TextureWatchFX's mask: the magenta of the clock's face, where the dial is drawn, as bright
/// as the magenta is.
fn face(pixel: &image::Rgba<u8>) -> bool {
    let [r, g, b, _] = pixel.0;
    r == b && g == 0 && b > 0
}

/// A pack's clock with no face of its own is given the default clock's.
///
/// Beta draws the clock from its jar's own sprite whatever the pack, so the face is always
/// there. Here the pack's sprite is used, and packs made for an HD patcher (Faithful among
/// them) leave the face clear instead of magenta: with nowhere to draw the dial, the clock
/// was an empty ring. Where such a clock is clear and the default clock has its face, here
/// or a texel beside (an HD ring's inner edge is finer than the default's), the face is put
/// in, as bright as the default's. A clock that draws its own face, or paints over it, is
/// left as its pack made it.
fn give_face(clock: &mut RgbaImage, default: &RgbaImage) {
    if clock.pixels().any(face) || !default.pixels().any(face) {
        return;
    }
    let (width, height) = clock.dimensions();
    let (default_width, default_height) = default.dimensions();
    // How bright the face is at each clear pixel that could be part of it.
    let shades: Vec<Option<u8>> = clock
        .enumerate_pixels()
        .map(|(x, y, pixel)| {
            // Clear is what the shader would not draw anyway.
            if pixel[3] >= 26 {
                return None;
            }
            let (cx, cy) = (
                (x * default_width / width) as i32,
                (y * default_height / height) as i32,
            );
            let at = |dx: i32, dy: i32| {
                let (nx, ny) = (cx + dx, cy + dy);
                (nx >= 0 && ny >= 0 && nx < default_width as i32 && ny < default_height as i32)
                    .then(|| default.get_pixel(nx as u32, ny as u32))
                    .filter(|p| face(p))
                    .map(|p| p[0])
            };
            at(0, 0).or_else(|| {
                (-1..=1)
                    .flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)))
                    .find_map(|(dx, dy)| at(dx, dy))
            })
        })
        .collect();
    // The face is one enclosed area: the largest of those that touch. A clear pixel or two
    // outside the ring, where its curve is finer than the default's corner, is not it.
    let index = |x: u32, y: u32| (y * width + x) as usize;
    let mut area = vec![0_u32; shades.len()];
    let mut sizes = vec![0_usize];
    for start in 0..shades.len() {
        if shades[start].is_none() || area[start] != 0 {
            continue;
        }
        let id = sizes.len() as u32;
        let mut size = 0;
        let mut open = vec![start];
        area[start] = id;
        while let Some(at) = open.pop() {
            size += 1;
            let (x, y) = (at as u32 % width, at as u32 / width);
            let beside = [
                (x > 0).then(|| index(x - 1, y)),
                (x + 1 < width).then(|| index(x + 1, y)),
                (y > 0).then(|| index(x, y - 1)),
                (y + 1 < height).then(|| index(x, y + 1)),
            ];
            for next in beside.into_iter().flatten() {
                if shades[next].is_some() && area[next] == 0 {
                    area[next] = id;
                    open.push(next);
                }
            }
        }
        sizes.push(size);
    }
    let Some(largest) = (1..sizes.len()).max_by_key(|&id| sizes[id]) else {
        return;
    };
    for (i, pixel) in clock.pixels_mut().enumerate() {
        if let Some(shade) = shades[i].filter(|_| area[i] == largest as u32) {
            *pixel = image::Rgba([shade, 0, shade, 255]);
        }
    }
}

pub struct Instruments {
    compass: Spring,
    clock: Spring,
    /// The selected pack's compass and clock sprites, at its native item resolution.
    base: [RgbaImage; 2],
    /// The selected pack's dial, resampled to one item tile.
    dial: RgbaImage,
    accumulator: f64,
    random: crate::biome::JavaRandom,
}
impl Instruments {
    pub fn new(ui: &crate::assets::UiAssets) -> Self {
        let (base, dial) = Self::sprites(ui);
        Self {
            compass: Default::default(),
            clock: Default::default(),
            base,
            dial,
            accumulator: 0.,
            random: crate::biome::JavaRandom::new(173),
        }
    }
    /// A texture pack change: new sprites, the needles keep their positions.
    pub fn reload(&mut self, ui: &crate::assets::UiAssets) {
        (self.base, self.dial) = Self::sprites(ui);
    }
    /// The side of one frame in texels (16 for vanilla, more for HD packs).
    pub fn tile_size(&self) -> u32 {
        self.base[0].width()
    }
    /// Unlike Beta, which drew from the jar's own sprites whatever the pack, both instruments
    /// use the selected pack's items.png and misc/dial.png, at the pack's item resolution.
    /// The array layer has been upscaled to the largest UI image, so it is brought back to the
    /// native size first: HD needles stay as fine as the pack's own art, no finer.
    fn sprites(ui: &crate::assets::UiAssets) -> ([RgbaImage; 2], RgbaImage) {
        use image::imageops::{FilterType, resize};
        let side = (ui.item_size[0] / 16).max(16);
        let mut base = [54, 70].map(|tile| ui.item_sprite(tile));
        if let Some(default) = &ui.default_clock {
            give_face(&mut base[1], default);
        }
        let dial = resize(&ui.layers[13], side, side, FilterType::Nearest);
        (base, dial)
    }
    pub fn advance(
        &mut self,
        dt: f64,
        feet: DVec3,
        yaw: f32,
        spawn: IVec3,
        time: i64,
        dimension: i8,
    ) -> Option<[(u32, Vec<u8>); 2]> {
        self.accumulator += dt.clamp(0., 0.5);
        if self.accumulator < 0.05 {
            return None;
        }
        while self.accumulator >= 0.05 {
            self.accumulator -= 0.05;
            let target = f64::from(yaw - 90.).to_radians()
                - (f64::from(spawn.z) - feet.z).atan2(f64::from(spawn.x) - feet.x);
            let clock =
                -f64::from(crate::lighting::celestial_angle(time, 0)) * std::f64::consts::TAU;
            // Nor do they know the way or the hour in the End.
            let lost = dimension == -1 || crate::end::is(dimension);
            self.compass.tick(if lost {
                self.random.double() * std::f64::consts::TAU
            } else {
                target
            });
            self.clock.tick(if lost {
                self.random.double() * std::f64::consts::TAU
            } else {
                clock
            });
        }
        let side = self.tile_size();
        // Texels per vanilla texel; packs need not be a multiple of 16 (24x, 48x).
        let scale = f64::from(side) / 16.;
        let mut compass = self.base[0].clone();
        let (sin, cos) = self.compass.angle.sin_cos();
        // TextureCompassFX, with the needle's length, centre and width scaled to the tile:
        // the same number of steps per vanilla texel, so an HD needle stays solid.
        let (cx, cy) = ((8. * scale).floor() + 0.5, (7. * scale).floor() + 0.5);
        let width = ((scale / 2.).round() as u32).max(1);
        let mut plot = |x: f64, y: f64, colour: [u8; 4]| {
            let (x, y) = (x as u32, y as u32);
            for py in y.saturating_sub((width - 1) / 2)..(y + width / 2 + 1).min(side) {
                for px in x.saturating_sub((width - 1) / 2)..(x + width / 2 + 1).min(side) {
                    compass.put_pixel(px, py, image::Rgba(colour));
                }
            }
        };
        let steps = (scale.round() as i32).max(1);
        let stride = scale / f64::from(steps);
        for i in -4 * steps..=4 * steps {
            let i = f64::from(i);
            plot(
                cx + cos * i * 0.3 * stride,
                cy - sin * i * 0.15 * stride,
                [100, 100, 100, 255],
            );
        }
        for i in -8 * steps..=16 * steps {
            let colour = if i >= 0 {
                [255, 20, 20, 255]
            } else {
                [100, 100, 100, 255]
            };
            let i = f64::from(i);
            plot(
                cx + sin * i * 0.3 * stride,
                cy + cos * i * 0.15 * stride,
                colour,
            );
        }
        let mut clock = self.base[1].clone();
        let (sin, cos) = self.clock.angle.sin_cos();
        // TextureWatchFX: the pack's magenta face shows the dial turned to the time of day.
        let last = f64::from(side - 1);
        let size = f64::from(side);
        for (x, y, pixel) in clock.enumerate_pixels_mut() {
            let [r, g, b, _] = pixel.0;
            if r == b && g == 0 && b > 0 {
                let dx = -(f64::from(x) / last - 0.5);
                let dy = f64::from(y) / last - 0.5;
                let u = (((dx * cos + dy * sin + 0.5) * size) as i32).rem_euclid(side as i32);
                let v = (((dy * cos - dx * sin + 0.5) * size) as i32).rem_euclid(side as i32);
                let p = self.dial.get_pixel(u as u32, v as u32);
                *pixel = image::Rgba([
                    ((u16::from(p[0]) * u16::from(r)) / 255) as u8,
                    ((u16::from(p[1]) * u16::from(r)) / 255) as u8,
                    ((u16::from(p[2]) * u16::from(r)) / 255) as u8,
                    p[3],
                ]);
            }
        }
        Some([(54, compass.into_raw()), (70, clock.into_raw())])
    }
}

#[cfg(test)]
mod tests;
