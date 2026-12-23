//! How the blocks of `late` look: RenderBlocks of Release 1.0 for the kinds of block Beta
//! 1.7.3 has none of (stairs of other stone aside), in the world and as items.
//!
//! Whole cubes, and the enchantment table, need nothing of their own here: the mesher draws
//! them from their tiles and their bounds. So does it all where no world has these blocks.
use crate::{
    assets::late_textures::TERRAIN_PAGE,
    block, block_update,
    geometry::BoundingBox,
    late::*,
    late_shapes,
    mesh::{BlockShape, ColumnClimate, FACES, Mesh, ShapeBox, Vertex, face_uv},
    terrain::Terrain,
};
use glam::{IVec3, Vec3};

/// ColorizerFoliage.getFoliageColorBasic and BlockLilyPad.getBlockColor.
const VINE_ITEM: u32 = 0x48B518;
const LILY: u32 = 0x208030;

/// The mode the shader draws the End's portal in.
pub const PORTAL_MODE: f32 = 56.;

/// A box in sixteenths of a block: its least corner, then its greatest.
type Box16 = [f32; 6];

/// Block.getRenderColor: the colour a block's picture is drawn in by its metadata, where it
/// is not its own.
pub fn color(id: u8, metadata: u8) -> [f32; 3] {
    match id {
        // The colour of a vine's item, and of a vine where the land has none.
        VINE => crate::biome::rgb(VINE_ITEM),
        LILY_PAD => crate::biome::rgb(LILY),
        // BlockStem.getRenderColor: from green to yellow as it grows.
        PUMPKIN_STEM | MELON_STEM => {
            let age = u32::from(metadata.min(7));
            crate::biome::rgb((age * 32) << 16 | (255 - age * 8) << 8 | age * 4)
        }
        _ => [1.; 3],
    }
}

/// BlockStep.getBlockTextureFromSideAndMetadata for the kinds Beta 1.7.3 has not.
pub fn slab_tile(metadata: u8) -> u16 {
    match metadata & 15 {
        4 => 7,
        5 => TERRAIN_PAGE + 54,
        _ => 6,
    }
}

/// Beta's tile that looks most like one of 1.0's, for the land beyond the chunks, whose
/// tiles are Beta's alone. By the pictures' mean colours, and what they are of.
pub fn far_tile(tile: u16) -> u8 {
    match tile.checked_sub(TERRAIN_PAGE) {
        None => tile as u8,
        Some(54 | 101) => 16,
        Some(100) => 36,
        Some(77) => 2,
        Some(78) => 16,
        // The caps: red wool, dirt, and white wool for the stem; the pores are sand's colour.
        Some(125) => 129,
        Some(126) => 2,
        Some(141) => 64,
        Some(142) => 192,
        // Lime wool for melons, black for nether brick.
        Some(136 | 137) => 146,
        Some(224) => 113,
        Some(175) => 176,
        Some(tile) if tile < 54 => tile as u8,
        Some(_) => 1,
    }
}

const fn box16(b: Box16, tiles: [Option<u16>; 6]) -> ShapeBox {
    ShapeBox {
        low: [b[0] / 16., b[1] / 16., b[2] / 16.],
        high: [b[3] / 16., b[4] / 16., b[5] / 16.],
        tiles,
    }
}

/// The dragon egg's eight slices from the top down: how far each reaches from the middle, and
/// how thick it is.
const EGG: [(f32, f32); 8] = [
    (2., 1.),
    (3., 1.),
    (4., 1.),
    (5., 2.),
    (6., 3.),
    (7., 5.),
    (6., 2.),
    (3., 1.),
];

fn egg() -> impl Iterator<Item = Box16> {
    let mut top = 16.;
    EGG.into_iter().map(move |(reach, thick)| {
        let high = top;
        top -= thick;
        [8. - reach, top, 8. - reach, 8. + reach, high, 8. + reach]
    })
}

