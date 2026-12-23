//! The enchantment table's screen (GuiEnchantment of Release 1.0): its window, the book that
//! leafs as things are put in, and the three offers, written in the galactic alphabet. The
//! slots are the HUD's to draw, as every container's are.
use crate::{
    assets::{ALTERNATE_LAYER, ENCHANT_LAYER},
    biome::JavaRandom,
    enchanting::{self, WINDOW},
    enchanting_table::Pages,
    hud::{Builder, gui_size},
    inventory::{ItemStack, Window},
};
use glam::{Mat4, Vec3};
use web_time::{Duration, Instant};

/// Builder's mode that draws from any UI layer, by the vertex's number.
const ANY_LAYER: f32 = 55.;
const TICK: Duration = Duration::from_millis(50);

/// What the screen keeps from frame to frame.
pub struct Screen {
    pages: Pages,
    item: Option<ItemStack>,
    random: JavaRandom,
    ticked: Option<Instant>,
    /// How wide each letter of the alternate font is, a to z, a pixel of space included.
    widths: [u8; 26],
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            pages: Pages::default(),
            item: None,
            random: JavaRandom::new(41),
            ticked: None,
            widths: [6; 26],
        }
    }
}

impl Screen {
    /// GuiEnchantment.updateScreen, twenty times a second while the table's window is up.
    /// `font` is the alternate font's sheet, measured as the screen opens.
    pub fn advance(&mut self, window: Option<&Window>, font: Option<&image::RgbaImage>) {
        let Some(window) = window.filter(|window| window.kind == WINDOW) else {
            self.ticked = None;
            return;
        };
        let now = Instant::now();
        let Some(mut ticked) = self.ticked else {
            *self = Self {
                random: std::mem::replace(&mut self.random, JavaRandom::new(0)),
                ticked: Some(now),
                widths: font.map_or([6; 26], letter_widths),
                ..Self::default()
            };
            return;
        };
        if now.saturating_duration_since(ticked) > TICK * 10 {
            ticked = now - TICK * 10;
        }
        while now.saturating_duration_since(ticked) >= TICK {
            ticked += TICK;
            self.tick(window);
        }
        self.ticked = Some(ticked);
    }

    fn tick(&mut self, window: &Window) {
        let item = window.slots.first().copied().flatten();
        if item != self.item {
            self.item = item;
            loop {
                self.pages.leaf(&mut self.random);
                if (self.pages.flip.1 - self.pages.target()).abs() > 1. {
                    break;
                }
            }
        }
        self.pages.open.0 = self.pages.open.1;
        let offered = window.progress.iter().any(|&level| level != 0);
        self.pages.open.1 += if offered { 0.2 } else { -0.2 };
        self.pages.open.1 = self.pages.open.1.clamp(0., 1.);
        self.pages.turn();
    }

    /// GuiEnchantment.drawGuiContainerBackgroundLayer with the window's corner at `at`, on a
    /// screen of `size` GUI pixels. `level` is the player's, or `None` where offers are free.
    pub(crate) fn draw(
        &self,
        b: &mut Builder<'_>,
        window: &Window,
        (at, size): ([f32; 2], (f32, f32)),
        level: Option<i32>,
        cursor: [f32; 2],
    ) {
        let [left, top] = at;
        sheet(b, [left, top, 176., 166.], [0., 0.]);
        self.draw_book(b, size);
        let names = enchanting::names(window.names);
        for (row, name) in names.iter().enumerate() {
            let [x, y, w, h] = offer_rect(at, row);
            let cost = window.progress[row];
            if cost == 0 {
                sheet(b, [x, y, w, h], [0., 185.]);
                continue;
            }
            let rgb = |color: u32| [16, 8, 0].map(|bits| (color >> bits & 255) as f32 / 255.);
            let dear = level.is_some_and(|level| level < i32::from(cost));
            let inside = cursor[0] >= x && cursor[1] >= y && cursor[0] < x + w && cursor[1] < y + h;
            let (source, ink, number) = if dear {
                (185., (6_839_882 & 0xFE_FEFE) >> 1, 4_226_832)
            } else if inside {
                (204., 16_777_088, 8_453_920)
            } else {
                (166., 6_839_882, 8_453_920)
            };
            sheet(b, [x, y, w, h], [0., source]);
            self.write(b, name, [x + 2., y + 2.], 104., rgb(ink));
            let cost = cost.to_string();
            let right = x + 2. + 104. - b.width(&cost);
            b.text(&cost, right, y + 9., rgb(number));
        }
    }

    /// FontRenderer.drawSplitString in the alternate font: as many words to a line as fit.
    fn write(&self, b: &mut Builder<'_>, text: &str, at: [f32; 2], wide: f32, ink: [f32; 3]) {
        let letters = |word: &str| -> f32 { word.bytes().map(|c| self.width(c)).sum() };
        let [mut x, mut y] = at;
        for word in text.split(' ') {
            if x > at[0] && x + letters(word) >= at[0] + wide {
                (x, y) = (at[0], y + 8.);
            }
            for c in word.bytes().filter(u8::is_ascii_lowercase) {
                let (u, v) = (f32::from(c % 16) / 16., f32::from(c / 16) / 16.);
                b.quad(
                    [x, y, 8., 8.],
                    [
                        [u, v + 1. / 16.],
                        [u + 1. / 16., v + 1. / 16.],
                        [u + 1. / 16., v],
                        [u, v],
                    ],
                    ANY_LAYER,
                    ALTERNATE_LAYER,
                    ink,
                );
                x += self.width(c);
            }
            x += 4.;
        }
    }

