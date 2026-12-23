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
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;
@group(0) @binding(3) var skins: texture_2d_array<f32>;
@group(0) @binding(4) var ui_textures: texture_2d_array<f32>;
@group(0) @binding(5) var player_textures: texture_2d_array<f32>;
@group(0) @binding(6) var paintings: texture_2d<f32>;
@group(0) @binding(7) var particles: texture_2d<f32>;
@group(0) @binding(8) var minimap_texture: texture_2d<f32>;
@group(0) @binding(9) var light_table: texture_2d<f32>;
@group(1) @binding(0) var<uniform> sign_origin: vec4<f32>;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec3<f32>,
    @location(2) shade: f32,
    @location(3) @interpolate(flat) mode: f32,
    @location(4) distance: f32,
    @location(5) @interpolate(flat) tile: u32,
    @location(6) lit_tint: vec3<f32>,
    @location(7) hurt_red: f32,
    // RenderLiving's colour multiplier: how much white is laid over.
    @location(8) @interpolate(flat) white: f32,
    @location(9) prism_view_position: vec3<f32>,
    @location(10) prism_light: vec2<f32>,
    // Camera-relative terrain position; zero for everything else. Fog uses its
    // length per fragment, because distance is not linear across a large quad.
    @location(11) fog_relative: vec3<f32>,
}

// Terrain vertices store light before sky darkening, so a change in darkness
// needs no remesh. A negative shade is -(1 + factor + 4 * sample 3 + 8192 * the
// tile's ninth and tenth bits), and the tile's upper 24 bits hold samples 0-2 (each block << 4 | sky). The table holds
// the CPU-computed factor * average brightness for every combination of levels.
struct TerrainLight {
    shade: f32,
    tile: u32,
}
fn terrain_light(shade: f32, tile: u32) -> TerrainLight {
    if shade >= 0.0 {return TerrainLight(shade, tile);}
    let code = u32(-shade) - 1u;
    let samples = (tile >> 8u) | ((code >> 2u) << 24u);
    let darkness = u32(camera.entity_offset.w);
    var index = (code & 3u) << 16u;
    for (var i = 0u; i < 4u; i++) {
        let sample = (samples >> (8u * i)) & 255u;
        let sky = sample & 15u;
        index |= max(sample >> 4u, sky - min(sky, darkness)) << (4u * i);
    }
    let lit = textureLoad(light_table, vec2<i32>(i32(index & 511u), i32(index >> 9u)), 0).r;
    return TerrainLight(lit, lit_tile(shade, tile));
}

// mesh::Vertex::atlas_tile: a GPU-lit vertex keeps its tile's ninth and tenth bits in the shade code.
fn lit_tile(shade: f32, tile: u32) -> u32 {
    if shade >= 0.0 {return tile;}
    return (tile & 255u) | (((u32(-shade) - 1u) >> 13u) & 3u) << 8u;
}

// EntityRenderer.updateLightmap in the End: what no block lights is a dim green, which goes
// over into white as the light does. The light itself is `lighting::brightness`'s.
fn end_cast(shade: f32) -> vec3<f32> {
    if camera.position_low.w >= 0.0 {return vec3(1.0);}
    return mix(vec3(0.89, 1.11, 1.0), vec3(1.0), clamp((shade - 0.25) / 0.6, 0.0, 1.0));
}

fn terrain_relative(position: vec3<f32>, position_low: vec3<f32>) -> vec3<f32> {
    // Subtract the rounded high component first, then the small remainder.
    return (position-camera.position.xyz)+(position_low-camera.position_low.xyz);
}

struct WaterDepthVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) mode: f32,
    @location(2) @interpolate(flat) tile: u32,
}

@vertex
fn vs_water_depth(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(3) shade: f32, @location(4) mode: f32, @location(5) packed_tile: u32,
    @location(6) position_low: vec3<f32>) -> WaterDepthVertex {
    // Packed light samples share the atlas selector. Depth needs only the tile.
    let tile = lit_tile(shade, packed_tile);
    let clip = camera.relative_view_projection * vec4(terrain_relative(position, position_low), 1.0);
    return WaterDepthVertex(clip, uv, mode, tile);
}

@vertex
fn vs_terrain(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) packed_mode: f32,
    @location(5) tile: u32, @location(6) position_low: vec3<f32>) -> VertexOut {
    let light = terrain_light(shade, tile);
    return terrain_vertex(position, uv, tint, light.shade, packed_mode, light.tile, position_low);
}

// Packed opaque chunk vertices: chunk-local positions and 8-bit tint with the
// mode in the fourth byte. The integer chunk origin is the
// high position part and the local offset the low part.
@vertex
fn vs_chunk(@location(0) local: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint_mode: vec4<f32>, @location(3) shade: f32, @location(5) tile: u32,
    @location(6) origin: vec4<f32>) -> VertexOut {
    let light = terrain_light(shade, tile);
    let mode = round(tint_mode.a * 255.0);
    return terrain_vertex(origin.xyz, uv, tint_mode.rgb, light.shade, mode,
        light.tile, local);
}

@vertex
fn vs_prism_crack(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) packed_mode: f32,
    @location(5) tile: u32, @location(6) position_low: vec3<f32>) -> VertexOut {
    let light = terrain_light(shade, tile);
    var out = terrain_vertex(position, uv, tint, light.shade, packed_mode, light.tile, position_low);
    // Forward depth has fewer significant bits at distance. Cover its rounding
    // error after the depth restore, in addition to the native polygon offset.
    out.position.z += 0.00000024 * out.position.w;
    return out;
}

fn terrain_vertex(position: vec3<f32>, uv: vec2<f32>, tint: vec3<f32>,
    shade: f32, packed_mode: f32, tile: u32, position_low: vec3<f32>) -> VertexOut {
    var out: VertexOut;
    let white=floor(packed_mode/1024.0);
    let mode=packed_mode-white*1024.0;
    out.white=white/255.0;
    let relative = terrain_relative(position, position_low);
    out.position = camera.relative_view_projection*vec4(relative,1.0);
    if mode>9.5 && mode<10.5 {
        // RenderGlobal.drawSelectionBox: GL lines stay 2 pixels wide at any distance.
        // Clip both ends to the near plane for the direction; offsets scale with w.
        var a=out.position;
        var b=camera.relative_view_projection*vec4(relative+tint,1.0);
        if a.w<0.01 {a=mix(b,a,(b.w-0.01)/(b.w-a.w));}
        if b.w<0.01 {b=mix(a,b,(a.w-0.01)/(a.w-b.w));}
        let half=camera.viewport.xy*0.5;
        let along=(b.xy/b.w-a.xy/a.w)*half;
        let side=normalize(vec2(-along.y,along.x)+vec2(1e-6,0.0));
        out.position+=vec4(side*uv.x/half*out.position.w,0.0,0.0);
    }
    out.uv = uv;
    out.tint = tint;
    out.shade = shade;
    out.mode = mode;
    out.distance = length(relative);
    out.fog_relative = relative;
    out.tile = tile;
    // Tessellator stores vertex colours in unsigned bytes before interpolation.
    out.lit_tint = floor(clamp(tint*shade*end_cast(shade),vec3(0.0),vec3(1.0))*255.0)/255.0;
    if (mode-select(0.0,64.0,mode>=64.0))<3.5 || (mode>10.5 && mode<11.5) {out.shade=floor(shade*255.0)/255.0;}
    out.hurt_red=select(-1.0,clamp(tint.r*shade,0.0,1.0),mode>=64.0);
    out.mode=mode-select(0.0,64.0,mode>=64.0);
    return out;
}

@vertex
fn vs_entities(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) packed_mode: f32,
    @location(5) tile: u32) -> VertexOut {
    return entity_vertex(position+camera.entity_offset.xyz, uv, tint, shade, packed_mode, tile);
}

