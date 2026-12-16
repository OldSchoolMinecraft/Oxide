// What mods draw in the world: shapes about the frame's eye, each batch with one image, in
// the scene's own fog.

struct Camera {
    view_projection: mat4x4<f32>,
    inverse_view_projection: mat4x4<f32>,
    relative_view_projection: mat4x4<f32>,
    position: vec4<f32>,
    position_low: vec4<f32>,
    viewport: vec4<f32>,
    sky: vec4<f32>,
    fog: vec4<f32>,
    entity_offset: vec4<f32>,
}
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var picture_sampler: sampler;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) relative: vec3<f32>,
}

@vertex
fn vs_world(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>) -> VertexOut {
    var out: VertexOut;
    out.position = camera.relative_view_projection * vec4(position, 1.0);
    out.uv = uv;
    out.color = color;
    out.relative = position;
    return out;
}

// As terrain.wgsl's fog_amount.
fn fog_amount(distance: f32) -> f32 {
    if camera.fog.w > 0.0 && camera.fog.w != 1.0 {
        return 1.0 - exp(-distance * camera.fog.w);
    }
    let near = camera.viewport.z;
    let far = camera.viewport.w;
    return clamp((distance - near) / max(far - near, 0.001), 0.0, 1.0);
}

@fragment
fn fs_world(in: VertexOut) -> @location(0) vec4<f32> {
    let color = textureSample(picture, picture_sampler, in.uv) * in.color;
    // Beta's alpha test: a clear texel hides nothing.
    if color.a < 0.1 {
        discard;
    }
    return vec4(mix(color.rgb, camera.fog.rgb, fog_amount(length(in.relative))), color.a);
}

// What is drawn over everything is not lost in the fog either.
@fragment
fn fs_through(in: VertexOut) -> @location(0) vec4<f32> {
    let color = textureSample(picture, picture_sampler, in.uv) * in.color;
    if color.a < 0.02 {
        discard;
    }
    return color;
}
