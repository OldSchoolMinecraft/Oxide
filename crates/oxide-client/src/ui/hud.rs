//! Beta HUD in integer-scaled GUI pixels. There is no hunger/XP bar in Beta; a singleplayer
//! world whose rules have hunger shows Beta 1.8's food bar.
use crate::{
    inventory::{BREWING, Inventory, ItemStack},
    mesh::{self, Mesh, Vertex},
};

/// The enchantment table's window.
const TABLE: u8 = crate::enchanting::WINDOW;

/// A letter of the Unicode private use area that text draws as [`OMEGA`], white as an Oxide
/// player's nameplate has it whatever colour the text is: the mark before an Oxide player's name
/// in chat and in the tab list. It is Oxide's own and no font's, so nothing else draws it.
pub const OXIDE_MARK: char = '\u{e000}';

/// How far [`OXIDE_MARK`] moves the text on: the omega's seven pixels and one, as a letter of
/// Beta's font does.
const MARK_WIDTH: f32 = 8.;

/// A capital omega as Beta's default font draws it, in rectangles of whole pixels
/// (x, y, width, height). It is drawn so and not from the font: Beta's character list has
/// no omega, and a texture pack's font may leave the place empty.
pub const OMEGA: [[f32; 4]; 9] = [
    [2., 0., 3., 1.],
    [1., 1., 2., 1.],
    [4., 1., 2., 1.],
    [0., 2., 2., 2.],
    [5., 2., 2., 2.],
    [1., 4., 2., 2.],
    [4., 4., 2., 2.],
    [0., 6., 3., 1.],
    [4., 6., 3., 1.],
];

// FontRenderer's 32 display-list colours. The gold adjustment applies only to
// list 6, not its shadow list 22; shadows divide integer channels by four.
pub fn font_glyph(c: char) -> Option<u8> {
    static GLYPHS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    let glyphs = GLYPHS.get_or_init(|| {
        let characters = include_str!("../../../../data/vanilla-font-characters.txt");
        let mut table = vec![256; characters.chars().map(|c| c as usize).max().unwrap_or(0) + 1];
        for (i, c) in characters.chars().enumerate() {
            if table[c as usize] == 256 {
                table[c as usize] = (i + 32) as u16;
            }
        }
        table
    });
    glyphs
        .get(c as usize)
        .copied()
        .filter(|&g| g < 256)
        .map(|g| g as u8)
}
/// FontRenderer's unicodeFlag: in a language written in the Unicode font, every character
/// that font has is drawn in it, so a line is all of one hand. A space stays Beta's.
fn unicode_first(c: char) -> Option<crate::lang::Glyph> {
    (c != ' ' && crate::lang::unicode())
        .then(|| crate::lang::glyph(c))
        .flatten()
}
/// Tessellator.setNormal: (byte)(x * 128), (byte)(y * 127), (byte)(z * 127),
/// sign-extended and ORed into one word that GL reads back as three bytes.
/// x = +1 wraps to -128, so Beta lights the +X face as if it faced -X.
fn tessellator_normal(normal: glam::Vec3) -> glam::Vec3 {
    let byte = |value: f32, scale: f32| (value * scale) as i32 as i8 as i32 as u32;
    let word = byte(normal.x, 128.) | byte(normal.y, 127.) << 8 | byte(normal.z, 127.) << 16;
    let component = |i: u32| (f32::from((word >> (8 * i)) as u8 as i8) / 127.).max(-1.);
    glam::Vec3::new(component(0), component(1), component(2))
}

/// GuiIngame/GuiContainer turn RenderHelper.enableStandardItemLighting 120° about X:
/// 0.4 ambient plus 0.6 per light, on the icon's eye-space normal.
fn gui_light(normal: glam::Vec3) -> f32 {
    let turn = glam::Mat3::from_rotation_x(120_f32.to_radians());
    let lights = [
        glam::Vec3::new(0.2, 1., -0.7),
        glam::Vec3::new(-0.2, 1., 0.7),
    ];
    let normal = normal.normalize();
    let diffuse: f32 = lights
        .iter()
        .map(|&l| normal.dot(turn * l.normalize()).max(0.) * 0.6)
        .sum();
    (0.4 + diffuse).min(1.)
}

pub(crate) fn formatting_color(code: u8, shadow: bool) -> [f32; 3] {
    let bright = ((code >> 3) & 1) * 85;
    let mut rgb = [
        ((code >> 2) & 1) * 170 + bright,
        ((code >> 1) & 1) * 170 + bright,
        (code & 1) * 170 + bright,
    ];
    if code == 6 && !shadow {
        rgb[0] += 85;
    }
    if shadow {
        rgb = rgb.map(|v| v / 4);
    }
    rgb.map(|v| f32::from(v) / 255.)
}

// Numeric sprite indices read from the local Beta item registry (gm.class).
const ITEM_TILES: [u8; 104] = [
    82, 98, 114, 5, 10, 21, 37, 7, 55, 23, 39, 66, 64, 80, 96, 112, 65, 81, 97, 113, 67, 83, 99,
    115, 53, 71, 72, 68, 84, 100, 116, 8, 24, 40, 128, 129, 130, 131, 132, 9, 25, 41, 0, 16, 32,
    48, 1, 17, 33, 49, 2, 18, 34, 50, 3, 19, 35, 51, 4, 20, 36, 52, 6, 87, 88, 26, 11, 42, 43, 74,
    75, 76, 135, 104, 44, 56, 14, 136, 103, 77, 22, 57, 27, 58, 59, 30, 151, 167, 12, 54, 69, 70,
    73, 89, 90, 78, 28, 13, 29, 45, 86, 92, 60, 93,
];

/// GuiInventory draws its player with the depth test and back faces culled; the HUD has no
/// depth buffer, so this drops the faces turned away and draws box by box, far to near, an
/// inner layer before the one around it. Boxes are the builders' runs of six faces; the flat
/// held item is one piece, strips first and its face last. Fire (mode 11) goes over it all.
fn far_to_near(doll: &Mesh) -> Vec<u32> {
    let quads = doll.indices.as_chunks::<6>().0;
    let point = |i: u32| glam::Vec3::from_array(doll.vertices[i as usize].position);
    let middle = |q: &[u32; 6]| q.iter().map(|&i| point(i)).sum::<glam::Vec3>() / 6.;
    let normal = |q: &[u32; 6]| (point(q[1]) - point(q[0])).cross(point(q[2]) - point(q[0]));
    let mode = |q: &[u32; 6]| doll.vertices[q[0] as usize].mode % crate::enchanting_table::GLINT;
    let flat = |q: &[u32; 6]| matches!(mode(q), 16. | 17.);
    let mut boxes = 0;
    let group: Vec<usize> = quads
        .iter()
        .map(|q| {
            if flat(q) {
                0
            } else {
                boxes += 1;
                (boxes - 1) / 6 + 1
            }
        })
        .collect();
    let mut sums = vec![(glam::Vec3::ZERO, 0., 0_u32); boxes.div_ceil(6) + 1];
    for (q, &g) in quads.iter().zip(&group) {
        sums[g].0 += middle(q);
        sums[g].1 += normal(q).length();
        sums[g].2 += 1;
    }
    let largest = quads
        .iter()
        .filter(|q| flat(q))
        .map(|q| normal(q).length())
        .fold(0., f32::max);
    let mut keyed: Vec<_> = quads
        .iter()
        .zip(group)
        .filter(|(q, _)| mode(q) == 11. || normal(q).z > 0.)
        .map(|(q, g)| {
            let (sum, size, count) = sums[g];
            // Layers and armour share their box's centre: even, so the smaller goes first.
            let depth = if mode(q) == 11. {
                f32::MAX
            } else {
                (sum.z / count as f32 * 1024.).round()
            };
            let inner = if flat(q) && normal(q).length() > largest / 2. {
                f32::MAX
            } else {
                middle(q).z
            };
            ((depth, size, g, inner), q)
        })
        .collect();
    keyed.sort_by(|(a, _), (b, _)| {
        a.0.total_cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.total_cmp(&b.3))
    });
    keyed.into_iter().flat_map(|(_, q)| *q).collect()
}

