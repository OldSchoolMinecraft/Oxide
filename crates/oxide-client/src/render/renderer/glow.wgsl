// Coloured light and what glows (render/glow.rs, renderer/glow.rs). This follows terrain.wgsl
// in a module of its own, made only once a mod has light spread in colour.
//
// The scene's alpha, which nothing else uses, tells how much of a pixel glows: 1 is none of
// it. What is blended over a lamp leaves as much of its glow as of its colour.
struct Glow {
    // The camera in the light's index: X and Z from 0 to 2048, and its height. W: each face
    // takes one cell's light, as without smooth lighting.
    eye: vec4<f32>,
    // The colour of light that is not worked out yet. W: how dark corners are.
    lamp: vec4<f32>,
    // Top, north and south, east and west, bottom: how much of its light a face shows.
    faces: vec4<f32>,
    // How much lamps glow (0 without a halo, 1 with), the Brightness setting, the light at the
    // eye, 1 over the depth of the bricks' texture.
    look: vec4<f32>,
    // How much the sky's lights glow: the sun, the moon, the stars and the sunset's glow.
    sky: vec4<f32>,
    // What of each tile of the atlas glows: see renderer/glow.rs.
    tiles: array<vec4<u32>, 64>,
}
@group(2) @binding(0) var<uniform> glow: Glow;
@group(2) @binding(1) var glow_index: texture_3d<u32>;
@group(2) @binding(2) var glow_bricks: texture_3d<f32>;
@group(2) @binding(3) var glow_sampler: sampler;
@group(2) @binding(4) var glow_mask: texture_2d<f32>;

const GLOW_UNKNOWN: u32 = 0u;
const GLOW_DARK: u32 = 1u;

// A vertex's light apart: what it has of the sky, and what of lamps. X below 0: the mesh
// holds the light of both already, which is in Y.
fn glow_shades(shade: f32, tile: u32) -> vec2<f32> {
    if shade >= 0.0 {return vec2(-1.0, shade);}
    let code = u32(-shade) - 1u;
    let samples = (tile >> 8u) | ((code >> 2u) << 24u);
    let darkness = u32(camera.entity_offset.w);
    var sky = (code & 3u) << 16u;
    var lamps = sky;
    for (var i = 0u; i < 4u; i++) {
        let sample = (samples >> (8u * i)) & 255u;
        sky |= ((sample & 15u) - min(sample & 15u, darkness)) << (4u * i);
        lamps |= (sample >> 4u) << (4u * i);
    }
    return vec2(
        textureLoad(light_table, vec2<i32>(i32(sky & 511u), i32(sky >> 9u)), 0).r,
        textureLoad(light_table, vec2<i32>(i32(lamps & 511u), i32(lamps >> 9u)), 0).r,
    );
}