fn entity_vertex(relative: vec3<f32>, uv: vec2<f32>, tint: vec3<f32>,
    shade: f32, packed_mode: f32, tile: u32) -> VertexOut {
    var out: VertexOut;
    let white=floor(packed_mode/1024.0);
    let flagged=packed_mode-white*1024.0;
    let enchanted=select(0.0,128.0,flagged>=128.0);
    let mode=flagged-enchanted;
    out.white=white/255.0;
    out.position=camera.relative_view_projection*vec4(relative,1.0);
    out.uv=uv; out.tint=tint; out.shade=shade; out.mode=mode; out.tile=tile;
    out.distance=length(relative);
    out.lit_tint=floor(clamp(tint*shade*end_cast(shade),vec3(0.0),vec3(1.0))*255.0)/255.0;
    if (mode-select(0.0,64.0,mode>=64.0))<3.5 || (mode>10.5 && mode<11.5) {out.shade=floor(shade*255.0)/255.0;}
    out.hurt_red=select(-1.0,clamp(tint.r*shade,0.0,1.0),mode>=64.0);
    out.mode=mode-select(0.0,64.0,mode>=64.0)+enchanted;
    return out;
}

struct PrismEntityCamera {
    view: mat4x4<f32>,
    projection: mat4x4<f32>,
}
@group(1) @binding(0) var<uniform> prism_entity_camera: PrismEntityCamera;

@vertex
fn vs_prism_entities(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) packed_mode: f32,
    @location(5) tile: u32, @location(6) position_low: vec3<f32>,
    @location(7) prism_tint: vec4<f32>, @location(8) prism_light: vec2<f32>) -> VertexOut {
    let relative = position + camera.entity_offset.xyz + position_low;
    let has_light = prism_tint.a > 0.5;
    var out = entity_vertex(relative, uv, select(tint, prism_tint.rgb, has_light),
        select(shade, 1.0, has_light), packed_mode, tile);
    let view_position = prism_entity_camera.view * vec4(relative, 1.0);
    let clip = prism_entity_camera.projection * view_position;
    out.position = vec4(clip.x, -clip.y, (clip.z + clip.w) * 0.5, clip.w);
    out.prism_view_position = view_position.xyz;
    out.prism_light = select(vec2(0.0, 1.0), prism_light, has_light);
    return out;
}

struct PrismEntityGbuffer {
    @location(0) albedo: vec4<f32>,
    @location(1) material_light: vec4<f32>,
    @location(2) normal: vec4<f32>,
    @location(3) specular: vec4<f32>,
    @location(4) solid_normal: vec4<f32>,
}

@fragment
fn fs_prism_entities(in: VertexOut) -> PrismEntityGbuffer {
    let tangent = dpdx(in.prism_view_position);
    let bitangent = dpdy(in.prism_view_position);
    let normal = normalize(cross(tangent, bitangent));
    let facing = select(-normal, normal, dot(normal, in.prism_view_position) < 0.0);
    let encoded_normal = vec4(facing * 0.5 + 0.5, 1.0);
    var color = surface_color(in);
    if color.a <= 0.1 { discard; }
    if in.hurt_red >= 0.0 {
        color = vec4(mix(color.rgb, vec3(in.hurt_red, 0.0, 0.0), 0.4), color.a);
    }
    color = vec4(mix(color.rgb, vec3(1.0), in.white), color.a);
    let block_light = in.prism_light.x * in.prism_light.x * in.prism_light.x;
    return PrismEntityGbuffer(color, vec4(1.0 / 255.0, block_light, in.prism_light.y, 1.0),
        encoded_normal, vec4(0.0, 0.0, 0.0, 1.0), encoded_normal);
}

@fragment
fn fs_terrain(in: VertexOut) -> @location(0) vec4<f32> {
    var color = surface_color(in);
    if in.hurt_red>=0.0 { color=vec4(mix(color.rgb,vec3(in.hurt_red,0.0,0.0),0.4),color.a); }
    if in.white>0.0 { color=vec4(mix(color.rgb,vec3(1.0),in.white),color.a); }
    let terrain = any(in.fog_relative != vec3(0.0));
    let fog = fog_amount(select(in.distance, length(in.fog_relative), terrain));
    return vec4(mix(color.rgb,camera.fog.rgb,fog),color.a);
}

@fragment
fn fs_water_depth(in: WaterDepthVertex) {
    var alpha: f32;
    if in.mode == 19.0 {
        alpha = sample_terrain_atlas(in.uv).a;
    } else if in.mode == 11.0 {
        alpha = sample_water_tile(in.tile, in.uv).a;
    } else {
        // Mode 40 uses a regular tile, including glass and ice.
        alpha = sample_tile(in.tile, in.uv).a;
    }
    if alpha < 0.1 { discard; }
}

@vertex
fn vs_sign_text(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) mode: f32,
    @location(5) tile: u32) -> VertexOut {
    return sign_text_vertex(position, uv, tint, shade, mode, tile);
}

@vertex
fn vs_prism_sign_text(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) mode: f32,
    @location(5) tile: u32) -> VertexOut {
    var out = sign_text_vertex(position, uv, tint, shade, mode, tile);
    // The text sits 0.005 blocks off its board. Depth restored from a pack's
    // forward depth is coarser than that past about 50 blocks: see vs_prism_crack.
    out.position.z += 0.00000024 * out.position.w;
    return out;
}

fn sign_text_vertex(position: vec3<f32>, uv: vec2<f32>, tint: vec3<f32>, shade: f32,
    mode: f32, tile: u32) -> VertexOut {
    let relative=position+sign_origin.xyz;
    var out: VertexOut;
    out.position=camera.relative_view_projection*vec4(relative,1.0);
    // TileEntityRenderer measures the sign block's center, not each glyph
    // corner. Relocating only some corners stretches triangles across the view.
    let anchor=vec3<f32>(f32(bitcast<i32>(tile<<24u)>>24),
        f32(bitcast<i32>(tile<<16u)>>24),f32(bitcast<i32>(tile<<8u)>>24));
    let sign_center=anchor+vec3(0.5)+sign_origin.xyz;
    if dot(sign_center,sign_center)>=4096.0 {out.position=vec4(0.0,0.0,2.0,1.0);}
    out.uv=uv;out.tint=tint;out.shade=shade;out.mode=mode;out.tile=tile;
    out.distance=length(relative);out.lit_tint=clamp(tint*shade,vec3(0.0),vec3(1.0));
    out.hurt_red=-1.0; return out;
}

// A "%blur%" texture: GL_LINEAR over one UI layer.
fn ui_linear(uv: vec2<f32>, layer: i32) -> vec4<f32> {
    let p=clamp(uv,vec2<f32>(0.0),vec2<f32>(1.0))*f32(textureDimensions(ui_textures).x)-0.5;
    let f=fract(p);
    let a=clamp(vec2<i32>(floor(p)),vec2<i32>(0),vec2<i32>(textureDimensions(ui_textures))-vec2<i32>(1));
    let b=clamp(vec2<i32>(floor(p))+vec2<i32>(1),vec2<i32>(0),vec2<i32>(textureDimensions(ui_textures))-vec2<i32>(1));
    let top=mix(textureLoad(ui_textures,a,layer,0),textureLoad(ui_textures,vec2<i32>(b.x,a.y),layer,0),f.x);
    let bottom=mix(textureLoad(ui_textures,vec2<i32>(a.x,b.y),layer,0),textureLoad(ui_textures,b,layer,0),f.x);
    return mix(top,bottom,f.y);
}

fn minimap_texel(source: vec2<f32>, side: i32, filtering: bool, texel_pixels: f32) -> vec4<f32> {
    let pixel = vec2<i32>(floor(source));
    if any(pixel < vec2(0)) || any(pixel >= vec2(side)) {
        return vec4(0.0);
    }
    if !filtering {
        return textureLoad(minimap_texture, pixel, 0);
    }
    // At high zoom, limit the blend across each block boundary to one screen pixel.
    let p = source - 0.5;
    let lo = vec2<i32>(floor(p));
    let a = clamp(lo, vec2(0), vec2(side - 1));
    let b = clamp(lo + 1, vec2(0), vec2(side - 1));
    let weight = clamp((fract(p) - 0.5) * max(1.0, texel_pixels) + 0.5, vec2(0.0), vec2(1.0));
    let top = mix(textureLoad(minimap_texture, a, 0),
        textureLoad(minimap_texture, vec2(b.x, a.y), 0), weight.x);
    let bottom = mix(textureLoad(minimap_texture, vec2(a.x, b.y), 0),
        textureLoad(minimap_texture, b, 0), weight.x);
    return mix(top, bottom, weight.y);
}

