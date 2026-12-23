//! RenderBlocks geometry captured from the original client, independent of picking/collision.
use crate::{
    mesh::{Mesh, Vertex},
    terrain::Terrain,
};
use glam::{IVec3, Vec3};
use std::sync::OnceLock;

type CapturedVertex = (f32, f32, f32, f32, f32, i32);
struct Capture {
    entries: Vec<[usize; 4]>,
    shapes: Vec<Vec<[CapturedVertex; 4]>>,
}
struct Models {
    lookup: Vec<Vec<usize>>,
    shapes: Vec<Mesh>,
    properties: [Properties; 256],
}
#[derive(Clone, Copy, Default)]
struct Properties {
    render_type: i8,
    normal: bool,
    power: bool,
    flammable: bool,
}
pub fn item_in_3d(id: u8) -> bool {
    // A mod's block is held as a block if it is a whole cube or has boxes for its item, and
    // flat if it is not.
    if (0..16).any(|meta| mod_item_boxes(id, meta).is_some()) {
        return true;
    }
    if let Some(as_block) = crate::late_blocks::item_in_3d(id) {
        return as_block;
    }
    if let Some(shape) = crate::content::shape(id) {
        use crate::content::Shape;
        return matches!(shape, Shape::Cube | Shape::Cutout | Shape::Clear);
    }
    matches!(
        models().properties[usize::from(id)].render_type,
        0 | 10 | 11 | 13 | 16
    )
}
pub fn normal_render(id: u8) -> bool {
    models().properties[usize::from(id)].normal
        || crate::late::one(id) && crate::block::material::is_opaque_cube(id)
}
fn variants(id: u8) -> usize {
    match id {
        85 => 16,
        55 => 256,
        51 => 64,
        90 => 2,
        _ => 1,
    }
}
fn models() -> &'static Models {
    static MODELS: OnceLock<Models> = OnceLock::new();
    MODELS.get_or_init(|| {
        let mut raw: serde_json::Value =
            serde_json::from_str(include_str!("../../../../data/vanilla-block-models.json"))
                .expect("checked-in RenderBlocks capture");
        let data = Capture {
            entries: serde_json::from_value(raw["entries"].take()).unwrap(),
            shapes: serde_json::from_value(raw["shapes"].take()).unwrap(),
        };
        let mut properties = [Properties::default(); 256];
        let props: Vec<(u8, i8, bool, bool, bool)> =
            serde_json::from_value(raw["properties"].take()).unwrap();
        for (id, render_type, normal, power, flammable) in props {
            properties[usize::from(id)] = Properties {
                render_type,
                normal,
                power,
                flammable,
            };
        }
        let mut lookup = vec![Vec::new(); 256];
        for [id, meta, mask, shape] in data.entries {
            let count = variants(id as u8);
            lookup[id].resize(16 * count, 0);
            lookup[id][meta * count + mask] = shape;
        }
        let shapes = data
            .shapes
            .into_iter()
            .map(|quads| {
                let mut mesh = Mesh::default();
                for quad in quads {
                    let base = mesh.vertices.len() as u32;
                    for (x, y, z, u, v, rgba) in quad {
                        // Capture is canonical little-endian RGBA, not a host-native colour.
                        let color = (rgba as u32).to_le_bytes();
                        mesh.vertices.push(Vertex {
                            #[cfg(debug_assertions)]
                            prism: Default::default(),
                            position_low: [0.; 3],
                            position: [x, y, z],
                            // Captured from Beta's atlas of 16 rows, into Oxide's taller one.
                            uv: [u, v * 16. / crate::assets::ATLAS_ROWS as f32],
                            tint: std::array::from_fn(|i| f32::from(color[i]) / 255.),
                            shade: 1.,
                            mode: 16.,
                            tile: 0,
                        });
                    }
                    mesh.indices
                        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
                }
                mesh
            })
            .collect();
        Models {
            lookup,
            shapes,
            properties,
        }
    })
}
const SIDES: [IVec3; 4] = [IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z];
fn normal_cube(terrain: &Terrain, pos: IVec3) -> bool {
    let id = terrain.block(pos);
    crate::registry::block(id).is_some_and(|b| normal_render(id) && b.solid)
        && !crate::content::kind(id).is_some_and(|kind| kind.redstone)
}
fn wire_connects(terrain: &Terrain, pos: IVec3, side: i32) -> bool {
    let (id, meta) = terrain.block_state(pos);
    if models().properties[usize::from(id)].power
        || crate::content::kind(id).is_some_and(|kind| kind.redstone)
    {
        return true;
    }
    match id {
        28 | 55 | 69 | 70 | 72 | 75 | 76 | 77 => true,
        93 | 94 => side == [2, 3, 0, 1][usize::from(meta & 3)],
        _ => false,
    }
}
fn flammable(id: u8) -> bool {
    models().properties[usize::from(id)].flammable
}
pub(crate) fn variant(terrain: &Terrain, pos: IVec3, id: u8) -> usize {
    let mut mask = 0;
    match id {
        85 => {
            for (i, side) in SIDES.iter().enumerate() {
                // Beta fences connect only to fences, not solid walls (a later feature).
                // A gate is joined in every version that has one.
                let beside = terrain.block(pos + side);
                if beside == 85 || crate::late::is(beside, crate::late::FENCE_GATE) {
                    mask |= 1 << i;
                }
            }
        }
        55 => {
            for (i, side) in SIDES.iter().enumerate() {
                let p = pos + side;
                let up = !normal_cube(terrain, pos + IVec3::Y)
                    && normal_cube(terrain, p)
                    && terrain.block(p + IVec3::Y) == 55;
                let connects = wire_connects(terrain, p, [1, 3, 2, 0][i])
                    || (!normal_cube(terrain, p) && wire_connects(terrain, p - IVec3::Y, -1))
                    || (!normal_cube(terrain, pos + IVec3::Y)
                        && normal_cube(terrain, p)
                        && wire_connects(terrain, p + IVec3::Y, -1));
                mask |= (if up {
                    2
                } else if connects {
                    1
                } else {
                    0
                }) << (i * 2);
            }
        }
        51 => {
            for (i, side) in SIDES
                .into_iter()
                .chain([IVec3::NEG_Y, IVec3::Y])
                .enumerate()
            {
                if flammable(terrain.block(pos + side))
                    || (i == 4 && normal_cube(terrain, pos + side))
                {
                    mask |= 1 << i;
                }
            }
        }
        90 => {
            mask = usize::from(
                terrain.block(pos + IVec3::X) == 90 || terrain.block(pos - IVec3::X) == 90,
            )
        }
        _ => {}
    }
    mask
}
pub(crate) fn shape(id: u8, meta: u8, variant: usize) -> Option<&'static Mesh> {
    let models = models();
    let index =
        models.lookup[usize::from(id)].get(usize::from(meta & 15) * variants(id) + variant)?;
    Some(&models.shapes[*index])
}
/// The boxes a mod's block's item is drawn as (`item` in `oxide.blocks.add`), where it
/// has them for this metadata.
pub fn mod_item_boxes(id: u8, meta: u8) -> Option<&'static [crate::mesh::ShapeBox]> {
    let boxes = crate::content::kind(id)?.item_shape.of(meta);
    (!boxes.is_empty()).then_some(boxes)
}

