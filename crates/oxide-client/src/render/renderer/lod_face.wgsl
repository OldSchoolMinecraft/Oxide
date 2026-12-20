// A face of the far land, had again from its three words (`far_land/mesh/face.rs` says which
// bits are what, and has the same in Rust). Read by the drawing and by the culling.
struct LodFace {
    // How many cells along x, 72nds of a block up, and cells along z: the corner it starts
    // from, and what leads from there to the next and to the one before.
    start: vec3<f32>,
    across: vec3<f32>,
    up: vec3<f32>,
}
const LOD_UP = 2u;
const LOD_DOWN = 5u;
fn lod_level(word: u32) -> bool {
    let way = word & 7u;
    return way == LOD_UP || way == LOD_DOWN;
}
fn lod_face(words: vec2<u32>) -> LodFace {
    let way = words.x & 7u;
    let plane = f32(extractBits(words.x, 5u, 7u));
    let least = f32(extractBits(words.x, 12u, 6u));
    let far = f32(extractBits(words.x, 18u, 6u));
    let low = f32(extractBits(words.y, 0u, 14u));
    if lod_level(words.x) {
        return LodFace(vec3(plane, low, least), vec3(0.0, 0.0, far + 1.0),
            vec3(f32(extractBits(words.x, 24u, 6u)) + 1.0, 0.0, 0.0));
    }
    let up = vec3(0.0, f32(extractBits(words.y, 14u, 14u)) - low, 0.0);
    if extractBits(words.x, 3u, 2u) == 2u {
        return LodFace(vec3(plane + far, low, least), vec3(1.0 - 2.0 * far, 0.0, 1.0), up);
    }
    let end = least + far + 1.0;
    switch way {
        case 1u: {return LodFace(vec3(plane, low, least), vec3(0.0, 0.0, far + 1.0), up);}
        case 3u: {return LodFace(vec3(plane, low, end), vec3(0.0, 0.0, -far - 1.0), up);}
        case 0u: {return LodFace(vec3(end, low, plane), vec3(-far - 1.0, 0.0, 0.0), up);}
        default: {return LodFace(vec3(least, low, plane), vec3(far + 1.0, 0.0, 0.0), up);}
    }
}
// Its corner of that number, from 0 to 3: cells along x, 72nds up and cells along z. All are
// whole numbers, so this is exact.
fn lod_corner(face: LodFace, corner: u32) -> vec3<f32> {
    var place = face.start;
    if corner == 1u || corner == 2u {place += face.across;}
    if corner >= 2u {place += face.up;}
    return place;
}
// What `lod_cull.wgsl` makes of the runs of faces there are to draw, and the drawing reads.
struct Run {
    // As the tile's: its corner of least x and z, and how wide its cells are.
    origin: vec4<f32>,
    first: u32,
    count: u32,
    group: u32,
    unused: u32,
}
struct Group {
    marks: vec4<u32>,
    run: u32,
    count: u32,
    before: u32,
    unused: u32,
}
struct List {
    starts: vec4<u32>,
    counts: vec4<u32>,
    entries: array<u32>,
}
// Faces to a group, groups to a block.
const GROUP = 128u;
const BLOCK = 256u;
// Faces to an instance of the draw (`lod.rs`).
const BATCH = 4096u;