fn minimap_color(in: VertexOut) -> vec4<f32> {
    let local = in.tint.xy;
    let axis = abs(local);
    let radius = in.tint.z;
    let round = (in.tile & 1u) != 0u;
    let straight = max(axis.x, axis.y) - radius;
    let chamfer = (axis.x + axis.y - 2.0 * radius + 2.0) * 0.7071068;
    let radial = length(local);
    let distance = select(max(straight, chamfer), radial - radius, round);
    let edge = 1.0 - smoothstep(1.5 - in.shade, 1.5 + in.shade, distance);
    let inner = 1.0 - smoothstep(-in.shade, in.shade, distance);
    let terrain = minimap_texel(in.uv, i32(in.tile >> 3u), (in.tile & 2u) != 0u, in.distance);
    let opacity = select(1.0, 0.7, (in.tile & 4u) != 0u);
    let background = vec3(0.035, 0.08, 0.10);
    // Light falls from the upper left onto a beveled graphite rim.
    let square_normal = select(vec2(0.0, sign(local.y)), vec2(sign(local.x), 0.0), axis.x > axis.y);
    let diagonal_normal = sign(local) * 0.7071068;
    let corner_normal = select(square_normal, diagonal_normal, chamfer > straight);
    let normal = select(corner_normal, local / max(radial, 0.01), round);
    let light = clamp(0.54 - dot(normal, vec2(0.22, 0.43)), 0.0, 1.0);
    let bevel = smoothstep(0.0, 0.5, distance) * (1.0 - smoothstep(0.9, 1.45, distance));
    let metal = mix(vec3(0.30, 0.38, 0.40), vec3(0.74, 0.82, 0.83), light);
    let frame = mix(vec3(0.11, 0.15, 0.18), metal, bevel);
    let fill = terrain.rgb + background * (1.0 - terrain.a);
    let alpha = mix(edge, opacity, inner);
    let color = mix(frame * edge, fill * opacity, inner) / max(alpha, 0.001);
    return vec4(color, alpha);
}

// A pixel of misc/particlefield.png: black, but for about one in ninety, white or grey with
// a dimmer one under it.
fn portal_star(texel: vec2<i32>) -> f32 {
    var h = u32(texel.x & 255) * 374761393u + u32(texel.y & 255) * 668265263u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    h = h ^ (h >> 16u);
    return select(0.0, f32((h >> 8u) & 255u) / 340.0 + 0.25, h % 90u == 7u);
}

// RenderEndPortal: sixteen fields of stars, each a block further below the surface than the
// next, scaled, turned and tinted its own way, all drifting. Where the eye's ray through this
// place meets each field is what its texture matrix works out. `relative` is from the eye;
// camera.position.w is the seconds they have drifted for, a whole picture in 700. Drawn without the jar's pictures.
fn end_portal(relative: vec3<f32>) -> vec3<f32> {
    // The colours Java's Random(31100) gives, and each field's turn in degrees.
    var fields = array<vec4<f32>, 16>(
        vec4(1.0, 1.0, 1.0, 0.0), vec4(0.1011, 0.8154, 0.7606, 20.0),
        vec4(0.2211, 0.8135, 0.8026, 44.0), vec4(0.3492, 0.8241, 0.8613, 72.0),
        vec4(0.4543, 0.8239, 0.6803, 104.0), vec4(0.4144, 0.5648, 0.8037, 140.0),
        vec4(0.5089, 0.6720, 0.9983, 180.0), vec4(0.5362, 0.8477, 0.5009, 224.0),
        vec4(0.5308, 0.6557, 0.9760, 272.0), vec4(0.4397, 0.4958, 0.8425, 324.0),
        vec4(0.5341, 0.5531, 0.5943, 20.0), vec4(0.2450, 0.8517, 0.8253, 80.0),
        vec4(0.5903, 0.4287, 0.6441, 144.0), vec4(0.1182, 0.7883, 0.8049, 212.0),
        vec4(0.4093, 0.7800, 0.6041, 284.0), vec4(0.1214, 0.4722, 0.9922, 0.0));
    let high = max(-relative.y, 0.02);
    // Only the place within 1024 blocks matters, and a float holds that one finely.
    let eye = camera.position.xz - round(camera.position.xz / 1024.0) * 1024.0
        + camera.position_low.xz;
    let away = length(relative);
    // How wide a pixel is here, of a view about a radian high.
    let pixel = away * away / high * 1.2 / max(camera.viewport.y, 1.0);
    var sum = vec3(0.0);
    for (var i = 0; i < 16; i++) {
        var depth = f32(16 - i);
        var scale = 0.0625;
        if i == 0 {depth = 65.0; scale = 0.125;}
        if i == 1 {scale = 0.5;}
        let further = (high + depth) / high;
        let place = -(eye + relative.xz * further) - 0.5;
        let turn = radians(fields[i].w);
        let turned = vec2(cos(turn) * place.x - sin(turn) * place.y,
            sin(turn) * place.x + cos(turn) * place.y) + 0.5;
        let uv = fract(turned * scale + vec2(0.0, fract(camera.position.w / 700.0))) * 256.0;
        if i == 0 {
            // misc/tunnel.png: noise of every colour, a tenth as bright.
            let at = vec2<u32>(uv * 0.5);
            var h = at.x * 374761393u + at.y * 668265263u + 77u;
            h = (h ^ (h >> 13u)) * 1274126177u;
            h = h ^ (h >> 16u);
            let noise = vec3(f32(h & 255u), f32((h >> 8u) & 255u), f32((h >> 16u) & 255u)) / 255.0;
            sum += mix(noise, vec3(0.5), clamp(pixel * further * scale * 128.0 - 1.0, 0.0, 1.0)) * 0.1;
        } else {
            let texel = vec2<i32>(uv);
            let star = max(portal_star(texel), portal_star(texel - vec2(0, 1)) * 0.5);
            // Stars smaller than a pixel are the field's mean light, not a flicker.
            let blur = clamp(pixel * further * scale * 256.0 - 1.0, 0.0, 1.0);
            sum += fields[i].rgb * (mix(star, 0.01, blur) / (depth + 1.0));
        }
    }
    return min(sum, vec3(1.0));
}

// `mode` from 128 on is what is enchanted, drawn as the mode less 128 and with Release 1.0's
// glint over it (enchanting_table::GLINT).
fn surface_color(in: VertexOut) -> vec4<f32> {
    // One call for both: each is compiled in whole wherever it stands.
    let enchanted = in.mode > 127.5;
    var plain = in;
    if enchanted {plain.mode = in.mode - 128.0;}
    var color = plain_color(plain);
    if enchanted {color = vec4(min(color.rgb + glint(plain), vec3(1.0)), color.a);}
    return color;
}

