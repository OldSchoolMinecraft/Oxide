// Which of the far land's faces can show (`renderer/lod.rs`). Far off most are so small that
// they lie between the centres of the pixels, where nothing of them would be drawn; finding
// that out here costs far less than having each set up as two triangles. What is left is
// listed in the order it was in, so the picture is the same to the pixel.
//
// The runs to draw (a tile's faces that look some way) are gone through in groups of
// `GROUP` faces, each of one run. `cull` marks the faces of each group that can show,
// `count` and `total` add up how many come before each, and `list_faces` writes them down.
//
// It is done once the chunks and the nearest tiles are drawn, for the rest: a face is held
// against the depth of every pixel it could show in. That is this frame's own depth, so
// nothing comes into view late.
struct Cull {
    matrix: mat4x4<f32>,
    // The camera's place, rounded, and what is left of it (`terrain_relative`).
    position: vec4<f32>,
    position_low: vec4<f32>,
    // How many groups and runs there are.
    groups: u32,
    runs: u32,
    unused: vec2<u32>,
    // The groups each of the three draws begins at: those of it and those before.
    parts: vec4<u32>,
}
@group(0) @binding(0) var<uniform> cull_info: Cull;
@group(0) @binding(1) var<storage, read> faces: array<u32>;
@group(0) @binding(2) var<storage, read> runs: array<Run>;
@group(0) @binding(3) var<storage, read_write> groups: array<Group>;
@group(0) @binding(4) var<storage, read_write> blocks: array<u32>;
@group(0) @binding(5) var<storage, read_write> list: List;
@group(0) @binding(6) var<storage, read_write> draws: array<u32>;

// What is drawn already.
@group(1) @binding(0) var drawn: texture_depth_2d;

var<workgroup> run_index: u32;
var<workgroup> marks: array<atomic<u32>, 4>;

fn group_number(id: vec3<u32>) -> u32 {
    return id.x + id.y * 65535u;
}
// Where a face lies in the picture.
struct Place {
    // From its least to its greatest, right and down, the whole picture being 0 to 1.
    low: vec2<f32>,
    high: vec2<f32>,
    // The depth of its nearest corner: 1 at the eye, less the farther off.
    nearest: f32,
    // Its corners, as the first two.
    corners: array<vec2<f32>, 4>,
    // It is beside the eye or behind it, in part: left for the card to cut.
    beside: bool,
    outside: bool,
}
// The first and last pixels whose centres lie between two places in pixels. The card rounds a
// corner to a 256th of a pixel, so one this near counts. None if the last is before the first.
const NEAR = 1.0 / 64.0;
fn first_pixel(least: vec2<f32>) -> vec2<f32> {return ceil(least - NEAR - 0.5);}
fn last_pixel(most: vec2<f32>) -> vec2<f32> {return floor(most + NEAR - 0.5);}
fn find(face: LodFace, origin: vec4<f32>) -> Place {
    var least = vec2(1e30);
    var most = vec2(-1e30);
    var nearest = 0.0;
    var corners: array<vec2<f32>, 4>;
    let base = (vec3(origin.x, 0.0, origin.z) - cull_info.position.xyz);
    for (var corner = 0u; corner < 4u; corner++) {
        let place = lod_corner(face, corner);
        let local = vec3(place.x * origin.w, place.y / 72.0, place.z * origin.w);
        let clip = cull_info.matrix * vec4(base + (local - cull_info.position_low.xyz), 1.0);
        // Beside the eye or behind it: left for the card to cut.
        if clip.w < 0.5 {return Place(vec2(0.0), vec2(0.0), 0.0, corners, true, false);}
        let at = clip.xyz / clip.w;
        least = min(least, at.xy);
        most = max(most, at.xy);
        nearest = max(nearest, at.z);
        // The pixels' rows are counted from the top.
        corners[corner] = vec2(at.x, -at.y) * 0.5 + 0.5;
    }
    let outside = any(most < vec2(-1.001)) || any(least > vec2(1.001));
    return Place(vec2(least.x, -most.y) * 0.5 + 0.5, vec2(most.x, -least.y) * 0.5 + 0.5,
        nearest, corners, false, outside);
}
// Whether a place in pixels is in the face or within `NEAR` of it: on the same side of all its
// edges, however it is turned.
fn within(place: Place, size: vec2<f32>, at: vec2<f32>) -> bool {
    var left = true;
    var right = true;
    var last = place.corners[3] * size - at;
    for (var corner = 0u; corner < 4u; corner++) {
        let to = place.corners[corner] * size - at;
        let edge = to - last;
        // How far off the edge's line it is, times the edge's length.
        let side = last.x * edge.y - last.y * edge.x;
        let near = (abs(edge.x) + abs(edge.y)) * NEAR;
        left = left && side >= -near;
        right = right && side <= near;
        last = to;
    }
    return left || right;
}
// Whether a face has a pixel's centre in it where nothing drawn already is nearer. One that
// goes over many pixels is kept: there are few of those.
const MOST_PIXELS = 4.0;
fn shows(face: LodFace, origin: vec4<f32>) -> bool {
    let place = find(face, origin);
    if place.beside {return true;}
    if place.outside {return false;}
    let size = vec2<f32>(textureDimensions(drawn));
    let first = max(first_pixel(place.low * size), vec2(0.0));
    let last = min(last_pixel(place.high * size), size - 1.0);
    if any(last < first) {return false;}
    if any(last - first >= vec2(MOST_PIXELS)) {return true;}
    // A little nearer than it is, for what the card rounds.
    let nearest = place.nearest * 1.0001;
    for (var y = i32(first.y); y <= i32(last.y); y++) {
        for (var x = i32(first.x); x <= i32(last.x); x++) {
            if nearest >= textureLoad(drawn, vec2(x, y), 0)
                && within(place, size, vec2(f32(x), f32(y)) + 0.5) {return true;}
        }
    }
    return false;
}
fn find_run(group: u32, lane: u32) {
    if lane != 0u {return;}
    // The last run that begins at this group or before it.
    var low = 0u;
    var high = cull_info.runs;
    while high - low > 1u {
        let middle = (low + high) / 2u;
        if runs[middle].group <= group {low = middle;} else {high = middle;}
    }
    run_index = low;
}
// Where the face of a lane begins among `faces`, if the group has one for it.
const NO_FACE = 0xFFFFFFFFu;
fn face_of(group: u32, lane: u32, run: Run) -> u32 {
    let face = (group - run.group) * GROUP + lane;
    if group >= cull_info.groups || face >= run.count {return NO_FACE;}
    return (run.first + face) * 3u;
}
fn mark(lane: u32) {
    atomicOr(&marks[lane / 32u], 1u << (lane % 32u));
}
fn note_group(group: u32, lane: u32, run: u32) {
    if lane != 0u || group >= cull_info.groups {return;}
    let found = vec4(atomicLoad(&marks[0]), atomicLoad(&marks[1]),
        atomicLoad(&marks[2]), atomicLoad(&marks[3]));
    let each = countOneBits(found);
    groups[group] = Group(found, run, each.x + each.y + each.z + each.w, 0u, 0u);
}
@compute @workgroup_size(128)
fn cull(@builtin(workgroup_id) id: vec3<u32>,
    @builtin(local_invocation_index) lane: u32) {
    let group = group_number(id);
    find_run(group, lane);
    let at = workgroupUniformLoad(&run_index);
    let run = runs[at];
    let word = face_of(group, lane, run);
    if word != NO_FACE
        && shows(lod_face(vec2(faces[word], faces[word + 1u])), run.origin) {
        mark(lane);
    }
    workgroupBarrier();
    note_group(group, lane, at);
}