/// GuiIngame of Release 1.0, seeded each tick with updateCounter * 312871: how far down each
/// heart is with two hearts or less left, then each piece of food (1 is its place) with no
/// saturation left, which shakes the oftener the emptier the stomach is.
fn shakes(ticks: i32, health: i16, (level, saturation): (i32, f32)) -> ([u32; 10], [u32; 10]) {
    let mut random = crate::biome::JavaRandom::new(i64::from(ticks.wrapping_mul(312871)));
    let hearts = std::array::from_fn(|_| if health <= 4 { random.int(2) as u32 } else { 0 });
    let hungry = saturation <= 0. && ticks % (level.max(0) * 3 + 1) == 0;
    let food = std::array::from_fn(|_| if hungry { random.int(3) as u32 } else { 1 });
    (hearts, food)
}

pub fn item_tile(stack: ItemStack) -> Option<u32> {
    match stack.id {
        351 => Some(
            78 + u32::from(stack.damage.min(15) % 8) * 16 + u32::from(stack.damage.min(15) / 8),
        ),
        256..=359 => Some(u32::from(ITEM_TILES[usize::from(stack.id - 256)])),
        2256..=2257 => Some(u32::from(stack.id - 2256 + 240)),
        // An item a mod added, by the tile of the sheet its picture was put in.
        id if id >= 256 => crate::content::item(id)
            .filter(|item| !item.atlas)
            .map(|item| u32::from(item.icon(stack.damage))),
        _ => None,
    }
}

/// The terrain atlas's tile an item a mod added is drawn with, where its icon is one.
pub fn terrain_item_tile(stack: ItemStack) -> Option<u32> {
    if stack.id < 256 {
        return None;
    }
    if stack.id == crate::late::POTION && crate::late::known() {
        return Some(u32::from(crate::potions::icon(stack.damage)));
    }
    crate::content::item(stack.id)
        .filter(|item| item.atlas)
        .map(|item| u32::from(item.icon(stack.damage)))
}

/// A flat item's picture: its tile, and whether that is of the terrain atlas (a block's
/// item, or a mod's item drawn from it) rather than of the sheet of items.
pub fn item_picture(stack: ItemStack) -> Option<(u32, bool)> {
    if stack.id < 256 {
        let id = stack.id as u8;
        crate::registry::block(id)?;
        let tile = mesh::material(id, stack.damage as u8, &mesh::FACES[5]).0;
        return Some((u32::from(tile), true));
    }
    if let Some(tile) = terrain_item_tile(stack) {
        return Some((tile, true));
    }
    item_tile(stack).map(|tile| (tile, false))
}

#[derive(Default)]
pub struct Hud {
    pub on_fire: bool,
    pub health: i16,
    pub cursor: [f32; 2],
    pub look: Option<crate::player_appearance::Look>,
    pub third_person: bool,
    /// The first-person hand is not drawn: the player sees their own body there (sitting).
    pub hand_hidden: bool,
    pub sleeping: bool,
    /// EntityPlayer.sleepTimer, which darkens the screen.
    pub sleep_timer: i32,
    pub air: Option<i16>,
    /// FoodStats' level and saturation, in a singleplayer world with hunger: the food bar
    /// is drawn. `food_icons` says the pack's icons.png has Beta 1.8's food icons.
    pub food: Option<(i32, f32)>,
    pub food_icons: bool,
    /// The potion effects on the player, in singleplayer: they colour the hearts and the
    /// food, and are listed beside the inventory.
    pub effects: crate::gameplay::effects::Effects,
    /// The ender dragon's health, of 1, while there is one in sight; `boss_icons` says that
    /// the pack's icons.png has Release 1.0's bar for it.
    pub boss: Option<f32>,
    pub boss_icons: bool,
    /// The player's level and how far to the next, in a singleplayer world with experience.
    /// `experience_bar` says the icons.png in use has Beta 1.8's bar.
    pub experience: Option<(i32, f32)>,
    pub experience_bar: bool,
    /// The book of the enchantment table's screen.
    pub enchanting: crate::enchanting_screen::Screen,
    pub show_debug: bool,
    pub flight_speed: Option<u16>,
    /// The tab list, while List Players is held on a server.
    pub player_list: Option<TabList>,
    /// The singleplayer world is in Creative mode.
    pub creative: bool,
    pub debug: crate::debug_overlay::DebugOverlay,
    /// Voice chat's lines (who is talking, and this player's microphone) and the corner they
    /// are drawn in: 1 top left, 2 top right (`Settings::voice_indicator`).
    pub voice: Vec<VoiceLine>,
    pub voice_corner: u8,
    /// How far into a portal the player is, this frame.
    pub portal: f32,
    /// Fancy graphics, which draw the vignette.
    pub fancy: bool,
    /// One less the brightness where the player stands, which the vignette eases toward.
    pub darkness: f32,
    /// GuiIngame.prevVignetteBrightness.
    vignette: f32,
    /// GuiIngame.recordPlaying and the ticks it still shows for.
    record: (String, f32),
    previous_health: i16,
    flash: f32,
    time: f32,
}

/// A line of voice chat's indicator: a speaker drawn before it when `speaking`.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceLine {
    pub text: String,
    pub color: [f32; 3],
    pub speaking: bool,
}

impl Hud {
    pub fn new(health: i16) -> Self {
        Self {
            health,
            previous_health: health,
            ..Self::default()
        }
    }
    /// GuiIngame.setRecordPlayingMessage, as RenderGlobal.playRecord words it.
    pub fn now_playing(&mut self, record: &str) {
        self.record = (format!("Now playing: C418 - {record}"), 60.);
    }
    pub fn advance(&mut self, seconds: f32, health: i16) {
        self.time += seconds;
        self.record.1 = (self.record.1 - seconds * 20.).max(0.);
        // GuiIngame.renderVignette moves a hundredth of the way each frame; this is that at
        // sixty frames a second.
        let target = self.darkness.clamp(0., 1.);
        self.vignette += (target - self.vignette) * (1. - 0.99_f32.powf(seconds * 60.));
        self.flash = (self.flash - seconds).max(0.);
        if health != self.health {
            self.previous_health = self.health;
            if health < self.health {
                self.flash = 1.;
            }
            self.health = health;
        }
    }