// Chunks are most of the screen, so what can be is found out here, once for each corner: which
// brick has the section's light, where in it a face is lit from, and what of the tile glows.
// A brick has the cells around its section too, so a face never looks into another's.
//
// `prism_view_position` is the place in the bricks' texture, in texels; `hurt_red` how much of
// its light the face shows; `white` the tile's kind, plus 4 for a section without light or 8
// for one with, plus 16 for a face that lies along two axes.
@vertex
fn vs_glow_chunk(@location(0) local: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint_mode: vec4<f32>, @location(3) shade: f32, @location(5) tile: u32,
    @location(6) origin: vec4<f32>) -> VertexOut {
    let baked = shade >= 0.0;
    let mode = round(tint_mode.a * 255.0);
    let atlas_tile = lit_tile(shade, tile);
    var out = terrain_vertex(origin.xyz, uv, tint_mode.rgb, select(1.0, shade, baked), mode,
        atlas_tile, local);
    out.prism_light = glow_shades(shade, tile);
    // mesh::face_way: the axis the face looks along, and which way.
    let way = select(((u32(-shade) - 1u) >> 10u) & 7u, 0u, baked);
    var slot = GLOW_UNKNOWN;
    if origin.w > 0.5 && max(abs(out.fog_relative.x), abs(out.fog_relative.z)) < 1008.0 {
        let n = u32(origin.w) - 1u;
        let section = vec3(n / 8u % 128u, n % 8u, n / 1024u);
        slot = textureLoad(glow_index, vec3<i32>(section), 0).r;
        // How far into the section the mesh begins. Its least corner may lie on the far side.
        var start = origin.xyz - vec3<f32>(section) * 16.0;
        start -= round(start / 2048.0) * 2048.0;
        var place = start + local;
        // A face is lit from the middle of the cells it looks into, so that nothing of what
        // is behind it and nothing of what is a block further off is taken in. That is one
        // and the same for all of the face.
        let axis = vec3(0u, 1u, 2u) == vec3((way - 1u) / 2u);
        let home = floor(place + select(-0.02, 0.02, way % 2u == 1u)) + 0.5;
        place = select(place, home, axis & vec3(way > 0u));
        out.prism_view_position = glow_brick(max(slot, 2u)) + place;
    }
    out.hurt_red = 1.0;
    if way == 3u {out.hurt_red = glow.faces.x;}
    if way == 4u {out.hurt_red = glow.faces.w;}
    if way == 5u || way == 6u {out.hurt_red = glow.faces.y;}
    if way == 1u || way == 2u {out.hurt_red = glow.faces.z;}
    var shared_by_all = f32(min(slot, 2u)) * 4.0 + select(0.0, 16.0, way > 0u);
    if mode < 2.0 || mode == 37.0 {shared_by_all += f32(glow_kind(atlas_tile));}
    out.white = shared_by_all;
    return out;
}

@vertex
fn vs_glow_terrain(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) packed_mode: f32,
    @location(5) tile: u32, @location(6) position_low: vec3<f32>) -> VertexOut {
    let baked = shade >= 0.0;
    var out = terrain_vertex(position, uv, tint, select(1.0, shade, baked), packed_mode,
        lit_tile(shade, tile), position_low);
    out.prism_light = glow_shades(shade, tile);
    out.prism_view_position = terrain_relative(position, position_low);
    return out;
}

@vertex
fn vs_glow_entities(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) packed_mode: f32,
    @location(5) tile: u32) -> VertexOut {
    let relative = position + camera.entity_offset.xyz;
    var out = entity_vertex(relative, uv, tint, shade, packed_mode, tile);
    out.prism_light = vec2(-1.0, shade);
    out.prism_view_position = relative;
    return out;
}

// The hand is in the light at the eye.
@vertex
fn vs_glow_hand(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>,
    @location(2) tint: vec3<f32>, @location(3) shade: f32, @location(4) mode: f32,
    @location(5) tile: u32) -> VertexOut {
    // As vs_hand has it.
    let f = 1.0/tan(radians(max(camera.sky.w,1.0))*0.5);
    let aspect = camera.viewport.x/camera.viewport.y;
    var out: VertexOut;
    out.position = vec4(position.x*f/aspect,position.y*f,
        -10.0/9.95*position.z-0.5/9.95,-position.z);
    out.position.z=out.position.w-out.position.z;
    out.uv=uv; out.tint=tint; out.shade=shade; out.mode=mode; out.tile=tile;
    out.lit_tint=floor(clamp(tint*shade,vec3(0.0),vec3(1.0))*255.0)/255.0;
    if mode<3.5 {out.shade=floor(shade*255.0)/255.0;}
    out.hurt_red=-1.0;
    let lamps = glow_lifted(glow_in_air(glow.eye.xyz, vec3(0.0)));
    out.prism_view_position = glow_hue(lamps, glow.look.z);
    return out;
}