/// The boxes a stack is drawn as where a mod gave them: a mod's block's item, or a mod's
/// item (`shape` in `oxide.items.add`, by damage up to 15).
pub fn mod_stack_boxes(id: u16, damage: u16) -> Option<&'static [crate::mesh::ShapeBox]> {
    if let Ok(block) = u8::try_from(id) {
        return mod_item_boxes(block, damage as u8);
    }
    let shape = &crate::content::item(id)?.shape;
    let boxes = match u8::try_from(damage) {
        Ok(state) if state < 16 => shape.of(state),
        _ => &shape.boxes,
    };
    (!boxes.is_empty()).then_some(boxes)
}

/// The tile, tint and mode of a face a box leaves as the stack's own: the block's, or the
/// item's icon on the terrain atlas.
pub fn mod_stack_face(id: u16, damage: u16, face: &crate::mesh::Face) -> (u16, [f32; 3], f32) {
    match u8::try_from(id) {
        Ok(block) => crate::mesh::material(block, damage as u8, face),
        Err(_) => (
            crate::content::item(id).map_or(0, |item| item.icon(damage)),
            [1.; 3],
            0.,
        ),
    }
}

/// A stack drawn as a mod's boxes, in the block's own space, faces lit as an item's are.
fn mod_stack_mesh(id: u16, damage: u16, boxes: &[crate::mesh::ShapeBox]) -> Mesh {
    let mut mesh = Mesh::default();
    for part in boxes {
        let (low, high) = (Vec3::from_array(part.low), Vec3::from_array(part.high));
        for (side, face) in crate::mesh::FACES.iter().enumerate() {
            if part.tiles[side] == Some(crate::mesh::NO_FACE) {
                continue;
            }
            let (own, tint, mode) = mod_stack_face(id, damage, face);
            let tile = part.tiles[side].unwrap_or(own);
            let base = mesh.vertices.len() as u32;
            for corner in face.corners {
                let p = low + Vec3::from_array(corner) * (high - low);
                mesh.vertices.push(Vertex {
                    #[cfg(debug_assertions)]
                    prism: Default::default(),
                    position_low: [0.; 3],
                    position: p.to_array(),
                    uv: crate::mesh::face_uv(face.normal, p).map(|v| v.clamp(0., 1.)),
                    tint,
                    shade: face.shade,
                    mode,
                    tile: u32::from(tile),
                });
            }
            mesh.indices
                .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    mesh
}

/// A mod's stack drawn as its boxes, made again whenever the mods' content changes.
pub fn mod_stack_shape(id: u16, damage: u16) -> Option<&'static Mesh> {
    mod_stack_boxes(id, damage)?;
    // By id and damage, damage past 15 as 16.
    static MESHES: crate::content::Table<std::collections::HashMap<(u16, u16), Mesh>> =
        crate::content::Table::new();
    let meshes = MESHES.get(|| {
        let items = crate::content::current()
            .into_iter()
            .flat_map(|content| content.items.keys().copied());
        (1..256_u16)
            .chain(items)
            .flat_map(|id| (0..=16_u16).map(move |damage| (id, damage)))
            .filter_map(|(id, damage)| {
                let boxes = mod_stack_boxes(id, damage)?;
                Some(((id, damage), mod_stack_mesh(id, damage, boxes)))
            })
            .collect()
    });
    meshes.get(&(id, damage.min(16)))
}

/// Whether a stack is drawn as a block is, in three dimensions.
pub fn stack_in_3d(id: u16, damage: u16) -> bool {
    match u8::try_from(id) {
        Ok(block) => item_in_3d(block),
        Err(_) => mod_stack_boxes(id, damage).is_some(),
    }
}

/// The mesh a stack drawn in three dimensions has, where it is not a plain cube.
pub fn stack_shape(id: u16, damage: u16) -> Option<&'static Mesh> {
    match u8::try_from(id) {
        Ok(block) => inventory_shape(block, damage as u8),
        Err(_) => mod_stack_shape(id, damage),
    }
}

