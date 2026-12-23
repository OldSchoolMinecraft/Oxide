//! The book over an enchantment table (TileEntityEnchantmentTable, RenderEnchantmentTable and
//! ModelBook of Release 1.0), and the turning of its pages, which the table's screen shares.
use crate::{assets::Skin, biome::JavaRandom, late, mesh::Mesh, terrain::Terrain};
use glam::{DVec3, IVec3, Mat4, Vec3};
use std::f32::consts::{PI, TAU};

/// Added to the `mode` of a vertex of an enchanted item or piece of armour: the shader lays
/// `misc/glint.png` over it (`surface_color` in terrain.wgsl).
pub const GLINT: f32 = 128.;

/// Gives what was drawn of `stack`, from vertex `start` on, its glint if it is enchanted.
pub fn glint(mesh: &mut Mesh, start: usize, stack: crate::inventory::ItemStack) {
    if !stack.enchants.is_empty() {
        for vertex in &mut mesh.vertices[start..] {
            vertex.mode += GLINT;
        }
    }
}

/// The seconds the glint has run for, starting over where both its passes over an item do:
/// they take 3 seconds and 4.873.
pub fn glint_clock() -> f32 {
    static START: std::sync::OnceLock<web_time::Instant> = std::sync::OnceLock::new();
    let run = START.get_or_init(web_time::Instant::now).elapsed();
    (run.as_secs_f64() % 14619.) as f32
}

/// The pages of a book as TileEntityEnchantmentTable and GuiEnchantment turn them: now and a
/// tick ago.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pages {
    pub flip: (f32, f32),
    target: f32,
    speed: f32,
    /// How far the book is open, from 0 to 1.
    pub open: (f32, f32),
}

impl Pages {
    /// Leafs to another page.
    pub fn leaf(&mut self, random: &mut JavaRandom) {
        self.target += random.int(4) as f32 - random.int(4) as f32;
    }
    /// The page it is turning to.
    pub fn target(&self) -> f32 {
        self.target
    }
    /// The end of either's update: the pages go after their target, faster and faster.
    pub fn turn(&mut self) {
        self.flip.0 = self.flip.1;
        let step = ((self.target - self.flip.1) * 0.4).clamp(-0.2, 0.2);
        self.speed += (step - self.speed) * 0.9;
        self.flip.1 += self.speed;
    }
    /// What `model` takes: the two loose pages' places and how far the book is open.
    pub fn at(&self, partial: f32) -> ([f32; 2], f32) {
        let mix = |(before, now): (f32, f32)| before + (now - before) * partial;
        let flip = mix(self.flip);
        let page = |offset: f32| {
            let at = flip + offset;
            ((at - at.floor()) * 1.6 - 0.3).clamp(0., 1.)
        };
        ([page(0.25), page(0.75)], mix(self.open))
    }
}

/// The book of one table, as its tile entity's last tick left it.
#[derive(Clone, Copy, Debug)]
pub struct Book {
    ticks: i32,
    pages: Pages,
    /// The way it faces, a tick ago and now, and the way it is turning to.
    yaw: (f32, f32),
    toward: f32,
    /// When that tick ran.
    at: web_time::Instant,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            ticks: 0,
            pages: Pages::default(),
            yaw: (0., 0.),
            toward: 0.,
            at: web_time::Instant::now(),
        }
    }
}