// misc/glint.png (assets::GLINT_LAYER), side by side for ever and smoothed.
fn glint_texel(uv: vec2<f32>) -> vec3<f32> {
    let side = i32(textureDimensions(ui_textures).x);
    let p = fract(uv) * f32(side) - 0.5;
    let f = fract(p);
    let a = (vec2<i32>(floor(p)) + vec2(side)) % vec2(side);
    let b = (a + vec2(1)) % vec2(side);
    let top = mix(textureLoad(ui_textures, a, 27, 0), textureLoad(ui_textures, vec2(b.x, a.y), 27, 0), f.x);
    let bottom = mix(textureLoad(ui_textures, vec2(a.x, b.y), 27, 0), textureLoad(ui_textures, b, 27, 0), f.x);
    return mix(top, bottom, f.y).rgb;
}
fn glint_turn(uv: vec2<f32>, degrees: f32) -> vec2<f32> {
    let s = sin(radians(degrees));
    let c = cos(radians(degrees));
    return vec2(uv.x * c - uv.y * s, uv.x * s + uv.y * c);
}
// Two passes of it, each blended as GL_SRC_COLOR, GL_ONE: its own colour squared.
fn glint(in: VertexOut) -> vec3<f32> {
    let time = camera.position.w;
    let runs = vec2(fract(time / 3.0), fract(time / 4.873));
    var color = vec3(0.5, 0.25, 0.8);
    var first: vec2<f32>;
    var second: vec2<f32>;
    if in.mode > 2.5 && in.mode < 3.5 {
        // RenderLiving's over armour, by where its skin is on the 64 by 32 texture.
        color *= 0.76;
        let origin = vec2(f32((in.tile >> 5u) & 63u), f32((in.tile >> 11u) & 63u));
        let size = vec2(f32((in.tile >> 17u) & 63u), f32((in.tile >> 23u) & 63u));
        let uv = (origin + in.uv * size) / vec2(64.0, 32.0);
        let ticks = time * 20.0;
        first = glint_turn(uv + vec2(0.0, ticks * 0.02), 30.0) / 3.0;
        second = glint_turn(uv + vec2(0.0, ticks * 0.08), -30.0) / 3.0;
    } else {
        // Where in its own picture it is: of the items, of the terrain, or of a tile alone.
        var uv = in.uv;
        if (in.mode > 5.5 && in.mode < 6.5) || (in.mode > 16.5 && in.mode < 17.5) {
            uv = fract(in.uv * 16.0);
        } else if in.mode > 15.5 && in.mode < 16.5 {
            let size = vec2<f32>(textureDimensions(atlas, 0));
            uv = fract(in.uv * vec2(16.0, 16.0 * size.y / size.x));
        }
        if in.distance < 0.0 {
            // RenderItem.renderItemIntoGUI: over the 20 pixels square about the slot's 16.
            let p = uv * 16.0 + 2.0;
            first = vec2(runs.x + (p.x + p.y * 4.0) / 256.0, p.y / 256.0);
            second = vec2(runs.y + (p.x - p.y) / 256.0, p.y / 256.0);
        } else {
            // ItemRenderer.renderItem.
            color *= 0.76;
            first = glint_turn(uv, -50.0) / 8.0 + vec2(runs.x, 0.0);
            second = glint_turn(uv, 10.0) / 8.0 - vec2(runs.y, 0.0);
        }
    }
    let a = glint_texel(first) * color;
    let b = glint_texel(second) * color;
    return a * a + b * b;
}