/// The boxes a block's item is drawn as where it is neither a cube nor flat
/// (RenderBlocks.renderBlockOnInventory).
pub fn item_shape(id: u8) -> BlockShape {
    let boxes: Vec<Box16> = match id {
        BRICK_STAIR | STONE_BRICK_STAIR | NETHER_BRICK_STAIR => {
            vec![[0., 0., 0., 16., 16., 8.], [0., 0., 8., 16., 8., 16.]]
        }
        NETHER_FENCE => vec![
            [6., 0., 0., 10., 16., 4.],
            [6., 0., 12., 10., 16., 16.],
            [7., 13., -2., 9., 15., 18.],
            [7., 5., -2., 9., 7., 18.],
        ],
        FENCE_GATE => vec![
            [7., 4.8, 0., 9., 16., 2.],
            [7., 4.8, 14., 9., 16., 16.],
            [7., 8., 0., 9., 15., 16.],
        ],
        ENCHANTMENT_TABLE => vec![[0., 0., 0., 16., 12., 16.]],
        DRAGON_EGG => egg().collect(),
        _ => Vec::new(),
    };
    BlockShape {
        boxes: boxes.into_iter().map(|b| box16(b, [None; 6])).collect(),
        ..BlockShape::default()
    }
}

/// RenderBlocks.renderItemIn3d for the blocks here with no boxes of their own: a cube is held
/// as one, and the rest flat, as their picture. `None` for any other block.
pub fn item_in_3d(id: u8) -> Option<bool> {
    one(id).then(|| crate::block::material::is_opaque_cube(id))
}

/// The colour a flat item of these is drawn in, in the world: a vine's or a lily pad's.
pub fn item_tint(id: u16) -> Option<[f32; 3]> {
    let id = u8::try_from(id).ok()?;
    (matches!(id, VINE | LILY_PAD) && one(id)).then(|| color(id, 0))
}

/// What the pieces of one block are drawn with.
struct Pen<'a> {
    mesh: &'a mut Mesh,
    pos: IVec3,
    /// The light where the block is: these pieces have no shading of their own.
    light: u8,
}

impl Pen<'_> {
    /// One side of a sheet, its corners in the order RenderBlocks gives them.
    fn quad(
        &mut self,
        corners: [[f32; 3]; 4],
        uvs: [[f32; 2]; 4],
        tile: u16,
        tint: [f32; 3],
        mode: f32,
    ) {
        let (shade, tile) = Vertex::gpu_lit(1., [self.light; 4], u32::from(tile));
        let base = self.mesh.vertices.len() as u32;
        for (corner, uv) in corners.into_iter().zip(uvs) {
            self.mesh.vertices.push(Vertex {
                #[cfg(debug_assertions)]
                prism: Default::default(),
                position_low: [0.; 3],
                position: (self.pos.as_vec3() + Vec3::from_array(corner)).to_array(),
                uv,
                tint,
                shade,
                mode,
                tile,
            });
        }
        (self.mesh.indices).extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// An upright sheet from `a` to `b` (each an x and a z), from `low` to `high`, seen from
    /// both sides. `u` is the picture's edge at `a` and at `b`; from behind the picture is the
    /// same way round as from the front where `mirrored`, as it is on a plant.
    fn sheet(
        &mut self,
        [a, b]: [[f32; 2]; 2],
        [low, high]: [f32; 2],
        [ua, ub]: [f32; 2],
        [top, bottom]: [f32; 2],
        mirrored: bool,
        tile: u16,
        tint: [f32; 3],
    ) {
        let (ba, bb) = if mirrored { (ub, ua) } else { (ua, ub) };
        for ([p, q], [up, uq]) in [([a, b], [ua, ub]), ([b, a], [bb, ba])] {
            self.quad(
                [
                    [p[0], high, p[1]],
                    [p[0], low, p[1]],
                    [q[0], low, q[1]],
                    [q[0], high, q[1]],
                ],
                [[up, top], [up, bottom], [uq, bottom], [uq, top]],
                tile,
                tint,
                0.,
            );
        }
    }

    /// A side of a cube moved `by` along the way it looks, all of its picture on it.
    fn side(&mut self, side: usize, by: f32, tile: u16) {
        let face = &FACES[side];
        let normal = face.normal.as_vec3();
        self.quad(
            (face.corners).map(|corner| (Vec3::from_array(corner) + normal * by).to_array()),
            (face.corners).map(|corner| face_uv(face.normal, Vec3::from_array(corner))),
            tile,
            [1.; 3],
            0.,
        );
    }
}

