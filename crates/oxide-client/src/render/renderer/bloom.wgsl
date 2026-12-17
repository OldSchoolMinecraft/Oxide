// The soft halo about what glows (renderer/glow/halo.rs). The scene's alpha says how much of
// each pixel does (glow.wgsl); only that is spread, so snow, the sun and white walls never
// bloom, and a lamp behind a wall has no pixel to bloom from.
//
// Two passes, as each pass has a cost of its own however little it draws: `gather` makes the
// three rings at once, each four times as wide as the last, and `compose` lays them over the
// scene.
struct Bloom {
    // How strong the halo is, and how much of each wider ring goes into it.
    strength: f32,
    spread: f32,
    // The scene has the target's own size: its pixels are taken as they are.
    exact: f32,
    unused: f32,
}
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<uniform> bloom: Bloom;

@group(1) @binding(0) var near_out: texture_storage_2d<rgba16float, write>;
@group(1) @binding(1) var middle_out: texture_storage_2d<rgba16float, write>;
@group(1) @binding(2) var far_out: texture_storage_2d<rgba16float, write>;

@group(1) @binding(3) var near: texture_2d<f32>;
@group(1) @binding(4) var middle: texture_2d<f32>;
@group(1) @binding(5) var far: texture_2d<f32>;

var<workgroup> sums: array<vec3<f32>, 256>;

// The light the 16 scene pixels under a texel of the nearest ring send out, as light adds up
// and not as screens show it.
fn light_under(texel: vec2<i32>) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(source));
    let first = texel * 4;
    if any(first >= size) {return vec3(0.0);}
    // Nearly everywhere none of them glows, which their alpha alone tells, four at a time.
    let step = 1.0 / vec2<f32>(size);
    let corner = vec2<f32>(first) * step;
    let dull = textureGather(3, source, linear_sampler, corner + step)
        + textureGather(3, source, linear_sampler, corner + step * vec2(3.0, 1.0))
        + textureGather(3, source, linear_sampler, corner + step * vec2(1.0, 3.0))
        + textureGather(3, source, linear_sampler, corner + step * 3.0);
    if dull.x + dull.y + dull.z + dull.w > 15.998 {return vec3(0.0);}
    var sum = vec3(0.0);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let pixel = textureLoad(source, min(first + vec2(x, y), size - 1), 0);
            sum += pixel.rgb * pixel.rgb * (1.0 - pixel.a);
        }
    }
    return sum / 16.0;
}

// A group is 16 texels of the near ring each way: 4 of the middle one and 1 of the far.
@compute @workgroup_size(16, 16)
fn gather(@builtin(global_invocation_id) id: vec3<u32>,
    @builtin(local_invocation_id) local: vec3<u32>,
    @builtin(workgroup_id) group: vec3<u32>) {
    let at = vec2<i32>(id.xy);
    let light = light_under(at);
    if all(at < vec2<i32>(textureDimensions(near_out))) {
        textureStore(near_out, at, vec4(light, 1.0));
    }
    let index = local.y * 16u + local.x;
    sums[index] = light;
    workgroupBarrier();
    if local.x % 4u == 0u && local.y % 4u == 0u {
        var sum = vec3(0.0);
        for (var y = 0u; y < 4u; y++) {
            for (var x = 0u; x < 4u; x++) {
                sum += sums[index + y * 16u + x];
            }
        }
        sums[index] = sum / 16.0;
    }
    workgroupBarrier();
    if local.x % 4u == 0u && local.y % 4u == 0u {
        let place = vec2<i32>(group.xy * 4u + local.xy / 4u);
        if all(place < vec2<i32>(textureDimensions(middle_out))) {
            textureStore(middle_out, place, vec4(sums[index], 1.0));
        }
    }
    if index == 0u {
        var sum = vec3(0.0);
        for (var y = 0u; y < 16u; y += 4u) {
            for (var x = 0u; x < 16u; x += 4u) {
                sum += sums[y * 16u + x];
            }
        }
        let place = vec2<i32>(group.xy);
        if all(place < vec2<i32>(textureDimensions(far_out))) {
            textureStore(far_out, place, vec4(sum / 16.0, 1.0));
        }
    }
}

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) corner: u32) -> Out {
    let position = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0))[corner];
    return Out(vec4(position, 0.0, 1.0), position * vec2(0.5, -0.5) + vec2(0.5));
}

fn ring_tap(ring: texture_2d<f32>, at: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(ring, linear_sampler, at, 0.0).rgb;
}

// A ring at many times its size, smooth between its texels: a cubic B-spline over 16 of them,
// in four taps.
fn smooth_tap(ring: texture_2d<f32>, uv: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(ring));
    let at = uv * size - 0.5;
    let first = floor(at);
    let f = at - first;
    let g = 1.0 - f;
    let w0 = g * g * g / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let low = (first - 0.5 + w1 / (w0 + w1)) / size;
    let high = (first + 1.5 + w3 / (w2 + w3)) / size;
    let x = w0.x + w1.x;
    let y = w0.y + w1.y;
    return mix(
        mix(ring_tap(ring, high), ring_tap(ring, vec2(low.x, high.y)), x),
        mix(ring_tap(ring, vec2(high.x, low.y)), ring_tap(ring, low), x), y);
}

@fragment
fn compose(in: Out) -> @location(0) vec4<f32> {
    var scene: vec4<f32>;
    if bloom.exact > 0.5 {
        scene = textureLoad(source, vec2<i32>(in.position.xy), 0);
    } else {
        scene = textureSampleLevel(source, linear_sampler, in.uv, 0.0);
    }
    let color = scene.rgb;
    let spread = bloom.spread;
    let light = (textureSampleLevel(near, linear_sampler, in.uv, 0.0).rgb
        + spread * smooth_tap(middle, in.uv)
        + spread * spread * smooth_tap(far, in.uv)) * bloom.strength;
    if max(max(light.r, light.g), light.b) < 0.00002 {return vec4(color, 1.0);}
    // Any amount of light comes to less than white, and is laid over what is there: neither
    // clips. Little of it lies on what glows itself, whose picture it would bleach. Some noise
    // keeps the dark ends of a halo from showing as rings.
    let part = light / (light + 0.8);
    let shown = mix(sqrt(part), part, 0.35) * mix(0.25, 1.0, scene.a);
    let noise = fract(52.9829189 * fract(dot(in.position.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
    return vec4(1.0 - (1.0 - color) * (1.0 - shown) + noise / 255.0, 1.0);
}