// Lamps as the eye has them: near one its light is strong and nearly white, and its colour
// deepens as it fades. Then the Brightness setting, as lighting::lifted has it.
fn glow_lifted(lamps: vec3<f32>) -> vec3<f32> {
    let most = max(max(lamps.r, lamps.g), lamps.b);
    let light = mix(lamps, vec3(most), 0.35 * most) * (0.92 + 0.45 * most);
    let dark = 1.0 - min(light, vec3(1.0));
    if glow.look.y == 0.0 {return light;}
    return mix(light, 1.0 - dark * dark * dark * dark, glow.look.y);
}

fn glow_slot(cell: vec3<i32>) -> u32 {
    if cell.y < 0 || cell.y > 127 {return GLOW_DARK;}
    let section = vec3((cell.x >> 4u) & 127, cell.y >> 4u, (cell.z >> 4u) & 127);
    return textureLoad(glow_index, section, 0).r;
}

// Where a section's light begins in the bricks' texture, its border counted in.
fn glow_brick(slot: u32) -> vec3<f32> {
    let n = slot - 2u;
    return vec3(f32(n % 14u), f32(n / 14u % 14u), f32(n / 196u)) * 18.0 + 1.0;
}

fn glow_sample(slot: u32, at: vec3<f32>) -> vec4<f32> {
    let texel = glow_brick(slot) + at - floor(at / 16.0) * 16.0;
    return textureSampleLevel(glow_bricks, glow_sampler,
        texel * vec3(1.0 / 252.0, 1.0 / 252.0, glow.look.w), 0.0);
}

// The light about a place in the open: no face turns any of it away.
fn glow_in_air(at: vec3<f32>, unknown: vec3<f32>) -> vec3<f32> {
    let slot = glow_slot(vec3<i32>(floor(at)));
    if slot == GLOW_UNKNOWN {return unknown;}
    if slot == GLOW_DARK {return vec3(0.0);}
    let light = glow_sample(slot, at);
    return light.rgb / max(light.a, 0.02);
}

// The light on a face at `relative` to the camera whose normal is `normal`.
fn glow_on(relative: vec3<f32>, normal: vec3<f32>, unknown: vec3<f32>) -> vec3<f32> {
    // The index comes round again after 2048 blocks.
    if max(abs(relative.x), abs(relative.z)) > 1008.0 {return unknown;}
    let place = glow.eye.xyz + relative;
    let along = step(vec3(0.98), abs(normal));
    if along.x + along.y + along.z < 0.5 {return glow_in_air(place, unknown);}
    // In the middle of the cells the face looks into, so that nothing of what is behind it
    // and nothing of what is a block further off is taken in.
    let home = floor(place + normal * 0.02) + 0.5;
    var at = mix(place, home, along);
    if glow.eye.w > 0.5 {at = home;}
    let cell = floor(at);
    let slot = glow_slot(vec3<i32>(cell));
    if slot == GLOW_UNKNOWN {return unknown;}
    if slot == GLOW_DARK {return vec3(0.0);}
    let light = glow_sample(slot, at);
    if light.a > 0.996 {return light.rgb;}
    // Beside a block that lets no light in: it darkens the corner, as in smooth lighting, and
    // where two of them meet at an edge nothing comes through between them.
    let base = vec3<i32>(glow_brick(slot) + cell - floor(at / 16.0) * 16.0);
    let off = at - cell - 0.5;
    let side = select(vec3(-1), vec3(1), off >= vec3(0.0));
    let share = abs(off);
    var u = vec3(1, 0, 0);
    var v = vec3(0, 0, 1);
    var s = share.xz;
    if along.x > 0.5 {u = vec3(0, 1, 0); s = share.yz;}
    if along.z > 0.5 {v = vec3(0, 1, 0); s = share.xy;}
    let own = textureLoad(glow_bricks, base, 0);
    let a = textureLoad(glow_bricks, base + u * side, 0);
    let b = textureLoad(glow_bricks, base + v * side, 0);
    var far = textureLoad(glow_bricks, base + (u + v) * side, 0);
    if a.a + b.a == 0.0 {far = vec4(0.0);}
    let sum = mix(mix(own, a, s.x), mix(b, far, s.x), s.y);
    return sum.rgb * mix(1.0 / max(sum.a, 0.02), 1.0, glow.lamp.w);
}