fn plain_color(in: VertexOut) -> vec4<f32> {
    if in.mode == 57.0 || in.mode == 58.0 {
        // The whole of a skin's layer, for a sheet finer than the 64 parts `sample_skin` knows:
        // the ender dragon's, lit, or its eyes and the beam to it, which are not.
        let side = f32(textureDimensions(skins).x);
        let v = select(in.uv.y, fract(in.uv.y), in.uv.y < 0.0 || in.uv.y > 1.0);
        let pixel = clamp(vec2<i32>(floor(vec2(in.uv.x, v) * side)), vec2<i32>(0), vec2<i32>(i32(side) - 1));
        let sheet = textureLoad(skins, pixel, i32(in.tile & 255u), 0);
        if sheet.a < 0.1 { discard; }
        if in.mode == 58.0 { return vec4(sheet.rgb * in.tint, select(1.0, sheet.a, (in.tile & 256u) != 0u)); }
        // RenderDragon's death: gone where the third picture is no more than the time past.
        let worn = (in.tile >> 8u) & 255u;
        if worn > 0u && textureLoad(skins, pixel, i32((in.tile >> 16u) & 255u), 0).a <= f32(worn) / 255.0 { discard; }
        return vec4(sheet.rgb * in.lit_tint, 1.0);
    }
    if in.mode == 56.0 {
        return vec4(end_portal(in.fog_relative), 1.0);
    }
    if in.mode == 53.0 {
        return minimap_color(in);
    }
    if in.mode == 55.0 {
        // Release 1.6.4's Unicode glyph pages, on the layers after the GUI's own: the
        // vertex names the layer.
        let size = vec2<f32>(textureDimensions(ui_textures));
        let pixel = clamp(vec2<i32>(floor(in.uv * size)), vec2<i32>(0), vec2<i32>(size) - vec2<i32>(1));
        let glyph = textureLoad(ui_textures, pixel, i32(in.tile), 0);
        if glyph.a < 0.1 { discard; }
        return vec4(glyph.rgb * in.tint * in.shade, glyph.a);
    }
    if in.mode == 54.0 {
        let fallback = (in.tile & 0x80000000u) != 0u;
        let layer = i32(in.tile & 0x7fffffffu);
        var skin: vec4<f32>;
        if fallback {
            skin = textureLoad(skins, vec2<i32>(in.uv * vec2<f32>(textureDimensions(skins))), layer, 0);
        } else {
            skin = textureLoad(player_textures, vec2<i32>(in.uv * 64.0), layer, 0);
        }
        return vec4(skin.rgb, skin.a * in.shade);
    }
    var color = vec4(1.0);
    if in.mode>42.5 && in.mode<43.5 {return vec4(in.tint,in.shade);
    } else if in.mode>38.5 && in.mode<39.5 {
        let pixel=clamp(vec2<i32>(floor(in.uv*f32(textureDimensions(ui_textures).x))),vec2<i32>(0),vec2<i32>(textureDimensions(ui_textures))-vec2<i32>(1));
        color=textureLoad(ui_textures,pixel,14,0);
        let alpha=color.a*in.shade;
        if alpha<0.1 {discard;}
        return vec4(color.rgb,alpha);
    } else if in.mode>8.5 && in.mode<9.5 {
        let crack=sample_tile(in.tile,in.uv);
        // RenderGlobal uses glColor(1,1,1,.5), alpha test > .1,
        // and GL_DST_COLOR/GL_SRC_COLOR with vertex colours disabled.
        if crack.a*0.5<=0.1 {discard;}
        return vec4(crack.rgb,crack.a*0.5);
    } else if in.mode>34.5 && in.mode<35.5 {
        color=sample_skin(in.tile,in.uv); if color.a<0.1 {discard;}
        return vec4(color.rgb*in.lit_tint,color.a);
    } else if in.mode>35.5 && in.mode<36.5 {
        color=sample_tile(in.tile,in.uv); if color.a<0.1 {discard;}
        return vec4(color.rgb,color.a*in.shade);
    } else if in.mode>36.5 && in.mode<37.5 {
        var uv=in.uv;
        uv=select(uv,fract(uv),uv>vec2(1.0));
        color=sample_tile(in.tile,uv);
        return vec4(color.rgb*in.shade,1.0);
    } else if in.mode>37.5 && in.mode<38.5 {
        color=sample_tile(in.tile,in.uv);
        return vec4(min(color.rgb*in.shade+in.tint,vec3(1.0)),1.0);
    } else if in.mode>41.5 && in.mode<42.5 {
        let size=textureDimensions(atlas,0);
        let pixel=vec2<i32>(floor(fract(in.uv)*vec2<f32>(size)));
        color=textureLoad(atlas,pixel,0);
        return vec4(color.rgb*in.tint,1.0);
    } else if in.mode>40.5 && in.mode<41.5 {
        let pixel=vec2<i32>(floor(fract(in.uv)*f32(textureDimensions(ui_textures).x)));
        color=textureLoad(ui_textures,pixel,15,0);
        return vec4(color.rgb*in.tint,color.a*in.shade);
    } else if in.mode>39.5 && in.mode<40.5 {
        color=sample_tile(in.tile,in.uv); if color.a<0.1 {discard;}
        return vec4(color.rgb*in.lit_tint,color.a);
    } else if in.mode>43.5 && in.mode<44.5 {
        let pixel=clamp(vec2<i32>(floor(in.uv*64.0)),vec2<i32>(0),vec2<i32>(63));
        color=textureLoad(player_textures,pixel,i32(in.tile),0); if color.a<0.1 {discard;}
        return vec4(color.rgb*in.tint,color.a);
    } else if in.mode>44.5 && in.mode<45.5 {
        // armor/power.png, 64x32 in the top of its square layer, repeating as it scrolls.
        let side = textureDimensions(skins,0).x;
        let pixel = vec2<i32>(floor(fract(in.uv)*vec2<f32>(f32(side),f32(side/2u))));
        color=textureLoad(skins,pixel,i32(in.tile),0); if color.a<0.1 {discard;}
        return vec4(color.rgb*in.tint,1.0);
    } else if in.mode>51.5 && in.mode<52.5 {
        let pixel=clamp(vec2<i32>(floor(in.uv*f32(textureDimensions(ui_textures).x))),vec2<i32>(0),vec2<i32>(textureDimensions(ui_textures))-vec2<i32>(1));
        color=textureLoad(ui_textures,pixel,23,0);
        if color.a<0.1 {discard;}
        return vec4(color.rgb*in.tint,color.a);
    } else if in.mode>50.5 && in.mode<51.5 {
        // The title's stone letters: drawn, then drawn again with GL_SRC_COLOR, GL_ONE.
        let stone=sample_tile(in.tile,in.uv).rgb*in.lit_tint;
        return vec4(min(stone+stone*stone,vec3<f32>(1.0)),1.0);
    } else if in.mode>48.5 && in.mode<49.5 {
        // misc/vignette.png darkens by its own brightness (GL_ZERO, GL_ONE_MINUS_SRC_COLOR).
        return vec4(0.0,0.0,0.0,ui_linear(in.uv,21).r*in.shade);
    } else if in.mode>49.5 && in.mode<50.5 {
        // misc/pumpkinblur.png, blended as it is.
        return ui_linear(in.uv,22);
    } else if in.mode>47.5 && in.mode<48.5 {
        // RenderSpider's eyes: unlit, blended by the alpha the mesh worked out.
        color=sample_skin(in.tile,in.uv); if color.a<0.1 {discard;}
        return vec4(color.rgb,color.a*in.tint.r);
    } else if in.mode>45.5 && in.mode<47.5 {
        // achievement/bg.png and gui/slot.png, the layers after the first nineteen.
        let pixel=clamp(vec2<i32>(floor(in.uv*f32(textureDimensions(ui_textures).x))),vec2<i32>(0),vec2<i32>(textureDimensions(ui_textures))-vec2<i32>(1));
        color=textureLoad(ui_textures,pixel,i32(in.mode)-27,0);
        if color.a<0.1 {discard;}
        return vec4(color.rgb*in.tint,color.a);
    } else if in.mode>=20.0 {
        let pixel=clamp(vec2<i32>(floor(in.uv*f32(textureDimensions(ui_textures).x))),vec2<i32>(0),vec2<i32>(textureDimensions(ui_textures))-vec2<i32>(1));
        color=textureLoad(ui_textures,pixel,i32(in.mode)-20,0);
        if color.a<0.1 {discard;}
        return vec4(color.rgb*in.tint,color.a);
    } else if in.mode>10.5 && in.mode<11.5 {
        color=sample_water_tile(in.tile,in.uv);
        // Render's fire sheets use GL_ALPHA_TEST. Transparent texels must not
        // write entity depth or hide the next animated flame layer.
        if color.a<0.1 {discard;}
        return vec4(color.rgb*in.shade,color.a);
    } else if in.mode>12.5 && in.mode<13.5 {
        let pixel=clamp(vec2<i32>(floor(in.uv*f32(textureDimensions(ui_textures).x))),vec2<i32>(0),vec2<i32>(textureDimensions(ui_textures))-vec2<i32>(1));
        let font=textureLoad(ui_textures,pixel,3,0);if font.a<0.1 {discard;}return vec4(font.rgb*in.tint,font.a*in.shade);
    } else if in.mode>18.5 && in.mode<19.5 {
        color=sample_terrain_atlas(in.uv); if color.a<0.1 {discard;}
        return vec4(color.rgb*in.lit_tint,color.a);
    } else if in.mode>17.5 && in.mode<18.5 {
        color=sample_sheet(in.tile,in.uv); if color.a<0.1 {discard;}
        return vec4(color.rgb*in.lit_tint,color.a);
    } else if in.mode>16.5 && in.mode<17.5 {
        let pixel=clamp(vec2<i32>(floor(in.uv*f32(textureDimensions(ui_textures).x))),vec2<i32>(0),vec2<i32>(textureDimensions(ui_textures))-vec2<i32>(1));
        color=textureLoad(ui_textures,pixel,2,0); if color.a<0.1 {discard;}
        return vec4(color.rgb*in.lit_tint,1.0);
    } else if in.mode>15.5 && in.mode<16.5 {
        let size=textureDimensions(atlas,0);
        let pixel=clamp(vec2<i32>(floor(in.uv*vec2<f32>(size))),vec2<i32>(0),vec2<i32>(size)-vec2<i32>(1));
        color=textureLoad(atlas,pixel,0); if color.a<0.1 {discard;}
        return vec4(color.rgb*in.lit_tint,1.0);
    } else if in.mode>14.5 && in.mode<15.5 {
        let pixel=clamp(vec2<i32>(floor(in.uv*64.0)),vec2<i32>(0),vec2<i32>(63));
        color=textureLoad(player_textures,pixel,i32(in.tile),0); if color.a<0.1 {discard;}
        return vec4(color.rgb*in.lit_tint,1.0);
    } else if in.mode>13.5 && in.mode<14.5 {
        color=sample_sheet(in.tile,in.uv); if color.a<0.1 {discard;}
        return vec4(color.rgb*in.lit_tint,1.0);
    } else if in.mode>11.5 { return vec4(in.tint,in.shade);
    } else if in.mode>9.5 { return vec4(0.0,0.0,0.0,select(0.4,1.0,in.uv.y>0.5));
    } else if in.mode>7.5 {
        color = vec4(in.tint,1.0);
    } else if in.mode>3.5 {
        let layer = i32(in.mode)-4;
        let pixel = clamp(vec2<i32>(floor(in.uv*f32(textureDimensions(ui_textures).x))),vec2<i32>(0),vec2<i32>(textureDimensions(ui_textures))-vec2<i32>(1));
        color = textureLoad(ui_textures,pixel,layer,0);
        if color.a<0.1 {discard;}
        color = vec4(color.rgb*in.tint,color.a);
    } else if in.mode>2.5 {
        color = sample_skin(in.tile,in.uv);
        if color.a<0.1 {discard;}
        color = vec4(color.rgb,1.0);
    } else if in.mode>1.5 {
        // Beta fills liquid sprites at runtime; raw terrain.png contains placeholders.
        color = vec4(1.0);
    } else {
        // Greedy-merged cube faces span several blocks with UVs 0..size, so the
        // tile repeats once per block. Unit faces stay within 0..1 and clamp.
        let uv = select(in.uv, fract(in.uv), in.uv > vec2(1.0));
        color = sample_tile(in.tile,uv);
        if color.a<0.1 { discard; }
        color = vec4(color.rgb,1.0);
        if in.mode>0.5 {
            let overlay = sample_tile(38u,uv);
            return vec4(mix(color.rgb*in.shade,overlay.rgb*in.lit_tint,overlay.a),1.0);
        }
    }
    if in.mode<3.5 {return vec4(color.rgb*in.lit_tint,color.a);}
    return vec4(color.rgb*in.shade,color.a);
}

// Chunk faces in modes 0-2 on tiles with no transparent texels: the same
// colour as fs_terrain, without a discard, so tile-based GPUs keep
// hidden-surface removal for them. Packed chunk modes carry no white flash
// or hurt tint.
@fragment
fn fs_chunk_opaque(in: VertexOut) -> @location(0) vec4<f32> {
    var color = vec4(in.lit_tint, 1.0);
    if in.mode < 1.5 {
        let uv = select(in.uv, fract(in.uv), in.uv > vec2(1.0));
        let base = sample_tile(in.tile, uv).rgb;
        color = vec4(base * in.lit_tint, 1.0);
        if in.mode > 0.5 {
            let overlay = sample_tile(38u, uv);
            color = vec4(mix(base * in.shade, overlay.rgb * in.lit_tint, overlay.a), 1.0);
        }
    }
    let terrain = any(in.fog_relative != vec3(0.0));
    let fog = fog_amount(select(in.distance, length(in.fog_relative), terrain));
    return vec4(mix(color.rgb, camera.fog.rgb, fog), 1.0);
}

@fragment
fn fs_overlay(in: VertexOut) -> @location(0) vec4<f32> {
    var color = surface_color(in);
    if in.hurt_red>=0.0 { color=vec4(mix(color.rgb,vec3(in.hurt_red,0.0,0.0),0.4),color.a); }
    return color;
}