pub fn inventory_shape(id: u8, meta: u8) -> Option<&'static Mesh> {
    if mod_item_boxes(id, meta).is_some() {
        return mod_stack_shape(u16::from(id), u16::from(meta & 15));
    }
    if inventory_bounds(id).is_some() {
        // One for each damage value, which picks a slab's texture.
        static ITEMS: crate::content::Table<Vec<Mesh>> = crate::content::Table::new();
        let index = BOUNDED.iter().position(|&i| i == id).unwrap();
        return Some(
            &ITEMS.get(|| {
                BOUNDED
                    .into_iter()
                    .flat_map(|id| (0..16).map(move |meta| (id, meta)))
                    .map(|(id, meta)| {
                        let mut mesh = Mesh::default();
                        for bounds in inventory_bounds(id).unwrap() {
                            let min = Vec3::from_slice(&bounds[..3]);
                            let max = Vec3::from_slice(&bounds[3..]);
                            for face in &crate::mesh::FACES {
                                let (tile, tint, mode) = crate::mesh::material(id, meta, face);
                                let base = mesh.vertices.len() as u32;
                                for corner in face.corners {
                                    let p = min + Vec3::from_array(corner) * (max - min);
                                    mesh.vertices.push(Vertex {
                                        #[cfg(debug_assertions)]
                                        prism: Default::default(),
                                        position_low: [0.; 3],
                                        position: p.to_array(),
                                        uv: crate::mesh::face_uv(face.normal, p),
                                        tint,
                                        shade: face.shade,
                                        mode,
                                        tile: u32::from(tile),
                                    });
                                }
                                mesh.indices.extend([
                                    base,
                                    base + 1,
                                    base + 2,
                                    base,
                                    base + 2,
                                    base + 3,
                                ]);
                            }
                        }
                        mesh
                    })
                    .collect()
            })[index * 16 + usize::from(meta & 15)],
        );
    }
    if id != 85 {
        return shape(id, meta, 0);
    }
    static FENCE: OnceLock<Mesh> = OnceLock::new();
    Some(FENCE.get_or_init(|| {
        let mut mesh = Mesh::default();
        for (min, max) in [
            ([0.375, 0., 0.], [0.625, 1., 0.25]),
            ([0.375, 0., 0.75], [0.625, 1., 1.]),
            ([0.4375, 0.8125, -0.125], [0.5625, 0.9375, 1.125]),
            ([0.4375, 0.3125, -0.125], [0.5625, 0.4375, 1.125]),
        ] {
            let min = Vec3::from_array(min);
            let max = Vec3::from_array(max);
            for face in &crate::mesh::FACES {
                let base = mesh.vertices.len() as u32;
                for corner in face.corners {
                    let p = min + Vec3::from_array(corner) * (max - min);
                    mesh.vertices.push(Vertex {
                        #[cfg(debug_assertions)]
                        prism: Default::default(),
                        position_low: [0.; 3],
                        position: p.to_array(),
                        uv: crate::mesh::face_uv(face.normal, p),
                        tint: [1.; 3],
                        shade: face.shade,
                        mode: 0.,
                        tile: 4,
                    });
                }
                mesh.indices
                    .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
        mesh
    }))
}

/// The blocks `inventory_bounds` has boxes for.
const BOUNDED: [u8; 8] = [44, 53, 67, 70, 72, 77, 78, 96];

/// RenderBlocks.renderBlockOnInventory's stair boxes, and the bounds it draws (the block's
/// own, or Block.setBlockBoundsForItemRender's)
/// for the blocks that are not a whole cube as an item: a slab is its lower half.
/// These are independent of placement metadata and world neighbour state.
pub fn inventory_bounds(id: u8) -> Option<&'static [[f32; 6]]> {
    match id {
        44 => Some(&[[0., 0., 0., 1., 0.5, 1.]]),
        53 | 67 => Some(&[[0., 0., 0., 1., 1., 0.5], [0., 0., 0.5, 1., 0.5, 1.]]),
        70 | 72 => Some(&[[0., 0.375, 0., 1., 0.625, 1.]]),
        77 => Some(&[[0.3125, 0.375, 0.375, 0.6875, 0.625, 0.625]]),
        78 => Some(&[[0., 0., 0., 1., 0.125, 1.]]),
        96 => Some(&[[0., 0.40625, 0., 1., 0.59375, 1.]]),
        _ => None,
    }
}