// A face's normal, toward the camera.
fn glow_normal(relative: vec3<f32>) -> vec3<f32> {
    let across = cross(dpdx(relative), dpdy(relative));
    let normal = across / max(length(across), 1e-12);
    return select(normal, -normal, dot(normal, relative) > 0.0);
}

// A surface in the light of the sky and of lamps. They add up nearly as light does (the root
// of their squares' sum, without the root), and the eye is used to the brighter: by day a lamp
// warms what is near it and no more. What lamps add draws near to white's edge in a curve and
// never runs into it. Without lamps this is the game's own colour.
fn glow_lit(surface: vec3<f32>, sky: f32, lamps: vec3<f32>) -> vec3<f32> {
    let lamp = lamps * (1.0 - 0.58 * min(sky, 1.0));
    let more = max(lamp, vec3(sky));
    let light = max(more, 0.93 * more + 0.42 * min(lamp, vec3(sky)));
    let base = surface * sky;
    let want = min(surface * light, vec3(1.3));
    let past = max(want - 0.7, vec3(0.0));
    let was = max(base - 0.7, vec3(0.0));
    return want - 0.833 * (past * past - was * was);
}

// Lamps as bright as the game has them, in the colour the spread light gives them there. How
// bright is Beta's block light at the face (`block`, from the mesh): it falls off as Beta's
// does, darkens corners as smooth lighting does, and is no more where many lamps of different
// colours meet. The spread light only says what colour it is, and that there is any: where it
// has none, a wall or a corner keeps it out. Near a lamp its light is nearly white; its colour
// deepens as it fades.
fn glow_tinted(lamps: vec3<f32>, block: f32) -> vec3<f32> {
    let most = max(max(lamps.r, lamps.g), lamps.b);
    if most <= 0.0 {return vec3(0.0);}
    return mix(lamps / most, vec3(1.0), 0.35 * min(block, 1.0)) * block;
}

// What light of lamps makes of the colours of a thing whose mesh holds its light: the hue of
// the lamps, as far as they and not the sky light it.
fn glow_hue(lamps: vec3<f32>, light: f32) -> vec3<f32> {
    let most = max(max(lamps.r, lamps.g), lamps.b);
    let share = clamp((1.3 * most - light) / (0.3 * most + 0.001), 0.0, 1.0);
    return mix(vec3(1.0), lamps / max(most, 0.001), share);
}

// The colour of a thing drawn as it is, in no light: a lamp held or dropped shines as one placed.
fn glow_unlit(in: VertexOut, lit: vec3<f32>) -> vec3<f32> {
    let mode = round(in.mode);
    let uv = select(in.uv, fract(in.uv), in.uv > vec2(1.0));
    if mode < 2.0 || (mode >= 36.0 && mode <= 38.0) || mode == 40.0 {
        return sample_tile(in.tile, uv).rgb * in.tint;
    }
    if mode == 11.0 {return sample_water_tile(in.tile, in.uv).rgb * in.tint;}
    if mode == 16.0 || mode == 19.0 {return sample_terrain_atlas(in.uv).rgb * in.tint;}
    return lit;
}

