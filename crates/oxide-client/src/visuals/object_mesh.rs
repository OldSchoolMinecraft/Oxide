//! Dedicated Beta object models and tile-entity signs.
use crate::{
    assets::Skin,
    mesh::{Mesh, Vertex},
    terrain::Terrain,
};
use glam::{DVec3, IVec3, Mat4, Quat, Vec3};
use std::{collections::BTreeMap, sync::OnceLock};

struct Capture {
    models: BTreeMap<String, Vec<[[f32; 5]; 4]>>,
    art: Vec<(String, u16, u16, u16, u16)>,
}
fn capture() -> &'static Capture {
    static DATA: OnceLock<Capture> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut raw: serde_json::Value =
            serde_json::from_str(include_str!("../../../../data/vanilla-object-models.json"))
                .expect("original object model capture");
        Capture {
            models: serde_json::from_value(raw["models"].take()).unwrap(),
            art: serde_json::from_value(raw["art"].take()).unwrap(),
        }
    })
}
/// EnumArt in Java's order: title, width and height in pixels, then where it is on kz.png.
pub(crate) fn arts() -> &'static [(String, u16, u16, u16, u16)] {
    &capture().art
}
pub(crate) fn quad(
    mesh: &mut Mesh,
    points: [Vec3; 4],
    uv: [[f32; 2]; 4],
    mode: f32,
    tile: u32,
    tint: [f32; 3],
    shade: f32,
) {
    let base = mesh.vertices.len() as u32;
    for (p, uv) in points.into_iter().zip(uv) {
        mesh.vertices.push(Vertex {
            #[cfg(debug_assertions)]
            prism: Default::default(),
            position_low: [0.; 3],
            position: p.to_array(),
            uv,
            tint,
            shade,
            mode,
            tile,
        });
    }
    mesh.indices
        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
}
pub(crate) fn model(mesh: &mut Mesh, name: &str, skin: Skin, transform: Mat4, brightness: f32) {
    for face in &capture().models[name] {
        let points = face.map(|p| transform.transform_point3(Vec3::new(p[0], p[1], p[2])));
        let normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize_or_zero();
        quad(
            mesh,
            points,
            face.map(|p| [p[3], p[4]]),
            14.,
            skin as u32,
            [brightness; 3],
            crate::lighting::model_light(normal),
        );
    }
}
pub(crate) fn sign_frame(pos: Vec3, id: u8, meta: u8) -> Mat4 {
    let yaw = if id == 63 {
        -f32::from(meta & 15) * std::f32::consts::TAU / 16.
    } else {
        match meta {
            2 => -std::f32::consts::PI,
            4 => -std::f32::consts::FRAC_PI_2,
            5 => std::f32::consts::FRAC_PI_2,
            _ => 0.,
        }
    };
    let mut frame =
        Mat4::from_translation(pos + Vec3::new(0.5, 0.5, 0.5)) * Mat4::from_rotation_y(yaw);
    if id == 68 {
        frame *= Mat4::from_translation(Vec3::new(0., -5. / 16., -7. / 16.));
    }
    frame
}
pub fn sign(mesh: &mut Mesh, terrain: &Terrain, pos: IVec3, id: u8, meta: u8) {
    let start = mesh.vertices.len();
    let frame = sign_frame(Vec3::ZERO, id, meta)
        * Mat4::from_scale(Vec3::new(1., -1., -1.) * (2. / 3. / 16.));
    let brightness = terrain.brightness(pos, id);
    model(mesh, "signBoard", Skin::Sign, frame, brightness);
    if id == 63 {
        model(mesh, "signStick", Skin::Sign, frame, brightness);
    }
    // Transform the board locally before splitting its world position. Building
    // the matrix at world coordinates rounds away the gap in front of the text.
    for v in &mut mesh.vertices[start..] {
        let world = pos.as_dvec3() + Vec3::from_array(v.position).as_dvec3();
        let high = world.as_vec3();
        v.position = high.to_array();
        v.position_low = (world - high.as_dvec3()).as_vec3().to_array();
    }
}
fn append_sign_text(
    mesh: &mut Mesh,
    terrain: &Terrain,
    pos_key: (i32, i32, i32),
    lines: &[String; 4],
    origin: DVec3,
    widths: &[u8; 256],
) {
    let (x, y, z) = pos_key;
    let pos = IVec3::new(x, y, z);
    let (id, meta) = terrain.block_state(pos);
    if !matches!(id, 63 | 68) {
        return;
    }
    let frame = sign_frame((pos.as_dvec3() - origin).as_vec3(), id, meta)
        * Mat4::from_translation(Vec3::new(0., 1. / 3., 0.07 * 2. / 3.))
        * Mat4::from_scale(Vec3::new(1., -1., 1.) / 90.);
    // Font sampling does not use tile. Store the chunk-local block anchor so
    // every vertex of a sign makes the same range-culling decision.
    let local = (pos.as_dvec3() - origin).as_ivec3();
    let anchor =
        (local.x as u32 & 255) | ((local.y as u32 & 255) << 8) | ((local.z as u32 & 255) << 16);
    let mut b = crate::hud::Builder {
        mesh: Mesh::default(),
        scale: 1.,
        glyph_widths: widths,
    };
    for (i, line) in lines.iter().enumerate() {
        b.text_plain(
            line,
            -(b.width(line) / 2.).floor(),
            (i as f32) * 10. - 20.,
            [0.; 3],
        );
    }
    // A shader pack's inputs: the glyph's place in the font, black, the
    // light at the sign and TileEntitySignRenderer's normal.
    #[cfg(debug_assertions)]
    let (light, normal) = (
        terrain
            .prism_light(pos)
            .map_or([0, 255], |light| light.map(|level| level * 17)),
        frame
            .transform_vector3(Vec3::NEG_Z)
            .normalize_or_zero()
            .extend(0.)
            .to_array()
            .map(|axis| (axis * 127.).round() as i8),
    );
    for v in &mut b.mesh.vertices {
        v.position = frame
            .transform_point3(Vec3::from_array(v.position))
            .to_array();
        v.mode = 13.;
        v.tile = anchor;
        #[cfg(debug_assertions)]
        {
            v.prism.atlas_uv = v.uv;
            v.prism.color = [0, 0, 0, 255];
            v.prism.light = light;
            v.prism.normal = normal;
            v.prism.material = f32::from(id);
        }
    }
    mesh.append(b.mesh);
}
pub fn sign_text_chunk(
    terrain: &Terrain,
    key: crate::terrain::ChunkPos,
    origin: DVec3,
    widths: &[u8; 256],
) -> Mesh {
    let mut mesh = Mesh::default();
    for (pos, lines) in terrain.signs_in(key) {
        append_sign_text(&mut mesh, terrain, pos, lines, origin, widths);
    }
    mesh
}
#[cfg(test)]
pub fn sign_text(mesh: &mut Mesh, terrain: &Terrain, origin: DVec3, widths: &[u8; 256]) {
    for (pos, lines) in terrain.all_signs() {
        append_sign_text(mesh, terrain, pos, lines, origin, widths);
    }
}
/// `angles` are the yaw, pitch and the roll of a vehicle just hit.
pub fn vehicle(mesh: &mut Mesh, kind: u8, pos: Vec3, angles: (f32, f32, f32), brightness: f32) {
    let (yaw, pitch, rock) = angles;
    let frame = Mat4::from_translation(pos)
        * Mat4::from_rotation_y(std::f32::consts::PI - yaw)
        * Mat4::from_rotation_z(-pitch)
        * Mat4::from_rotation_x(rock);
    model(
        mesh,
        if kind == 1 { "boat" } else { "cart" },
        if kind == 1 { Skin::Boat } else { Skin::Cart },
        frame * Mat4::from_scale(Vec3::new(-1., -1., 1.) / 16.),
        brightness,
    );
    if matches!(kind, 11 | 12) {
        block_cube(
            mesh,
            if kind == 11 { 54 } else { 61 },
            0,
            frame
                * Mat4::from_scale(Vec3::splat(0.75))
                * Mat4::from_translation(Vec3::new(0., 5. / 16., 0.))
                * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2),
            brightness,
        );
    }
}
/// A block as an item or an entity, lit by `brightness`. The light goes with each face's
/// shade and not with its tint: a grass block's side takes its tint for the overlay alone,
/// and the dirt under the overlay is lit by the shade.
pub(crate) fn block_cube(mesh: &mut Mesh, id: u8, meta: u8, frame: Mat4, brightness: f32) {
    for face in &crate::mesh::FACES {
        let (tile, tint, mode) = crate::mesh::material(id, meta, face);
        let points = face
            .corners
            .map(|p| frame.transform_point3(Vec3::from_array(p) - Vec3::splat(0.5)));
        quad(
            mesh,
            points,
            face.corners
                .map(|p| crate::mesh::face_uv(face.normal, p.into())),
            mode,
            u32::from(tile),
            tint,
            face.shade * brightness,
        );
    }
}
/// `light` gives the brightness of the tile centred `(x, y)` pixels from the middle.
pub fn painting(
    mesh: &mut Mesh,
    title: &str,
    pos: Vec3,
    yaw: f32,
    light: impl Fn(f32, f32) -> f32,
) {
    let art = capture()
        .art
        .iter()
        .find(|a| a.0 == title)
        .unwrap_or(&capture().art[0]);
    let (_, width, height, u, v) = *art;
    let frame = Mat4::from_translation(pos)
        * Mat4::from_rotation_y(yaw)
        * Mat4::from_scale(Vec3::splat(1. / 16.));
    for x in 0..width / 16 {
        for y in 0..height / 16 {
            let x0 = -(width as f32) / 2. + f32::from(x * 16);
            let x1 = x0 + 16.;
            let y0 = -(height as f32) / 2. + f32::from(y * 16);
            let y1 = y0 + 16.;
            let u0 = f32::from(u + width - (x + 1) * 16) / 256.;
            let u1 = u0 + 1. / 16.;
            let v1 = f32::from(v + height - y * 16) / 256.;
            let v0 = v1 - 1. / 16.;
            // RenderPainting: each tile takes the light of the block at its own centre.
            let brightness = light((x0 + x1) / 2., (y0 + y1) / 2.);
            // Beta's normals, as GL lit them: the edge normals point inwards.
            let normals = [
                Vec3::NEG_Z,
                Vec3::Z,
                Vec3::NEG_Y,
                Vec3::Y,
                Vec3::NEG_X,
                Vec3::X,
            ];
            let faces = [
                (
                    [
                        [x1, y0, -0.5],
                        [x0, y0, -0.5],
                        [x0, y1, -0.5],
                        [x1, y1, -0.5],
                    ],
                    [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
                ),
                (
                    [[x1, y1, 0.5], [x0, y1, 0.5], [x0, y0, 0.5], [x1, y0, 0.5]],
                    [[0.75, 0.], [0.8125, 0.], [0.8125, 0.0625], [0.75, 0.0625]],
                ),
                (
                    [[x1, y1, -0.5], [x0, y1, -0.5], [x0, y1, 0.5], [x1, y1, 0.5]],
                    [
                        [0.75, 0.001953125],
                        [0.8125, 0.001953125],
                        [0.8125, 0.001953125],
                        [0.75, 0.001953125],
                    ],
                ),
                (
                    [[x1, y0, 0.5], [x0, y0, 0.5], [x0, y0, -0.5], [x1, y0, -0.5]],
                    [
                        [0.75, 0.001953125],
                        [0.8125, 0.001953125],
                        [0.8125, 0.001953125],
                        [0.75, 0.001953125],
                    ],
                ),
                (
                    [[x1, y1, 0.5], [x1, y0, 0.5], [x1, y0, -0.5], [x1, y1, -0.5]],
                    [
                        [(385. / 512.), 0.],
                        [(385. / 512.), 0.0625],
                        [(385. / 512.), 0.0625],
                        [(385. / 512.), 0.],
                    ],
                ),
                (
                    [[x0, y1, -0.5], [x0, y0, -0.5], [x0, y0, 0.5], [x0, y1, 0.5]],
                    [
                        [(385. / 512.), 0.],
                        [(385. / 512.), 0.0625],
                        [(385. / 512.), 0.0625],
                        [(385. / 512.), 0.],
                    ],
                ),
            ];
            for ((p, uv), normal) in faces.into_iter().zip(normals) {
                quad(
                    mesh,
                    p.map(|p| frame.transform_point3(p.into())),
                    uv,
                    14.,
                    Skin::Art as u32,
                    [brightness; 3],
                    crate::lighting::model_light(frame.transform_vector3(normal).normalize()),
                );
            }
        }
    }
}
/// RenderPainting's light sample: the block under a tile's centre, `(x, y)` pixels along
/// and up the painting from its middle, which faces `direction` (0 north to 3 east).
fn painting_tile(centre: DVec3, direction: u8, x: f32, y: f32) -> IVec3 {
    let along = match direction {
        0 => DVec3::X,
        1 => DVec3::NEG_Z,
        2 => DVec3::NEG_X,
        _ => DVec3::Z,
    };
    (centre + along * f64::from(x / 16.) + DVec3::Y * f64::from(y / 16.))
        .floor()
        .as_ivec3()
}
#[allow(clippy::too_many_arguments)]
pub fn sprite(
    mesh: &mut Mesh,
    pos: Vec3,
    view: Vec3,
    size: f32,
    bottom: f32,
    uv: [f32; 4],
    mode: f32,
    tile: u32,
    brightness: f32,
) {
    let view = view.normalize_or_zero();
    let right = view.cross(Vec3::Y).normalize_or_zero();
    let right = if right.length_squared() < 0.5 {
        Vec3::X
    } else {
        right
    };
    let up = right.cross(view).normalize_or_zero();
    let p = [
        [-0.5, bottom],
        [0.5, bottom],
        [0.5, bottom + 1.],
        [-0.5, bottom + 1.],
    ]
    .map(|[x, y]| pos + (right * x + up * y) * size);
    let [u, v, w, h] = uv;
    quad(
        mesh,
        p,
        [[u, v + h], [u + w, v + h], [u + w, v], [u, v]],
        mode,
        tile,
        [brightness; 3],
        1.,
    );
}

#[cfg(not(test))]
static ITEMS_3D: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// A test chooses for itself alone: tests run side by side.
#[cfg(test)]
thread_local! {
    static ITEMS_3D: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Chooses how a dropped item that isn't a block is drawn from now on: release 1.12's sprite
/// with a thickness, turning, or Beta's flat one facing the viewer.
pub fn set_items_3d(on: bool) {
    #[cfg(not(test))]
    ITEMS_3D.store(on, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    ITEMS_3D.with(|choice| choice.set(on));
}

fn items_3d() -> bool {
    #[cfg(not(test))]
    return ITEMS_3D.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    ITEMS_3D.with(std::cell::Cell::get)
}

/// Returns true for every nonliving entity, including unsupported future IDs.
pub fn append_entity(
    mesh: &mut Mesh,
    entity: &crate::entities::Entity,
    now: web_time::Instant,
    terrain: Option<&Terrain>,
    origin: DVec3,
    view: Vec3,
) -> bool {
    use crate::entities::Kind;
    let (world, yaw) = entity.transform(now);
    let pos = (world - origin).as_vec3();
    // An arrow keeps its shape and its light between frames.
    if let Kind::Object { kind: 60 } = entity.kind {
        let turn = (yaw, entity.model_angles(now).pitch);
        let mut look = entity.arrow_look.borrow_mut();
        ArrowLook::append(&mut look, mesh, entity, terrain, pos, turn);
        return true;
    }
    let mut brightness = terrain.map_or(1., |t| crate::lighting::entity_brightness(t, entity));
    // A lamp whose light a mod has coloured shines dropped as it does placed, by its own light.
    if let Kind::Item { id, .. } = entity.kind {
        brightness = crate::mesh::own_light(u16::try_from(id).unwrap_or(0), brightness);
    }
    if entity.drop_motion.landed && matches!(entity.kind, Kind::Object { kind: 70 | 71 }) {
        return true;
    }
    let drawn = mesh.vertices.len();
    match &entity.kind {
        Kind::Object { kind: 2 } => {
            // Its picture, and the turn of its colours, which the world counts.
            let (which, ticks, _) = entity.rock;
            let ticks = ticks as f32 + entity.partial_tick(now);
            crate::enchanting_table::orb(mesh, pos, view, (which, ticks), brightness);
        }
        Kind::Painting {
            title, direction, ..
        } => {
            let centre = entity.current_position();
            painting(mesh, title, pos, yaw, |x, y| {
                terrain.map_or(1., |t| {
                    t.brightness(painting_tile(centre, *direction, x, y), 0)
                })
            })
        }
        Kind::Object {
            kind: kind @ (1 | 10..=12),
            ..
        } => {
            let (position, yaw, pitch) = if *kind != 1 {
                terrain.and_then(|t| cart_pose(t, world)).unwrap_or((
                    world,
                    yaw,
                    entity.model_angles(now).pitch,
                ))
            } else {
                (world, yaw, entity.model_angles(now).pitch)
            };
            vehicle(
                mesh,
                *kind,
                (position - origin).as_vec3(),
                (yaw, pitch, entity.rock_angle(now).to_radians()),
                brightness,
            );
        }
        Kind::Object {
            kind: kind @ (50 | 70 | 71),
            ..
        } => {
            let id = match kind {
                50 => 46,
                70 => 12,
                _ => 13,
            };
            let fuse = 80. - now.saturating_duration_since(entity.created).as_secs_f32() * 20.;
            let scale = if *kind == 50 {
                1. + (1. - (fuse + 1.) / 10.).clamp(0., 1.).powi(4) * 0.3
            } else {
                1.
            };
            let start = mesh.vertices.len();
            let falling = *kind != 50 && terrain.is_some();
            block_cube(
                mesh,
                id,
                0,
                Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(scale)),
                if falling { 1. } else { brightness },
            );
            // RenderBlocks.renderBlockFallingSand: each face lit by the block beside it, never
            // darker than the block it's in.
            if falling && let Some(t) = terrain {
                let cell = entity.current_position().floor().as_ivec3();
                let own = t.brightness(cell, 0);
                for (i, face) in crate::mesh::FACES.iter().enumerate() {
                    let light = t.brightness(cell + face.normal, 0).max(own);
                    for v in &mut mesh.vertices[start + i * 4..start + i * 4 + 4] {
                        v.shade *= light;
                    }
                }
            }
            if *kind == 50 && (fuse.max(0.).ceil() as u32 / 5).is_multiple_of(2) {
                for v in &mut mesh.vertices[start..] {
                    v.mode = 38.;
                    v.tint = [(1. - (fuse + 1.) / 100.) * 0.8; 3];
                }
            }
        }
        Kind::Object {
            kind: kind @ (14 | 15),
            ..
        } => {
            // RenderSnowball of a thrown ender pearl or an eye of ender.
            let stack = crate::inventory::ItemStack {
                id: if *kind == 14 {
                    crate::late::ENDER_PEARL
                } else {
                    crate::late::EYE_OF_ENDER
                },
                damage: 0,
                count: 1,
                enchants: Default::default(),
            };
            if let Some(tile) = crate::hud::terrain_item_tile(stack) {
                let [u, v] = crate::assets::atlas_uv(tile, 0., 0.);
                let source = [u, v, 1. / 16., 1. / crate::assets::ATLAS_ROWS as f32];
                // EntityEnderEye.getEntityBrightness: an eye shines by itself.
                let light = if *kind == 15 { 1. } else { brightness };
                sprite(mesh, pos, view, 0.5, -0.25, source, 16., 0, light);
            }
        }
        Kind::Object {
            kind: kind @ (61..=63),
            ..
        } => {
            let tile = crate::hud::item_tile(crate::inventory::ItemStack {
                id: if *kind == 62 { 344 } else { 332 },
                damage: 0,
                count: 1,
                enchants: Default::default(),
            })
            .unwrap();
            sprite(
                mesh,
                pos,
                view,
                if *kind == 63 { 2. } else { 0.5 },
                -0.25,
                [
                    (tile % 16) as f32 / 16.,
                    (tile / 16) as f32 / 16.,
                    1. / 16.,
                    1. / 16.,
                ],
                17.,
                0,
                brightness,
            );
        }
        // RenderFireball at 0.5, of Release 1.0's own picture of a fireball.
        Kind::Object { kind: 64, .. } => {
            let [u, v] = crate::assets::atlas_uv(u32::from(crate::assets::late_textures::ITEM_PAGE) + 46, 0., 0.);
            let uv = [u, v, 1. / 16., 1. / crate::assets::ATLAS_ROWS as f32];
            sprite(mesh, pos, view, 0.5, -0.25, uv, 16., 0, brightness)
        }
        // RenderSnowball, of a potion: the bottle and its liquid are one picture here.
        Kind::Potion(damage) => {
            let tile = u32::from(crate::potions::icon(*damage));
            let [u, v] = crate::assets::atlas_uv(tile, 0., 0.);
            let rect = [u, v, 1. / 16., 1. / crate::assets::ATLAS_ROWS as f32];
            sprite(mesh, pos, view, 0.5, -0.25, rect, 16., 0, brightness);
        }
        Kind::Object { kind: 90, .. } => sprite(
            mesh,
            pos,
            view,
            0.5,
            -0.5,
            [1. / 16., 2. / 16., 1. / 16., 1. / 16.],
            14.,
            Skin::Particles as u32,
            brightness,
        ),
        Kind::Item { id, damage, count } => {
            if *id <= 0 {
                return true;
            }
            let age = now.saturating_duration_since(entity.created).as_secs_f32() * 20.;
            let bob = crate::entities::animation_sin(age / 10. + entity.drop_phase) * 0.1 + 0.1;
            let count = match entity.item_group {
                crate::entities::ItemGroup::Leads(total) => total,
                _ => *count,
            };
            let block_id = *id as u8;
            // A block's item, or a mod's item it gave boxes.
            let is_3d = crate::special_blocks::stack_in_3d(*id as u16, *damage as u16);
            // Release 1.12's RenderEntityItem, for the items Beta draws as flat sprites.
            let thick = !is_3d && items_3d();
            let copies = if thick {
                // RenderEntityItem.getModelCount.
                match count {
                    49.. => 5,
                    33.. => 4,
                    17.. => 3,
                    2.. => 2,
                    _ => 1,
                }
            } else if count > 20 {
                4
            } else if count > 5 {
                3
            } else if count > 1 {
                2
            } else {
                1
            };
            // RenderItem resets java.util.Random to 187 every frame; 1.12's RenderEntityItem
            // to the item's ID and damage, so each kind of item has a pile of its own.
            let seed = if thick {
                i64::from(*id) + i64::from(*damage)
            } else {
                187
            };
            let mut seed = (seed as u64 ^ 0x5DEECE66D) & ((1_u64 << 48) - 1);
            let mut random = || {
                seed = (seed.wrapping_mul(0x5DEECE66D).wrapping_add(11)) & ((1_u64 << 48) - 1);
                (seed >> 24) as f32 / (1_u32 << 24) as f32
            };
            // Its flat picture: a tile of the terrain atlas or of the sheet of items.
            let (tile, on_terrain) = crate::hud::item_picture(crate::inventory::ItemStack {
                id: *id as u16,
                damage: *damage as u16,
                count,
                enchants: Default::default(),
            })
            .unwrap_or((0, *id < 256));
            if thick {
                let start = mesh.vertices.len();
                // The model is half a block across, standing on the entity's feet: Beta's
                // EntityItem is drawn from the middle of its quarter-block box, an eighth up.
                // Its copies are 0.09375 apart at that scale, the pile centred on the item.
                const STEP: f32 = 0.09375 * 0.5;
                let turned = Mat4::from_translation(pos + Vec3::Y * (bob + 0.125))
                    * Mat4::from_rotation_y(age / 20. + entity.drop_phase)
                    * Mat4::from_translation(Vec3::Z * (-STEP * (copies - 1) as f32 * 0.5));
                // The sprite is read from behind: turned about, 1.12's front faces +Z.
                let model = Mat4::from_scale(Vec3::splat(0.5))
                    * Mat4::from_rotation_y(std::f32::consts::PI)
                    * Mat4::from_translation(Vec3::new(-0.5, -0.5, 1. / 32.));
                for copy in 0..copies {
                    let mut offset = Vec3::Z * (STEP * copy as f32);
                    if copy > 0 {
                        offset.x = (random() * 2. - 1.) * 0.15 * 0.5;
                        offset.y = (random() * 2. - 1.) * 0.15 * 0.5;
                    }
                    crate::equipment::append_sprite(
                        mesh,
                        tile,
                        if on_terrain { 16. } else { 17. },
                        turned * Mat4::from_translation(offset) * model,
                        brightness,
                    );
                }
                crate::equipment::tint_item(mesh, start, *id as u16);
                if let Some(stack) = entity.equipment[0] {
                    crate::enchanting_table::glint(mesh, drawn, stack);
                }
                return true;
            }
            let start = mesh.vertices.len();
            for copy in 0..copies {
                let mut center = pos + Vec3::Y * bob;
                if copy > 0 {
                    let radius = if is_3d { 0.2 } else { 0.15 };
                    let offset =
                        Vec3::new(random() * 2. - 1., random() * 2. - 1., random() * 2. - 1.)
                            * radius;
                    center += if is_3d {
                        Quat::from_rotation_y(age / 20. + entity.drop_phase) * offset
                    } else {
                        offset
                    };
                }
                if is_3d {
                    // A mod's item drawn as boxes is no normal block either.
                    let scale = if *id >= 256
                        || !crate::special_blocks::normal_render(block_id)
                            && block_id != 44
                            && !matches!(block_id, 29 | 33)
                    {
                        0.5
                    } else {
                        0.25
                    };
                    let frame = Mat4::from_translation(center)
                        * Mat4::from_rotation_y(age / 20. + entity.drop_phase)
                        * Mat4::from_scale(Vec3::splat(scale));
                    if let Some(shape) =
                        crate::special_blocks::stack_shape(*id as u16, *damage as u16)
                    {
                        let mut shape = shape.clone();
                        for v in &mut shape.vertices {
                            v.position = frame
                                .transform_point3(Vec3::from_array(v.position) - Vec3::splat(0.5))
                                .to_array();
                            // Each face keeps its own shade under the light.
                            v.shade *= brightness;
                        }
                        mesh.append(shape);
                    } else {
                        block_cube(mesh, block_id, *damage as u8, frame, brightness);
                    }
                } else {
                    let flat_view = Vec3::new(view.x, 0., view.z).normalize_or_zero();
                    sprite(
                        mesh,
                        center,
                        flat_view,
                        0.5,
                        -0.25,
                        if on_terrain {
                            let [u, v] = crate::assets::atlas_uv(tile, 0., 0.);
                            [u, v, 1. / 16., 1. / crate::assets::ATLAS_ROWS as f32]
                        } else {
                            [
                                (tile % 16) as f32 / 16.,
                                (tile / 16) as f32 / 16.,
                                1. / 16.,
                                1. / 16.,
                            ]
                        },
                        if on_terrain { 16. } else { 17. },
                        0,
                        brightness,
                    );
                }
            }
            crate::equipment::tint_item(mesh, start, *id as u16);
        }
        Kind::Object { .. } => {}
        Kind::Player(_) | Kind::Mob(_) => return false,
    }
    // Release 1.0's own drops have no glint; they have the held item's here.
    if matches!(entity.kind, Kind::Item { .. })
        && let Some(stack) = entity.equipment[0]
    {
        crate::enchanting_table::glint(mesh, drawn, stack);
    }
    true
}

// EntityMinecart's rail endpoints and RenderMinecart's +/-0.3 probes.
pub(crate) const RAILS: [[[i32; 3]; 2]; 10] = [
    [[0, 0, -1], [0, 0, 1]],
    [[-1, 0, 0], [1, 0, 0]],
    [[-1, -1, 0], [1, 0, 0]],
    [[-1, 0, 0], [1, -1, 0]],
    [[0, 0, -1], [0, -1, 1]],
    [[0, -1, -1], [0, 0, 1]],
    [[0, 0, 1], [1, 0, 0]],
    [[0, 0, 1], [-1, 0, 0]],
    [[0, 0, -1], [-1, 0, 0]],
    [[0, 0, -1], [1, 0, 0]],
];
fn rail_at(terrain: &Terrain, p: DVec3) -> Option<(IVec3, usize)> {
    let mut cell = p.floor().as_ivec3();
    if matches!(terrain.block(cell - IVec3::Y), 27 | 28 | 66) {
        cell -= IVec3::Y;
    }
    let (id, meta) = terrain.block_state(cell);
    if !matches!(id, 27 | 28 | 66) {
        return None;
    }
    let meta = if id == 66 { meta } else { meta & 7 };
    (meta < 10).then_some((cell, usize::from(meta)))
}
pub(crate) fn rail_point(terrain: &Terrain, p: DVec3) -> Option<DVec3> {
    let (cell, meta) = rail_at(terrain, p)?;
    let [a, b] = RAILS[meta].map(|p| IVec3::from_array(p).as_dvec3());
    let start = cell.as_dvec3() + DVec3::splat(0.5) + a * 0.5;
    let mut delta = (b - a) * 0.5;
    delta.y *= 2.;
    let t = if delta.x == 0. {
        p.z - f64::from(cell.z)
    } else if delta.z == 0. {
        p.x - f64::from(cell.x)
    } else {
        ((p.x - start.x) * delta.x + (p.z - start.z) * delta.z) * 2.
    };
    let mut point = start + delta * t;
    if delta.y < 0. {
        point.y += 1.;
    }
    if delta.y > 0. {
        point.y += 0.5;
    }
    Some(point)
}
fn rail_offset(terrain: &Terrain, p: DVec3, offset: f64) -> Option<DVec3> {
    let (cell, meta) = rail_at(terrain, p)?;
    let [a, b] = RAILS[meta].map(IVec3::from_array);
    let direction = DVec3::new(f64::from(b.x - a.x), 0., f64::from(b.z - a.z)).normalize();
    let mut p = p + direction * offset;
    p.y = f64::from(cell.y + if (2..=5).contains(&meta) { 1 } else { 0 });
    let diff = p.floor().as_ivec3() - cell;
    if a.y != 0 && diff.x == a.x && diff.z == a.z {
        p.y += f64::from(a.y);
    } else if b.y != 0 && diff.x == b.x && diff.z == b.z {
        p.y += f64::from(b.y);
    }
    rail_point(terrain, p)
}
fn cart_pose(terrain: &Terrain, p: DVec3) -> Option<(DVec3, f32, f32)> {
    let center = rail_point(terrain, p)?;
    let front = rail_offset(terrain, p, f64::from(0.3_f32)).unwrap_or(center);
    let back = rail_offset(terrain, p, -f64::from(0.3_f32)).unwrap_or(center);
    let direction = (back - front).normalize_or_zero();
    Some((
        DVec3::new(center.x, (front.y + back.y) / 2., center.z),
        direction.z.atan2(direction.x) as f32,
        (direction.y.atan() * 73.).to_radians() as f32,
    ))
}

/// RenderArrow's model as an arrow's yaw and pitch turn it, wherever the arrow is. Most arrows
/// are stuck in the ground, turned the same way frame after frame, so each keeps its shape
/// (`ArrowLook`) and a frame only adds where it stands.
///
/// The model's matrix puts a corner at its translation plus the corner turned and scaled, and
/// only the translation holds the arrow's position, added last. The two parts are kept as the
/// matrix makes them, so `append` gives the very numbers the matrix would.
pub struct ArrowShape {
    yaw: f32,
    pitch: f32,
    /// The matrix's translation for an arrow at the origin.
    offset: Vec3,
    /// The two ends, then the four blades: each corner turned and scaled.
    corners: [Vec3; 24],
}

impl ArrowShape {
    pub fn new(yaw: f32, pitch: f32) -> Self {
        let frame = Mat4::from_rotation_y(yaw - std::f32::consts::FRAC_PI_2)
            * Mat4::from_rotation_z(pitch)
            * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_4)
            * Mat4::from_scale(Vec3::splat(0.05625))
            * Mat4::from_translation(Vec3::new(-4., 0., 0.));
        let mut corners = [Vec3::ZERO; 24];
        let mut next = 0;
        let mut quad = |points: [Vec3; 4]| {
            for p in points {
                corners[next] = frame.transform_vector3(p);
                next += 1;
            }
        };
        for reverse in [false, true] {
            let mut p = [
                [-7., -2., -2.],
                [-7., -2., 2.],
                [-7., 2., 2.],
                [-7., 2., -2.],
            ];
            if reverse {
                p.reverse();
            }
            quad(p.map(Vec3::from_array));
        }
        for i in 1..=4 {
            let rotation = Quat::from_rotation_x(i as f32 * std::f32::consts::FRAC_PI_2);
            quad(
                [[-8., -2., 0.], [8., -2., 0.], [8., 2., 0.], [-8., 2., 0.]]
                    .map(|p| rotation * Vec3::from_array(p)),
            );
        }
        Self {
            yaw,
            pitch,
            offset: frame.w_axis.truncate(),
            corners,
        }
    }

    /// Whether this is the shape of an arrow turned so.
    pub fn turned(&self, yaw: f32, pitch: f32) -> bool {
        (self.yaw, self.pitch) == (yaw, pitch)
    }

    /// The arrow at `pos`.
    pub fn append(&self, mesh: &mut Mesh, pos: Vec3, brightness: f32) {
        const END: [[f32; 2]; 4] = [
            [0., 5. / 32.],
            [5. / 32., 5. / 32.],
            [5. / 32., 10. / 32.],
            [0., 10. / 32.],
        ];
        const BLADE: [[f32; 2]; 4] = [[0., 0.], [0.5, 0.], [0.5, 5. / 32.], [0., 5. / 32.]];
        let at = self.offset + pos;
        mesh.vertices.reserve(24);
        mesh.indices.reserve(36);
        for (i, corners) in self.corners.as_chunks::<4>().0.iter().enumerate() {
            quad(
                mesh,
                corners.map(|corner| at + corner),
                if i < 2 { END } else { BLADE },
                14.,
                Skin::Arrow as u32,
                [brightness; 3],
                1.,
            );
        }
    }
}

/// What an arrow's renderer keeps from one frame to the next (`Entity::arrow_look`): its shape
/// while it stays turned as it is, and its light, which is read once a tick. An entity's light
/// is that of the block it is in (Entity.getEntityBrightness), and it changes blocks only when
/// it is ticked.
pub struct ArrowLook {
    shape: ArrowShape,
    /// The tick and place the light was read on, and the light.
    lit: Option<(web_time::Instant, DVec3, f32)>,
}

impl ArrowLook {
    fn append(
        look: &mut Option<Box<Self>>,
        mesh: &mut Mesh,
        entity: &crate::entities::Entity,
        terrain: Option<&Terrain>,
        pos: Vec3,
        (yaw, pitch): (f32, f32),
    ) {
        let look = look.get_or_insert_with(|| {
            Box::new(Self {
                shape: ArrowShape::new(yaw, pitch),
                lit: None,
            })
        });
        if !look.shape.turned(yaw, pitch) {
            look.shape = ArrowShape::new(yaw, pitch);
        }
        let brightness = terrain.map_or(1., |terrain| {
            let now = (entity.animation_tick(), entity.current_position());
            match look.lit {
                Some((tick, at, light)) if (tick, at) == now => light,
                _ => {
                    let light = crate::lighting::entity_brightness(terrain, entity);
                    look.lit = Some((now.0, now.1, light));
                    light
                }
            }
        });
        look.shape.append(mesh, pos, brightness);
    }
}

#[cfg(test)]
mod tests;
