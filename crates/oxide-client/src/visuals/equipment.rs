//! RenderPlayer/RenderBiped attachment transforms and ItemRenderer sprite extrusion.
use crate::{inventory::ItemStack, mesh::Mesh};
use glam::{Mat4, Vec3};
use std::sync::{Arc, Mutex, OnceLock};

fn flags(id: u16) -> (bool, bool) {
    static FLAGS: OnceLock<Vec<(u16, bool, bool)>> = OnceLock::new();
    FLAGS
        .get_or_init(|| {
            serde_json::from_str(include_str!("../../../../data/vanilla-equipment.json")).unwrap()
        })
        .iter()
        .find(|f| f.0 == id)
        // A mod's tool is held by its handle, as Beta's are.
        .map_or_else(
            || {
                let held = crate::content::item(id).is_some_and(|item| item.handheld);
                (held, false)
            },
            |f| (f.1, f.2),
        )
}
pub fn rotates_in_first_person(id: u16) -> bool {
    flags(id).1
}
pub fn in_3d(stack: ItemStack) -> bool {
    stack.id != 0 && crate::special_blocks::stack_in_3d(stack.id, stack.damage)
}
#[cfg(test)]
pub fn hand_transform(stack: ItemStack, player: bool) -> Mat4 {
    hand_transform_using(stack, player, crate::item_use::Held::default())
}
/// `hand_transform` of a body that may be using what it holds.
pub fn hand_transform_using(
    stack: ItemStack,
    player: bool,
    held: crate::item_use::Held,
) -> Mat4 {
    let t = |x, y, z| Mat4::from_translation(Vec3::new(x, y, z));
    let s = |x, y, z| Mat4::from_scale(Vec3::new(x, y, z));
    let rx = |a: f32| Mat4::from_rotation_x(a.to_radians());
    let ry = |a: f32| Mat4::from_rotation_y(a.to_radians());
    let rz = |a: f32| Mat4::from_rotation_z(a.to_radians());
    let grip = t(-1. / 16., 7. / 16., 1. / 16.);
    if in_3d(stack) {
        grip * t(0., 3. / 16., -5. / 16.) * rx(20.) * ry(45.) * s(0.375, -0.375, 0.375)
    } else if let Some(bow) = held.bow(stack) {
        grip * bow
    } else if flags(stack.id).0 {
        grip * if player && flags(stack.id).1 {
            rz(180.) * t(0., -2. / 16., 0.)
        } else {
            Mat4::IDENTITY
        } * held.blocking()
            * t(0., 3. / 16., 0.)
            * s(0.625, -0.625, 0.625)
            * rx(-100.)
            * ry(45.)
    } else {
        grip * t(0.25, 3. / 16., -3. / 16.) * s(0.375, 0.375, 0.375) * rz(60.) * rx(-90.) * rz(20.)
    }
}
pub fn append(mesh: &mut Mesh, stack: ItemStack, frame: Mat4, brightness: f32) {
    append_drawn(mesh, stack, None, frame, brightness);
}
/// `append`, with another tile of the terrain atlas in the picture's place: a drawn bow's.
pub fn append_drawn(
    mesh: &mut Mesh,
    stack: ItemStack,
    drawn: Option<u32>,
    mut frame: Mat4,
    brightness: f32,
) {
    // A lamp whose light a mod has coloured shines held or worn as it does placed.
    let brightness = crate::mesh::own_light(stack.id, brightness);
    if stack.id == 0
        || (stack.id < 256 && crate::registry::block(stack.id as u8).is_none())
        || (stack.id >= 256 && crate::hud::item_picture(stack).is_none())
    {
        return;
    }
    if in_3d(stack) {
        if let Some(shape) = crate::special_blocks::stack_shape(stack.id, stack.damage) {
            let mut shape = shape.clone();
            for v in &mut shape.vertices {
                v.position = frame
                    .transform_point3(Vec3::from_array(v.position) - Vec3::splat(0.5))
                    .to_array();
                v.shade *= brightness;
            }
            // The attachment's Y flip reverses winding.
            if frame.determinant() < 0. {
                for tri in shape.indices.as_chunks_mut::<3>().0 {
                    tri.swap(1, 2);
                }
            }
            mesh.append(shape);
        } else {
            let start = mesh.indices.len();
            crate::object_mesh::block_cube(
                mesh,
                stack.id as u8,
                stack.damage as u8,
                frame,
                brightness,
            );
            if frame.determinant() < 0. {
                for tri in mesh.indices[start..].as_chunks_mut::<3>().0 {
                    tri.swap(1, 2);
                }
            }
        }
        return;
    }
    let (tile, on_terrain) = drawn
        .map(|tile| (tile, true))
        .or_else(|| crate::hud::item_picture(stack))
        .unwrap_or((0, stack.id < 256));
    let mode = if on_terrain { 16. } else { 17. };
    frame = frame
        * Mat4::from_translation(Vec3::new(0., -0.3, 0.))
        * Mat4::from_scale(Vec3::splat(1.5))
        * Mat4::from_rotation_y(50_f32.to_radians())
        * Mat4::from_rotation_z(335_f32.to_radians())
        * Mat4::from_translation(Vec3::new(-15. / 16., -1. / 16., 0.));
    let start = mesh.vertices.len();
    append_sprite(mesh, tile, mode, frame, brightness);
    tint_item(mesh, start, stack.id);
    crate::enchanting_table::glint(mesh, start, stack);
}