    /// EntityRenderer.rendererUpdateCount plus the partial tick, near enough.
    pub fn ticks(&self) -> f32 {
        self.time * 20.
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn build(
        &self,
        inventory: &Inventory,
        size: (u32, u32),
        glyph_widths: &[u8; 256],
        player: Option<&crate::entities::Entity>,
    ) -> (Mesh, Mesh) {
        let (mut hud, crosshair, window) = self.build_layers(inventory, size, glyph_widths, player);
        hud.append(window);
        (hud, crosshair)
    }

    /// GuiInventory's player (func_110423_a in release 1.6.4): standing with its feet at
    /// `feet`, `size` GUI pixels to a block, looking at the pointer from the height `eyes`.
    /// The Creative inventory stands a smaller one on its own tab.
    pub fn doll(
        &self,
        inventory: &Inventory,
        player: Option<&crate::entities::Entity>,
        feet: [f32; 2],
        eyes: f32,
        size: f32,
        scale: f32,
    ) -> Mesh {
        let pose = crate::entity_mesh::PortraitPose::from_cursor(
            feet[0] - (self.cursor[0] / scale).floor(),
            eyes - (self.cursor[1] / scale).floor(),
        );
        let mut doll = crate::entity_mesh::portrait_with_fire(
            inventory,
            self.look,
            pose,
            self.on_fire,
            player,
        );
        doll.indices = far_to_near(&doll);
        for v in &mut doll.vertices {
            let p = glam::Vec3::from_array(v.position);
            v.position = [
                (feet[0] + p.x * size) * scale,
                (feet[1] - p.y * size) * scale,
                p.z,
            ];
        }
        doll
    }

    /// Vanilla draws GuiIngame (including chat) before the current GuiScreen.
    /// `player` is the local player's entity, which the inventory draws.
    pub fn build_layers(
        &self,
        inventory: &Inventory,
        size: (u32, u32),
        glyph_widths: &[u8; 256],
        player: Option<&crate::entities::Entity>,
    ) -> (Mesh, Mesh, Mesh) {
        // The containers' titles are drawn in the chosen language.
        let _translating = crate::lang::translating();
        let scale = gui_size(size).0 as u32;
        let (w, h) = (
            (size.0 as f32 / scale as f32).ceil(),
            (size.1 as f32 / scale as f32).ceil(),
        );
        let (left, bottom) = ((w / 2.).floor() - 91., h - 22.);
        let mut b = Builder {
            mesh: Mesh::default(),
            scale: scale as f32,
            glyph_widths,
        };
        // GuiIngame.renderVignette: the screen's edges darken where the player stands in the dark.
        if self.fancy {
            b.sprite([0., 0., w, h], [0., 0., 256., 256.], 49.);
            let start = b.mesh.vertices.len() - 4;
            for vertex in &mut b.mesh.vertices[start..] {
                vertex.shade = self.vignette;
            }
        }
        // GuiIngame.renderPumpkinBlur: looking out of a pumpkin worn as a helmet.
        if !self.third_person
            && inventory.slots[5].is_some_and(|s| s.id == u16::from(crate::block::PUMPKIN))
        {
            b.sprite([0., 0., w, h], [0., 0., 256., 256.], 50.);
        }
        // GuiIngame.renderPortalOverlay: the portal's texture over the screen, fading in.
        if self.portal > 0. {
            let mut alpha = self.portal;
            if alpha < 1. {
                alpha *= alpha;
                alpha *= alpha;
                alpha = alpha * 0.8 + 0.2;
            }
            b.quad(
                [0., 0., w, h],
                [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                36.,
                u32::from(
                    crate::registry::block(crate::block::PORTAL)
                        .unwrap()
                        .textures[0][2]
                        .unsigned_abs(),
                ),
                [1.; 3],
            );
            let start = b.mesh.vertices.len() - 4;
            for vertex in &mut b.mesh.vertices[start..] {
                vertex.shade = alpha;
            }
        }
        b.sprite([left, bottom, 182., 22.], [0., 0., 182., 22.], 4.);
        b.sprite(
            [
                left - 1. + f32::from(inventory.selected) * 20.,
                h - 23.,
                24.,
                22.,
            ],
            [0., 22., 24., 22.],
            4.,
        );
        if let Some(health) = self.boss {
            crate::boss_bar::draw(&mut b, w, health, self.boss_icons);
        }
        let blink = self.flash > 0.5 && ((self.flash * 20.) as u32 / 3) % 2 == 1;
        // Release 1.6.4's PlayerControllerMP.shouldDrawHUD: Creative has no health, air or
        // armour to show.
        let bars = !self.creative;
        use crate::gameplay::effects::Effect;
        // GuiIngame.renderGameOverlay of Release 1.0: the poisoned have green hearts, 36
        // along on the sheet, and a wave runs along the hearts of who regenerates.
        let on = |effect| self.effects.has(effect);
        let sick = if on(Effect::Poison) { 36. } else { 0. };
        let wave = on(Effect::Regeneration).then(|| (self.time * 20.) as u32 % 25);
        let shaking = self.food.filter(|_| bars).map(|food| {
            let ticks = (self.time * 20.) as i32;
            shakes(ticks, self.health, food)
        });
        // Beta 1.8's GuiIngame: with an experience bar over the hotbar the rows above it stand
        // seven pixels higher.
        let experience = self.experience.filter(|_| bars);
        let row = h - if experience.is_some() { 39. } else { 32. };
        let upper = row - if experience.is_some() { 10. } else { 9. };
        if let Some((_, progress)) = experience {
            draw_experience_bar(&mut b, [left, h - 29.], progress, self.experience_bar);
        }
        for heart in (0..10).filter(|_| bars) {
            let jitter = if let Some((hearts, _)) = &shaking {
                hearts[heart as usize]
            } else if self.health <= 4 {
                (((self.time * 20.) as u32)
                    .wrapping_mul(312871)
                    .wrapping_add(heart * 17)
                    >> (heart % 8))
                    & 1
            } else {
                0
            };
            let raised = if wave == Some(heart) { 2. } else { 0. };
            let pos = [left + heart as f32 * 8., row + jitter as f32 - raised, 9., 9.];
            b.sprite(pos, [if blink { 25. } else { 16. }, 0., 9., 9.], 5.);
            let threshold = (heart * 2 + 1) as i16;
            if blink && self.previous_health >= threshold {
                b.sprite(
                    pos,
                    [
                        sick + if self.previous_health == threshold {
                            79.
                        } else {
                            70.
                        },
                        0.,
                        9.,
                        9.,
                    ],
                    5.,
                );
            }
            if self.health >= threshold {
                let full = if self.health == threshold { 61. } else { 52. };
                b.sprite(pos, [sick + full, 0., 9., 9.], 5.);
            }
        }
        let armor = if bars { inventory.armor() } else { 0 };
        // Beta 1.8's GuiIngame: with a food bar on the right of the hearts' row, the air is
        // above it and the armour above the hearts, each filling from its own side.
        let food = self.food.filter(|_| bars);
        if let Some(air) = self.air.filter(|_| bars) {
            let full = ((f32::from(air) - 2.) * 10. / 300.).ceil().max(0.) as u32;
            let total = (f32::from(air) * 10. / 300.).ceil().max(0.) as u32;
            for i in 0..total.min(10) {
                let x = if food.is_some() {
                    left + 182. - i as f32 * 8. - 9.
                } else {
                    left + i as f32 * 8.
                };
                b.sprite(
                    [x, upper, 9., 9.],
                    [if i < full { 16. } else { 25. }, 18., 9., 9.],
                    5.,
                );
            }
        }
        if armor > 0 {
            for i in 0..10 {
                let threshold = i * 2 + 1;
                let at = if food.is_some() {
                    [left + i as f32 * 8., upper, 9., 9.]
                } else {
                    [left + 182. - i as f32 * 8. - 9., row, 9., 9.]
                };
                b.sprite(
                    at,
                    [
                        if armor > threshold {
                            34.
                        } else if armor == threshold {
                            25.
                        } else {
                            16.
                        },
                        9.,
                        9.,
                        9.,
                    ],
                    5.,
                );
            }
        }
        if let (Some((level, _)), Some((_, shake))) = (food, &shaking) {
            // Hunger's own food icons: the outline 13 pictures along, the rest 36 pixels.
            let rotten = on(Effect::Hunger);
            let (outline, along) = if rotten { (133., 36.) } else { (16., 0.) };
            for i in 0..10_u32 {
                let shake = shake[i as usize];
                let x = left + 182. - i as f32 * 8. - 9.;
                let y = row + shake as f32 - 1.;
                let threshold = (i * 2 + 1) as i32;
                if self.food_icons {
                    // icons.png of Beta 1.8: the outline at 16, 27, full at 52 and half at 61.
                    b.sprite([x, y, 9., 9.], [outline, 27., 9., 9.], 5.);
                    if level > threshold {
                        b.sprite([x, y, 9., 9.], [along + 52., 27., 9., 9.], 5.);
                    } else if level == threshold {
                        b.sprite([x, y, 9., 9.], [along + 61., 27., 9., 9.], 5.);
                    }
                } else {
                    // A sheet of Beta 1.7.3 has no food icons: plain pips, filling from the
                    // right as the icons do.
                    b.solid([x + 1., y + 1., 7., 7.], [0.; 3]);
                    b.solid([x + 2., y + 2., 5., 5.], [0.25, 0.16, 0.08]);
                    let fill = if rotten {
                        [0.42, 0.5, 0.2]
                    } else {
                        [0.78, 0.5, 0.2]
                    };
                    if level > threshold {
                        b.solid([x + 2., y + 2., 5., 5.], fill);
                    } else if level == threshold {
                        b.solid([x + 4., y + 2., 3., 5.], fill);
                    }
                }
            }
        }
        for (slot, stack) in inventory.hotbar().iter().enumerate() {
            let Some(stack) = stack else {
                continue;
            };
            let x = left + 3. + slot as f32 * 20.;
            let y = h - 19.;
            let start = b.mesh.vertices.len();
            b.item(*stack, x, y);
            let remaining = inventory.pickup_remaining(slot, web_time::Instant::now());
            if remaining > 0. {
                let [sx, sy] = crate::visual_effects::hotbar_scale(remaining);
                let pivot = [(x + 8.) * b.scale, (y + 12.) * b.scale];
                for vertex in &mut b.mesh.vertices[start..] {
                    vertex.position[0] = pivot[0] + (vertex.position[0] - pivot[0]) * sx;
                    vertex.position[1] = pivot[1] + (vertex.position[1] - pivot[1]) * sy;
                }
            }
            b.slot_overlay(*stack, x, y, inventory.max_damage(stack.id));
        }
        if let Some((level, _)) = experience.filter(|&(level, _)| level > 0) {
            let text = level.to_string();
            let x = ((w - b.width(&text)) / 2.).floor();
            for [dx, dy] in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
                b.text_plain(&text, x + dx, h - 35. + dy, [0.; 3]);
            }
            b.text_plain(&text, x, h - 35., [128. / 255., 1., 32. / 255.]);
        }
        // GuiIngame: the screen darkens over five seconds asleep and lightens in half a
        // second after waking.
        if self.sleep_timer > 0 {
            let timer = self.sleep_timer as f32;
            let mut fade = timer / 100.;
            if fade > 1. {
                fade = 1. - (timer - 100.) / 10.;
            }
            let alpha = (220. * fade) as i32 as f32 / 255.;
            b.alpha([0., 0., w, h], [16. / 255., 16. / 255., 32. / 255.], alpha);
        }
        let mut cross = Builder {
            mesh: Mesh::default(),
            scale: scale as f32,
            glyph_widths,
        };
        cross.sprite(
            [(w / 2.).floor() - 7., (h / 2.).floor() - 7., 16., 16.],
            [0., 0., 16., 16.],
            5.,
        );
        if let Some(speed) = self.flight_speed {
            b.text(
                &format!("Flight enabled @ {speed}x speed"),
                2.,
                h - 12.,
                [1., 1., 0.],
            );
        }
        // Voice chat's indicator; the debug screen has the top left to itself.
        if !(self.show_debug && self.voice_corner == 1) {
            draw_voice_lines(&mut b, &self.voice, self.voice_corner, w);
        }
        if self.show_debug {
            self.debug.build(&mut b, size, (w, h));
        }
        if let Some(list) = &self.player_list {
            draw_player_list(&mut b, w, list);
        }
        // GuiIngame.renderGameOverlay: the record's name over the hotbar, fading out over its
        // last second and turning through the colours.
        let alpha = (self.record.1 * 256. / 20.).floor().min(255.);
        if alpha > 0. {
            let width = b.width(&self.record.0);
            let start = b.mesh.vertices.len();
            b.text(
                &self.record.0,
                (w / 2.).floor() - (width / 2.).floor(),
                h - 52.,
                hsb(self.record.1 / 50., 0.7, 0.6),
            );
            for vertex in &mut b.mesh.vertices[start..] {
                vertex.mode = 13.;
                vertex.shade = alpha / 255.;
            }
        }
        let hud = std::mem::take(&mut b.mesh);
        if let Some(window) = &inventory.window {
            let rows = window_rows(window) as f32;
            let left = ((w - 176.) / 2.).floor();
            let top = ((h - window_height(window)) / 2.).floor();
            // GuiScreen.drawDefaultBackground over the world.
            crate::menus::world_background(&mut b, w, h);
            let layer = match window.kind {
                1 => 8,
                2 => 9,
                3 => 10,
                4 => 6,
                _ => 7,
            };
            if window.kind == TABLE {
                // Where nothing is paid with levels, every offer can be had.
                let level = self.experience.filter(|_| !self.creative).map(|own| own.0);
                let cursor = self.cursor.map(|v| (v / scale as f32).floor());
                self.enchanting
                    .draw(&mut b, window, ([left, top], (w, h)), level, cursor);
            } else if window.kind == BREWING {
                for (dest, source) in std::iter::once(([0., 0., 176., 166.], [0.; 2]))
                    .chain(brewing_progress(window.progress[0]))
                {
                    b.layer(
                        [left + dest[0], top + dest[1], dest[2], dest[3]],
                        source,
                        crate::assets::BREWING_LAYER,
                    );
                }
            } else if matches!(window.kind, 1..=4) {
                b.sprite(
                    [left, top, 176., 166.],
                    [0., 0., 176., 166.],
                    20. + layer as f32,
                );
            } else {
                let upper = rows * 18. + 17.;
                b.sprite([left, top, 176., upper], [0., 0., 176., upper], 27.);
                b.sprite([left, top + upper, 176., 96.], [0., 126., 176., 96.], 27.);
            }
            b.text_plain(
                // GuiFurnace and GuiDispenser draw their own names.
                &match window.kind {
                    2 => "Furnace".into(),
                    3 => "Dispenser".into(),
                    _ => window.title.chars().take(27).collect::<String>(),
                },
                left + match window.kind {
                    1 => 28.,
                    BREWING => 56.,
                    2 | 3 => 60.,
                    TABLE => 12.,
                    4 => 86.,
                    _ => 8.,
                },
                top + if window.kind == 4 { 16. } else { 6. },
                [64. / 255.; 3],
            );
            if window.kind == 4 {
                crate::effect_list::draw(&mut b, &self.effects, left, top);
            }
            if window.kind == 2 {
                for (dest, source) in furnace_progress(window.progress) {
                    b.sprite(
                        [left + dest[0], top + dest[1], dest[2], dest[3]],
                        source,
                        29.,
                    );
                }
            }
            if window.kind != 4 {
                b.text_plain(
                    "Inventory",
                    left + 8.,
                    top + if matches!(window.kind, 1..=3 | TABLE | BREWING) {
                        72.
                    } else {
                        rows * 18. + 20.
                    },
                    [64. / 255.; 3],
                );
            }
            if window.kind == 4 {
                b.mesh.append(self.doll(
                    inventory,
                    player,
                    [left + 51., top + 75.],
                    top + 25.,
                    30.,
                    scale as f32,
                ));
            }
            for (slot, stack) in window.slots.iter().enumerate() {
                let [x, y] = slot_position(window, slot, (w, h));

                if let Some(stack) = stack {
                    b.item(*stack, x, y);
                    b.slot_overlay(*stack, x, y, inventory.max_damage(stack.id));
                }
            }
            let hovered = window_slot(window, self.cursor, size);
            if hovered >= 0 {
                let [x, y] = slot_position(window, hovered as usize, (w, h));
                b.alpha([x, y, 16., 16.], [1.; 3], 128. / 255.);
                if inventory.cursor.is_none()
                    && let Some(stack) = window.slots[hovered as usize]
                    && let Some(name) = crate::item_names::name(stack)
                {
                    // GuiContainer.drawScreen's item name, or release 1.6.4's (`tooltip`).
                    let mouse = self.cursor.map(|v| (v / scale as f32).floor() as i32);
                    crate::tooltip::stack(&mut b, stack, name, mouse, [w as i32, h as i32]);
                }
            }
            cross.mesh = Mesh::default();
        }
        (hud, cross.mesh, b.mesh)
    }
}

static GUI_SCALE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub fn set_gui_scale(scale: u8) {
    GUI_SCALE.store(scale, std::sync::atomic::Ordering::Relaxed);
}
pub fn gui_size(size: (u32, u32)) -> (f32, (f32, f32)) {
    let requested = GUI_SCALE.load(std::sync::atomic::Ordering::Relaxed);
    let mut scale = 1;
    while (requested == 0 || scale < u32::from(requested))
        && size.0 / (scale + 1) >= 320
        && size.1 / (scale + 1) >= 240
    {
        scale += 1;
    }
    (
        scale as f32,
        (
            (size.0 as f32 / scale as f32).ceil(),
            (size.1 as f32 / scale as f32).ceil(),
        ),
    )
}
/// java.awt.Color.HSBtoRGB.
fn hsb(hue: f32, saturation: f32, brightness: f32) -> [f32; 3] {
    let h = (hue - hue.floor()) * 6.;
    let f = h - h.floor();
    let p = brightness * (1. - saturation);
    let q = brightness * (1. - saturation * f);
    let t = brightness * (1. - saturation * (1. - f));
    let rgb = match h as i32 {
        0 => [brightness, t, p],
        1 => [q, brightness, p],
        2 => [p, brightness, t],
        3 => [p, q, brightness],
        4 => [t, p, brightness],
        _ => [brightness, p, q],
    };
    rgb.map(|c| (c * 255. + 0.5).floor() / 255.)
}
/// GuiIngame's experience bar, 182 pixels wide, filled as far as `progress`. A sheet with none
/// has a plain one.
fn draw_experience_bar(b: &mut Builder<'_>, [x, y]: [f32; 2], progress: f32, drawn: bool) {
    let filled = (progress * 183.).floor().clamp(0., 182.);
    if drawn {
        b.sprite([x, y, 182., 5.], [0., 64., 182., 5.], 5.);
        if filled > 0. {
            b.sprite([x, y, filled, 5.], [0., 69., filled, 5.], 5.);
        }
    } else {
        b.solid([x, y, 182., 5.], [0.; 3]);
        b.solid([x + 1., y + 1., 180., 3.], [0.16, 0.24, 0.12]);
        b.solid([x + 1., y + 1., (filled - 2.).max(0.), 3.], [0.5, 1., 0.125]);
    }
}
/// GuiContainer.ySize: 166, or GuiChest's 114 and its rows.
fn window_height(window: &crate::inventory::Window) -> f32 {
    if matches!(window.kind, 1..=4 | TABLE | BREWING) {
        166.
    } else {
        window_rows(window) as f32 * 18. + 114.
    }
}
fn window_rows(window: &crate::inventory::Window) -> usize {
    if matches!(window.kind, 1..=4 | TABLE | BREWING) {
        3
    } else {
        window.top_slots.div_ceil(9)
    }
}

/// GuiBrewingStand's arrow and bubbles, with `left` ticks of the brew to go: where each goes on
/// the window, and where it is on gui/alchemy.png.
fn brewing_progress(left: i16) -> impl Iterator<Item = ([f32; 4], [f32; 2])> {
    let (mut arrow, mut bubbles) = (0., 0.);
    if left > 0 {
        let whole = crate::potions::BREWING_TICKS as f32;
        arrow = (28. * (1. - f32::from(left) / whole)).floor();
        bubbles = [29., 24., 20., 16., 11., 6., 0.][usize::from(left as u16) / 2 % 7];
    }
    [
        ([97., 16., 9., arrow], [176., 0.]),
        ([65., 43. - bubbles, 12., bubbles], [185., 29. - bubbles]),
    ]
    .into_iter()
    .filter(|(dest, _)| dest[3] > 0.)
}

fn furnace_progress(progress: [i16; 3]) -> Vec<([f32; 4], [f32; 4])> {
    let [cook, burn, fuel] = progress.map(|v| i32::from(v).max(0));
    let mut result = Vec::with_capacity(2);
    if burn > 0 {
        let height = (burn * 12 / if fuel == 0 { 200 } else { fuel }).clamp(0, 12) as f32;
        result.push((
            [56., 48. - height, 14., height + 2.],
            [176., 12. - height, 14., height + 2.],
        ));
    }
    let width = (cook * 24 / 200).clamp(0, 24) as f32 + 1.;
    result.push(([79., 34., width, 16.], [176., 14., width, 16.]));
    result
}
pub(crate) fn slot_position(
    window: &crate::inventory::Window,
    slot: usize,
    size: (f32, f32),
) -> [f32; 2] {
    let rows = window_rows(window);
    let left = ((size.0 - 176.) / 2.).floor();
    let top = ((size.1 - window_height(window)) / 2.).floor();
    if slot < window.top_slots {
        let (x, y) = match window.kind {
            4 => match slot {
                0 => (144., 36.),
                1..=4 => (
                    88. + ((slot - 1) % 2) as f32 * 18.,
                    26. + ((slot - 1) / 2) as f32 * 18.,
                ),
                _ => (8., 8. + (slot - 5) as f32 * 18.),
            },
            1 => {
                if slot == 0 {
                    (124., 35.)
                } else {
                    (
                        30. + ((slot - 1) % 3) as f32 * 18.,
                        17. + ((slot - 1) / 3) as f32 * 18.,
                    )
                }
            }
            2 => match slot {
                0 => (56., 17.),
                1 => (56., 53.),
                _ => (116., 35.),
            },
            TABLE => (25., 47.),
            // ContainerBrewingStand: the three bottles, then the ingredient.
            BREWING => [(56., 46.), (79., 53.), (102., 46.), (79., 17.)][slot.min(3)],
            3 => (62. + (slot % 3) as f32 * 18., 17. + (slot / 3) as f32 * 18.),
            _ => (8. + (slot % 9) as f32 * 18., 18. + (slot / 9) as f32 * 18.),
        };
        return [left + x, top + y];
    }
    let n = slot - window.top_slots;
    let storage_y = if matches!(window.kind, 1..=4 | TABLE | BREWING) {
        84.
    } else {
        rows as f32 * 18. + 31.
    };
    [
        left + 8. + (n % 9) as f32 * 18.,
        top + storage_y + if n < 27 { (n / 9) as f32 * 18. } else { 58. },
    ]
}

/// The middle of each slot, for a controller's d-pad.
pub fn slot_centers(window: &crate::inventory::Window, size: (f32, f32)) -> Vec<[f32; 2]> {
    (0..window.slots.len())
        .map(|slot| slot_position(window, slot, size).map(|v| v + 8.))
        .chain(crate::enchanting_screen::offer_centers(window, size))
        .collect()
}
pub fn window_slot(window: &crate::inventory::Window, cursor: [f32; 2], size: (u32, u32)) -> i16 {
    let (scale, logical) = gui_size(size);
    let p = [cursor[0] / scale, cursor[1] / scale];
    for i in 0..window.slots.len() {
        let [x, y] = slot_position(window, i, logical);
        if p[0] >= x - 1. && p[0] < x + 17. && p[1] >= y - 1. && p[1] < y + 17. {
            return i as i16;
        }
    }
    let height = window_height(window);
    let left = (logical.0 - 176.) / 2.;
    let top = (logical.1 - height) / 2.;
    if p[0] >= left && p[0] < left + 176. && p[1] >= top && p[1] < top + height {
        -1
    } else {
        -999
    }
}
pub fn cursor_mesh(
    inventory: &Inventory,
    cursor: [f32; 2],
    size: (u32, u32),
    glyph_widths: &[u8; 256],
) -> Mesh {
    let (scale, _) = gui_size(size);
    let mut b = Builder {
        mesh: Mesh::default(),
        scale,
        glyph_widths,
    };
    if let Some(stack) = inventory.cursor {
        b.item(stack, cursor[0] / scale - 8., cursor[1] / scale - 8.);
        let maximum = inventory.max_damage(stack.id);
        b.slot_overlay(
            stack,
            cursor[0] / scale - 8.,
            cursor[1] / scale - 8.,
            maximum,
        );
    }
    b.mesh
}

/// The tab list as the HUD draws it: the players, and where each one's head is.
#[derive(Clone, Debug, Default)]
pub struct TabList {
    pub list: crate::network::PlayerList,
    /// Each player's skin layer (`player_appearance::Look::layer`), in the list's order, once
    /// their skin has come; None draws the face of Beta's own skin.
    pub heads: Vec<Option<u32>>,
}

/// Where a face and its hat are on a skin, in pixels of its 64 wide square.
const FACE: [f32; 2] = [8., 8.];
const HAT: [f32; 2] = [40., 8.];

/// Release 1.6.4's GuiIngame.renderGameOverlay player list, as long as List Players is held:
/// columns of at most twenty, each player on a faint band in a dark box at the top of the screen,
/// with their head before their name as later releases have it, and their connection's bars at
/// the end of the band. An Oxide player has the Oxide mark at the start of the band, before their
/// head; every band keeps that place, so the heads stand in a column. A player with a name of
/// their own in chat is listed by it. The columns are 1.6.4's width, or as much wider as the
/// longest name needs; a name is cut short only where the screen has no more room. Beta servers
/// send no list, so without a Hydra
/// server's there are only the players in view, no bars, and the list says so under the box.
pub fn draw_player_list(b: &mut Builder<'_>, w: f32, tab: &TabList) {
    let list = &tab.list;
    let count = list.players.len();
    if count == 0 {
        return;
    }
    let mut columns = 1;
    let mut rows = count;
    while rows > 20 {
        columns += 1;
        rows = count.div_ceil(columns);
    }
    // The bars take the band's last twelve pixels, as 1.6.4's ping icon does.
    let bars = if list.complete { 12. } else { 0. };
    // The mark's place, the head and a pixel: the name begins seventeen pixels in.
    let indent = MARK_WIDTH + 9.;
    let listed = |player: &crate::hydra_flags::ListedPlayer| {
        if player.display_name.is_empty() {
            player.name.clone()
        } else {
            player.display_name.clone()
        }
    };
    let longest = (list.players.iter())
        .map(|player| b.width(&listed(player)))
        .fold(0., f32::max);
    let usual = (300 / columns).min(150) as f32;
    // The box and its edge, a pixel clear of the screen's sides.
    let room = ((w - 4.) / columns as f32).floor();
    // A band is a pixel narrower than its column.
    let column = (indent + longest.ceil() + bars + 1.).min(room).max(usual);
    let left = ((w - column * columns as f32) / 2.).floor();
    let top = 10.;
    // drawRect's Integer.MIN_VALUE and 0x20FFFFFF.
    b.alpha(
        [
            left - 1.,
            top - 1.,
            column * columns as f32 + 1.,
            9. * rows as f32 + 1.,
        ],
        [0.; 3],
        128. / 255.,
    );
    for (i, player) in list.players.iter().enumerate() {
        let x = left + (i % columns) as f32 * column;
        let y = top + (i / columns) as f32 * 9.;
        b.alpha([x, y, column - 1., 8.], [1.; 3], 32. / 255.);
        if player.oxide() {
            b.text(&OXIDE_MARK.to_string(), x, y, [1.; 3]);
        }
        draw_head(b, x + MARK_WIDTH, y, tab.heads.get(i).copied().flatten());
        let mut shown = listed(player);
        while b.width(&shown) > column - 1. - indent - bars && shown.pop().is_some() {
            // A colour code cut in half is no letter.
            if shown.ends_with('\u{a7}') {
                shown.pop();
            }
        }
        b.text(&shown, x + indent, y, [1.; 3]);
        if list.complete {
            draw_ping(b, x + column - 12., y, player.ping);
        }
    }
    if !list.complete {
        b.center(
            "Only players near you: this server sends no player list",
            (w / 2.).floor(),
            top + 9. * rows as f32 + 3.,
            [160. / 255.; 3],
        );
    }
}

/// A player's face and its hat, eight pixels square: from their skin's layer once it has come,
/// and from Beta's own skin (`mob/char.png`, the first of the mob skins) before.
fn draw_head(b: &mut Builder<'_>, x: f32, y: f32, layer: Option<u32>) {
    for [u, v] in [FACE, HAT] {
        let (uv, mode, tile) = match layer {
            Some(layer) => {
                let [u0, v0, u1, v1] = [u / 64., v / 64., (u + 8.) / 64., (v + 8.) / 64.];
                ([[u0, v1], [u1, v1], [u1, v0], [u0, v0]], 44., layer)
            }
            // `sample_skin`'s packed region: layer, origin and size, in pixels of 64.
            None => (
                [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                3.,
                (u as u32) << 5 | (v as u32) << 11 | 8 << 17 | 8 << 23,
            ),
        };
        b.quad([x, y, 8., 8.], uv, mode, tile, [1.; 3]);
    }
}

/// How many of the five bars a ping lights: release 1.6.4's GuiIngame, five under 150
/// milliseconds, four under 300, three under 600, two under 1000, one past that.
pub fn ping_bars(ping: u16) -> usize {
    match ping {
        0..150 => 5,
        150..300 => 4,
        300..600 => 3,
        600..1000 => 2,
        _ => 1,
    }
}

/// A connection's bars, ten pixels wide and rising to the right as 1.6.4's ping icon does: the
/// lit ones green for a good connection, yellow for a middling one and red for a poor one, the
/// rest grey. A player whose ping nobody knows has all five grey.
fn draw_ping(b: &mut Builder<'_>, x: f32, y: f32, ping: Option<u16>) {
    let lit = ping.map_or(0, ping_bars);
    let color = match lit {
        4.. => [0.33, 1., 0.33],
        3 => [1., 1., 0.33],
        _ => [1., 0.33, 0.33],
    };
    for bar in 0..5 {
        let height = 2. + bar as f32;
        let rect = [x + bar as f32 * 2., y + 7. - height, 1., height];
        if bar < lit {
            b.alpha(rect, color, 1.);
        } else {
            b.alpha(rect, [0.35; 3], 1.);
        }
    }
}

/// Truncate a row by its actual font width.
/// Voice chat's lines down a top corner, each on a dark band, with a speaker before those that
/// are speaking.
fn draw_voice_lines(b: &mut Builder<'_>, lines: &[VoiceLine], corner: u8, w: f32) {
    if corner == 0 {
        return;
    }
    for (row, line) in lines.iter().enumerate() {
        let icon = if line.speaking { 10. } else { 0. };
        let width = icon + b.width(&line.text);
        let x = if corner == 2 { w - width - 3. } else { 3. };
        let y = 3. + row as f32 * 11.;
        b.alpha([x - 2., y - 1., width + 4., 10.], [0.; 3], 0.4);
        if line.speaking {
            speaker_icon(b, x, y, line.color);
        }
        b.text(&line.text, x + icon, y, line.color);
    }
}

/// A small speaker giving off sound, eight pixels square, in rectangles of whole pixels
/// (x, y, width, height): the sign of one who is talking, here and on their nameplate.
pub const SPEAKER: [[f32; 4]; 5] = [
    [0., 2., 2., 4.],
    [2., 1., 1., 6.],
    [3., 0., 1., 8.],
    [5., 2., 1., 4.],
    [7., 1., 1., 6.],
];

/// [`SPEAKER`] at `x`, `y`.
pub(crate) fn speaker_icon(b: &mut Builder<'_>, x: f32, y: f32, color: [f32; 3]) {
    for [px, py, w, h] in SPEAKER {
        b.solid([x + px, y + py, w, h], color);
    }
}

pub(crate) fn fit(text: &str, b: &Builder<'_>, width: f32) -> String {
    if b.width(text) <= width {
        return text.into();
    }
    let mut result = String::new();
    let mut used = 0.;
    let available = width - b.width("...");
    for c in text.chars() {
        let next = b.width(&c.to_string());
        if used + next > available {
            break;
        }
        used += next;
        result.push(c);
    }
    result.push_str("...");
    result
}

pub(crate) struct Builder<'a> {
    pub mesh: Mesh,
    pub scale: f32,
    pub glyph_widths: &'a [u8; 256],
}
impl Builder<'_> {
    pub fn quad(
        &mut self,
        rect: [f32; 4],
        uv: [[f32; 2]; 4],
        mode: f32,
        tile: u32,
        tint: [f32; 3],
    ) {
        let [x, y, w, h] = rect;
        let base = self.mesh.vertices.len() as u32;
        for (position, uv) in [
            [x, y + h, 0.],
            [x + w, y + h, 0.],
            [x + w, y, 0.],
            [x, y, 0.],
        ]
        .into_iter()
        .zip(uv)
        {
            self.mesh.vertices.push(Vertex {
                #[cfg(debug_assertions)]
                prism: Default::default(),
                position_low: [0.; 3],
                position: position.map(|p| p * self.scale),
                uv,
                tint,
                shade: 1.,
                mode,
                tile,
            });
        }
        self.mesh
            .indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    pub fn sprite(&mut self, rect: [f32; 4], source: [f32; 4], mode: f32) {
        let [u, v, w, h] = source;
        self.quad(
            rect,
            [
                [u / 256., (v + h) / 256.],
                [(u + w) / 256., (v + h) / 256.],
                [(u + w) / 256., v / 256.],
                [u / 256., v / 256.],
            ],
            mode,
            0,
            [1.; 3],
        );
    }
    /// A piece of a UI layer that has no mode of its own, from `[u, v]` on its 256 pixels.
    fn layer(&mut self, [x, y, w, h]: [f32; 4], [u, v]: [f32; 2], layer: u32) {
        let [u0, v0, u1, v1] = [u, v, u + w, v + h].map(|p| p / 256.);
        self.quad(
            [x, y, w, h],
            [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
            55.,
            layer,
            [1.; 3],
        );
    }
    pub fn solid(&mut self, rect: [f32; 4], color: [f32; 3]) {
        self.quad(rect, [[0.; 2]; 4], 8., 0, color);
    }
    pub fn alpha(&mut self, rect: [f32; 4], color: [f32; 3], alpha: f32) {
        let start = self.mesh.vertices.len();
        self.quad(rect, [[0.; 2]; 4], 12., 0, color);
        for v in &mut self.mesh.vertices[start..] {
            v.shade = alpha;
        }
    }
    /// A translucent quad through four corners, given as `quad` orders its own: around the
    /// shape from the bottom left to the top left.
    pub fn alpha_corners(&mut self, corners: [[f32; 2]; 4], color: [f32; 3], alpha: f32) {
        let start = self.mesh.vertices.len();
        self.alpha([0.; 4], color, alpha);
        for (vertex, [x, y]) in self.mesh.vertices[start..].iter_mut().zip(corners) {
            vertex.position = [x * self.scale, y * self.scale, 0.];
        }
    }
    /// The width of `text` as it is drawn: in the chosen language on a screen (`lang`).
    pub fn width(&self, text: &str) -> f32 {
        self.shown_width(&crate::lang::shown(text))
    }
    fn shown_width(&self, text: &str) -> f32 {
        let mut chars = text.chars();
        let mut width = 0.;
        while let Some(c) = chars.next() {
            if c == '§' {
                chars.next();
            } else if c == OXIDE_MARK {
                width += MARK_WIDTH;
            } else if let Some(glyph) = unicode_first(c) {
                width += glyph.advance();
            } else if let Some(glyph) = font_glyph(c) {
                width += f32::from(self.glyph_widths[glyph as usize]);
            } else if let Some(glyph) = crate::lang::glyph(c) {
                width += glyph.advance();
            }
        }
        width
    }
    pub fn center(&mut self, text: &str, x: f32, y: f32, color: [f32; 3]) {
        // Gui.drawCenteredString: whole numbers, so an odd width leans right.
        let text = crate::lang::shown(text);
        let left = x.floor() - (self.shown_width(&text) / 2.).floor();
        self.text_impl(&text, left, y, color, true);
    }
    pub fn text(&mut self, text: &str, x: f32, y: f32, color: [f32; 3]) {
        self.text_impl(&crate::lang::shown(text), x, y, color, true);
    }
    pub fn text_plain(&mut self, text: &str, x: f32, y: f32, color: [f32; 3]) {
        self.text_impl(&crate::lang::shown(text), x, y, color, false);
    }
    fn text_impl(&mut self, text: &str, x: f32, y: f32, color: [f32; 3], shadow: bool) {
        // Java FontRenderer takes integer GUI coordinates, including centered text.
        let (x, y) = (x.floor(), y.floor());
        for &offset in if shadow { &[1., 0.][..] } else { &[0.][..] } {
            let mut x = x + offset;
            let dark = offset == 1.;
            let mut tint = if dark {
                color.map(|v| f32::from((v * 255.).round() as u8 / 4) / 255.)
            } else {
                color
            };
            let mut chars = text.chars();
            while let Some(c) = chars.next() {
                if c == '§' {
                    if let Some(code) = chars.next() {
                        tint = formatting_color(code.to_digit(16).unwrap_or(15) as u8, dark);
                    }
                    continue;
                }
                if c == OXIDE_MARK {
                    // Translucent quads of plain colour: a line that fades fades it too.
                    let shade = if dark { 63. / 255. } else { 1. };
                    for [px, py, pw, ph] in OMEGA {
                        self.alpha([x + px, y + offset + py, pw, ph], [shade; 3], 1.);
                    }
                    x += MARK_WIDTH;
                    continue;
                }
                let Some(c) = font_glyph(c).filter(|_| unicode_first(c).is_none()) else {
                    // Release 1.6.4's FontRenderer.renderUnicodeChar, for a letter Beta's
                    // font lacks: half the size of its 16 pixel page, from the page's layer.
                    if let Some(glyph) = crate::lang::glyph(c) {
                        let (u, v, w) = (glyph.x / 256., glyph.y / 256., glyph.width / 256.);
                        let h = 15.98 / 256.;
                        self.quad(
                            [x, y + offset, glyph.width / 2., 7.99],
                            [[u, v + h], [u + w, v + h], [u + w, v], [u, v]],
                            55.,
                            glyph.layer,
                            tint,
                        );
                        x += glyph.advance();
                    }
                    continue;
                };
                let (u, v) = (f32::from(c % 16) * 16., f32::from(c / 16) * 16.);
                let base = self.mesh.vertices.len();
                self.sprite([x, y + offset, 8., 8.], [u, v, 16., 16.], 7.);
                for vertex in &mut self.mesh.vertices[base..] {
                    vertex.tint = tint;
                }
                x += f32::from(self.glyph_widths[c as usize]);
            }
        }
    }
    pub fn item_overlay(&mut self, stack: ItemStack, x: f32, y: f32) {
        self.slot_overlay(stack, x, y, crate::registry::max_damage(stack.id));
    }
    /// The player's own stacks, whose durability is the server's version's.
    fn slot_overlay(&mut self, stack: ItemStack, x: f32, y: f32, maximum: u16) {
        if stack.count > 1 {
            let text = stack.count.to_string();
            self.text(&text, x + 17. - self.width(&text), y + 9., [1.; 3]);
        }
        if maximum > 0 && stack.damage > 0 {
            let remaining = 1. - (f32::from(stack.damage) / f32::from(maximum)).min(1.);
            self.solid([x + 2., y + 13., 13., 2.], [0.; 3]);
            // RenderItem.renderItemOverlayIntoGUI: a dim track under the bar.
            let level = (255. * remaining).round();
            self.solid(
                [x + 2., y + 13., 12., 1.],
                [((255. - level) / 4.).floor() / 255., 63. / 255., 0.],
            );
            self.solid(
                [x + 2., y + 13., (remaining * 13.).round(), 1.],
                [1. - remaining, remaining, 0.],
            );
        }
    }
    pub fn item(&mut self, stack: ItemStack, x: f32, y: f32) {
        let start = self.mesh.vertices.len();
        self.plain_item(stack, x, y);
        crate::enchanting_table::glint(&mut self.mesh, start, stack);
    }
    fn plain_item(&mut self, stack: ItemStack, x: f32, y: f32) {
        if let Some(boxes) = crate::special_blocks::mod_stack_boxes(stack.id, stack.damage) {
            self.boxes_icon(stack, boxes, x, y);
        } else if let Some(tile) = item_tile(stack) {
            self.sprite(
                [x, y, 16., 16.],
                [(tile % 16 * 16) as f32, (tile / 16 * 16) as f32, 16., 16.],
                6.,
            );
        } else if let Some(tile) = terrain_item_tile(stack) {
            self.quad(
                [x, y, 16., 16.],
                [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                0.,
                tile,
                [1.; 3],
            );
        } else if (1..256).contains(&stack.id) {
            let id = stack.id as u8;
            if let Some((tile, tint)) = mesh::plant(id, stack.damage as u8) {
                self.quad(
                    [x, y, 16., 16.],
                    [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                    0.,
                    tile,
                    tint,
                );
                return;
            }
            if !crate::special_blocks::item_in_3d(id) {
                let (tile, tint, _) = mesh::material(id, stack.damage as u8, &mesh::FACES[5]);
                self.quad(
                    [x, y, 16., 16.],
                    [[0., 1.], [1., 1.], [1., 0.], [0., 0.]],
                    0.,
                    u32::from(tile),
                    tint,
                );
                return;
            }
            // RenderItem.drawItemIntoGui: T(x-2,y+3) S(10) T(1,.5,1),
            // reverse Z, rotate X 210°, Y 45° then -90°, center the block.
            let transform = glam::Mat4::from_translation(glam::Vec3::new(x + 8., y + 8., 7.))
                * glam::Mat4::from_scale(glam::Vec3::new(10., 10., -10.))
                * glam::Mat4::from_rotation_x(210_f32.to_radians())
                * glam::Mat4::from_rotation_y((-45_f32).to_radians())
                * glam::Mat4::from_translation(glam::Vec3::splat(-0.5));
            // RenderBlocks uses dedicated inventory bounds, independent of world
            // metadata and neighbour connections (notably stairs and fences).
            let cuboids: &[[f32; 6]] =
                crate::special_blocks::inventory_bounds(id).unwrap_or(match id {
                    44 => &[[0., 0., 0., 1., 0.5, 1.]],
                    70 | 72 => &[[0., 0.375, 0., 1., 0.625, 1.]],
                    77 => &[[0.3125, 0.375, 0.375, 0.6875, 0.625, 0.625]],
                    78 => &[[0., 0., 0., 1., 0.125, 1.]],
                    92 => &[[0.0625, 0., 0.0625, 0.9375, 0.5, 0.9375]],
                    96 => &[[0., 0.40625, 0., 1., 0.59375, 1.]],
                    53 | 67 => &[[0., 0., 0., 1., 1., 0.5], [0., 0., 0.5, 1., 0.5, 1.]],
                    85 => &[
                        [0.375, 0., 0., 0.625, 1., 0.25],
                        [0.375, 0., 0.75, 0.625, 1., 1.],
                        [0.4375, 0.8125, -0.125, 0.5625, 0.9375, 1.125],
                        [0.4375, 0.3125, -0.125, 0.5625, 0.4375, 1.125],
                    ],
                    _ => &[[0., 0., 0., 1., 1., 1.]],
                });
            let mut icon = Mesh::default();
            for bounds in cuboids {
                let min = glam::Vec3::from_slice(&bounds[..3]);
                let max = glam::Vec3::from_slice(&bounds[3..]);
                for face in [&mesh::FACES[0], &mesh::FACES[2], &mesh::FACES[4]] {
                    let damage = if matches!(id, 29 | 33) {
                        1
                    } else {
                        stack.damage as u8
                    };
                    let (mut tile, tint, mode) = mesh::material(id, damage, face);
                    if matches!(id, 29 | 33) && face.normal == glam::IVec3::Y {
                        // Reset full piston bounds before choosing the cap. The
                        // registry's world capture may retain extended bounds.
                        tile = if id == 29 { 106 } else { 107 };
                    }
                    let normal = tessellator_normal(face.normal.as_vec3());
                    let light = gui_light(transform.transform_vector3(normal));
                    let mut face_min = min;
                    if matches!(id, 53 | 67) && max.y == 1. && face.normal == glam::IVec3::Z {
                        // The lower half is inside the other stair cuboid. The
                        // depthless GUI painter must not draw this internal face.
                        face_min.y = 0.5;
                    }
                    let corners = face
                        .corners
                        .map(|c| face_min + glam::Vec3::from_array(c) * (max - face_min));
                    let mut uvs = corners.map(|c| mesh::face_uv(face.normal, c));
                    // RenderBlocks resets UV extent for bounds outside a cube.
                    for axis in 0..2 {
                        let lo = uvs.iter().map(|uv| uv[axis]).fold(f32::INFINITY, f32::min);
                        let hi = uvs
                            .iter()
                            .map(|uv| uv[axis])
                            .fold(f32::NEG_INFINITY, f32::max);
                        if lo < 0. || hi > 1. {
                            for uv in &mut uvs {
                                uv[axis] = (uv[axis] - lo) / (hi - lo);
                            }
                        }
                    }
                    let base = icon.vertices.len() as u32;
                    for (mut corner, uv) in corners.into_iter().zip(uvs) {
                        // Cactus inventory faces move inward without shrinking
                        // either their UV rectangle or their other face axis.
                        if id == 81 {
                            if face.normal == glam::IVec3::X {
                                corner.x -= 0.0625;
                            }
                            if face.normal == glam::IVec3::Z {
                                corner.z -= 0.0625;
                            }
                        }
                        let position = transform.transform_point3(corner);
                        icon.vertices.push(Vertex {
                            #[cfg(debug_assertions)]
                            prism: Default::default(),
                            position_low: [0.; 3],
                            position: [
                                position.x * self.scale,
                                position.y * self.scale,
                                position.z,
                            ],
                            uv,
                            tint,
                            shade: light,
                            mode,
                            tile: u32::from(tile),
                        });
                    }
                    icon.indices
                        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
                }
            }
            // The GUI pass has no depth attachment. Paint cuboid faces far to near.
            let mut faces: Vec<_> = icon.indices.as_chunks::<6>().0.to_vec();
            faces.sort_by(|a, b| {
                let depth = |f: &[u32; 6]| {
                    f.iter()
                        .map(|&i| icon.vertices[i as usize].position[2])
                        .sum::<f32>()
                };
                depth(b).total_cmp(&depth(a))
            });
            icon.indices = faces.into_iter().flatten().collect();
            self.mesh.append(icon);
        } else {
            self.text("?", x + 5., y + 4., [1.; 3]);
        }
    }

    /// A stack a mod gave boxes (a block's `item`, an item's `shape`), drawn as a block's
    /// item is: the three faces seen of each box, each face's tile the box's or the
    /// stack's own.
    fn boxes_icon(&mut self, stack: ItemStack, boxes: &[mesh::ShapeBox], x: f32, y: f32) {
        // RenderItem.drawItemIntoGui, as for a block.
        let transform = glam::Mat4::from_translation(glam::Vec3::new(x + 8., y + 8., 7.))
            * glam::Mat4::from_scale(glam::Vec3::new(10., 10., -10.))
            * glam::Mat4::from_rotation_x(210_f32.to_radians())
            * glam::Mat4::from_rotation_y((-45_f32).to_radians())
            * glam::Mat4::from_translation(glam::Vec3::splat(-0.5));
        let mut icon = Mesh::default();
        // How far each face's box is: the GUI pass has no depth attachment, so the boxes
        // are painted far to near, a box at a time, as a big face of one may reach nearer
        // than a small box standing on it.
        let mut face_box: Vec<f32> = Vec::new();
        for part in boxes {
            let (min, max) = (glam::Vec3::from(part.low), glam::Vec3::from(part.high));
            let middle = transform.transform_point3((min + max) / 2.).z;
            for side in [0, 2, 4] {
                if part.tiles[side] == Some(mesh::NO_FACE) {
                    continue;
                }
                let face = &mesh::FACES[side];
                let (own, tint, mode) =
                    crate::special_blocks::mod_stack_face(stack.id, stack.damage, face);
                let tile = part.tiles[side].unwrap_or(own);
                let light = gui_light(
                    transform.transform_vector3(tessellator_normal(face.normal.as_vec3())),
                );
                let base = icon.vertices.len() as u32;
                for corner in face.corners {
                    let p = min + glam::Vec3::from_array(corner) * (max - min);
                    let position = transform.transform_point3(p);
                    icon.vertices.push(Vertex {
                        #[cfg(debug_assertions)]
                        prism: Default::default(),
                        position_low: [0.; 3],
                        position: [position.x * self.scale, position.y * self.scale, position.z],
                        uv: mesh::face_uv(face.normal, p).map(|v| v.clamp(0., 1.)),
                        tint,
                        shade: light,
                        mode,
                        tile: u32::from(tile),
                    });
                }
                icon.indices
                    .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
                face_box.push(middle);
            }
        }
        let mut faces: Vec<_> = (icon.indices.as_chunks::<6>().0.iter().copied())
            .zip(face_box)
            .collect();
        faces.sort_by(|(a, a_box), (b, b_box)| {
            let depth = |f: &[u32; 6]| {
                f.iter()
                    .map(|&i| icon.vertices[i as usize].position[2])
                    .sum::<f32>()
            };
            a_box
                .total_cmp(b_box)
                .then_with(|| depth(b).total_cmp(&depth(a)))
        });
        icon.indices = faces.into_iter().flat_map(|(face, _)| face).collect();
        self.mesh.append(icon);
    }
}

#[cfg(test)]
mod tests;
