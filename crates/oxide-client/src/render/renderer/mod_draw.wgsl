// What mods draw: flat shapes in GUI units, each batch with one image and at most one mask.

struct Screen {
    viewport: vec2<f32>,
    scale: f32,
    unused: f32,
}
@group(0) @binding(0) var<uniform> screen: Screen;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var picture_sampler: sampler;
@group(1) @binding(2) var mask: texture_2d<f32>;
@group(1) @binding(3) var mask_sampler: sampler;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) mask: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) flags: u32,
}

@vertex
fn vs_mod(@location(0) position: vec2<f32>, @location(1) uv: vec2<f32>,
    @location(2) mask: vec2<f32>, @location(3) color: vec4<f32>,
    @location(4) flags: u32) -> VertexOut {
    var out: VertexOut;
    let pixel = position * screen.scale;
    out.position = vec4(pixel.x / screen.viewport.x * 2.0 - 1.0,
        1.0 - pixel.y / screen.viewport.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    out.mask = mask;
    out.color = color;
    out.flags = flags;
    return out;
}

@fragment
fn fs_mod(in: VertexOut) -> @location(0) vec4<f32> {
    // Sharp (4): the smoothing between two texels is held to one pixel of the screen.
    let size = vec2<f32>(textureDimensions(picture));
    let source = in.uv * size;
    let step = vec2(length(vec2(dpdx(source.x), dpdy(source.x))),
        length(vec2(dpdx(source.y), dpdy(source.y))));
    let between = source - 0.5;
    let low = floor(between);
    let weight = clamp((between - low - 0.5) * max(vec2(1.0), 1.0 / max(step, vec2(1e-6))) + 0.5,
        vec2(0.0), vec2(1.0));
    let sharp = (low + 0.5 + weight) / size;
    let texel = textureSample(picture, picture_sampler, select(in.uv, sharp, (in.flags & 4u) != 0u));
    let cover = textureSample(mask, mask_sampler, in.mask).a;
    let masking = in.flags & 3u;
    if masking != 0u {
        // Outside the mask's image counts as clear.
        let inside = all(in.mask >= vec2(0.0)) && all(in.mask <= vec2(1.0));
        let solid = inside && cover > 0.1;
        if (masking == 1u && solid) || (masking == 2u && !solid) {
            discard;
        }
    }
    let color = texel * in.color;
    if color.a <= 0.0 {
        discard;
    }
    return color;
}