fn fog_amount(distance: f32) -> f32 {
    if camera.fog.w>0.0 && camera.fog.w!=1.0 {return 1.0-exp(-distance*camera.fog.w);}
    return clamp((distance-camera.viewport.z)/(camera.viewport.w-camera.viewport.z),0.0,1.0);
}

@vertex
fn vs_hand(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) mode: f32,
    @location(5) tile: u32) -> VertexOut {
    // Separate arm/item FOV, including underwater and death camera modifiers.
    let f = 1.0/tan(radians(max(camera.sky.w,1.0))*0.5);
    let aspect = camera.viewport.x/camera.viewport.y;
    var out: VertexOut;
    out.position = vec4(position.x*f/aspect,position.y*f,
        -10.0/9.95*position.z-0.5/9.95,-position.z);
    out.position.z=out.position.w-out.position.z;
    out.uv=uv; out.tint=tint; out.shade=shade; out.mode=mode; out.tile=tile; out.distance=0.0;
    out.lit_tint=floor(clamp(tint*shade*end_cast(shade),vec3(0.0),vec3(1.0))*255.0)/255.0;
    if mode<3.5 {out.shade=floor(shade*255.0)/255.0;}
    out.hurt_red=-1.0; return out;
}

@vertex
fn vs_hud(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) mode: f32,
    @location(5) tile: u32) -> VertexOut {
    var out: VertexOut;
    out.position=vec4(position.x/camera.viewport.x*2.0-1.0,1.0-position.y/camera.viewport.y*2.0,0.0,1.0);
    // The inventory's player is hurt like the one in the world: mode + 64.
    let enchanted=select(0.0,128.0,mode>=128.0);
    let hurt=mode-enchanted>=64.0;
    out.uv=uv; out.tint=tint; out.shade=shade; out.mode=mode-select(0.0,64.0,hurt); out.tile=tile;
    // An enchanted item's glint is measured in the slot's pixels here.
    out.distance=select(0.0,-1.0,enchanted>0.0);
    if mode == 53.0 { out.distance = position.z; }
    out.lit_tint=floor(clamp(tint*shade,vec3(0.0),vec3(1.0))*255.0)/255.0;
    out.hurt_red=select(-1.0,clamp(tint.r*shade,0.0,1.0),hurt); return out;
}

fn sample_skin(packed: u32, uv: vec2<f32>) -> vec4<f32> {
    let layer = i32((packed&31u)|((packed>>29u)<<5u));
    let scale = textureDimensions(skins,0).x/64u;
    let origin = vec2<u32>((packed>>5u)&63u,(packed>>11u)&63u)*scale;
    let size = vec2<u32>((packed>>17u)&63u,(packed>>23u)&63u)*scale;
    let pixel = clamp(vec2<i32>(floor(uv*vec2<f32>(size))),vec2<i32>(0),vec2<i32>(size)-vec2<i32>(1));
    return textureLoad(skins,vec2<i32>(origin)+pixel,layer,0);
}

fn sample_tile(tile: u32, uv: vec2<f32>) -> vec4<f32> {
    // Tiles are square, a 16th of the atlas's width; it has `assets::ATLAS_ROWS` rows.
    let tile_size = vec2(textureDimensions(atlas,0).x/16u);
    let origin = vec2<u32>(tile%16u,tile/16u)*tile_size;
    let pixel = clamp(vec2<i32>(floor(uv*vec2<f32>(tile_size))),
        vec2<i32>(0),vec2<i32>(tile_size)-vec2<i32>(1));
    return textureLoad(atlas,vec2<i32>(origin)+pixel,0);
}

fn sample_water_tile(tile: u32, uv: vec2<f32>) -> vec4<f32> {
    // RenderEngine repeats the flowing sprite in a 2x2 atlas area.
    var tile_uv = uv;
    // So does a mod's liquid's: its running surface reaches past one tile.
    tile_uv = select(uv, fract(uv), uv > vec2(1.0));
    return sample_tile(tile, tile_uv);
}

fn sample_terrain_atlas(uv: vec2<f32>) -> vec4<f32> {
    let size = textureDimensions(atlas, 0);
    let pixel = clamp(vec2<i32>(floor(uv * vec2<f32>(size))), vec2(0), vec2<i32>(size) - vec2(1));
    return textureLoad(atlas, pixel, 0);
}

// Sky layers sit just inside the far end of reversed depth, past any terrain
// (about 967 blocks) but clear of OpenGL's clip-space rounding near zero.
const SKY_DEPTH: f32 = 1e-5;
// The view ray comes from the interpolated clip position, not the pixel
// position: World Resolution draws the scene into a target smaller than
// camera.viewport, which stays the window size for the HUD.
struct SkyRay {
    @builtin(position) position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
}
fn sky_triangle(index: u32) -> SkyRay {
    var out: SkyRay;
    out.ndc=vec2(f32((index<<1u)&2u),f32(index&2u))*2.0-1.0;
    out.position=vec4(out.ndc,SKY_DEPTH,1.0);
    return out;
}
@vertex
fn vs_sky(@builtin(vertex_index) index: u32) -> SkyRay {
    return sky_triangle(index);
}

// RenderGlobal.renderSky in the End: misc/tunnel.png sixteen times across each side of a box
// about the eye, at 24 parts of 255. Each side is the floor turned: `p` is the ray as that has it.
const END_SKY_LAYER: i32 = 57;
fn end_sky(ray: vec3<f32>) -> vec3<f32> {
    let size = abs(ray);
    var p = ray;
    if size.y >= size.x && size.y >= size.z {
        if ray.y > 0.0 { p = vec3(ray.x, -ray.y, -ray.z); }
    } else if size.z >= size.x {
        if ray.z < 0.0 { p = vec3(ray.x, ray.z, -ray.y); } else { p = vec3(ray.x, -ray.z, ray.y); }
    } else {
        if ray.x > 0.0 { p = vec3(ray.y, -ray.x, ray.z); } else { p = vec3(-ray.y, ray.x, ray.z); }
    }
    let uv = fract((p.xz / max(-p.y, 0.00001) * 0.5 + 0.5) * 16.0);
    let side = textureDimensions(skins).x;
    let pixel = min(vec2<u32>(uv * f32(side)), vec2(side - 1u));
    return textureLoad(skins, pixel, END_SKY_LAYER, 0).rgb * (24.0 / 255.0);
}

@fragment
fn fs_sky(in: SkyRay) -> @location(0) vec4<f32> {
    // EntityRenderer.renderWorld draws no sky at Short and Tiny, and RenderGlobal.renderSky
    // none in the Nether: what shows is the clear colour, the fog's.
    let far=camera.inverse_view_projection*vec4(in.ndc,1.0,1.0);
    let ray=normalize(far.xyz/far.w);
    if camera.position_low.w == -1.0 {return vec4(end_sky(ray), 1.0);}
    if camera.position_low.w<=0.0 {return vec4(camera.fog.rgb,1.0);}
    // RenderGlobal's sky is two planes of the sky's colour, 16 blocks above the eye and
    // 16 below. setupFog(-1) fogs them from the eye to 80% of the far plane, nearer than
    // it fogs terrain, or with the liquid's own fog when the eye is in one.
    let plane_distance=16.0/max(abs(ray.y),0.00001);
    var fog=clamp(plane_distance/camera.position_low.w,0.0,1.0);
    if camera.fog.w>0.0 && camera.fog.w!=1.0 {fog=fog_amount(plane_distance);}
    return vec4(mix(camera.sky.rgb,camera.fog.rgb,fog),1.0);
}