/// Lays the colour of a flat item that has one (a vine's, a lily pad's) on what was drawn of
/// it since `start`.
pub(crate) fn tint_item(mesh: &mut Mesh, start: usize, id: u16) {
    let Some(tint) = crate::late_blocks::item_tint(id) else {
        return;
    };
    for vertex in &mut mesh.vertices[start..] {
        vertex.tint = std::array::from_fn(|i| vertex.tint[i] * tint[i]);
    }
}

/// ItemRenderer.renderItemIn2D's sprite of `tile` where `frame` puts it: a unit square from
/// the origin, a sixteenth thick behind it, read the right way round from behind. Its sides
/// are cut as finely as the textures in use are drawn (`set_sprite_pixels`).
pub(crate) fn append_sprite(mesh: &mut Mesh, tile: u32, mode: f32, frame: Mat4, brightness: f32) {
    // The sprite's quads are the same for every item and every frame; only where they stand,
    // their light and their tile differ. A crowd of skeletons draws one for each bow.
    let flipped = frame.determinant() < 0.;
    // Mode 16 draws from the terrain atlas, which has `ATLAS_ROWS` rows; 17 from the items.
    let rows = if mode == 16. {
        crate::assets::ATLAS_ROWS as f32
    } else {
        16.
    };
    let corner = [(tile % 16) as f32 / 16., (tile / 16) as f32 / rows];
    let pixels = sprite_pixels(mode == 16.);
    let quads = sprite_quads(pixels, strips_seen(pixels, frame));
    mesh.vertices.reserve(quads.len() * 4);
    mesh.indices.reserve(quads.len() * 6);
    for &(points, uv) in quads.iter() {
        let mut points = points.map(|p| frame.transform_point3(Vec3::from_array(p)));
        // The whole tile, where ItemRenderer stops 15.99 pixels across its 16: that leaves
        // the picture's pixels out of step with their sides, by a hundredth of a pixel at
        // the far edge and by a good part of one in an HD pack.
        let mut uv = uv.map(|[u, v]| [corner[0] + u / 16., corner[1] + v / rows]);
        if flipped {
            points.reverse();
            uv.reverse();
        }
        let normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize_or_zero();
        crate::object_mesh::quad(
            mesh,
            points,
            uv,
            mode,
            0,
            [brightness; 3],
            crate::lighting::model_light(normal),
        );
    }
}

/// A quad's corners in the sprite's own space, and where in its tile each draws from.
type SpriteQuad = ([[f32; 3]; 4], [[f32; 2]; 4]);

/// The pixels across and down one sprite of the items sheet, then of the terrain atlas, as
/// the textures in use have them: 16 unless a texture pack draws them finer.
#[cfg(not(test))]
static SPRITE_PIXELS: [std::sync::atomic::AtomicU32; 4] =
    [const { std::sync::atomic::AtomicU32::new(16) }; 4];
// A test chooses for itself alone: tests run side by side.
#[cfg(test)]
thread_local! {
    static SPRITE_PIXELS: std::cell::Cell<[[u32; 2]; 2]> =
        const { std::cell::Cell::new([[16; 2]; 2]) };
}

/// Tells the sprites how finely the textures in use are drawn: the pixels across and down
/// one sprite of the items sheet, then of the terrain atlas. A sprite's sides are cut to
/// them from now on, so that an HD pack's outline is closed all the way round.
pub fn set_sprite_pixels(pixels: [[u32; 2]; 2]) {
    // A UI sheet is 4096 pixels a side at most, sixteen sprites across.
    let pixels = pixels.map(|sheet| sheet.map(|side| side.clamp(1, 256)));
    #[cfg(not(test))]
    for (kept, side) in SPRITE_PIXELS.iter().zip(pixels.as_flattened()) {
        kept.store(*side, std::sync::atomic::Ordering::Relaxed);
    }
    #[cfg(test)]
    SPRITE_PIXELS.with(|kept| kept.set(pixels));
}

fn sprite_pixels(terrain: bool) -> [u32; 2] {
    #[cfg(not(test))]
    return [0, 1].map(|axis| {
        SPRITE_PIXELS[usize::from(terrain) * 2 + axis].load(std::sync::atomic::Ordering::Relaxed)
    });
    #[cfg(test)]
    SPRITE_PIXELS.with(|kept| kept.get()[usize::from(terrain)])
}