    fn width(&self, letter: u8) -> f32 {
        let at = usize::from(letter.wrapping_sub(b'a'));
        self.widths.get(at).map_or(4., |&width| f32::from(width))
    }

    /// The open book: ModelBook seen as GuiEnchantment sets its camera, in a view 320 by 240
    /// in the middle of the screen. There is no depth here, so its faces go far to near.
    fn draw_book(&self, b: &mut Builder<'_>, (w, h): (f32, f32)) {
        let since = self
            .ticked
            .map_or(0., |at| at.elapsed().as_secs_f32() * 20.);
        let (pages, open) = self.pages.at(since.min(1.));
        let shut = 1. - open;
        let turn = |degrees: f32| degrees.to_radians();
        let frame = Mat4::from_translation(Vec3::new(0., 3.3, -16.))
            * Mat4::from_scale(Vec3::splat(5.))
            * Mat4::from_rotation_z(turn(180.))
            * Mat4::from_rotation_x(turn(20.))
            * Mat4::from_translation(Vec3::new(shut * 0.2, shut * 0.1, shut * 0.25))
            * Mat4::from_rotation_y(turn(-shut * 90. - 90.))
            * Mat4::from_rotation_x(turn(180.));
        // glViewport's whole numbers, then gluPerspective(90, 4 / 3) moved by -0.34 and 0.23.
        let (x0, y0) = (((w - 320.) / 2.).trunc(), ((h - 240.) / 2.).trunc());
        let seen = |p: Vec3| {
            let across = p.x / -p.z / (4. / 3.) - 0.34;
            let up = p.y / -p.z + 0.23;
            [x0 + (across + 1.) * 160., h - y0 - (up + 1.) * 120.]
        };
        let mut faces = Vec::new();
        crate::enchanting_table::model(0., pages, open, frame, |corners, uv, tile| {
            let points = corners.map(seen);
            let side = |i: usize, axis: usize| points[i][axis] - points[0][axis];
            // Down the screen is down here, so what faces the viewer turns the other way.
            if side(1, 0) * side(2, 1) - side(1, 1) * side(2, 0) >= 0. {
                return;
            }
            let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
            let light = crate::lighting::model_light(normal.normalize_or_zero());
            let depth = corners.iter().map(|corner| corner.z).sum::<f32>();
            faces.push((depth, points, uv, tile, light));
        });
        faces.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, points, uv, tile, light) in faces {
            let start = b.mesh.vertices.len();
            b.quad([0.; 4], uv, 3., tile, [light; 3]);
            for (vertex, [x, y]) in b.mesh.vertices[start..].iter_mut().zip(points) {
                vertex.position = [x * b.scale, y * b.scale, 0.];
            }
        }
    }
}

/// A part of `gui/enchant.png` as large as it is drawn.
fn sheet(b: &mut Builder<'_>, rect: [f32; 4], [u, v]: [f32; 2]) {
    let [u0, v0, u1, v1] = [u, v, u + rect[2], v + rect[3]].map(|at| at / 256.);
    let uv = [[u0, v1], [u1, v1], [u1, v0], [u0, v0]];
    b.quad(rect, uv, ANY_LAYER, ENCHANT_LAYER, [1.; 3]);
}

/// FontRenderer's widths for a to z: to the last column with anything in it, and one more.
fn letter_widths(font: &image::RgbaImage) -> [u8; 26] {
    let scale = font.width() / 128;
    if scale == 0 || font.height() < font.width() {
        return [6; 26];
    }
    std::array::from_fn(|letter| {
        let code = u32::from(b'a') + letter as u32;
        let (x, y) = (code % 16 * 8, code / 16 * 8);
        let ink = |column: u32| {
            (0..8).any(|row| {
                let pixel = font.get_pixel((x + column) * scale, (y + row) * scale).0;
                pixel[2] > 0 && pixel[3] > 25
            })
        };
        (0..8)
            .rev()
            .find(|&column| ink(column))
            .map_or(4, |column| column as u8 + 2)
    })
}

fn offer_rect([left, top]: [f32; 2], row: usize) -> [f32; 4] {
    [left + 60., top + 14. + 19. * row as f32, 108., 19.]
}

fn corner((w, h): (f32, f32)) -> [f32; 2] {
    [((w - 176.) / 2.).floor(), ((h - 166.) / 2.).floor()]
}

/// The middle of each offer, for a controller's d-pad.
pub fn offer_centers(window: &Window, size: (f32, f32)) -> Vec<[f32; 2]> {
    if window.kind != WINDOW {
        return Vec::new();
    }
    (0..3)
        .map(|row| {
            let [x, y, w, h] = offer_rect(corner(size), row);
            [x + w / 2., y + (h / 2.).floor()]
        })
        .collect()
}

/// GuiEnchantment.mouseClicked: the offer under the pointer, if there is one to take.
pub fn offer_at(window: &Window, cursor: [f32; 2], size: (u32, u32)) -> Option<usize> {
    let (scale, logical) = gui_size(size);
    let [px, py] = cursor.map(|v| (v / scale).floor());
    (0..3).find(|&row| {
        let [x, y, w, h] = offer_rect(corner(logical), row);
        enchanting::offered(window, row) && px >= x && py >= y && px < x + w && py < y + h
    })
}