/// Draws a block of these that is no plain box. Returns whether it did.
pub(crate) fn append(
    mesh: &mut Mesh,
    terrain: &Terrain,
    climate: &mut ColumnClimate,
    pos: IVec3,
    id: u8,
    meta: u8,
) -> bool {
    if !one(id) {
        return false;
    }
    let mut boxes = |mesh: &mut Mesh, tile: Option<u16>, turns: u8, parts: &[Box16]| {
        for part in parts {
            let [x0, y0, z0, x1, y1, z1] = part.map(|v| f64::from(v) / 16.);
            let bb = BoundingBox::new(x0, y0, z0, x1, y1, z1);
            mesh.styled_box(terrain, climate, pos, id, meta, bb, tile, turns);
        }
    };
    let light = terrain.brightness_sample(pos, id);
    match id {
        BRICK_STAIR | STONE_BRICK_STAIR | NETHER_BRICK_STAIR => {
            let (parts, count) = late_shapes::collision(id, meta, Default::default());
            for bb in &parts[..count] {
                mesh.block_box(terrain, climate, pos, id, meta, *bb);
            }
        }
        NETHER_FENCE => boxes(mesh, None, 0, &fence(late_shapes::joins(terrain, pos, id))),
        FENCE_GATE => boxes(mesh, None, 0, &gate(meta)),
        DRAGON_EGG => boxes(mesh, None, 0, &egg().collect::<Vec<_>>()),
        END_PORTAL_FRAME => {
            // renderBlockEndPortalFrame's uvRotateTop, as quarter turns of the top alone.
            let turns = 4 | [2, 3, 0, 1][usize::from(meta & 3)];
            boxes(mesh, None, turns, &[[0., 0., 0., 16., 13., 16.]]);
            if meta & 4 != 0 {
                let eye = Some(TERRAIN_PAGE + 174);
                boxes(mesh, eye, turns, &[[4., 13., 4., 12., 16., 12.]]);
            }
        }
        BREWING_STAND => {
            boxes(mesh, None, 0, &[[7., 0., 7., 9., 14., 9.]]);
            let base = [
                [9., 0., 5., 15., 2., 11.],
                [2., 0., 1., 8., 2., 7.],
                [2., 0., 9., 8., 2., 15.],
            ];
            boxes(mesh, Some(TERRAIN_PAGE + 156), 0, &base);
            bottles(&mut Pen { mesh, pos, light }, meta);
        }
        CAULDRON => {
            mesh.block_box(terrain, climate, pos, id, meta, BoundingBox::CUBE);
            let mut pen = Pen { mesh, pos, light };
            // The walls' insides, an eighth in, and the floor a quarter up, from above and
            // from below, where it shows between the feet.
            for side in [0, 1, 4, 5] {
                pen.side(side, -0.875, TERRAIN_PAGE + 154);
            }
            pen.side(2, -0.75, TERRAIN_PAGE + 139);
            pen.side(3, -0.25, TERRAIN_PAGE + 139);
            if meta > 0 {
                let height = (6. + f32::from(meta.min(3)) * 3.) / 16.;
                pen.side(2, height - 1., 205);
            }
        }
        GLASS_PANE => pane(&mut Pen { mesh, pos, light }, terrain, id, 49, 148),
        IRON_BARS => pane(&mut Pen { mesh, pos, light }, terrain, id, 85, 85),
        VINE => {
            let tint = terrain.vegetation_in(|| climate.at(terrain, pos), true, 0);
            vine(&mut Pen { mesh, pos, light }, terrain, meta, tint);
        }
        LILY_PAD => lily_pad(&mut Pen { mesh, pos, light }),
        PUMPKIN_STEM | MELON_STEM => stem(&mut Pen { mesh, pos, light }, terrain, id, meta),
        NETHER_WART => {
            // renderBlockCropsImpl, a sixteenth into the soil as crops are.
            let tile = TERRAIN_PAGE + 226 + [0, 1, 1, 2][usize::from(meta.min(3))];
            let mut pen = Pen { mesh, pos, light };
            for at in [0.25, 0.75] {
                for ends in [[[at, 0.], [at, 1.]], [[0., at], [1., at]]] {
                    let (reach, white) = ([-0.0625, 0.9375], [1.; 3]);
                    pen.sheet(ends, reach, [0., 1.], [0., 1.], true, tile, white);
                }
            }
        }
        END_PORTAL => Pen {
            mesh,
            pos,
            // It shines: RenderEndPortal turns the light off.
            light: 0xF0,
        }
        .quad(
            [
                [0., 0.75, 0.],
                [0., 0.75, 1.],
                [1., 0.75, 1.],
                [1., 0.75, 0.],
            ],
            [[0., 0.], [0., 1.], [1., 1.], [1., 0.]],
            0,
            [1.; 3],
            PORTAL_MODE,
        ),
        _ => return false,
    }
    true
}