fn wrapped(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

impl Book {
    /// TileEntityEnchantmentTable.updateEntity for the table at `p`, with the player's posX,
    /// posY and posZ at `eyes`.
    pub fn tick(&mut self, p: IVec3, eyes: DVec3, random: &mut JavaRandom) {
        self.at = web_time::Instant::now();
        self.ticks = self.ticks.wrapping_add(1);
        self.pages.open.0 = self.pages.open.1;
        self.yaw.0 = self.yaw.1;
        let away = eyes - (p.as_dvec3() + DVec3::splat(0.5));
        if away.length_squared() < 9. {
            self.toward = away.z.atan2(away.x) as f32;
            self.pages.open.1 += 0.1;
            if self.pages.open.1 < 0.5 || random.int(40) == 0 {
                let before = self.pages.target();
                while self.pages.target() == before {
                    self.pages.leaf(random);
                }
            }
        } else {
            self.toward += 0.02;
            self.pages.open.1 -= 0.1;
        }
        self.pages.open.1 = self.pages.open.1.clamp(0., 1.);
        self.yaw.1 = wrapped(self.yaw.1);
        self.toward = wrapped(self.toward);
        self.yaw.1 += wrapped(self.toward - self.yaw.1) * 0.4;
        self.pages.turn();
    }

    #[cfg(test)]
    pub(crate) fn opened(&self) -> f32 {
        self.pages.open.1
    }
}

/// The tables about `viewer`, in a world that has them.
pub fn nearby(terrain: &Terrain, viewer: DVec3) -> Vec<IVec3> {
    /// TileEntityRenderer draws them within 64 blocks.
    const RADIUS: f64 = 64.;
    let mut found = Vec::new();
    if !late::known() {
        return found;
    }
    for (&(cx, cz), chunk) in &terrain.chunks {
        for &local in &chunk.tables {
            let p = local + IVec3::new(cx * 16, 0, cz * 16);
            if (p.as_dvec3() + DVec3::splat(0.5)).distance_squared(viewer) < RADIUS * RADIUS {
                found.push(p);
            }
        }
    }
    found
}

/// ModelBook.render: each face of the covers, the spine, the pages and the two loose ones, with
/// its corners put by `frame` (which takes the model's own units, blocks) and where on
/// `item/book.png` it is.
pub fn model(
    ticks: f32,
    pages: [f32; 2],
    open: f32,
    frame: Mat4,
    mut face: impl FnMut([Vec3; 4], [[f32; 2]; 4], u32),
) {
    let turn = (crate::lighting::java_sin(ticks * 0.02) * 0.1 + 1.25) * open;
    let out = crate::lighting::java_sin(turn);
    let loose = |page: f32| turn - turn * 2. * page;
    // Each part's rotation point, its turn about Y, its box and its place on the texture.
    let parts: [([f32; 3], f32, [f32; 3], [f32; 3], [u8; 2]); 7] = [
        (
            [0., 0., -1.],
            PI + turn,
            [-6., -5., 0.],
            [6., 10., 0.],
            [0, 0],
        ),
        ([0., 0., 1.], -turn, [0., -5., 0.], [6., 10., 0.], [16, 0]),
        ([0.; 3], PI / 2., [-1., -5., 0.], [2., 10., 0.], [12, 0]),
        ([out, 0., 0.], turn, [0., -4., -0.99], [5., 8., 1.], [0, 10]),
        (
            [out, 0., 0.],
            -turn,
            [0., -4., -0.01],
            [5., 8., 1.],
            [12, 10],
        ),
        (
            [out, 0., 0.],
            loose(pages[0]),
            [0., -4., 0.],
            [5., 8., 0.],
            [24, 10],
        ),
        (
            [out, 0., 0.],
            loose(pages[1]),
            [0., -4., 0.],
            [5., 8., 0.],
            [24, 10],
        ),
    ];
    for (pivot, yaw, min, size, texture) in parts {
        let part = frame
            * Mat4::from_scale(Vec3::splat(1. / 16.))
            * Mat4::from_translation(pivot.into())
            * Mat4::from_rotation_y(yaw);
        for own in crate::model_box::cuboid(min.into(), size.into(), texture, 0., false) {
            // A flat part has no edges.
            if own.rect[2] == 0 || own.rect[3] == 0 {
                continue;
            }
            face(
                own.corners.map(|corner| part.transform_point3(corner)),
                own.uv,
                crate::entity_mesh::skin_rectangle(Skin::Book, own.rect),
            );
        }
    }
}

/// RenderEnchantmentTable for every table near enough.
pub fn append(mesh: &mut Mesh, terrain: &Terrain, now: web_time::Instant, origin: DVec3) {
    for p in nearby(terrain, origin) {
        let Some(book) = terrain.books.get(&(p.x, p.y, p.z)) else {
            continue;
        };
        let partial = (now.saturating_duration_since(book.at).as_secs_f32() * 20.).min(1.);
        let ticks = book.ticks as f32 + partial;
        let yaw = book.yaw.0 + wrapped(book.yaw.1 - book.yaw.0) * partial;
        let hover = 0.1 + crate::lighting::java_sin(ticks * 0.1) * 0.01;
        let at = (p.as_dvec3() + DVec3::new(0.5, 0.75, 0.5) - origin).as_vec3();
        let frame = Mat4::from_translation(at + Vec3::Y * hover)
            * Mat4::from_rotation_y(-yaw)
            * Mat4::from_rotation_z(80_f32.to_radians());
        let brightness = terrain.brightness(p, terrain.block(p));
        let (pages, open) = book.pages.at(partial);
        model(ticks, pages, open, frame, |corners, uv, tile| {
            let normal = (corners[1] - corners[0])
                .cross(corners[2] - corners[0])
                .normalize_or_zero();
            crate::object_mesh::quad(
                mesh,
                corners,
                uv,
                3.,
                tile,
                [brightness; 3],
                crate::lighting::model_light(normal),
            );
        });
    }
}

/// RenderXPOrb: an orb's picture (`which`) facing the viewer, in the green that runs to yellow
/// with its age, and lit half way to full at the least.
pub fn orb(mesh: &mut Mesh, pos: Vec3, view: Vec3, (which, ticks): (i32, f32), brightness: f32) {
    let wave = |shift: f32| crate::lighting::java_sin(ticks / 2. + shift) + 1.;
    let tint = [wave(0.) * 0.5, 1., wave(PI * 4. / 3.) * 0.1];
    let light = (brightness + 0.5).min(1.);
    let start = mesh.vertices.len();
    let (u, v) = ((which % 4) as f32 / 4., (which / 4) as f32 / 4.);
    crate::object_mesh::sprite(
        mesh,
        pos,
        view,
        0.3,
        -0.25,
        [u, v, 0.999 / 4., 0.999 / 4.],
        14.,
        Skin::ExperienceOrb as u32,
        light,
    );
    for vertex in &mut mesh.vertices[start..] {
        vertex.tint = std::array::from_fn(|i| vertex.tint[i] * tint[i]);
    }
}
