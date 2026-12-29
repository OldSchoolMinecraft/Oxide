// Which sections nothing shows of, for the nearer ones are before all of them
// (`renderer/hidden.rs`). The nearest are drawn by now: `shrink` finds the farthest depth in
// each tile of `TILE` pixels a side, and `test` holds the box about each of the other sections
// against the tiles it goes over. One that is behind them all draws nothing this frame.
//
// The depth is this frame's own, so nothing comes into view late, and what is kept is drawn
// in the order it was in, so the picture is the same to the pixel.
struct Info {
    matrix: mat4x4<f32>,
    // The picture, in pixels.
    size: vec2<f32>,
    sections: u32,
}
struct Section {
    // Its box from the eye, and where its draws are among `draws`: the first of each kind,
    // and how many above `PLACE_BITS`, or `NONE`.
    low: vec3<f32>,
    high: vec3<f32>,
    opaque: u32,
    holed: u32,
    other: u32,
    covered: u32,
}
@group(0) @binding(0) var<uniform> info: Info;
@group(0) @binding(1) var<storage, read> sections: array<Section>;
@group(0) @binding(2) var<storage, read_write> draws: array<u32>;

@group(1) @binding(0) var tiles: texture_2d<f32>;

@group(0) @binding(3) var drawn: texture_depth_2d;
@group(0) @binding(4) var shrunk: texture_storage_2d<r32float, write>;

const TILE = 8u;
const NONE = 0xFFFFFFFFu;
const PLACE_BITS = 28u;

@compute @workgroup_size(8, 8)
fn shrink(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(drawn);
    let start = id.xy * TILE;
    if any(start >= size) {return;}
    let end = min(start + TILE, size);
    // Depth is 1 at the eye and less the farther off, 0 where nothing is drawn.
    var farthest = 1.0;
    for (var y = start.y; y < end.y; y++) {
        for (var x = start.x; x < end.x; x++) {
            farthest = min(farthest, textureLoad(drawn, vec2(x, y), 0));
        }
    }
    textureStore(shrunk, id.xy, vec4(farthest));
}

// The most tiles gone through for one section: one that covers more is drawn.
const MOST = 1024;

fn shows(section: Section) -> bool {
    var least = vec2(1e30);
    var most = vec2(-1e30);
    var nearest = 0.0;
    for (var corner = 0u; corner < 8u; corner++) {
        let high = vec3((corner & 1u) != 0u, (corner & 2u) != 0u, (corner & 4u) != 0u);
        let clip = info.matrix * vec4(select(section.low, section.high, high), 1.0);
        // Beside the eye or behind it.
        if clip.w < 0.5 {return true;}
        let at = clip.xyz / clip.w;
        least = min(least, at.xy);
        most = max(most, at.xy);
        nearest = max(nearest, at.z);
    }
    // Rows are counted from the top. A pixel more on every side, for what the card rounds.
    let low = (vec2(least.x, -most.y) * 0.5 + 0.5) * info.size - 1.0;
    let high = (vec2(most.x, -least.y) * 0.5 + 0.5) * info.size + 1.0;
    let side = f32(TILE);
    let first = vec2<i32>(clamp(low, vec2(0.0), info.size - 1.0) / side);
    let last = vec2<i32>(clamp(high, vec2(0.0), info.size - 1.0) / side);
    let across = last - first + 1;
    if across.x * across.y > MOST {return true;}
    // A little nearer than it is, for the same reason.
    nearest *= 1.0001;
    for (var y = first.y; y <= last.y; y++) {
        for (var x = first.x; x <= last.x; x++) {
            if nearest >= textureLoad(tiles, vec2(x, y), 0).x {return true;}
        }
    }
    return false;
}

fn leave(place: u32, instances: u32) {
    if place == NONE {return;}
    let first = place & ((1u << PLACE_BITS) - 1u);
    for (var at = first; at < first + (place >> PLACE_BITS); at++) {
        draws[at * 5u + 1u] = instances;
    }
}

@compute @workgroup_size(64)
fn test(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= info.sections {return;}
    let section = sections[id.x];
    // How many instances of it are drawn: the second of a draw's five arguments.
    let instances = u32(shows(section));
    leave(section.opaque, instances);
    leave(section.holed, instances);
    leave(section.other, instances);
    leave(section.covered, instances);
}