/// renderBlockFence: the post, and two rails toward each side it joins. A fence that joins
/// nothing has stubs of rails along X.
fn fence(joins: late_shapes::Joins) -> Vec<Box16> {
    let mut parts = vec![[6., 0., 6., 10., 16., 10.]];
    let (across, along) = (joins.west || joins.east, joins.north || joins.south);
    let low = |joined: bool| if joined { 0. } else { 7. };
    let high = |joined: bool| if joined { 16. } else { 9. };
    for (bottom, top) in [(12., 15.), (6., 9.)] {
        if across || !along {
            parts.push([low(joins.west), bottom, 7., high(joins.east), top, 9.]);
        }
        if along {
            parts.push([7., bottom, low(joins.north), 9., top, high(joins.south)]);
        }
    }
    parts
}

/// renderBlockFenceGate: two posts, and the gate shut between them or swung open to one side.
/// Worked out for a gate that spans X, and turned for one that spans Z.
fn gate(meta: u8) -> Vec<Box16> {
    let (facing, open) = (meta & 3, meta & 4 != 0);
    let mut parts = vec![[0., 5., 7., 2., 16., 9.], [14., 5., 7., 16., 16., 9.]];
    if !open {
        parts.extend([
            [6., 6., 7., 8., 15., 9.],
            [8., 6., 7., 10., 15., 9.],
            [10., 6., 7., 14., 9., 9.],
            [10., 12., 7., 14., 15., 9.],
            [2., 6., 7., 6., 9., 9.],
            [2., 12., 7., 6., 15., 9.],
        ]);
    } else {
        for x in [0., 14.] {
            // Facing 0 and 3 swing toward +Z and +X, 1 and 2 the other way.
            let leaf = if matches!(facing, 0 | 3) {
                [(13., 15., 6., 15.), (9., 13., 6., 9.), (9., 13., 12., 15.)]
            } else {
                [(1., 3., 6., 15.), (3., 7., 6., 9.), (3., 7., 12., 15.)]
            };
            parts.extend(leaf.map(|(z0, z1, y0, y1)| [x, y0, z0, x + 2., y1, z1]));
        }
    }
    if facing & 1 == 1 {
        for part in &mut parts {
            let [x0, y0, z0, x1, y1, z1] = *part;
            *part = [z0, y0, x0, z1, y1, x1];
        }
    }
    parts
}