// How much of a texel glows.
fn glow_texel(kind: u32, tile: u32, uv: vec2<f32>, tint: vec3<f32>) -> f32 {
    if kind == 0u {return 0.0;}
    // Glowing redstone ore has the dull one's picture: the mesher marks it.
    if kind == 3u && tint.b > 0.9975 {return 0.0;}
    if kind == 2u {
        let color = sample_tile(tile, uv).rgb;
        return smoothstep(0.3, 0.85, max(max(color.r, color.g), color.b));
    }
    let tile_size = vec2(textureDimensions(glow_mask, 0).x / 16u);
    let origin = vec2<u32>(tile % 16u, tile / 16u) * tile_size;
    let pixel = clamp(vec2<i32>(floor(uv * vec2<f32>(tile_size))), vec2(0),
        vec2<i32>(tile_size) - vec2(1));
    return textureLoad(glow_mask, vec2<i32>(origin) + pixel, 0).r;
}
fn glow_kind(tile: u32) -> u32 {
    if tile > 255u {return 0u;}
    return glow.tiles[tile / 4u][tile % 4u];
}
// The same for anything the scene draws, by its mode.
fn glow_emission(in: VertexOut) -> f32 {
    var tile = in.tile;
    var uv = in.uv;
    let mode = round(in.mode);
    // RenderSpider's eyes, and what of a pet is drawn unlit so that it glows.
    if mode == 48.0 || mode == 44.0 {return 0.8 * glow.look.x;}
    if mode == 14.0 || mode == 18.0 {
        // The particle sheet: a flame and a spark of lava.
        let cell = floor(uv * 16.0);
        return select(0.0, 1.0, tile == 34u && cell.y == 3.0 && cell.x <= 1.0
            && glow.tiles[20].x != 0u);
    }
    if mode == 16.0 || mode == 19.0 {
        // The whole atlas: 16 square tiles across and `assets::ATLAS_ROWS` down.
        let size = vec2<f32>(textureDimensions(atlas, 0));
        let grid = vec2(16.0, 16.0 * size.y / size.x);
        let cell = floor(clamp(uv, vec2(0.0), vec2(0.9999)) * grid);
        tile = u32(cell.y * 16.0 + cell.x);
        uv = uv * grid - cell;
    } else if mode < 2.0 || (mode >= 36.0 && mode <= 38.0) || mode == 40.0 || mode == 11.0 {
        uv = select(uv, fract(uv), uv > vec2(1.0));
    } else {
        return 0.0;
    }
    return glow_texel(glow_kind(tile), tile, uv, in.tint);
}

fn glow_fog(in: VertexOut) -> f32 {
    return fog_amount(length(in.prism_view_position));
}

// `glow_on` for chunks, from what their corners found out.
fn glow_on_chunk(in: VertexOut, shared_by_all: u32, unknown: vec3<f32>) -> vec3<f32> {
    let known = shared_by_all & 12u;
    if known == 0u {return unknown;}
    if known == 4u {return vec3(0.0);}
    var at = in.prism_view_position;
    if glow.eye.w > 0.5 {at = floor(at) + 0.5;}
    let light = textureSampleLevel(glow_bricks, glow_sampler,
        at * vec3(1.0 / 252.0, 1.0 / 252.0, glow.look.w), 0.0);
    if shared_by_all < 16u {return light.rgb / max(light.a, 0.02);}
    if light.a > 0.996 {return light.rgb;}
    // A corner that blocks darken, as in `glow_on`. The sample is that already, but where two
    // of them meet at an edge and light comes through between: then as much of the cell is
    // open as of the one across, which is rare enough to look closer.
    let cell = floor(at);
    let off = at - cell - 0.5;
    let s = abs(off);
    let r = 1.0 - s;
    let own = r.x * r.y * r.z;
    let across = s.x * s.y * r.z + s.x * r.y * s.z + r.x * s.y * s.z;
    var sum = light;
    if across > 0.002 && abs(own + across - light.a) < 0.01 {
        let side = vec3<i32>(sign(off));
        let base = vec3<i32>(cell);
        let beside = vec3(
            textureLoad(glow_bricks, base + vec3(side.x, 0, 0), 0).a,
            textureLoad(glow_bricks, base + vec3(0, side.y, 0), 0).a,
            textureLoad(glow_bricks, base + vec3(0, 0, side.z), 0).a);
        if dot(beside, step(vec3(0.001), s)) == 0.0 {
            sum = textureLoad(glow_bricks, base, 0) * own;
        }
    }
    return sum.rgb * mix(1.0 / max(sum.a, 0.02), 1.0, glow.lamp.w);
}