struct Atmosphere {
    matrix: mat4x4<f32>,
    cloud: vec4<f32>,
    stars: vec4<f32>,
    celestial: vec4<u32>,
    cloud_origin: vec4<f32>,
    cloud_uv: vec4<f32>,
    volume_origin: vec4<f32>,
    volume_tile: vec4<f32>,
    volume_glow: vec4<f32>,
    volume_blush: vec4<f32>,
    sky_rotation: mat4x4<f32>,
    sky: vec4<f32>,
    sky_line: vec4<f32>,
}
@group(1) @binding(1) var<uniform> atmosphere: Atmosphere;
struct SkyVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) shade: f32,
    @location(2) distance: f32,
}
// RenderGlobal.renderSky turns stars, sun and moon by the celestial angle about X.
fn celestial_turn(position: vec3<f32>) -> vec3<f32> {
    let s=sin(atmosphere.stars.x); let c=cos(atmosphere.stars.x);
    return vec3(position.x,c*position.y-s*position.z,s*position.y+c*position.z);
}
@vertex
fn vs_stars(@location(0) position: vec3<f32>) -> SkyVertex {
    let rotated=celestial_turn(position);
    var out: SkyVertex;
    out.position=atmosphere.matrix*vec4(rotated,1.0);
    out.position.z=SKY_DEPTH*out.position.w;
    out.uv=vec2(0.0);out.shade=1.0;out.distance=rotated.y;
    return out;
}
@fragment
fn fs_stars(in: SkyVertex) -> @location(0) vec4<f32> {
    return stars_color(in);
}
fn stars_color(in: SkyVertex) -> vec4<f32> {
    if in.distance<0.0 {discard;}
    return vec4(vec3(atmosphere.stars.y),atmosphere.stars.y);
}
// Draw the celestial planes by intersecting the sky ray in their unrotated
// frame. A fullscreen triangle avoids clipping away the projected sky quads at
// the camera plane and uses exactly the same view direction as the sky backdrop.
@vertex
fn vs_celestial(@builtin(vertex_index) index: u32) -> SkyRay {
    return sky_triangle(index);
}
@fragment
fn fs_celestial(in: SkyRay) -> @location(0) vec4<f32> {
    return celestial_color(in);
}
fn celestial_color(in: SkyRay) -> vec4<f32> {
    if atmosphere.stars.z <= 0.0 {discard;}
    let point=camera.inverse_view_projection*vec4(in.ndc,1.0,1.0);
    let ray=normalize(point.xyz/point.w);
    if ray.y < 0.0 {discard;}
    let s=sin(atmosphere.stars.x); let c=cos(atmosphere.stars.x);
    // Inverse of celestial_turn: the sun plane is y=100, moon plane y=-100.
    let local=vec3(ray.x,c*ray.y+s*ray.z,-s*ray.y+c*ray.z);
    if abs(local.y)<0.000001 {discard;}
    let hit=local.xz*(100.0/abs(local.y));
    let sun=local.y>0.0;
    // A mod's sky may draw a sun or a moon of its own in the game's place.
    if (atmosphere.celestial.z & select(2u,1u,sun)) != 0u {discard;}
    let half_size=select(20.0,30.0,sun);
    if any(abs(hit)>vec2(half_size)) {discard;}
    let uv=select(vec2(0.5-hit.x/40.0,0.5+hit.y/40.0),vec2(0.5)+hit/60.0,sun);
    let layer=select(atmosphere.celestial.y,atmosphere.celestial.x,sun);
    let texel=textureLoad(ui_textures,vec2<i32>(clamp(floor(uv*f32(textureDimensions(ui_textures).x)),vec2(0.0),vec2<f32>(textureDimensions(ui_textures))-vec2(1.0))),i32(layer),0);
    return vec4(texel.rgb,texel.a*atmosphere.stars.z);
}
struct SunriseVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) height: f32,
}
@vertex
fn vs_sunrise(@location(0) position: vec3<f32>, @location(2) tint: vec3<f32>, @location(3) shade: f32) -> SunriseVertex {
    var out: SunriseVertex;
    // A mod's sky turns the glow about the vertical, to where its sun rises and sets.
    let gs=sin(atmosphere.sky_line.w); let gc=cos(atmosphere.sky_line.w);
    let turned=vec3(position.x*gc-position.z*gs,position.y,position.x*gs+position.z*gc);
    out.position=atmosphere.matrix*vec4(turned,1.0);
    out.position.z=SKY_DEPTH*out.position.w;
    out.color=vec4(tint,shade);out.height=position.y;
    return out;
}
@fragment
fn fs_sunrise(in: SunriseVertex) -> @location(0) vec4<f32> {
    return sunrise_color(in);
}
fn sunrise_color(in: SunriseVertex) -> vec4<f32> {
    if in.height<0.0 {discard;}
    return in.color;
}
// A mod's sky (modding/mod_sky.rs). A vertex's tile holds the kind of the piece in its low
// four bits (0 a dot, 1 a disc, 2 a glow, 3 a streak, 4 one of the game's pictures, 5 an
// atlas tile, 6 a line, 7 a square), then flags: 16 fixed among the stars, 32 solid, 64 a round body,
// 128 a round mask; the picture in the next byte and the body's share of the sprite in the
// one after, and how strongly its unlit part is drawn in the top byte. `mode` is the lit share of the body, below 0 for none; `low` is the mask's
// centre and half width in the sprite's own measure, or for a fixed star its twinkle's seed
// (below 0 for haze, which does not twinkle).
struct ModSkyVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) height: f32,
    @location(3) @interpolate(flat) bits: u32,
    @location(4) @interpolate(flat) extra: vec4<f32>,
}
@vertex
fn vs_mod_sky(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) tint: vec3<f32>,
              @location(3) shade: f32, @location(4) mode: f32, @location(5) tile: u32,
              @location(6) low: vec3<f32>) -> ModSkyVertex {
    var place=position; var color=vec4(tint,shade); var extra=vec4(mode,low);
    if (tile & 16u) != 0u {
        place=(atmosphere.sky_rotation*vec4(position,0.0)).xyz;
        extra=vec4(-1.0,0.0,0.0,0.0);
        if (tile & 15u) == 6u {
            color=vec4(atmosphere.sky_line.rgb,atmosphere.sky.w);
        } else if low.x < 0.0 {
            // Haze: steady.
            color.a=atmosphere.sky.x;
        } else {
            let pace=1.5+fract(low.x*7.13)*4.0;
            let dim=atmosphere.sky.y*(0.5+0.5*sin(atmosphere.sky.z*pace+low.x*6.2832));
            color.a=atmosphere.sky.x*(1.0-dim);
        }
        // Stars and lines fade into the haze of the horizon.
        color.a*=clamp(place.y/12.0,0.0,1.0);
    }
    var out: ModSkyVertex;
    out.position=atmosphere.matrix*vec4(place,1.0);
    out.position.z=SKY_DEPTH*out.position.w;
    out.uv=uv;out.color=color;out.height=place.y;out.bits=tile;out.extra=extra;
    return out;
}
@fragment
fn fs_mod_sky(in: ModSkyVertex) -> @location(0) vec4<f32> {
    return mod_sky_color(in);
}
fn mod_sky_color(in: ModSkyVertex) -> vec4<f32> {
    if in.height<0.0 {discard;}
    let kind=in.bits & 15u;
    let picture=(in.bits>>8u) & 255u;
    let r=length(in.uv);
    var color=in.color.rgb;
    var alpha=1.0;
    let texture_uv=vec2(in.uv.x*0.5+0.5,0.5-in.uv.y*0.5);
    if kind == 0u {
        // A core with a faint halo, so that a large star glows and a small one is a point.
        alpha=(1.0-smoothstep(0.45,0.8,r))+0.25*pow(max(1.0-r,0.0),2.0);
    } else if kind == 1u {
        alpha=1.0-smoothstep(0.9,1.0,r);
    } else if kind == 2u {
        alpha=exp(-5.0*r*r)*(1.0-smoothstep(0.7,1.0,r));
    } else if kind == 3u {
        // The head is at u = 1: the trail thins and fades behind it.
        let along=clamp(in.uv.x*0.5+0.5,0.0,1.0);
        let width=0.25+0.75*along;
        alpha=along*along*exp(-4.0*in.uv.y*in.uv.y/(width*width))
            *(1.0-smoothstep(0.85,1.0,in.uv.x))*(1.0-smoothstep(0.7,1.0,abs(in.uv.y)));
    } else if kind == 4u {
        let size=vec2<f32>(textureDimensions(ui_textures));
        let texel=textureLoad(ui_textures,vec2<i32>(clamp(floor(texture_uv*size.x),vec2(0.0),size-vec2(1.0))),i32(picture),0);
        color*=texel.rgb;alpha=texel.a;
    } else if kind == 5u {
        let texel=sample_tile(picture,texture_uv);
        color*=texel.rgb;alpha=texel.a;
    } else if kind == 6u {
        alpha=1.0-abs(in.uv.y);
    }
    // The body's phase: lit from the right, the dark side all but lost in the sky.
    if in.extra.x >= 0.0 {
        let body=max(f32((in.bits>>16u) & 255u)/255.0,0.01);
        var q=in.uv/body;
        var share=in.extra.x;
        // Past full the body wanes: the lit side is the left.
        if share > 1.0 {share=2.0-share;q.x=-q.x;}
        let round=(in.bits & 64u) != 0u;
        let lit=2.0*share-1.0;
        if select(max(abs(q.x),abs(q.y)),length(q),round) <= 1.0 {
            let edge=-lit*select(1.0,sqrt(max(1.0-q.y*q.y,0.0)),round);
            alpha*=mix(f32(in.bits>>24u)/255.0,1.0,clamp((q.x-edge)*16.0+share,0.0,1.0));
        } else {
            alpha*=share;
        }
    }
    // The mask: what stands before the sprite hides it.
    if in.extra.w > 0.0 {
        let from_mask=in.uv-in.extra.yz;
        if select(max(abs(from_mask.x),abs(from_mask.y)),length(from_mask),(in.bits & 128u) != 0u) < in.extra.w {discard;}
    }
    // Rain hides the sky's bodies, as it hides the game's own.
    alpha*=in.color.a*atmosphere.stars.z;
    return vec4(color*alpha,select(0.0,min(alpha,1.0),(in.bits & 32u) != 0u));
}
@vertex
fn vs_clouds(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>, @location(3) shade: f32) -> SkyVertex {
    let origin = atmosphere.cloud_origin;
    let tex = atmosphere.cloud_uv;
    let relative = vec3((position.x - origin.x) * origin.w,
                        origin.y + position.y,
                        (position.z - origin.z) * origin.w);
    var out: SkyVertex;
    out.position = camera.relative_view_projection * vec4(relative, 1.0);
    out.uv = select(uv / tex.z + tex.xy, (uv + tex.xy) / tex.z, origin.w == 12.0);
    out.shade = shade;
    out.distance = length(relative);
    return out;
}
@fragment
fn fs_clouds(in: SkyVertex) -> @location(0) vec4<f32> {
    let texel=textureLoad(ui_textures,vec2<i32>(floor(fract(in.uv)*f32(textureDimensions(ui_textures).x))),11,0);
    let alpha=texel.a*atmosphere.cloud.a;
    if alpha<0.1 {discard;}
    let tint=floor(clamp(atmosphere.cloud.rgb*in.shade,vec3(0.0),vec3(1.0))*255.0)/255.0;
    let fog=fog_amount(in.distance);
    return vec4(mix(texel.rgb*tint,camera.fog.rgb,fog),alpha);
}