/// The strips across and up a sprite `pixels` across and down needs where `frame` puts it.
/// Up close that is one for each pixel. A world's mesh is built about the viewer, so the
/// sprite's place tells how far off it is, and from further off its pixels run together on
/// the screen: the strips are halved for as long as each stays about a screen pixel wide,
/// down to Beta's 16. A pile of drops across a room costs little more than it did. A model
/// built about its own origin, as the inventory's is, stands close and keeps every strip.
fn strips_seen(pixels: [u32; 2], frame: Mat4) -> [u32; 2] {
    // Screen pixels to a radian, at 70 degrees over 1440 pixels, to which any other window
    // is near enough.
    const DETAIL: f32 = 1024.;
    let across = frame
        .transform_vector3(Vec3::X)
        .length()
        .max(frame.transform_vector3(Vec3::Y).length());
    let away = frame
        .transform_point3(Vec3::new(0.5, 0.5, -1. / 32.))
        .length();
    let wanted = across / away * DETAIL;
    pixels.map(|pixels| {
        let mut strips = pixels;
        while strips.is_multiple_of(2) && strips / 2 >= 16 && (strips / 2) as f32 >= wanted {
            strips /= 2;
        }
        strips
    })
}

/// ItemRenderer.renderItemIn2D: the sprite's front and back, a sixteenth apart, and the
/// strips between them that give its rows and columns of pixels their sides: 64 of them for
/// Beta's 16 pixels (`sprite_quads_into`). Each shape is worked out once and kept.
fn sprite_quads(pixels: [u32; 2], strips: [u32; 2]) -> Arc<[SpriteQuad]> {
    type Kept = ([[u32; 2]; 2], Arc<[SpriteQuad]>);
    static QUADS: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
    let mut kept = QUADS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, quads)) = kept.iter().find(|(shape, _)| *shape == [pixels, strips]) {
        return quads.clone();
    }
    let mut quads = Vec::with_capacity(2 + 2 * (strips[0] + strips[1]) as usize);
    sprite_quads_into(pixels, strips, &mut |points, uv| quads.push((points, uv)));
    let quads: Arc<[SpriteQuad]> = quads.into();
    kept.push(([pixels, strips], quads.clone()));
    quads
}

/// The sprite's quads when it is `pixels` across and down and has `strips` strips across and
/// up it. A strip is a whole number of pixels wide, and each of its two sides reads the row
/// or column of pixels it stands against, so a side is never drawn where the picture beside
/// it is clear.
fn sprite_quads_into(
    pixels: [u32; 2],
    strips: [u32; 2],
    quad: &mut impl FnMut([[f32; 3]; 4], [[f32; 2]; 4]),
) {
    quad(
        [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        [[1., 1.], [0., 1.], [0., 0.], [1., 0.]],
    );
    quad(
        [
            [0., 1., -1. / 16.],
            [1., 1., -1. / 16.],
            [1., 0., -1. / 16.],
            [0., 0., -1. / 16.],
        ],
        [[1., 0.], [0., 0.], [0., 1.], [1., 1.]],
    );
    // Where the two sides of strip `i` of an axis stand, and what they read. Entities draw
    // without face culling, where Beta culls the strip faces turned away, and need none: a
    // side shows only where its own pixels are solid, and where the pixels on both sides of
    // an edge are solid the two sides there are inside the sprite, out of sight. Each side
    // stands exactly on its pixels' edge, where the faces' own pixels end: set any way out
    // from it, a side stands proud of the picture as a lip round every pixel, with a chink
    // between it and the face for the world behind to show through.
    let strip = |axis: usize, i: u32| {
        let (pixels, strips) = (pixels[axis] as f32, strips[axis] as f32);
        let wide = pixels / strips;
        (
            i as f32 / strips,
            (i + 1) as f32 / strips,
            1. - (i as f32 * wide + 0.5) / pixels,
            1. - ((i + 1) as f32 * wide - 0.5) / pixels,
        )
    };
    for i in 0..strips[0].max(strips[1]) {
        if i < strips[0] {
            let (p, q, tp, tq) = strip(0, i);
            quad(
                [
                    [p, 0., -1. / 16.],
                    [p, 0., 0.],
                    [p, 1., 0.],
                    [p, 1., -1. / 16.],
                ],
                [[tp, 1.], [tp, 1.], [tp, 0.], [tp, 0.]],
            );
            quad(
                [
                    [q, 1., -1. / 16.],
                    [q, 1., 0.],
                    [q, 0., 0.],
                    [q, 0., -1. / 16.],
                ],
                [[tq, 0.], [tq, 0.], [tq, 1.], [tq, 1.]],
            );
        }
        if i < strips[1] {
            let (p, q, tp, tq) = strip(1, i);
            quad(
                [
                    [0., q, 0.],
                    [1., q, 0.],
                    [1., q, -1. / 16.],
                    [0., q, -1. / 16.],
                ],
                [[1., tq], [0., tq], [0., tq], [1., tq]],
            );
            quad(
                [
                    [1., p, 0.],
                    [0., p, 0.],
                    [0., p, -1. / 16.],
                    [1., p, -1. / 16.],
                ],
                [[0., tp], [1., tp], [1., tp], [0., tp]],
            );
        }
    }
}

#[cfg(test)]
mod tests;