/// renderBlockBrewingStand's three arms: each half of the stand's picture, the half with a
/// bottle on it where the metadata has the arm's bit.
fn bottles(pen: &mut Pen, meta: u8) {
    for arm in 0..3_u8 {
        let angle = f32::from(arm) * std::f32::consts::TAU / 3. + std::f32::consts::FRAC_PI_2;
        let end = [0.5 + angle.sin() * 0.5, 0.5 + angle.cos() * 0.5];
        let u = if meta & 1 << arm != 0 {
            [0.5, 0.]
        } else {
            [0.5, 1.]
        };
        let tile = TERRAIN_PAGE + 157;
        let (reach, white) = ([0., 1.], [1.; 3]);
        pen.sheet([[0.5; 2], end], reach, u, [0., 1.], false, tile, white);
    }
}

/// renderBlockPane: a sheet along X, one along Z or both, each seen edge on from above, from
/// below and at an end that joins nothing.
fn pane(pen: &mut Pen, terrain: &Terrain, id: u8, tile: u16, edge: u16) {
    let (tile, edge) = (TERRAIN_PAGE + tile, TERRAIN_PAGE + edge);
    let sheets = late_shapes::joins(terrain, pen.pos, id).sheets();
    let white = [1.; 3];
    // Seven to nine sixteenths across the edge's picture.
    let (near, far) = (0.4375, 0.5625);
    let pos = pen.pos;
    // Its edge shows where neither more of the same nor an opaque cube is over it.
    let open = |up: i32| {
        let other = terrain.block(pos + IVec3::Y * up);
        other != id && !block::material::is_opaque_cube(other)
    };
    let shown = [open(1), open(-1)];
    for (axis, sheet) in sheets.into_iter().enumerate() {
        let Some((low, high)) = sheet.map(|(low, high)| (low as f32, high as f32)) else {
            continue;
        };
        let point = |along: f32, across: f32| {
            if axis == 0 {
                [along, across]
            } else {
                [across, along]
            }
        };
        let ends = [point(low, 0.5), point(high, 0.5)];
        pen.sheet(ends, [0., 1.], [low, high], [0., 1.], true, tile, white);
        if high - low < 1. && sheets[1 - axis].is_none() {
            let ends = [point(0.5, near), point(0.5, far)];
            pen.sheet(ends, [0., 1.], [near, far], [0., 1.], true, edge, white);
        }
        // The two sheets' edges lie a hundredth apart, so that neither fights the other.
        let clear = if axis == 0 { 0.01 } else { 0. };
        for (up, height) in [(1, 1. + clear), (-1, -clear)] {
            // Of a whole sheet under more of the same, a half whose own neighbour above is
            // air shows still: the pane over it may reach less far.
            let halves: &[(f32, f32)] = if shown[usize::from(up < 0)] {
                &[(low, high)]
            } else {
                &[(0., 0.5), (0.5, 1.)]
            };
            for &(from, to) in halves {
                if from < low || to > high {
                    continue;
                }
                if !shown[usize::from(up < 0)] {
                    let mut beside = pos + IVec3::Y * up;
                    beside[axis * 2] += if from < 0.5 { -1 } else { 1 };
                    if terrain.block(beside) != block::AIR {
                        continue;
                    }
                }
                let corners = [
                    point(from, near),
                    point(from, far),
                    point(to, far),
                    point(to, near),
                ]
                .map(|[x, z]| [x, height, z]);
                let uvs = [[near, from], [far, from], [far, to], [near, to]];
                let back = [3, 2, 1, 0];
                pen.quad(corners, uvs, edge, white, 0.);
                pen.quad(
                    back.map(|i| corners[i]),
                    back.map(|i| uvs[i]),
                    edge,
                    white,
                    0.,
                );
            }
        }
    }
}

