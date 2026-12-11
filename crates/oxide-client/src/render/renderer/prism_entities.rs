//! Entity and first-person meshes for a shader pack's entity and hand programs.
//!
//! Oxide's native shader picks among several texture arrays by vertex mode. A
//! pack program has one `texture` sampler. This sorts an entity mesh's
//! triangles by the image they read and rewrites their UVs for that image, so
//! the pack program can draw each group with one bound texture.
use super::Vertex;
use std::{collections::BTreeMap, ops::Range};

/// One image a pack's `texture` sampler can bind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Sheet {
    Atlas,
    /// A layer of the mob and armour skin array.
    Skin(u32),
    /// A layer of the downloaded player skins and capes.
    Player(u32),
    /// A layer of the GUI array; layer 2 is the item sheet.
    Ui(u32),
    Paintings,
    Particles,
}

/// A pack's `entityColor` in bytes: a colour, and how far the albedo moves
/// toward it. All zero is no overlay.
pub(super) type Overlay = [u8; 4];

/// One sheet's triangles that share an overlay.
pub(super) type Draw = (Sheet, Overlay, Range<u32>);

/// What `prepare` does with hurt mobs, a flashing creeper and flashing TNT.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Overlays {
    /// They stay with the native shader.
    Native,
    /// The pack program draws them without the overlay, as the loaders do
    /// for a program that never reads `entityColor`.
    Dropped,
    /// They are grouped by overlay, up to this many overlays in one mesh.
    /// Triangles past that stay native.
    Grouped(usize),
}

pub(super) struct Prepared {
    /// The mesh's triangles, grouped by sheet and overlay, then the rest.
    pub indices: Vec<u32>,
    pub draws: Vec<Draw>,
    /// How many leading indices of each draw, and of `native`, are within
    /// the pack's entity shadow distance.
    pub casters: Vec<u32>,
    pub native_casters: u32,
    /// Triangles only the native entity shader can draw: modes with no
    /// single image or with their own blending.
    pub native: Range<u32>,
    /// A spider's eyes by skin layer, after `native`, for the program on the
    /// pack's `gbuffers_spidereyes` hook. Empty unless `prepare` was asked.
    pub eyes: Vec<(Sheet, Range<u32>)>,
    /// How many of the `native` triangles there are, by why the pack's
    /// program could not draw them.
    pub reasons: BTreeMap<String, u32>,
}

/// Says once, per reason, that a mesh left triangles to the native shader.
/// No source of repeating tiles or low position parts was found by reading
/// the mesh builders, so the running client reports what it meets.
pub(super) fn report_native(what: &str, reasons: &BTreeMap<String, u32>) {
    static SEEN: std::sync::Mutex<std::collections::BTreeSet<String>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    let Ok(mut seen) = SEEN.lock() else {
        return;
    };
    for (reason, count) in reasons {
        if seen.insert(format!("{what}: {reason}")) {
            eprintln!(
                "Shader pack: {count} {what} triangles stay with the native shader: {reason}"
            );
        }
    }
}

/// Why `prepare` leaves a triangle with this corner to the native shader.
fn native_reason(vertex: Option<&Vertex>, overlays: Overlays, skin_side: u32) -> Option<String> {
    let Some(vertex) = vertex else {
        return Some("an index past the vertices".into());
    };
    if vertex.position_low != [0.; 3] {
        return Some("a low position part".into());
    }
    if vertex.shade < 0. {
        return Some("light samples packed in the tile".into());
    }
    let (mode, overlay) = overlay(vertex);
    if overlays == Overlays::Native && overlay != [0; 4] {
        return Some("a hurt or flash overlay the program cannot show".into());
    }
    if sheet_uv(mode, vertex.tile, vertex.uv, skin_side).is_some() {
        return None;
    }
    Some(
        if matches!(mode, 0. | 1.) || (mode == 11. && vertex.tile == 206) {
            format!("a tile that repeats across a face (mode {mode})")
        } else if matches!(mode, 3. | 35.) {
            format!("an empty skin rectangle (mode {mode})")
        } else {
            format!("mode {mode} has no single image")
        },
    )
}