var<workgroup> sums: array<u32, 256>;
// How many come before each group within its block of them, and how many each block has.
@compute @workgroup_size(256)
fn count(@builtin(workgroup_id) id: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let group = id.x * BLOCK + lane;
    var own = 0u;
    if group < cull_info.groups {own = groups[group].count;}
    sums[lane] = own;
    for (var step = 1u; step < BLOCK; step *= 2u) {
        workgroupBarrier();
        if (lane & step) != 0u {sums[lane] += sums[(lane | (step - 1u)) - step];}
        workgroupBarrier();
    }
    if group < cull_info.groups {groups[group].before = sums[lane] - own;}
    if lane == BLOCK - 1u {blocks[id.x] = sums[lane];}
}
fn before(group: u32, all: u32) -> u32 {
    if group >= cull_info.groups {return all;}
    return blocks[group / BLOCK] + groups[group].before;
}
// How many come before each block, and from that what the three draws are.
@compute @workgroup_size(1)
fn total() {
    var all = 0u;
    for (var block = 0u; block * BLOCK < cull_info.groups; block++) {
        let own = blocks[block];
        blocks[block] = all;
        all += own;
    }
    for (var part = 0u; part < 3u; part++) {
        let start = before(cull_info.parts[part], all);
        var end = all;
        if part < 2u {end = before(cull_info.parts[part + 1u], all);}
        list.starts[part] = start;
        list.counts[part] = end - start;
        let at = part * 5u;
        draws[at] = select(0u, BATCH * 6u, end > start);
        draws[at + 1u] = (end - start + BATCH - 1u) / BATCH;
        draws[at + 2u] = 0u;
        draws[at + 3u] = 0u;
        draws[at + 4u] = 0u;
    }
}
@compute @workgroup_size(128)
fn list_faces(@builtin(workgroup_id) id: vec3<u32>,
    @builtin(local_invocation_index) lane: u32) {
    let group = group_number(id);
    if group >= cull_info.groups {return;}
    let found = groups[group];
    let word = lane / 32u;
    let bit = lane % 32u;
    if (found.marks[word] >> bit & 1u) == 0u {return;}
    var place = blocks[group / BLOCK] + found.before
        + countOneBits(found.marks[word] & ((1u << bit) - 1u));
    for (var lower = 0u; lower < word; lower++) {place += countOneBits(found.marks[lower]);}
    list.entries[place] = group * GROUP + lane;
}