/// The tile Beta's torch is drawn from.
const TORCH_TILE: u32 = 80;

pub fn append(mesh: &mut Mesh, terrain: &Terrain, pos: IVec3, id: u8, meta: u8) -> bool {
    let meta = if id == 51 {
        (((pos.x + pos.y + pos.z) & 1) | (((pos.x / 2 + pos.y / 2 + pos.z / 2) & 1) << 1)) as u8
    } else {
        meta
    };
    // A torch of a mod's own is Beta's torch, and a pane of one the Nether's portal, each
    // drawn from the mod's tile.
    let own = crate::content::kind(id).and_then(|kind| {
        let tile = u32::from(kind.tiles[usize::from(meta & 15)][0]);
        match kind.shape {
            crate::content::Shape::Torch => Some((50, tile)),
            crate::content::Shape::Pane => Some((90, tile)),
            _ => None,
        }
    });
    let own_tile = own.map(|(_, tile)| tile);
    let pane = own.is_some_and(|(as_block, _)| as_block == 90);
    let own_id = id;
    let (id, across) = match own {
        Some((90, _)) => {
            let joined =
                terrain.block(pos + IVec3::X) == own_id || terrain.block(pos - IVec3::X) == own_id;
            (90, usize::from(joined))
        }
        Some((as_block, _)) => (as_block, 0),
        None => (id, variant(terrain, pos, id)),
    };
    let Some(shape) = shape(id, if pane { 0 } else { meta }, across) else {
        return false;
    };
    for quad in shape.vertices.as_chunks::<4>().0 {
        let p = quad.map(|v| Vec3::from_array(v.position));
        let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        if id == 90 {
            let across_x = across == 0;
            if (if across_x {
                normal.x.abs()
            } else {
                normal.z.abs()
            }) < 0.999
            {
                continue;
            }
            if terrain.block(pos + normal.round().as_ivec3()) == own_id {
                continue;
            }
        }
        let axis = normal.abs().max_element();
        let mut light_pos = pos;
        let mut boundary = false;
        if axis > 0.999 {
            let n = normal.round().as_ivec3();
            let edge = if n.element_sum() > 0 { 1. } else { 0. };
            let a = if n.x != 0 {
                0
            } else if n.y != 0 {
                1
            } else {
                2
            };
            if p.iter().all(|p| (p[a] - edge).abs() < 1e-6) {
                if crate::block::material::is_opaque_cube(terrain.block(pos + n)) {
                    continue;
                }
                light_pos += n;
                boundary = true;
            }
        }
        let base = mesh.vertices.len() as u32;
        let light = if id == 85 && axis > 0.999 {
            // RenderBlocks.renderBlockFence draws its post and rails with
            // renderStandardBlock, so each face is lit as a cube's is: from the cell it
            // faces, with smooth lighting's corners, whatever the box's bounds.
            let min = p.into_iter().reduce(Vec3::min).unwrap();
            let size = (p.into_iter().reduce(Vec3::max).unwrap() - min).max(Vec3::splat(1e-6));
            let corners = p.map(|p| ((p - min) / size).to_array());
            terrain.face_light_corners(pos, id, normal.round().as_ivec3(), &corners, !boundary)
        } else {
            [[terrain.brightness_sample(light_pos, id); 4]; 4]
        };
        for (v, samples) in quad.iter().zip(light) {
            let mut v = *v;
            v.position = (pos.as_vec3() + Vec3::from_array(v.position)).to_array();
            if let Some(tile) = own_tile {
                v.tile = tile;
                if v.mode == 16. {
                    // Beta's torch addresses its own tile in the whole atlas: the same place
                    // on the mod's.
                    let rows = crate::assets::ATLAS_ROWS as f32;
                    let (dx, dy) = (
                        tile as f32 % 16. - TORCH_TILE as f32 % 16.,
                        (tile / 16) as f32 - (TORCH_TILE / 16) as f32,
                    );
                    v.uv = [v.uv[0] + dx / 16., v.uv[1] + dy / rows];
                }
            }
            (v.shade, v.tile) = crate::mesh::Vertex::gpu_lit(1., samples, v.tile);
            if pane {
                // The mod's own picture, seen through as ice is.
                v.mode = 40.;
            } else if id == 90 {
                v.mode = 19.;
            }
            mesh.vertices.push(v);
        }
        mesh.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    true
}

#[cfg(test)]
mod tests;