/// RenderSpider's second pass: the eyes' texture over the whole model.
const SPIDER_EYES: f32 = 48.;

/// The upper bound keeps a UV of exactly 1 inside its last texel.
fn unit(value: f32) -> f32 {
    value.clamp(0., 1. - 1e-5)
}

/// The sheet and the UV within it that `surface_color` in `terrain.wgsl` reads
/// for an untinted, alpha-tested mode. `None` leaves the triangle native.
fn sheet_uv(mode: f32, tile: u32, [u, v]: [f32; 2], skin_side: u32) -> Option<(Sheet, [f32; 2])> {
    // A terrain tile that repeats across a face is the native shader's.
    if matches!(mode, 0. | 1.) && (u > 1. || v > 1. || tile >= 256) {
        return None;
    }
    let (u, v) = (unit(u), unit(v));
    Some(match mode as u32 {
        // GUI layers by mode; layer 2 is the item sheet a held sprite reads.
        layer @ 4..=7 => (Sheet::Ui(layer - 4), [u, v]),
        // sample_skin: a rectangle of a skin layer, packed in 64ths of its side.
        3 | 35 => {
            let field = |shift: u32| ((tile >> shift) & 63) as f32;
            let (origin, size) = ([field(5), field(11)], [field(17), field(23)]);
            if size[0] == 0. || size[1] == 0. || skin_side == 0 {
                return None;
            }
            (
                Sheet::Skin(tile & 31),
                [
                    (origin[0] + u * size[0]) / 64.,
                    (origin[1] + v * size[1]) / 64.,
                ],
            )
        }
        // sample_sheet: paintings, particles, or a whole skin layer.
        14 | 18 => match tile {
            33 => (Sheet::Paintings, [u, v]),
            34 => (Sheet::Particles, [u, v]),
            layer => (Sheet::Skin(layer), [u, v]),
        },
        15 => (Sheet::Player(tile), [u, v]),
        16 | 19 => (Sheet::Atlas, [u, v]),
        17 => (Sheet::Ui(2), [u, v]),
        // sample_tile: one of the atlas's 16 by 16 tiles. 38 is flashing TNT,
        // and 11 a fire sheet (its flowing-water tile repeats, and is native).
        // 1 is a grass block's side; `prepare` draws its overlay after it.
        11 if tile == 206 => return None,
        0 | 1 | 11 | 38 | 40 => (
            Sheet::Atlas,
            [
                ((tile % 16) as f32 + u) / 16.,
                ((tile / 16) as f32 + v) / 16.,
            ],
        ),
        _ => return None,
    })
}

/// The mode without its hurt and white-flash flags, and the overlay those
/// flags make the native shader mix in, as one `entityColor`.
fn overlay(vertex: &Vertex) -> (f32, Overlay) {
    let white = (vertex.mode / 1024.).floor();
    let mode = vertex.mode - white * 1024.;
    let hurt = mode >= 64.;
    let mode = if hurt { mode - 64. } else { mode };
    let white = (white / 255.).clamp(0., 1.);
    // RenderTNTPrimed's flash: white, as opaque as the mesh's tint says.
    if mode == 38. && !hurt && white == 0. {
        let alpha = (vertex.tint[0].clamp(0., 1.) * 255.).round() as u8;
        return (
            mode,
            if alpha == 0 {
                [0; 4]
            } else {
                [255, 255, 255, alpha]
            },
        );
    }
    // `fs_terrain`: 40% toward the hurt red, then `white` toward white.
    let kept = if hurt { 0.6 } else { 1. } * (1. - white);
    let alpha = 1. - kept;
    if alpha * 255. < 0.5 {
        return (mode, [0; 4]);
    }
    // RenderLiving's red is the entity's brightness. In sixteenths, so the
    // faces of one mob share an overlay.
    let red = if !hurt {
        0.
    } else if vertex.prism.color[3] != 0 {
        f32::from(vertex.prism.color[0]) / 255.
    } else {
        (vertex.tint[0] * vertex.shade).clamp(0., 1.)
    };
    let red = (red * 15.).round() / 15. * 0.4 * (1. - white);
    let color = [red + white, white, white].map(|channel| channel / alpha);
    let byte = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    (
        mode,
        [byte(color[0]), byte(color[1]), byte(color[2]), byte(alpha)],
    )
}