// Chunks: every surface here has its light apart from its colour but the models of signs.
fn glow_chunk(in: VertexOut, surface: vec3<f32>, e: f32) -> vec4<f32> {
    let shared_by_all = u32(in.white);
    let sky = in.prism_light.x;
    var color = surface;
    if sky >= 0.0 {
        let lamps = glow_tinted(glow_on_chunk(in, shared_by_all, glow.lamp.rgb), in.prism_light.y);
        color = surface * sky;
        if lamps.r + lamps.g + lamps.b > 0.0 {
            color = glow_lit(surface, sky, lamps);
        }
        color = mix(color, surface, e);
    } else {
        // The models of signs: their mesh holds their light, the brightness in the tint and
        // the model's shading of the face in the shade. They take the lamps' colour as the
        // blocks around them do (`glow_tinted`), where lamps and not the sky light them, but
        // half as much: a sign is lit evenly all over and carries text, and in the lamps' full
        // colour it stood out from what is around it.
        let lamps = glow_on_chunk(in, shared_by_all, vec3(0.0));
        let most = max(max(lamps.r, lamps.g), lamps.b);
        if most > 0.0 {
            let light = max(max(in.tint.r, in.tint.g), in.tint.b) * in.prism_light.y;
            let lifted = glow_lifted(lamps);
            let lamp = max(max(lifted.r, lifted.g), lifted.b);
            let share = clamp((1.3 * lamp - light) / (0.3 * lamp + 0.001), 0.0, 1.0);
            let hue = mix(lamps / most, vec3(1.0), 0.35 * min(light, 1.0));
            color = surface * mix(vec3(1.0), hue, 0.5 * share);
        }
    }
    let fog = fog_amount(length(in.fog_relative));
    // In the sun a lamp's halo is lost, as its light is.
    let shown = e * glow.look.x * (1.0 - 0.75 * clamp(sky, 0.0, 1.0));
    return vec4(mix(color, camera.fog.rgb, fog), 1.0 - shown * (1.0 - fog));
}

@fragment
fn fs_glow_chunk_opaque(in: VertexOut) -> @location(0) vec4<f32> {
    var surface = in.lit_tint;
    var e = 0.0;
    if in.mode < 1.5 {
        let uv = select(in.uv, fract(in.uv), in.uv > vec2(1.0));
        let base = sample_tile(in.tile, uv).rgb;
        surface = base * in.lit_tint;
        if in.mode > 0.5 {
            let overlay = sample_tile(38u, uv);
            surface = mix(base * in.shade, overlay.rgb * in.lit_tint, overlay.a);
        }
        let kind = u32(in.white) % 4u;
        if kind != 0u {e = glow_texel(kind, in.tile, uv, in.tint);}
    }
    return glow_chunk(in, surface, e);
}

@fragment
fn fs_glow_chunk(in: VertexOut) -> @location(0) vec4<f32> {
    let surface = surface_color(in);
    var e = 0.0;
    if u32(in.white) % 4u != 0u || in.mode == 16.0 {e = glow_emission(in);}
    return glow_chunk(in, surface.rgb, e);
}