// A mod's clouds: every cell is the same six quads, placed by its instance and coloured by
// it, cut out by the alpha of one terrain atlas tile and tinted with the game's cloud colour.
struct VolumeVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec3<f32>,
    @location(2) distance: f32,
    @location(3) haze: vec4<f32>,
}
@vertex
fn vs_cloud_volume(@location(0) corner: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) cell: vec3<f32>, @location(3) color: vec4<f32>) -> VolumeVertex {
    let relative = atmosphere.volume_origin.xyz + (cell + corner) * atmosphere.volume_origin.w;
    var out: VolumeVertex;
    out.position = camera.relative_view_projection * vec4(relative, 1.0);
    out.uv = uv;
    out.distance = length(relative);
    // The low sun (sky::cloud_glow): a cloud toward the glow takes its warm pink, one across
    // the sky from it a cooler and fainter one, and each keeps its own cells' shading under it.
    let toward = dot(relative.xz, atmosphere.volume_tile.zw) / max(out.distance, 0.001);
    let glow = mix(atmosphere.volume_blush, atmosphere.volume_glow, smoothstep(-0.6, 0.8, toward));
    let shade = 0.35 + 0.65 * dot(color.rgb, vec3(0.3, 0.59, 0.11));
    out.color = mix(atmosphere.cloud.rgb * color.rgb, glow.rgb * shade, glow.a);
    // Far off a cloud fades into the fog, which has none of that colour: while the sky
    // glows it fades into the fog tinted with the glow, and not quite all the way, so the
    // clouds at the edge of sight change colour with the near ones.
    out.haze = vec4(mix(camera.fog.rgb, glow.rgb * 0.9, glow.a * 0.8), 1.0 - 0.3 * glow.a);
    return out;
}
@fragment
fn fs_cloud_volume(in: VolumeVertex) -> @location(0) vec4<f32> {
    let side = vec2(f32(textureDimensions(atlas).x) / 16.0);
    let at = (atmosphere.volume_tile.xy + clamp(in.uv, vec2(0.0), vec2(0.9999))) * side;
    let texel = textureLoad(atlas, vec2<i32>(at), 0);
    if texel.a < 0.1 {discard;}
    let tint = floor(clamp(in.color, vec3(0.0), vec3(1.0)) * 255.0) / 255.0;
    let fog = fog_amount(in.distance) * in.haze.a;
    return vec4(mix(tint, in.haze.rgb, fog), 1.0);
}

// Weather geometry is already relative to the view position, independently of
// the entity batch origin. Texture V wraps to animate the falling rain sheets.
struct RainVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
    @location(2) distance: f32,
    @location(3) light: f32,
    @location(4) @interpolate(flat) layer: i32,
}
@vertex
fn vs_weather(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) alpha: f32,@location(4) mode:f32,
    @location(5) tile: u32) -> RainVertex {
    var out: RainVertex;
    out.position=camera.relative_view_projection*vec4(position,1.0);
    out.uv=uv;out.alpha=alpha;out.distance=length(position);out.light=tint.x;out.layer=select(12,16,mode>0.5);
    // A mod's weather draws rings on water from a tile of the terrain atlas: mode 2.
    if mode>1.5 {out.layer=-1-i32(tile);}
    return out;
}
fn weather_texel(in: RainVertex) -> vec4<f32> {
    if in.layer<0 {
        let tile=u32(-1-in.layer);
        let side=vec2(f32(textureDimensions(atlas).x)/16.0);
        let at=(vec2(f32(tile%16u),f32(tile/16u))+clamp(in.uv,vec2(0.0),vec2(0.9999)))*side;
        return textureLoad(atlas,vec2<i32>(at),0);
    }
    return textureLoad(ui_textures,vec2<i32>(fract(in.uv)*f32(textureDimensions(ui_textures).x)),in.layer,0);
}
@fragment
fn fs_weather(in: RainVertex) -> @location(0) vec4<f32> {
    let texel=weather_texel(in);
    let alpha=texel.a*in.alpha;
    if alpha<=0.01 {discard;}
    let fog=fog_amount(in.distance);
    return vec4(mix(texel.rgb*in.light,camera.fog.rgb,fog),alpha);
}

// Painting and particle sheets keep their own resolution instead of enlarging
// every layer of the mob/armor array.
fn sample_sheet(layer: u32, uv: vec2<f32>) -> vec4<f32> {
    if layer==33u {
        let size=textureDimensions(paintings,0);
        let pixel=clamp(vec2<i32>(floor(uv*vec2<f32>(size))),vec2<i32>(0),vec2<i32>(size)-vec2<i32>(1));
        return textureLoad(paintings,pixel,0);
    }
    if layer==34u {
        let size=textureDimensions(particles,0);
        let pixel=clamp(vec2<i32>(floor(uv*vec2<f32>(size))),vec2<i32>(0),vec2<i32>(size)-vec2<i32>(1));
        return textureLoad(particles,pixel,0);
    }
    let size=textureDimensions(skins,0);
    let pixel=clamp(vec2<i32>(floor(uv*vec2<f32>(size))),vec2<i32>(0),vec2<i32>(size)-vec2<i32>(1));
    return textureLoad(skins,pixel,i32(layer),0);
}