/// The tinted overlay BlockGrass draws over its side texture: terrain.png
/// tile 38, clear except for the grass that hangs over the edge.
const GRASS_SIDE_OVERLAY: u32 = 38;

/// Groups `indices` by sheet and fills the pack inputs of the vertices the
/// pack program will draw: UV in the sheet, face normal, colour and light.
/// Within each group, triangles inside the `caster_range` box around the
/// mesh's origin come first; `None` counts every triangle as inside.
///
/// A grass block's side is two images on one face. RenderBlocks draws it as
/// two quads, the side untinted and then the overlay in the grass colour,
/// and so does this: it appends a copy of the face's vertices for the
/// overlay, which follows the side in the same group. `grass` is the colour
/// the mesh tinted those faces with.
pub(super) fn prepare(
    vertices: &mut Vec<Vertex>,
    indices: &[u32],
    skin_side: u32,
    caster_range: Option<f32>,
    overlays: Overlays,
    grass: [f32; 3],
    eyes: bool,
) -> Prepared {
    let mut eye_groups = BTreeMap::<Sheet, Vec<u32>>::new();
    // Per group: the triangles within shadow range, then the rest.
    let mut groups = BTreeMap::<(Sheet, Overlay), [Vec<u32>; 2]>::new();
    let mut distinct = std::collections::BTreeSet::<Overlay>::new();
    let mut native = [Vec::<u32>::new(), Vec::new()];
    let mut reasons = BTreeMap::<String, u32>::new();
    // A grass side's vertex, and the copy of it that draws the overlay.
    let mut overlay_copies = BTreeMap::<usize, u32>::new();
    for triangle in indices.as_chunks::<3>().0 {
        let corners = triangle.map(|index| index as usize);
        let far = caster_range.is_some_and(|range| {
            corners.iter().all(|&corner| {
                vertices
                    .get(corner)
                    .is_none_or(|vertex| vertex.position.iter().any(|axis| axis.abs() > range))
            })
        });
        let far = usize::from(far);
        // RenderSpider.setSpiderEyeBrightness: white, with the alpha the mesh
        // worked out from the spider's brightness, in the spider's light.
        if eyes
            && let Some(eye) = corners
                .iter()
                .map(|&corner| {
                    let vertex = vertices.get(corner)?;
                    (vertex.mode == SPIDER_EYES && vertex.position_low == [0.; 3])
                        .then(|| sheet_uv(3., vertex.tile, vertex.uv, skin_side))?
                })
                .collect::<Option<Vec<_>>>()
            && eye.iter().all(|(sheet, _)| *sheet == eye[0].0)
        {
            let [p, q, r] = corners.map(|corner| glam::Vec3::from_array(vertices[corner].position));
            let normal = (q - p)
                .cross(r - p)
                .normalize_or_zero()
                .extend(0.)
                .to_array()
                .map(|axis| (axis * 127.).round() as i8);
            for (&corner, (_, uv)) in corners.iter().zip(&eye) {
                let vertex = &mut vertices[corner];
                vertex.prism.atlas_uv = *uv;
                vertex.prism.normal = normal;
                if vertex.prism.color[3] == 0 {
                    vertex.prism.light = [0, 255];
                }
                let alpha = (vertex.tint[0].clamp(0., 1.) * 255.).round() as u8;
                // Never zero: a zero alpha marks a vertex without pack light.
                vertex.prism.color = [255, 255, 255, alpha.max(1)];
            }
            eye_groups.entry(eye[0].0).or_default().extend(triangle);
            continue;
        }
        let mapped = corners.map(|corner| {
            let vertex = vertices.get(corner)?;
            // A negative shade packs GPU light samples into the tile.
            if vertex.position_low != [0.; 3] || vertex.shade < 0. {
                return None;
            }
            let (mode, overlay) = overlay(vertex);
            let overlay = match overlays {
                Overlays::Native if overlay != [0; 4] => return None,
                Overlays::Native | Overlays::Dropped => [0; 4],
                Overlays::Grouped(_) => overlay,
            };
            let (sheet, uv) = sheet_uv(mode, vertex.tile, vertex.uv, skin_side)?;
            Some(((sheet, overlay, mode == 1.), uv))
        });
        let [Some((group, a)), Some((second, b)), Some((third, c))] = mapped else {
            let reason = corners
                .iter()
                .find_map(|&corner| native_reason(vertices.get(corner), overlays, skin_side))
                .unwrap_or_else(|| "unknown".into());
            *reasons.entry(reason).or_default() += 1;
            native[far].extend(triangle);
            continue;
        };
        let full = match overlays {
            Overlays::Grouped(limit) => {
                group.1 != [0; 4] && !distinct.contains(&group.1) && distinct.len() >= limit
            }
            _ => false,
        };
        if group != second || group != third || full {
            let reason = if full {
                "more distinct overlays than the program has copies"
            } else {
                "corners in different images or overlays"
            };
            *reasons.entry(reason.into()).or_default() += 1;
            native[far].extend(triangle);
            continue;
        }
        let (group, grass_side) = ((group.0, group.1), group.2);
        if group.1 != [0; 4] {
            distinct.insert(group.1);
        }
        let [p, q, r] = corners.map(|corner| glam::Vec3::from_array(vertices[corner].position));
        let normal = (q - p)
            .cross(r - p)
            .normalize_or_zero()
            .extend(0.)
            .to_array()
            .map(|axis| (axis * 127.).round() as i8);
        let mut overlay_triangle = [0; 3];
        for (slot, (corner, uv)) in corners.into_iter().zip([a, b, c]).enumerate() {
            // Both triangles of a quad reach its shared corners. The first
            // to arrive makes the overlay's copy, before the side's colour
            // replaces the tint here.
            if grass_side && !overlay_copies.contains_key(&corner) {
                let mut copy = vertices[corner];
                let [u, v] = copy.uv.map(unit);
                copy.prism.atlas_uv = [
                    ((GRASS_SIDE_OVERLAY % 16) as f32 + u) / 16.,
                    ((GRASS_SIDE_OVERLAY / 16) as f32 + v) / 16.,
                ];
                copy.prism.normal = normal;
                if copy.prism.color[3] == 0 {
                    let [r, g, b] = copy
                        .tint
                        .map(|c| ((c * copy.shade).clamp(0., 1.) * 255.).round() as u8);
                    copy.prism.color = [r, g, b, 255];
                    copy.prism.light = [0, 255];
                }
                overlay_copies.insert(corner, vertices.len() as u32);
                vertices.push(copy);
                // The side itself is untinted: the overlay's colour with the
                // grass colour taken out, which leaves its brightness.
                let vertex = &mut vertices[corner];
                let untinted: [u8; 3] = std::array::from_fn(|channel| {
                    let tinted = f32::from(copy.prism.color[channel]);
                    (tinted / grass[channel].max(1. / 255.)).round().min(255.) as u8
                });
                vertex.prism.color = [untinted[0], untinted[1], untinted[2], 255];
                vertex.prism.light = copy.prism.light;
            }
            if grass_side {
                overlay_triangle[slot] = overlay_copies[&corner];
            }
            let vertex = &mut vertices[corner];
            vertex.prism.atlas_uv = uv;
            vertex.prism.normal = normal;
            // Meshes without terrain light keep their baked colour and take
            // full sky light, as the native entity G-buffer writer does.
            if vertex.prism.color[3] == 0 {
                // Fire and flashing TNT take no tint: `surface_color` gives
                // them the texel times the shade alone.
                let tint = if matches!(vertex.mode, 11. | 38.) {
                    [1.; 3]
                } else {
                    vertex.tint
                };
                let [r, g, b] =
                    tint.map(|c| ((c * vertex.shade).clamp(0., 1.) * 255.).round() as u8);
                vertex.prism.color = [r, g, b, 255];
                vertex.prism.light = [0, 255];
            }
        }
        let group = &mut groups.entry(group).or_default()[far];
        group.extend(triangle);
        if grass_side {
            group.extend(overlay_triangle);
        }
    }
    let mut sorted = Vec::with_capacity(indices.len());
    let mut draws = Vec::new();
    let mut casters = Vec::new();
    for ((sheet, overlay), [near, far]) in groups {
        let start = sorted.len() as u32;
        casters.push(near.len() as u32);
        sorted.extend(near);
        sorted.extend(far);
        draws.push((sheet, overlay, start..sorted.len() as u32));
    }
    let start = sorted.len() as u32;
    let [near, far] = native;
    let native_casters = near.len() as u32;
    sorted.extend(near);
    sorted.extend(far);
    let native = start..sorted.len() as u32;
    let eyes = eye_groups
        .into_iter()
        .map(|(sheet, group)| {
            let start = sorted.len() as u32;
            sorted.extend(group);
            (sheet, start..sorted.len() as u32)
        })
        .collect();
    Prepared {
        native,
        indices: sorted,
        draws,
        casters,
        native_casters,
        eyes,
        reasons,
    }
}