// Water, entities and particles.
@fragment
fn fs_glow_terrain(in: VertexOut) -> @location(0) vec4<f32> {
    let normal = glow_normal(in.prism_view_position);
    var color = surface_color(in);
    if in.hurt_red>=0.0 { color=vec4(mix(color.rgb,vec3(in.hurt_red,0.0,0.0),0.4),color.a); }
    let e = glow_emission(in);
    let sky = in.prism_light.x;
    if sky >= 0.0 {
        // Water takes the light above it, as BlockFluid.getBlockBrightness does: in it the
        // light is three steps dimmer.
        let above = vec3(0.0, select(0.0, 0.2, in.mode == 11.0), 0.0);
        let lamps = glow_tinted(glow_on(in.prism_view_position + above, normal, glow.lamp.rgb),
            in.prism_light.y);
        color = vec4(mix(glow_lit(color.rgb, sky, lamps), color.rgb, e), color.a);
    } else {
        // Its mesh has the game's light for it, with a share of it for each face: 0.75 is
        // about what they have between them.
        let place = glow.eye.xyz + in.prism_view_position;
        let lamps = glow_lifted(glow_in_air(place, vec3(0.0)));
        let hue = glow_hue(lamps, in.prism_light.y / 0.75);
        color = vec4(mix(color.rgb * hue, glow_unlit(in, color.rgb), e), color.a);
    }
    if in.white>0.0 { color=vec4(mix(color.rgb,vec3(1.0),in.white),color.a); }
    return vec4(mix(color.rgb, camera.fog.rgb, glow_fog(in)), color.a);
}

@fragment
fn fs_glow_hand(in: VertexOut) -> @location(0) vec4<f32> {
    var color = surface_color(in);
    if in.hurt_red>=0.0 { color=vec4(mix(color.rgb,vec3(in.hurt_red,0.0,0.0),0.4),color.a); }
    let e = glow_emission(in);
    return vec4(mix(color.rgb * in.prism_view_position, glow_unlit(in, color.rgb), e), color.a);
}

// What is blended cannot say how much it glows as it is drawn: its glow is drawn after it,
// into the scene's alpha alone.
@fragment
fn fs_glow_only(in: VertexOut) -> @location(0) vec4<f32> {
    let color = surface_color(in);
    let e = glow_emission(in) * color.a;
    if e < 0.004 {discard;}
    return vec4(0.0, 0.0, 0.0, 1.0 - e * glow.look.x * (1.0 - glow_fog(in)));
}
@fragment
fn fs_glow_only_hand(in: VertexOut) -> @location(0) vec4<f32> {
    let color = surface_color(in);
    let e = glow_emission(in) * color.a;
    if e < 0.004 {discard;}
    return vec4(0.0, 0.0, 0.0, 1.0 - e * glow.look.x);
}

// The sky's lights, drawn a second time for how much they glow: as much as they add to the
// sky, taken from the scene's alpha. Clouds and rain drawn after them hide it again.
fn sky_glow(light: f32) -> vec4<f32> {
    let e = clamp(light * glow.sky.x, 0.0, 1.0);
    if e < 0.004 {discard;}
    return vec4(0.0, 0.0, 0.0, e);
}
// The same for the pieces drawn from a mesh, whose pipelines have the sky's layout alone, as the
// game's own do: a draw of a mesh by a pipeline with the light's group too lost the device on
// DX12 (an RX 6900 XT, 2026-12-17). How much they glow is in the sky's uniform.
fn meshed_sky_glow(light: f32) -> vec4<f32> {
    let e = clamp(light * atmosphere.stars.w, 0.0, 1.0);
    if e < 0.004 {discard;}
    return vec4(0.0, 0.0, 0.0, e);
}
fn brightest(color: vec3<f32>) -> f32 {
    return max(max(color.r, color.g), color.b);
}
@fragment
fn fs_glow_stars(in: SkyVertex) -> @location(0) vec4<f32> {
    return meshed_sky_glow(stars_color(in).a * 0.9);
}
@fragment
fn fs_glow_celestial(in: SkyRay) -> @location(0) vec4<f32> {
    let color = celestial_color(in);
    return sky_glow(brightest(color.rgb) * color.a * 0.55);
}
@fragment
fn fs_glow_sunrise(in: SunriseVertex) -> @location(0) vec4<f32> {
    let color = sunrise_color(in);
    return meshed_sky_glow(brightest(color.rgb) * color.a * 0.25);
}
@fragment
fn fs_glow_mod_sky(in: ModSkyVertex) -> @location(0) vec4<f32> {
    return meshed_sky_glow(brightest(mod_sky_color(in).rgb) * 0.8);
}
