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

// What stands in the world (mod_placed.rs): the anchor its places are counted from, from the
// frame's eye, and the time since the epoch its times are counted from.
@group(2) @binding(0) var<uniform> standing: vec4<f32>;

struct ShapeCorner {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) uv_goal: vec2<f32>,
    @location(3) shown: vec2<f32>,
    @location(4) track_0: vec4<f32>,
    @location(5) track_1: vec4<f32>,
    @location(6) track_2: vec4<f32>,
    @location(7) track_3: vec4<f32>,
}

struct Thing {
    @location(8) origin: vec4<f32>,
    @location(9) goal: vec4<f32>,
    @location(10) phase: vec4<f32>,
    @location(11) color: vec4<f32>,
    @location(12) facing: u32,
}

// How much of its way something is that set out at `start`, `rate` of it a second.
fn gone(start: f32, rate: f32) -> f32 {
    if rate <= 0.0 {
        return 1.0;
    }
    return clamp((standing.w - start) * rate, 0.0, 1.0);
}

fn between(a: vec4<f32>, b: vec4<f32>, phase: f32) -> vec3<f32> {
    return mix(a.yzw, b.yzw, (phase - a.x) / max(b.x - a.x, 0.000001));
}

// Where a part is along its track.
fn along(corner: ShapeCorner, phase: f32) -> vec3<f32> {
    if phase <= corner.track_0.x {
        return corner.track_0.yzw;
    }
    if phase <= corner.track_1.x {
        return between(corner.track_0, corner.track_1, phase);
    }
    if phase <= corner.track_2.x {
        return between(corner.track_1, corner.track_2, phase);
    }
    if phase <= corner.track_3.x {
        return between(corner.track_2, corner.track_3, phase);
    }
    return corner.track_3.yzw;
}

// A shape's own up turned to a side: down, up, north, south, west, east.
fn turned(p: vec3<f32>, facing: u32) -> vec3<f32> {
    switch facing {
        case 0u: { return vec3(p.x, -p.y, -p.z); }
        case 2u: { return vec3(p.x, p.z, -p.y); }
        case 3u: { return vec3(p.x, -p.z, p.y); }
        case 4u: { return vec3(-p.y, p.x, p.z); }
        case 5u: { return vec3(p.y, -p.x, p.z); }
        default: { return p; }
    }
}

@vertex
fn vs_standing(corner: ShapeCorner, thing: Thing) -> VertexOut {
    var out: VertexOut;
    let phase = mix(thing.phase.x, thing.phase.y, gone(thing.phase.z, thing.phase.w));
    out.uv = mix(corner.uv, corner.uv_goal, clamp(phase, 0.0, 1.0));
    out.color = thing.color;
    if phase < corner.shown.x || phase > corner.shown.y {
        // Every corner of it at one place out of sight.
        out.position = vec4(2.0, 2.0, 2.0, 1.0);
        out.relative = vec3(0.0);
        return out;
    }
    let place = mix(thing.origin.xyz, thing.goal.xyz, gone(thing.origin.w, thing.goal.w));
    let relative = standing.xyz + place
        + turned(corner.position + along(corner, phase), thing.facing);
    out.position = camera.relative_view_projection * vec4(relative, 1.0);
    out.relative = relative;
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