/// Sorts the precipitation mesh into rain, then snow, and fills the pack's
/// inputs as EntityRenderer.renderRainSnow gives them: the scrolling UV, an
/// upward normal, and a colour of the column's brightness with its alpha.
pub(super) fn prepare_weather(
    vertices: &mut [Vertex],
    indices: &[u32],
    light: [u8; 2],
) -> (Vec<u32>, [Range<u32>; 2]) {
    let mut sorted = Vec::with_capacity(indices.len());
    let mut ranges = [0..0, 0..0];
    for (range, snow) in ranges.iter_mut().zip([false, true]) {
        let start = sorted.len() as u32;
        for triangle in indices.as_chunks::<3>().0 {
            let column_snow = vertices
                .get(triangle[0] as usize)
                .is_some_and(|vertex| vertex.mode > 0.5);
            if column_snow == snow {
                sorted.extend(triangle);
            }
        }
        *range = start..sorted.len() as u32;
    }
    for vertex in vertices {
        let brightness = (vertex.tint[0].clamp(0., 1.) * 255.).round() as u8;
        vertex.prism.atlas_uv = vertex.uv;
        vertex.prism.normal = [0, 127, 0, 0];
        vertex.prism.color = [
            brightness,
            brightness,
            brightness,
            (vertex.shade.clamp(0., 1.) * 255.).round() as u8,
        ];
        vertex.prism.light = light;
    }
    (sorted, ranges)
}

