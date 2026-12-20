// The land beyond the full-detail chunks (`renderer/lod.rs`): faces in square tiles,
// textured from the terrain atlas as a chunk's faces are. The file comes after `terrain.wgsl`
// and `lod_face.wgsl`.
// Not drawn where the mask has a chunk of the renderer's own.
struct Lod {
    // The camera's chunk: its corner from the camera's rounded place, and its texel in the mask.
    chunk: vec4<f32>,
    // How bright each level of light is, and (x) the level of open daylight.
    light: array<vec4<f32>, 4>,
    day: vec4<f32>,
    // Every shade a face can have, four bytes to a word (`far_land::shades`).
    shades: array<vec4<u32>, 8>,
}
@group(1) @binding(2) var<uniform> lod: Lod;
@group(1) @binding(3) var lod_mask: texture_2d<f32>;
// Each atlas tile's average colour and alpha.
@group(1) @binding(4) var lod_averages: texture_2d<f32>;
// The faces of every tile, and of them those that show (`lod_cull.wgsl`).
@group(1) @binding(5) var<storage, read> lod_faces: array<u32>;
@group(1) @binding(6) var<storage, read> lod_runs: array<Run>;
@group(1) @binding(7) var<storage, read> lod_groups: array<Group>;
@group(1) @binding(8) var<storage, read> lod_list: List;
// Or the origin of the tile drawn, where the card cannot do that.
@group(1) @binding(9) var<uniform> lod_origin: vec4<f32>;
struct LodVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) tint: vec3<f32>,
    @location(1) relative: vec3<f32>,
    // Where it is from the corner of the camera's chunk, in blocks.
    @location(2) from_chunk: vec2<f32>,
    // Where it is on its face, in blocks: a tile is laid on each block of it.
    @location(3) uv: vec2<f32>,
    @location(4) shade: f32,
    // The atlas tile; 1 for the side of a grass block, which has an overlay; and for
    // water how many blocks deep it is, its bed's tile being the tint's red times 255.
    @location(5) @interpolate(flat) tile: vec3<u32>,
    // As `from_chunk`, on the far side of the face it is on: for a curtain.
    @location(6) beyond: vec2<f32>,
}
const LOD_SKIRT = 253u;
const LOD_PLANT = 254u;
const LOD_CURTAIN = 255u;
// The faces listed for one of the draws: four corners of each, `BATCH` faces an instance. The
// last instance is filled up with faces of no size.
fn lod_listed(part: u32, vertex: u32, instance: u32) -> LodVertex {
    let place = instance * BATCH + vertex / 4u;
    if place >= lod_list.counts[part] {
        var none: LodVertex;
        none.position = vec4(2.0, 2.0, 2.0, 1.0);
        return none;
    }
    let entry = lod_list.entries[lod_list.starts[part] + place];
    let run = lod_runs[lod_groups[entry / GROUP].run];
    let at = (run.first + entry - run.group * GROUP) * 3u;
    return lod_vertex(vec3(lod_faces[at], lod_faces[at + 1u], lod_faces[at + 2u]),
        vertex % 4u, run.origin);
}
// A run's faces as they are: a face to every four vertices from the buffer's first, and an
// instance for the run.
@vertex
fn vs_lod_run(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32)
    -> LodVertex {
    let at = vertex / 4u * 3u;
    return lod_vertex(vec3(lod_faces[at], lod_faces[at + 1u], lod_faces[at + 2u]),
        vertex % 4u, lod_runs[instance].origin);
}
@vertex
fn vs_lod_near(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32)
    -> LodVertex {
    return lod_listed(0u, vertex, instance);
}
@vertex
fn vs_lod_whole(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32)
    -> LodVertex {
    return lod_listed(1u, vertex, instance);
}
@vertex
fn vs_lod_far(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32)
    -> LodVertex {
    return lod_listed(2u, vertex, instance);
}
@vertex
fn vs_lod_direct(@builtin(vertex_index) vertex: u32, @location(0) words: vec3<u32>)
    -> LodVertex {
    return lod_vertex(words, vertex % 4u, lod_origin);
}
fn lod_shade(number: u32) -> f32 {
    let word = lod.shades[number / 16u][number / 4u % 4u];
    return f32(extractBits(word, number % 4u * 8u, 8u)) / 255.0;
}
// A corner of a face: what `LodFace::corners` has in Rust.
fn lod_vertex(words: vec3<u32>, corner: u32, origin: vec4<f32>) -> LodVertex {
    var out: LodVertex;
    let way = words.x & 7u;
    let kind = extractBits(words.x, 3u, 2u);
    let tile = words.z & 255u;
    let tint = extractBits(words.z, 8u, 18u);
    var last = 0u;
    var shade: u32;
    let steps = vec3(tint & 63u, tint >> 6u & 63u, tint >> 12u);
    out.tint = vec3<f32>(steps * 255u / 63u) / 255.0;
    if lod_level(words.x) {
        let all = extractBits(words.y, 14u, 14u) | (words.x >> 30u) << 14u;
        shade = all >> (4u * corner) & 15u;
        if kind != 0u {
            // Water: its bed's tile, and how deep it is.
            out.tint = vec3(f32(tint & 255u) / 255.0, 0.0, 0.0);
            last = tint >> 8u;
        }
    } else {
        let both = words.x >> 24u | (words.z >> 26u) << 8u;
        shade = select(both & 127u, both >> 7u, corner >= 2u);
        if kind != 0u {last = LOD_SKIRT + kind - 1u;}
    }
    // A corner is so many of its tile's cells along x and z, and so many 72nds of a
    // block high; the origin is the tile's corner, and how wide its cells are.
    let place = lod_corner(lod_face(words.xy), corner);
    let local = vec3(place.x * origin.w, place.y / 72.0, place.z * origin.w);
    let relative = terrain_relative(vec3(origin.x, 0.0, origin.z), local);
    out.position = camera.relative_view_projection * vec4(relative, 1.0);
    // The brighter of daylight and the torches' and lava's on it.
    let level = max(words.y >> 28u, u32(lod.day.x));
    out.shade = lod_shade(shade) * lod.light[level / 4u][level % 4u];
    out.relative = relative;
    out.from_chunk = (origin.xz - camera.position.xz) - lod.chunk.xy + local.xz;
    // A tile's origin is whole blocks from the world's, so its own places do for the
    // texture's. A side's texture hangs down from each block's top. Which way the face
    // looks is its place in `far_land::FACINGS`: north, west, up, east, south, down. A side
    // between two chunks is its own cell's, so it is told apart a little way into that.
    out.uv = local.xz;
    var into = vec2(0.0);
    switch way {
        case 1u: {out.uv = vec2(local.z, -local.y); into.x = 0.02;}
        case 3u: {out.uv = vec2(local.z, -local.y); into.x = -0.02;}
        case 0u: {out.uv = vec2(local.x, -local.y); into.y = 0.02;}
        case 4u: {out.uv = vec2(local.x, -local.y); into.y = -0.02;}
        default: {}
    }
    // A plant stands in its cell, not on its edge.
    if last == LOD_PLANT {into = vec2(0.0);}
    out.beyond = out.from_chunk - into;
    out.from_chunk += into;
    let side = !lod_level(words.x);
    out.tile = vec3(tile, select(0u, 1u, tile == 3u && side), last);
    return out;
}
fn lod_average(tile: u32) -> vec4<f32> {
    return textureLoad(lod_averages, vec2<i32>(i32(tile % 16u), i32(tile / 16u)), 0);
}
// A tile that reaches under the chunks drawn in full, or past where the fog is whole: the
// fragments there are left out.
@fragment
fn fs_lod(in: LodVertex) -> @location(0) vec4<f32> {
    let color = lod_color(in);
    if lod_full(in.from_chunk) {discard;}
    if in.tile.z == LOD_CURTAIN {
        // Seen only from a chunk drawn in full on the other side of it.
        if !lod_full(in.beyond) {discard;}
    } else if in.tile.z == LOD_SKIRT {
        // And this only where there is none.
        if lod_full(in.beyond) {discard;}
    } else if in.tile.z == LOD_PLANT {
        if sample_tile(in.tile.x, fract(in.uv)).a < 0.5 {discard;}
    } else if lod_leaves(in.tile.x) {
        // Where there is a gap in the leaves and one in those behind them.
        if sample_tile(in.tile.x, fract(in.uv)).a < 0.5 && lod_behind(in).a < 0.5
            && lod_flatness(in) < 0.5 {discard;}
    }
    // Where the fog is whole the game's far plane would have cut the land off: the sky
    // shows there, not a shape of the fog's colour.
    if color.a >= 1.0 {discard;}
    return vec4(color.rgb, 1.0);
}
// Whether the chunk there is drawn in full.
fn lod_full(from_chunk: vec2<f32>) -> bool {
    let chunk = floor(from_chunk / 16.0);
    if any(abs(chunk) > vec2(31.0)) {return false;}
    let texel = (vec2<i32>(chunk) + vec2<i32>(lod.chunk.zw)) & vec2(63);
    return textureLoad(lod_mask, texel, 0).r > 0.5;
}
fn lod_leaves(tile: u32) -> bool {
    return tile == 52u || tile == 132u;
}
// The leaves behind those at a place, seen through their gaps: the same picture elsewhere,
// and behind that once more. A crown's edge is some three leaves thick.
fn lod_behind(in: LodVertex) -> vec4<f32> {
    let behind = sample_tile(in.tile.x, fract(in.uv + vec2(0.4375, 0.3125)));
    if behind.a >= 0.5 {return behind;}
    return sample_tile(in.tile.x, fract(in.uv + vec2(0.1875, 0.6875)));
}
// How many texels of the tile one pixel covers: past a few, the texture is noise, and the
// tile's average colour is drawn instead, more of it the farther off.
fn lod_flatness(in: LodVertex) -> f32 {
    let texels = max(fwidth(in.uv.x), fwidth(in.uv.y)) * f32(textureDimensions(atlas, 0).x / 16u);
    // The chunks drawn in full never do so: where the land takes over from them it is as
    // theirs, and only some way on is it smoothed, with no line where that begins.
    let reach = lod.day.y;
    return smoothstep(4.0, 16.0, texels) * smoothstep(reach * 1.25, reach * 2.5, length(in.relative));
}
// Every other tile is drawn whole. With nothing left out, what lies behind is rejected by
// its depth before it is shaded.
@fragment
fn fs_lod_whole(in: LodVertex) -> @location(0) vec4<f32> {
    return vec4(lod_color(in).rgb, 1.0);
}
// The land's colour with the fog over it, and how much fog that is.
fn lod_color(in: LodVertex) -> vec4<f32> {
    let far = lod_flatness(in);
    let uv = fract(in.uv);
    var near: vec3<f32>;
    var flat_color: vec3<f32>;
    if in.tile.z > 0u && in.tile.z < LOD_SKIRT {
        // Water is blended over its bed, as a chunk's is drawn over what is under it. The
        // bed has what light Beta leaves it: three levels fewer for each block of water.
        let dark = min(f32(in.tile.z) * 3.0, 15.0) / 15.0;
        let light = (1.0 - dark) / (dark * 3.0 + 1.0) * 0.95 + 0.05;
        let under = u32(round(in.tint.r * 255.0));
        let water = sample_tile(in.tile.x, uv);
        let average = lod_average(in.tile.x);
        near = mix(sample_tile(under, uv).rgb * light, water.rgb, water.a);
        flat_color = mix(lod_average(under).rgb * light, average.rgb, average.a);
    } else if in.tile.y == 1u {
        // RenderBlocks' grass side: the dirt and its green edge, with the biome's grass
        // over the edge.
        let over = sample_tile(38u, uv);
        near = mix(sample_tile(3u, uv).rgb, over.rgb * in.tint, over.a);
        let average = lod_average(38u);
        flat_color = mix(lod_average(3u).rgb, average.rgb * in.tint, average.a);
    } else {
        let texel = sample_tile(in.tile.x, uv);
        let average = lod_average(in.tile.x);
        near = texel.rgb * in.tint;
        flat_color = average.rgb * in.tint;
        if lod_leaves(in.tile.x) {
            // Through the gaps in Fancy's leaves are the leaves behind them: a crown here
            // is its outside alone.
            let behind = lod_behind(in);
            let filled = mix(average.rgb, behind.rgb, step(0.5, behind.a)) * 0.8;
            near = mix(filled, texel.rgb, step(0.5, texel.a)) * in.tint;
        }
    }
    let color = mix(near, flat_color, far) * in.shade;
    let fog = fog_amount(length(in.relative));
    return vec4(mix(color, camera.fog.rgb, fog), fog);
}