/// renderBlockVine: a sheet a twentieth of a block off each wall it hangs on, and one under
/// a solid cube.
fn vine(pen: &mut Pen, terrain: &Terrain, meta: u8, tint: [f32; 3]) {
    const OFF: f32 = 0.05;
    let tile = TERRAIN_PAGE + 143;
    for (bit, ends) in [
        (2, [[OFF, 1.], [OFF, 0.]]),
        (8, [[1. - OFF, 0.], [1. - OFF, 1.]]),
        (4, [[0., OFF], [1., OFF]]),
        (1, [[1., 1. - OFF], [0., 1. - OFF]]),
    ] {
        if meta & bit != 0 {
            pen.sheet(ends, [0., 1.], [0., 1.], [0., 1.], false, tile, tint);
        }
    }
    if block_update::normal(terrain.block(pen.pos + IVec3::Y)) {
        let y = 1. - OFF;
        pen.quad(
            [[1., y, 0.], [1., y, 1.], [0., y, 1.], [0., y, 0.]],
            [[0., 0.], [0., 1.], [1., 1.], [1., 0.]],
            tile,
            tint,
            0.,
        );
    }
}

/// renderBlockLilyPad: flat on the water, turned one of four ways by where it is, and half as
/// bright from below.
fn lily_pad(pen: &mut Pen) {
    let turn = (crate::mesh::position_hash(pen.pos) >> 16 & 3) as i32;
    let part = |n: i32| (n & 1) as f32 * 0.5 * (1 - n / 2 % 2 * 2) as f32;
    let (a, b) = (part(turn), part(turn + 1));
    let y = 0.015625;
    let corners = [
        [0.5 + a - b, y, 0.5 + a + b],
        [0.5 + a + b, y, 0.5 - a + b],
        [0.5 - a + b, y, 0.5 - a - b],
        [0.5 - a - b, y, 0.5 + a - b],
    ];
    let uvs = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
    let tile = TERRAIN_PAGE + 76;
    pen.quad(corners, uvs, tile, crate::biome::rgb(LILY), 0.);
    let back = [3, 2, 1, 0];
    let dim = crate::biome::rgb((LILY & 0xFEFEFE) >> 1);
    pen.quad(
        back.map(|i| corners[i]),
        back.map(|i| uvs[i]),
        tile,
        dim,
        0.,
    );
}

/// renderBlockStem: crossed as a flower is and as high as it has grown, or, beside the fruit
/// it bore, half as high and bent over to it.
fn stem(pen: &mut Pen, terrain: &Terrain, id: u8, meta: u8) {
    let tint = color(id, meta);
    let fruit = if id == PUMPKIN_STEM {
        block::PUMPKIN
    } else {
        MELON_BLOCK
    };
    let bent = [IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z]
        .into_iter()
        .position(|side| terrain.block(pen.pos + side) == fruit)
        .filter(|_| meta >= 7);
    let grown = f32::from(meta.min(7) * 2 + 2) / 16.;
    let height = if bent.is_some() { 0.5 } else { grown };
    let (low, high) = (0.05, 0.95);
    for ends in [[[low, low], [high, high]], [[low, high], [high, low]]] {
        let tile = TERRAIN_PAGE + 111;
        pen.sheet(ends, [0., height], [0., 1.], [0., height], true, tile, tint);
    }
    if let Some(side) = bent {
        let ends = if side < 2 {
            [[0., 0.5], [1., 0.5]]
        } else {
            [[0.5, 1.], [0.5, 0.]]
        };
        let u = if side.div_ceil(2) % 2 == 1 {
            [1., 0.]
        } else {
            [0., 1.]
        };
        let tile = TERRAIN_PAGE + 127;
        pen.sheet(ends, [0., grown], u, [0., grown], false, tile, tint);
    }
}

#[cfg(test)]
mod tests;