/// What the renderer keeps from `prepare` between uploads.
pub(super) struct Batches {
    pub draws: Vec<Draw>,
    pub native: Range<u32>,
    /// See `Prepared`.
    pub casters: Vec<u32>,
    pub native_casters: u32,
    pub eyes: Vec<(Sheet, Range<u32>)>,
}

/// Sorted indices, how many of them read the atlas, and each other image's
/// range after those.
pub(super) type ChunkSheets = (Vec<u32>, u32, Vec<(Sheet, Range<u32>)>);

/// Chunk triangles that read a skin layer instead of the terrain atlas: sign
/// boards and posts, which are tile entities with their own texture in Beta.
/// Returns the indices with those triangles moved behind the rest, the count
/// of indices before them, and each layer's range. `None` if there are none.
pub(super) fn chunk_sheets(vertices: &[Vertex], indices: &[u32]) -> Option<ChunkSheets> {
    let layer = |triangle: &[u32; 3]| {
        vertices
            .get(triangle[0] as usize)
            .filter(|vertex| vertex.mode == 14.)
            .map(|vertex| Sheet::Skin(vertex.tile))
    };
    let triangles = indices.as_chunks::<3>().0;
    if !triangles.iter().any(|triangle| layer(triangle).is_some()) {
        return None;
    }
    let mut sorted = Vec::with_capacity(indices.len());
    let mut groups = BTreeMap::<Sheet, Vec<u32>>::new();
    for triangle in triangles {
        match layer(triangle) {
            Some(sheet) => groups.entry(sheet).or_default().extend(triangle),
            None => sorted.extend(triangle),
        }
    }
    let atlas = sorted.len() as u32;
    let mut ranges = Vec::new();
    for (sheet, group) in groups {
        let start = sorted.len() as u32;
        sorted.extend(group);
        ranges.push((sheet, start..sorted.len() as u32));
    }
    Some((sorted, atlas, ranges))
}
