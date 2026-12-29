//! Execute the selected pack's terrain, shadow and post-processing programs.
use super::{Bounds, ChunkMesh, Renderer, Vertex, draw_dynamic};
use crate::{
    camera::{Camera, WORLD_FAR, WORLD_NEAR},
    debug_shaders::overrides::Viewport,
    debug_shaders::terrain_pack::{
        BLACK, CELESTIAL, ENTITIES, HAND, LABELS, LABELS_BACK, LABELS_GHOST, LIGHTNING, LINES,
        LINES_EARLY, OPAQUE_DEPTH, PARTICLES, Pack, Program, SCENE_DEPTH, SHADOW_DEPTH,
        SHADOW_DEPTH_OPAQUE, SHADOW_RAW, SHADOW_RAW_ALL, SIGN_TEXT, SKY, SPIDER_EYES, STARS,
        SUNRISE, SURFACE, WEATHER,
    },
    mesh::PrismVertex,
};
use anyhow::{Context, Result, bail, ensure};
use glam::{DVec3, Mat3, Mat4, Vec3, Vec4};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::{offset_of, size_of},
    sync::Arc,
};
use web_time::Instant;
use wgpu::util::DeviceExt;

use super::prism_entities::{Draw, Overlay, Overlays, Sheet};
use super::prism_link::{
    self, BindOptions, LinkOptions, LinkedPass, number, packed_attributes, texture_format,
};

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[derive(Clone, Copy, Default)]
pub(super) struct Environment {
    pub time: i64,
    pub rain: f32,
    pub eye_light: Option<[u8; 2]>,
    pub eye_fluid: u8,
    pub held_light: u8,
    /// The Beta ID of the held item; zero for an empty hand.
    pub held_item: u16,
    /// F1: the HUD is off.
    pub hud_hidden: bool,
    /// Where a lightning bolt drawn this frame strikes.
    pub lightning: Option<DVec3>,
}

#[derive(Clone, Copy)]
struct Transforms {
    view: Mat4,
    projection: Mat4,
    /// The eye in the world. Single precision is only reached in `Frame::write`.
    position: DVec3,
}

/// Iris keeps `cameraPosition` within this many blocks of zero on X and Z.
const CAMERA_WALK_RANGE: f64 = 30000.;

/// Where the pack's X or Z axis starts, given where it started last frame.
///
/// Packs add `cameraPosition` to a camera-relative position and take it away
/// again, in single precision. That rounds every vertex to the float grid at
/// the camera's coordinate, and the grid slides under a moving camera. As in
/// Iris's `CameraPositionTracker`, the reported coordinate stays within
/// `CAMERA_WALK_RANGE` by moving the pack's origin in whole ranges.
pub(super) fn camera_shift(shift: f64, position: f64) -> f64 {
    let reported = position - shift;
    if reported.abs() > CAMERA_WALK_RANGE {
        shift + reported - reported % CAMERA_WALK_RANGE
    } else {
        shift
    }
}

/// Iris's `ShadowMatrices.createBaselineModelViewMatrix` (re-read
/// 2026-12-11): a quarter turn about X, the sky angle about Z, then
/// `sunPathRotation` about X. Iris builds it for a sun that crosses from east
/// to west. Beta's crosses from south to north, a quarter turn about Y away,
/// so that turn comes first. The light ends up along +Z; how the map is
/// turned about that axis is Iris's.
pub(super) fn shadow_rotation(sun_angle: f32, sun_path_rotation: f32) -> Mat3 {
    let shadow_angle = if sun_angle < 0.5 {
        sun_angle
    } else {
        sun_angle - 0.5
    };
    let sky_angle = if shadow_angle < 0.25 {
        shadow_angle + 0.75
    } else {
        shadow_angle - 0.25
    };
    Mat3::from_rotation_x(std::f32::consts::FRAC_PI_2)
        * Mat3::from_rotation_z(-sky_angle * std::f32::consts::TAU)
        * Mat3::from_rotation_x(sun_path_rotation.to_radians())
        * Mat3::from_rotation_y(-std::f32::consts::FRAC_PI_2)
}

/// Iris's `snapModelViewToGrid`: the shadow map moves in steps of the pack's
/// `shadowIntervalSize`. The remainder is taken in double precision, where
/// Iris casts the camera to a float first.
pub(super) fn shadow_snap(camera: DVec3, interval: f32) -> Vec3 {
    if interval > 0. {
        (camera % f64::from(interval)).as_vec3() - Vec3::splat(interval / 2.)
    } else {
        Vec3::ZERO
    }
}

#[derive(Clone, Copy)]
struct History {
    transforms: Transforms,
    at: Instant,
    eye_light: [u8; 2],
    smoothed_eye_light: [f32; 2],
    wetness: f32,
}

fn smooth(previous: f32, target: f32, half_life: f32, elapsed: f32) -> f32 {
    if half_life <= 0. {
        return target;
    }
    target + (previous - target) * (-elapsed / half_life).exp2()
}

struct Frame {
    current: Transforms,
    previous: Transforms,
    /// The world position the pack sees as its origin: see `camera_shift`.
    shift: DVec3,
    shadow_view: Mat4,
    shadow_projection: Mat4,
    sun: Vec3,
    angle: f32,
    time: i32,
    elapsed: f32,
    rain: f32,
    wetness: f32,
    sky: Vec3,
    fog: Vec4,
    /// From the eye to the origin of the entity mesh.
    entity_offset: Vec3,
    /// The first-person projection, with the loaders' depth scale.
    hand_projection: Mat4,
    eye_light: [i32; 2],
    smoothed_eye_light: [i32; 2],
    eye_fluid: i32,
    held_light: i32,
    /// The pack's IDs for the held item and for a sign.
    held_item: i32,
    sign_id: i32,
    hud_hidden: bool,
    /// The bolt from the eye, if one is drawn.
    lightning: Option<Vec3>,
    width: f32,
    height: f32,
    far: f32,
    atlas_size: [i32; 2],
    /// Frames drawn since the pack was installed.
    counter: i32,
    /// Seconds since the previous frame.
    delta: f32,
    /// Whole days of world time.
    day: i32,
    /// This frame's values of the pack's custom uniforms, as bytes.
    custom: BTreeMap<String, Vec<u8>>,
}

impl Frame {
    /// What a pack's custom uniform expressions may read.
    fn inputs(&self) -> serde_json::Value {
        use serde_json::json;
        let view = self.current.view;
        let reported = |position: DVec3| (position - self.shift).as_vec3().to_array();
        let light = if self.angle < 0.5 {
            self.sun
        } else {
            -self.sun
        };
        let toward = |direction: Vec3| view.transform_vector3(direction * 100.).to_array();
        let mut inputs = json!({
            "sunAngle":{"f":[self.angle]},
            "shadowAngle":{"f":[self.angle % 0.5]},
            "frameCounter":{"i":[self.counter]},
            "frameTime":{"f":[self.delta]},
            "frameTimeCounter":{"f":[self.elapsed]},
            "worldTime":{"i":[self.time]},
            "worldDay":{"i":[self.day]},
            "moonPhase":{"i":[self.day.rem_euclid(8)]},
            "cameraPosition":{"f":reported(self.current.position)},
            "previousCameraPosition":{"f":reported(self.previous.position)},
            "eyeAltitude":{"f":[self.current.position.y as f32]},
            "eyeBrightness":{"i":self.eye_light},
            "eyeBrightnessSmooth":{"i":self.smoothed_eye_light},
            "isEyeInWater":{"i":[self.eye_fluid]},
            "heldBlockLightValue":{"i":[self.held_light]},
            "rainStrength":{"f":[self.rain]},
            "wetness":{"f":[self.wetness]},
            "viewWidth":{"f":[self.width]},
            "viewHeight":{"f":[self.height]},
            "aspectRatio":{"f":[self.width / self.height]},
            "near":{"f":[WORLD_NEAR]},
            "far":{"f":[self.far]},
            "sunPosition":{"f":toward(self.sun)},
            "moonPosition":{"f":toward(-self.sun)},
            "shadowLightPosition":{"f":toward(light)},
            "upPosition":{"f":toward(Vec3::Y)},
            "fogColor":{"f":self.fog.truncate().to_array()},
            "skyColor":{"f":self.sky.to_array()},
            "screenBrightness":{"f":[0.5]},
            // Beta's biomes have no IDs a pack knows: plains, where it rains.
            "biome":{"i":[1]},
            "biome_category":{"i":[0]},
            "biome_precipitation":{"i":[1]},
            "temperature":{"f":[0.8]},
            "rainfall":{"f":[0.4]},
        });
        // Column-major, as GLSL reads `matrix.column.row`.
        for (name, matrix) in [
            ("gbufferModelView", view),
            ("gbufferModelViewInverse", view.inverse()),
            ("gbufferProjection", self.current.projection),
            (
                "gbufferProjectionInverse",
                self.current.projection.inverse(),
            ),
            ("gbufferPreviousModelView", self.previous.view),
            ("gbufferPreviousProjection", self.previous.projection),
            ("shadowModelView", self.shadow_view),
            ("shadowModelViewInverse", self.shadow_view.inverse()),
            ("shadowProjection", self.shadow_projection),
            ("shadowProjectionInverse", self.shadow_projection.inverse()),
        ] {
            inputs[name] = json!({"f":matrix.to_cols_array()});
        }
        inputs
    }

    /// Writes the pass's uniform block and returns what it wrote.
    fn write(&self, pass: &Pass, queue: &wgpu::Queue) -> Vec<u8> {
        let Some(buffer) = &pass.gpu.uniform else {
            return Vec::new();
        };
        let view = self.current.view;
        let projection = self.current.projection;
        // Chunk and water vertices are world positions. A matrix that held the
        // camera's translation would cancel block coordinates against it in
        // single precision, and the rounding changes with every turn of the
        // view. So the shader first adds `chunkOffset`, the whole block
        // nearest the eye, which is exact, and the matrix moves by the rest.
        let anchor = self.current.position.round();
        let origin = Mat4::from_translation((anchor - self.current.position).as_vec3());
        let world = matches!(
            pass.name.as_str(),
            "shadow" | "gbuffers_terrain" | "gbuffers_water"
        );
        let reported = |position: DVec3| (position - self.shift).as_vec3().to_array();
        let (model, clip) = match pass.name.as_str() {
            "shadow" => (self.shadow_view * origin, self.shadow_projection),
            SHADOW_ENTITIES => (
                self.shadow_view * Mat4::from_translation(self.entity_offset),
                self.shadow_projection,
            ),
            // Particles share the entity mesh's origin.
            // Name tags are built around it too.
            ENTITIES | SPIDER_EYES | PARTICLES | LABELS_GHOST | LABELS_BACK | LABELS
            | LIGHTNING => (
                view * Mat4::from_translation(self.entity_offset),
                projection,
            ),
            // The first-person mesh is already in view space.
            HAND => (Mat4::IDENTITY, self.hand_projection),
            "gbuffers_terrain" | "gbuffers_water" => (view * origin, projection),
            // The sky plane, sun, moon and precipitation are built around
            // the eye.
            // So are the outline and the fishing line: `line_quads`.
            // Sign text is built around its chunk: each visible chunk draws
            // with a copy of this block that moves the matrix there.
            SKY | SUNRISE | CELESTIAL | STARS | WEATHER | LINES | LINES_EARLY | SIGN_TEXT => {
                (view, projection)
            }
            // Fullscreen passes draw the unit square under the loaders'
            // glOrtho(0, 1, 0, 1, 0, 1), so `ftransform()` and
            // `gl_Vertex.xy * 2.0 - 1.0` both cover the target.
            _ => (
                Mat4::IDENTITY,
                Mat4::orthographic_rh_gl(0., 1., 0., 1., 0., 1.),
            ),
        };
        // RenderGlobal.renderSky fogs from the eye to 80% of the far plane.
        let (fog_start, fog_end) = if pass.name == SKY {
            (0., self.far * 0.8)
        } else {
            (self.far * 0.25, self.far)
        };
        let normal = Mat3::from_mat4(model.inverse().transpose());
        let normal =
            [normal.x_axis, normal.y_axis, normal.z_axis].map(|axis| axis.extend(0.).to_array());
        let mut bytes = vec![0; buffer.size() as usize];
        for (name, start) in &pass.uniforms {
            // Every offset and field width comes from Prism's packed ABI.
            let mut write = |values: &[f32]| {
                let values = bytemuck::cast_slice(values);
                bytes[*start..*start + values.len()].copy_from_slice(values);
            };
            match name.as_str() {
                "modelViewMatrix" => write(&model.to_cols_array()),
                "projectionMatrix" => write(&clip.to_cols_array()),
                "normalMatrix" => write(bytemuck::cast_slice(&normal)),
                "modelViewMatrixInverse" => write(&model.inverse().to_cols_array()),
                "projectionMatrixInverse" => write(&clip.inverse().to_cols_array()),
                "textureMatrix0" => write(&Mat4::IDENTITY.to_cols_array()),
                // The light pair reaches legacy programs in OpenGL's 0..240
                // range; EntityRenderer's lightmap matrix scales it by 1/256
                // and moves it half a texel in.
                "textureMatrix1" => write(
                    &(Mat4::from_translation(Vec3::new(8. / 256., 8. / 256., 0.))
                        * Mat4::from_scale(Vec3::new(1. / 256., 1. / 256., 1.)))
                    .to_cols_array(),
                ),
                "gbufferModelView" => write(&view.to_cols_array()),
                "gbufferModelViewInverse" => write(&view.inverse().to_cols_array()),
                "gbufferProjection" => write(&projection.to_cols_array()),
                "gbufferProjectionInverse" => write(&projection.inverse().to_cols_array()),
                "gbufferPreviousModelView" => write(&self.previous.view.to_cols_array()),
                "gbufferPreviousProjection" => write(&self.previous.projection.to_cols_array()),
                "shadowModelView" => write(&self.shadow_view.to_cols_array()),
                "shadowModelViewInverse" => write(&self.shadow_view.inverse().to_cols_array()),
                "shadowProjection" => write(&self.shadow_projection.to_cols_array()),
                "shadowProjectionInverse" => {
                    write(&self.shadow_projection.inverse().to_cols_array())
                }
                // Zero for the shadow program's entity variant, whose mesh
                // has its own origin.
                "chunkOffset" => {
                    let offset = if world { -anchor } else { DVec3::ZERO };
                    write(&offset.as_vec3().to_array());
                }
                "cameraPosition" => write(&reported(self.current.position)),
                "previousCameraPosition" => write(&reported(self.previous.position)),
                "sunPosition" => write(&view.transform_vector3(self.sun * 100.).to_array()),
                "moonPosition" => write(&view.transform_vector3(-self.sun * 100.).to_array()),
                "upPosition" => write(&view.transform_vector3(Vec3::Y * 100.).to_array()),
                "shadowLightPosition" => {
                    let light = if self.angle < 0.5 {
                        self.sun
                    } else {
                        -self.sun
                    };
                    write(&view.transform_vector3(light * 100.).to_array());
                }
                "shadowAngle" => write(&[self.angle % 0.5]),
                "frameTime" => write(&[self.delta]),
                "frameCounter" => write(&[f32::from_bits(self.counter as u32)]),
                "worldDay" => write(&[f32::from_bits(self.day as u32)]),
                "moonPhase" => write(&[f32::from_bits(self.day.rem_euclid(8) as u32)]),
                "terrainTextureSize" => write(&self.atlas_size.map(|v| f32::from_bits(v as u32))),
                "terrainIconSize" => write(&[f32::from_bits(16)]),
                "alphaTestRef" => write(&[0.1]),
                "screenBrightness" => write(&[0.5]),
                // Nothing is in focus nearer than the far plane.
                "centerDepthSmooth" => write(&[1.]),
                "eyePosition" => write(&reported(self.current.position)),
                // Iris splits the camera position so packs keep precision.
                "cameraPositionFract" | "previousCameraPositionFract" => {
                    let position = if name.starts_with("previous") {
                        self.previous.position
                    } else {
                        self.current.position
                    } - self.shift;
                    write(&(position - position.floor()).as_vec3().to_array());
                }
                "cameraPositionInt" | "previousCameraPositionInt" => {
                    let position = if name.starts_with("previous") {
                        self.previous.position
                    } else {
                        self.current.position
                    } - self.shift;
                    write(
                        &position
                            .floor()
                            .as_ivec3()
                            .to_array()
                            .map(|v| f32::from_bits(v as u32)),
                    );
                }
                // Beta's clouds: EntityRenderer draws them at 108.33.
                "cloudHeight" => write(&[108.33]),
                "heightLimit" | "logicalHeightLimit" => write(&[f32::from_bits(128)]),
                "isRightHanded" => write(&[f32::from_bits(1)]),
                "eyeAltitude" => write(&[self.current.position.y as f32]),
                "aspectRatio" => write(&[self.width / self.height]),
                "near" => write(&[WORLD_NEAR]),
                "far" => write(&[self.far]),
                "fogEnd" => write(&[fog_end]),
                "fogStart" => write(&[fog_start]),
                "fogScale" => write(&[1. / (fog_end - fog_start)]),
                "fogDensity" => write(&[0.1]),
                "fixedFogColor" => write(&self.fog.to_array()),
                // No overlay. Hurt and flashing entities draw with copies of
                // this block that differ here: see `OverlaySlot`.
                "entityColor" => write(&[0.; 4]),
                // Beta entities have no pack id mapping yet, and one uniform
                // block serves the whole entity batch. Zero is "unmapped".
                // SEUS V11 declares this and never reads it.
                "entityId" => write(&[f32::from_bits(0)]),
                "fogColor" => write(&self.fog.truncate().to_array()),
                "skyColor" => write(&self.sky.to_array()),
                "viewWidth" => write(&[self.width]),
                "viewHeight" => write(&[self.height]),
                "frameTimeCounter" => write(&[self.elapsed]),
                "rainStrength" => write(&[self.rain]),
                "wetness" => write(&[self.wetness]),
                "sunAngle" => write(&[self.angle]),
                "worldTime" => write(&[f32::from_bits(self.time as u32)]),
                "eyeBrightness" => write(&self.eye_light.map(|v| f32::from_bits(v as u32))),
                "eyeBrightnessSmooth" => {
                    write(&self.smoothed_eye_light.map(|v| f32::from_bits(v as u32)))
                }
                "atlasSize" => write(&self.atlas_size.map(|v| f32::from_bits(v as u32))),
                "isEyeInWater" => write(&[f32::from_bits(self.eye_fluid as u32)]),
                "heldBlockLightValue" => write(&[f32::from_bits(self.held_light as u32)]),
                // Beta has one hand; `heldItemId2` stays zero.
                "heldItemId" => write(&[f32::from_bits(self.held_item as u32)]),
                "currentRenderedItemId" if pass.name == HAND => {
                    write(&[f32::from_bits(self.held_item as u32)]);
                }
                // Signs are the block entities a pack program draws.
                "blockEntityId" if pass.name == SIGN_TEXT => {
                    write(&[f32::from_bits(self.sign_id as u32)]);
                }
                "hideGUI" => write(&[f32::from_bits(u32::from(self.hud_hidden))]),
                "playerLookVector" => {
                    write(&view.inverse().transform_vector3(Vec3::NEG_Z).to_array());
                }
                "lightningBoltPosition" => {
                    if let Some(bolt) = self.lightning {
                        write(&bolt.extend(1.).to_array());
                    }
                }
                "fogMode" => {
                    // RenderGlobal.renderSky disables GL_FOG after the sky
                    // plane: the sunrise fan, sun, moon and stars are unfogged.
                    let mode = if matches!(pass.name.as_str(), SUNRISE | CELESTIAL | STARS) {
                        0
                    } else if self.eye_fluid == 0 {
                        9729
                    } else {
                        2048
                    };
                    write(&[f32::from_bits(mode)]);
                }
                // `allocate` keeps only the names `uniform_size` knows and
                // the pack's own.
                _ => {
                    if let Some(value) = self.custom.get(name) {
                        write(&bytemuck::pod_collect_to_vec::<u8, f32>(value));
                    }
                }
            };
        }
        queue.write_buffer(buffer, 0, &bytes);
        bytes
    }
}

fn uniform_size(name: &str) -> Option<usize> {
    Some(match name {
        "modelViewMatrix"
        | "projectionMatrix"
        | "textureMatrix0"
        | "textureMatrix1"
        | "modelViewMatrixInverse"
        | "projectionMatrixInverse"
        | "gbufferModelView"
        | "gbufferModelViewInverse"
        | "gbufferProjection"
        | "gbufferProjectionInverse"
        | "gbufferPreviousModelView"
        | "gbufferPreviousProjection"
        | "shadowModelView"
        | "shadowModelViewInverse"
        | "shadowProjection"
        | "shadowProjectionInverse" => 64,
        "normalMatrix" => 48,
        "fixedFogColor" | "entityColor" | "lightningBoltPosition" => 16,
        "chunkOffset"
        | "cameraPosition"
        | "previousCameraPosition"
        | "sunPosition"
        | "moonPosition"
        | "upPosition"
        | "shadowLightPosition"
        | "eyePosition"
        | "cameraPositionFract"
        | "playerLookVector"
        // First person: the eye is the camera. Beta has no End.
        | "relativeEyePosition"
        | "endFlashPosition"
        | "previousCameraPositionFract"
        | "cameraPositionInt"
        | "previousCameraPositionInt"
        | "fogColor"
        | "skyColor" => 12,
        "eyeBrightness" | "eyeBrightnessSmooth" | "atlasSize" | "terrainTextureSize" => 8,
        "eyeAltitude"
        | "aspectRatio"
        | "near"
        | "far"
        | "fogEnd"
        | "fogStart"
        | "fogScale"
        | "fogDensity"
        | "viewWidth"
        | "viewHeight"
        | "frameTimeCounter"
        | "rainStrength"
        | "wetness"
        | "sunAngle"
        | "worldTime"
        | "isEyeInWater"
        | "heldBlockLightValue"
        | "entityId"
        | "shadowAngle"
        | "frameTime"
        | "frameCounter"
        | "worldDay"
        | "moonPhase"
        | "terrainIconSize"
        | "alphaTestRef"
        | "screenBrightness"
        | "centerDepthSmooth"
        | "cloudHeight"
        | "heightLimit"
        | "logicalHeightLimit"
        | "isRightHanded"
        | "heldItemId"
        | "heldItemId2"
        | "currentRenderedItemId"
        | "blockEntityId"
        | "hideGUI"
        // Zero is the value in Beta: no potions, no offhand, no elytra, no
        // mood or darkness, bedrock at zero, no End, no distant terrain.
        | "nightVision"
        | "blindness"
        | "darknessFactor"
        | "darknessLightFactor"
        | "heldBlockLightValue2"
        | "bedrockLevel"
        | "endFlashIntensity"
        | "isElytraFlying"
        | "playerMood"
        // A mod's uniform that packs default to false.
        | "heavyFog"
        | "dhRenderDistance"
        | "vxRenderDistance"
        | "fogMode" => 4,
        _ => return None,
    })
}

/// The fixed-function state Beta holds while a program's geometry draws.
/// Packs written for OpenGL loaders rely on it; none of it is in the shaders.
#[derive(Clone, Copy)]
struct RenderState {
    cull: Option<wgpu::Face>,
    blend: Option<wgpu::BlendState>,
}

impl RenderState {
    fn of(pass: &str) -> Self {
        match pass {
            // RenderGlobal's opaque and cutout pass: back faces culled, no
            // blending. The alpha test is the manifest's `alpha_cutoff`. The
            // first-person mesh culls back faces too, as Oxide's own hand
            // pipeline does.
            "gbuffers_terrain" | HAND => Self {
                cull: Some(wgpu::Face::Back),
                blend: None,
            },
            // EntityRenderer's translucent pass: culling off so surfaces show
            // from below, and GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA.
            // renderRainSnow sets the same two, and so does renderSky for the
            // sunrise fan. Particles fall through to the default: Beta draws
            // them alpha-tested, unblended, both faces.
            // RenderGlobal.drawSelectionBox blends the outline the same way.
            // RenderLiving.renderLivingLabel blends name tags the same way.
            // RenderLightningBolt: GL_SRC_ALPHA, GL_ONE, lighting and texture
            // off. Its faces are wound to be seen from outside the bolt, but
            // Beta leaves culling as the entity pass has it; the native
            // pipeline draws both faces and so does this.
            // Spider eyes take Iris's default blend for the SpiderEyes program
            // (ProgramId, re-read 2026-12-11; the owner chose it over Beta's
            // source-alpha blend): SRC_ALPHA, ONE for colour and ZERO, ONE for
            // alpha, so the eyes add light and leave each target's alpha.
            SPIDER_EYES => Self {
                cull: None,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Zero,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
            },
            LIGHTNING => Self {
                cull: None,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
            },
            "gbuffers_water" | WEATHER | SUNRISE | LINES | LINES_EARLY | LABELS_GHOST
            | LABELS_BACK | LABELS => Self {
                cull: None,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
            },
            // RenderGlobal.renderSky draws the sun, moon and stars with
            // GL_SRC_ALPHA, GL_ONE; the vertex alpha fades them in rain.
            CELESTIAL | STARS => Self {
                cull: None,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
            },
            // Shadow casters keep both faces, as the loaders draw them. The
            // sky plane and the fullscreen passes have one face each.
            _ => Self {
                cull: None,
                blend: None,
            },
        }
    }
}

/// The loaders' hand depth scale: Iris's `HandRenderer.DEPTH`.
const HAND_DEPTH: f32 = 0.125;

/// Shadow depth along the light, relative to the camera: casters up to 100
/// blocks toward the light and receivers up to 156 blocks past the camera.
const SHADOW_NEAR: f32 = -100.05;
const SHADOW_FAR: f32 = 156.;

/// Offscreen pack passes flip Y to keep OpenGL's row order, which reverses
/// the winding of Oxide's counter-clockwise meshes.
const PACK_FRONT_FACE: wgpu::FrontFace = wgpu::FrontFace::Cw;

/// The shadow program linked a second time for entity meshes, which have
/// their own origin and no single texture.
const SHADOW_ENTITIES: &str = "shadow_entities";

/// A one-texel opaque white image, for draws that have no texture.
const WHITE: &str = "white";

/// What a colour attachment holds before the first pass of a frame draws.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Clear {
    /// colortex0 starts as the fog colour, as OptiFine and Iris clear it.
    Fog,
    Color([f32; 4]),
}

impl Clear {
    /// The buffer's own `colortexNClearColor`, or the loaders' default:
    /// colortex1 starts white and the others zero.
    fn of(attachment: &str, colors: &BTreeMap<usize, [f32; 4]>) -> Self {
        let index = color_index(attachment);
        match (index, index.and_then(|index| colors.get(&index))) {
            (_, Some(&color)) => Self::Color(color),
            (Some(0), None) => Self::Fog,
            (Some(1), None) => Self::Color([1.; 4]),
            _ => Self::Color([0.; 4]),
        }
    }

    fn color(self, fog: wgpu::Color) -> wgpu::Color {
        match self {
            Self::Fog => fog,
            Self::Color(color) => {
                let [r, g, b, a] = color.map(f64::from);
                wgpu::Color { r, g, b, a }
            }
        }
    }
}

/// The colour buffer behind an attachment name: `color4_composite1` is 4.
fn color_index(attachment: &str) -> Option<usize> {
    let (index, _) = attachment.strip_prefix("color")?.split_once('_')?;
    index.parse().ok()
}

/// Fills an image with one colour, in a pass of its own.
fn clear_image(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, color: wgpu::Color) {
    let mut attachment = color_attachment(view);
    attachment.ops.load = wgpu::LoadOp::Clear(color);
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Prism buffer clear"),
        color_attachments: &[Some(attachment)],
        ..Default::default()
    });
}

struct ColorTarget {
    view: wgpu::TextureView,
    /// An earlier pass of this frame already drew into this image.
    load: bool,
    clear: Clear,
}

struct Pass {
    name: String,
    gpu: LinkedPass,
    uniforms: Vec<(String, usize)>,
    colors: Vec<ColorTarget>,
    /// Owned vertices and their count, for passes that draw no scene mesh.
    vertices: Option<(wgpu::Buffer, u32)>,
    /// `scale.<program>`: the part of the targets it draws to, in pixels.
    viewport: Option<[f32; 4]>,
    before: Vec<Transfer>,
    /// Images this pass both samples and draws into, and the copies it
    /// samples instead. Each is copied before the pass begins.
    snapshots: Vec<(wgpu::Texture, wgpu::Texture)>,
}

#[derive(Clone, Copy)]
enum SceneDraw<'a> {
    Shadow {
        terrain: bool,
        cull: ShadowCull<'a>,
        sheets: Option<&'a BlockSheets>,
    },
    /// The native entity writer, and whether a pack program draws the sorted
    /// part of the entity mesh.
    Terrain {
        entities: Option<(&'a EntityGbuffer, bool)>,
        sheets: Option<&'a BlockSheets>,
    },
    Water,
    /// The pass's own vertices; `false` only clears its attachments.
    Owned(bool),
}

impl Pass {
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        surface: &wgpu::TextureView,
        depth: Option<&wgpu::TextureView>,
        renderer: &Renderer,
        draw: SceneDraw<'_>,
    ) {
        for transfer in &self.before {
            transfer.encode(encoder);
        }
        let mut pass = self.begin(encoder, surface, depth, false, fog_color(renderer));
        if let Some((vertices, count)) = &self.vertices {
            if !matches!(draw, SceneDraw::Owned(false)) {
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.draw(0..*count, 0..1);
            }
        } else if matches!(draw, SceneDraw::Water) {
            draw_dynamic(&mut pass, &renderer.water_mesh);
        } else if !matches!(draw, SceneDraw::Shadow { terrain: false, .. }) {
            if renderer.index_count != 0 {
                pass.set_vertex_buffer(0, renderer.vertices.slice(..));
                pass.set_index_buffer(renderer.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..renderer.index_count, 0, 0..1);
            }
            let chunks: Vec<&ChunkMesh> = if let SceneDraw::Shadow { cull, .. } = draw {
                renderer
                    .chunks
                    .values()
                    .filter(|chunk| {
                        chunk.faces.count() != 0
                            && chunk
                                .bounds
                                .is_none_or(|bounds| cull.visible(bounds, renderer.camera_position))
                    })
                    .collect()
            } else {
                renderer
                    .visible_chunks_in_depth_order()
                    .iter()
                    .map(|chunk| &renderer.chunks[&chunk.key])
                    .collect()
            };
            let pages = &renderer.prism_pages;
            let mut bound = None;
            for chunk in &chunks {
                if let Some(full) = &chunk.full {
                    pages.draw(&mut pass, &mut bound, full, 0..chunk.full_atlas);
                }
            }
            // Sign boards read their own image, so the program is bound to
            // it for them and to the atlas again afterwards.
            let sheets = match draw {
                SceneDraw::Shadow { sheets, .. } | SceneDraw::Terrain { sheets, .. } => sheets,
                _ => None,
            };
            let mut rebound = false;
            for chunk in &chunks {
                for (sheet, range) in &chunk.full_sheets {
                    let Some(groups) = sheets.and_then(|sheets| sheets.get(sheet)) else {
                        continue;
                    };
                    for (index, group) in groups.iter().enumerate() {
                        pass.set_bind_group(index as u32, group, &[]);
                    }
                    rebound = true;
                    if let Some(full) = &chunk.full {
                        pages.draw(&mut pass, &mut bound, full, range.clone());
                    }
                }
            }
            if rebound {
                for (index, group) in self.gpu.bindings.iter().enumerate() {
                    pass.set_bind_group(index as u32, group, &[]);
                }
            }
            if let SceneDraw::Terrain {
                entities: Some((entities, sorted)),
                ..
            } = draw
            {
                entities.draw(renderer, &mut pass, sorted);
            }
        }
    }
    fn begin<'encoder>(
        &self,
        encoder: &'encoder mut wgpu::CommandEncoder,
        surface: &wgpu::TextureView,
        depth: Option<&wgpu::TextureView>,
        load_existing: bool,
        fog: wgpu::Color,
    ) -> wgpu::RenderPass<'encoder> {
        let attachments: Vec<_> = if self.name == "final" {
            vec![Some(color_attachment(surface))]
        } else {
            self.colors
                .iter()
                .map(|target| {
                    let mut attachment = color_attachment(&target.view);
                    attachment.ops.load = if target.load || load_existing {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(target.clear.color(fog))
                    };
                    Some(attachment)
                })
                .collect()
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(&self.name),
            color_attachments: &attachments,
            depth_stencil_attachment: depth.map(|view| {
                let mut attachment = depth_attachment(view);
                if load_existing
                    || matches!(
                        self.name.as_str(),
                        "gbuffers_water"
                            | ENTITIES
                            | SPIDER_EYES
                            | PARTICLES
                            | HAND
                            | WEATHER
                            | LINES
                            | LINES_EARLY
                            | LABELS_BACK
                            | LABELS
                            | SIGN_TEXT
                            | LIGHTNING
                    )
                {
                    attachment.depth_ops.as_mut().unwrap().load = wgpu::LoadOp::Load;
                }
                attachment
            }),
            ..Default::default()
        });
        if let Some([x, y, width, height]) = self.viewport {
            pass.set_viewport(x, y, width, height, 0., 1.);
        }
        pass.set_pipeline(&self.gpu.pipeline);
        for (index, group) in self.gpu.bindings.iter().enumerate() {
            pass.set_bind_group(index as u32, group, &[]);
        }
        pass
    }
}

fn fog_color(renderer: &Renderer) -> wgpu::Color {
    let [r, g, b, _] = renderer.fog_color.map(f64::from);
    wgpu::Color { r, g, b, a: 1. }
}

/// Whether any part of `bounds` is inside the box of half-size `range`
/// around the camera, which is how the loaders bound shadow casters.
fn shadow_chunk_visible(bounds: Bounds, camera: glam::DVec3, range: f32) -> bool {
    let center = bounds.center().as_dvec3() - camera;
    let extents = (bounds.max - bounds.min).as_dvec3() * 0.5;
    (center.abs() - extents).max_element() <= f64::from(range)
}

/// Which terrain casters the shadow pass draws this frame.
#[derive(Clone, Copy)]
struct ShadowCull<'a> {
    /// Nothing wholly outside this box around the camera casts.
    range: Option<f32>,
    /// Whatever touches this box casts without the plane test.
    keep: Option<f32>,
    planes: &'a [glam::Vec4],
}

impl ShadowCull<'_> {
    /// Iris's AdvancedShadowCullingFrustum.isVisible and its Reversed
    /// variant: the distance box, then the kept box, then each plane against
    /// the box corner furthest along its normal.
    fn visible(&self, bounds: Bounds, camera: glam::DVec3) -> bool {
        if self
            .range
            .is_some_and(|range| !shadow_chunk_visible(bounds, camera, range))
        {
            return false;
        }
        if self
            .keep
            .is_some_and(|keep| shadow_chunk_visible(bounds, camera, keep))
        {
            return true;
        }
        let min = (bounds.min.as_dvec3() - camera).as_vec3();
        let max = (bounds.max.as_dvec3() - camera).as_vec3();
        self.planes.iter().all(|plane| {
            let corner = Vec3::select(plane.truncate().cmplt(Vec3::ZERO), min, max);
            plane.truncate().dot(corner) + plane.w >= 0.
        })
    }
}

/// The planes a shadow caster must be inside to cast into the view, around
/// the camera: Iris's AdvancedShadowCullingFrustum (re-read 2026-12-11).
/// Of the view frustum's six planes it keeps those that face away from the
/// light, since nothing behind them can cast into the view, and adds a plane
/// through each edge between such a plane and one that faces the light, along
/// the light's direction. A point is inside a plane when `xyz . p + w >= 0`.
pub(super) fn shadow_planes(view_projection: Mat4, light: Vec3) -> Vec<glam::Vec4> {
    let row = |index| view_projection.row(index);
    // Pairs of opposite planes, as Iris's NeighboringPlaneSet expects:
    // left, right, bottom, top, far, near.
    let base = [
        row(3) + row(0),
        row(3) - row(0),
        row(3) + row(1),
        row(3) - row(1),
        row(3) - row(2),
        row(3) + row(2),
    ]
    .map(|plane| plane / plane.length());
    let facing = base.map(|plane| plane.truncate().dot(light));
    let mut planes: Vec<glam::Vec4> = base
        .iter()
        .zip(facing)
        .filter(|(_, facing)| *facing >= 0.)
        .map(|(plane, _)| *plane)
        .collect();
    for (index, back) in base.iter().enumerate() {
        if facing[index] <= 0. {
            continue;
        }
        let pair = index / 2;
        for (other, front) in base.iter().enumerate() {
            if other / 2 == pair || facing[other] > 0. {
                continue;
            }
            let (back_normal, front_normal) = (back.truncate(), front.truncate());
            let line = back_normal.cross(front_normal);
            let normal = line.cross(light);
            let point = (line.cross(back_normal) * -front.w - front_normal.cross(line) * back.w)
                / line.length_squared();
            if point.is_finite() {
                planes.push(normal.extend(-normal.dot(point)));
            }
        }
    }
    planes
}

/// Iris's ShadowMatrices.createPerspectiveMatrix for a pack's `shadowMapFov`
/// (re-read 2026-12-11), element for element, with its NEAR of -100.05 and
/// FAR of 156. Its last column ends in 1 where a perspective matrix has 0,
/// so clip W is 1 - z. No pack here sets shadowMapFov: this is Iris's
/// arithmetic, not something seen to render as Iris renders it.
pub(super) fn shadow_perspective(fov: f32) -> Mat4 {
    let scale = 1. / (fov.to_radians() * 0.5).tan();
    let span = SHADOW_NEAR - SHADOW_FAR;
    Mat4::from_cols_array(&[
        scale,
        0.,
        0.,
        0.,
        0.,
        scale,
        0.,
        0.,
        0.,
        0.,
        (SHADOW_FAR + SHADOW_NEAR) / span,
        -1.,
        0.,
        0.,
        2. * SHADOW_FAR * SHADOW_NEAR / span,
        1.,
    ])
}

pub(super) struct Pipeline {
    pub pack: Arc<Pack>,
    pub dimension: i8,
    passes: Vec<Pass>,
    shadow_depth: wgpu::TextureView,
    terrain_depth: wgpu::TextureView,
    // Copies are made immediately after the producing draw, before later passes sample them.
    opaque_shadow_copy: Transfer,
    /// The same moment's depth as a depth image, for `sampler2DShadow shadowtex1`.
    opaque_shadow_depth_copy: Option<Transfer>,
    /// The finished shadow depth as a float image, for `sampler2D shadowtex0`.
    all_shadow_copy: Option<Transfer>,
    /// Copied when a frame ends: a kept colour buffer's last image, and the
    /// image the next frame reads it from.
    history: Vec<(wgpu::Texture, wgpu::Texture)>,
    /// Untouched buffers that show the fog's colour, which changes.
    fog_clears: Vec<wgpu::TextureView>,
    lightmap: wgpu::Texture,
    /// The sky darkening and Brightness setting the lightmap was drawn for.
    lightmap_light: Option<(u8, u8)>,
    /// Draws entity meshes into the shadow maps before the opaque copy.
    entity_shadow: Option<Pass>,
    /// The translucent program with colour writes off, for Fancy graphics.
    water_depth: Option<Pass>,
    entity_program: Option<EntityProgram>,
    hand_program: Option<EntityProgram>,
    /// Each name tag pass's program bound to opaque white, then to the font.
    label_groups: BTreeMap<String, [Vec<wgpu::BindGroup>; 2]>,
    /// The lightning hook's program bound to opaque white: bolts have no
    /// texture.
    lightning_groups: Option<Vec<wgpu::BindGroup>>,
    /// The block-entity hook's program, bound to the font for sign text.
    sign_text: Option<SignText>,
    /// The program on the spider-eyes hook, bound per skin layer.
    eyes_program: Option<EntityProgram>,
    particle_program: Option<EntityProgram>,
    /// Vertices drawn this frame by the sunrise and star passes.
    sunrise_count: u32,
    star_count: u32,
    /// Vertices the line passes draw this frame: `line_quads`.
    line_count: u32,
    /// The eye, the camera's clip matrix and the target's height as of the
    /// last camera update, which the lines are built around.
    line_view: Option<(DVec3, Mat4, f32)>,
    /// The sign text pass's uniform block, the view matrix and the eye as of
    /// the last camera update.
    sign_view: Option<(Vec<u8>, Mat4, DVec3)>,
    /// The star mesh as triangles, before the celestial turn.
    star_triangles: Vec<Vec3>,
    /// Clamps the star pass's colour targets to 1 after its additive draw.
    star_saturate: Option<wgpu::RenderPipeline>,
    /// The weather program bound to the rain sheet, then the snow sheet.
    weather: Option<[Vec<wgpu::BindGroup>; 2]>,
    /// The last pass that adds opaque depth; the depth copies follow it.
    opaque_end: usize,
    celestial: Option<Celestial>,
    /// Per-texture bindings for `entity_shadow`.
    entity_shadow_sheets: Option<EntityProgram>,
    /// The terrain and shadow programs, bound once more for each image
    /// that chunk geometry reads in place of the atlas (sign boards).
    terrain_sheets: Option<EntityProgram>,
    shadow_sheets: Option<EntityProgram>,
    /// A failure to bind one of those is reported once.
    sheet_error_reported: bool,
    /// The entity pass's uniform block as last written, for its overlays.
    entity_uniform: Vec<u8>,
    shadow_mips: Vec<Transfer>,
    shadow_water_indices: BTreeMap<Option<crate::render_scene::SectionPos>, wgpu::Buffer>,
    /// This frame's caster planes around the camera; empty when the pack
    /// culls by distance alone.
    shadow_planes: Vec<glam::Vec4>,
    opaque_copy: Transfer,
    scene_copy: Transfer,
    native_depth: NativeDepth,
    entity_gbuffer: Option<EntityGbuffer>,
    water: bool,
    previous: Option<History>,
    /// The pack's origin on X and Z, carried between frames: `camera_shift`.
    camera_shift: DVec3,
    started: Instant,
    frames: u32,
    /// Evaluates the pack's custom uniforms; started with the first frame.
    custom: Option<super::prism_uniforms::Server>,
    custom_slots: BTreeMap<String, usize>,
    custom_values: BTreeMap<String, Vec<u8>>,
    custom_error_reported: bool,
    /// Uniforms the pack declares that the client has no value for.
    pub(crate) unsupplied: BTreeSet<String>,
    #[cfg(test)]
    pub(crate) debug_sunlight: Option<wgpu::Texture>,
    #[cfg(test)]
    pub(crate) debug_camera_depths: [wgpu::Texture; 2],
    #[cfg(test)]
    pub(crate) debug_shadow_depths: [wgpu::Texture; 2],
    /// Every attachment by its contract name, for readback.
    #[cfg(test)]
    pub(crate) debug_attachments: BTreeMap<String, wgpu::Texture>,
    /// Bytes of colour and depth attachments this pipeline allocated.
    #[cfg(test)]
    pub(crate) debug_attachment_bytes: u64,
    /// Encode only this many passes, to time them cumulatively.
    #[cfg(test)]
    pub(crate) debug_pass_limit: Option<usize>,
    /// GPU timestamps: one before each pass and one after the last.
    #[cfg(test)]
    pass_timer: Option<PassTimer>,
}

/// Times each pass on the GPU, where the adapter has timestamp queries.
#[cfg(test)]
struct PassTimer {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
}

impl Pipeline {
    pub fn new(renderer: &Renderer, pack: Arc<Pack>, dimension: i8) -> Result<Self> {
        let device = &renderer.device;
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let result = Self::allocate(renderer, pack, dimension);
        let memory_error = pollster::block_on(memory.pop());
        let validation_error = pollster::block_on(validation.pop());
        if let Some(error) = memory_error.or(validation_error) {
            bail!("Allocating Prism terrain pipeline: {error}");
        }
        if let Ok(pipeline) = &result {
            for note in &pipeline.pack.notes {
                eprintln!("Shader pack: {note}");
            }
            if !pipeline.unsupplied.is_empty() {
                let names: Vec<_> = pipeline.unsupplied.iter().map(String::as_str).collect();
                eprintln!("Shader pack uniforms left at zero: {}", names.join(", "));
            }
        }
        result
    }

    fn allocate(renderer: &Renderer, pack: Arc<Pack>, dimension: i8) -> Result<Self> {
        let device = &renderer.device;
        let queue = &renderer.queue;
        let size = renderer.size;
        let shadow_size = pack.shadow.size;
        ensure!(
            shadow_size >= 16
                && shadow_size.is_power_of_two()
                && shadow_size <= device.limits().max_texture_dimension_2d
                && pack.shadow.distance.is_finite()
                && (1. ..=512.).contains(&pack.shadow.distance)
                && pack.shadow.interval.is_finite()
                && (0. ..=pack.shadow.distance).contains(&pack.shadow.interval)
                && pack.shadow.sun_rotation.is_finite()
                && pack
                    .shadow
                    .fov
                    .is_none_or(|fov| fov.is_finite() && (1. ..179.).contains(&fov)),
            "Unsupported terrain shadow projection or resolution"
        );
        ensure!(
            (1..=2048).contains(&pack.noise_size),
            "Unsupported noise texture size"
        );

        let mut formats = pack
            .formats
            .iter()
            .map(|(name, format)| Ok((name.clone(), texture_format(format)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        formats.insert(SURFACE.into(), renderer.format);
        let mut mip_sizes: BTreeMap<&str, u32> = BTreeMap::new();
        let mut used = BTreeSet::new();
        for program in &pack.programs {
            for resource in bindings(program)? {
                if resource["kind"] != "texture" {
                    continue;
                }
                let name = resource["attachment"]
                    .as_str()
                    .context("Missing texture attachment")?;
                used.insert(name);
                let level = resource
                    .get("mip_level")
                    .map(number)
                    .transpose()?
                    .unwrap_or_default();
                let count = level.checked_add(1).context("Invalid Prism mip level")?;
                let current = mip_sizes.entry(name).or_default();
                *current = (*current).max(count);
            }
            used.extend(writes(program)?);
            for name in &program.sampling.mipmaps {
                let dims = color_index(name).map_or(size, |index| buffer_size(&pack, index, size));
                mip_sizes.insert(name, mip_count(dims));
            }
        }
        for name in &pack.shadow.mipmaps {
            mip_sizes.insert(name, mip_count((shadow_size, shadow_size)));
        }
        used.extend([SHADOW_DEPTH, SHADOW_RAW, OPAQUE_DEPTH, SCENE_DEPTH]);
        for (output, previous) in &pack.loaded_outputs {
            let count = mip_sizes.get(output.as_str()).copied().unwrap_or(1);
            let needs = mip_sizes.entry(previous.as_str()).or_insert(1);
            *needs = (*needs).max(count);
        }
        let mut textures = BTreeMap::from([
            ("atlas".to_owned(), renderer.atlas_texture.clone()),
            (
                "normals".to_owned(),
                renderer.prism_material_maps[0].clone().unwrap_or_else(|| {
                    upload_texture(
                        device,
                        queue,
                        "Default flat normal",
                        1,
                        &[128, 128, 255, 255],
                    )
                }),
            ),
            (
                "specular".to_owned(),
                renderer.prism_material_maps[1].clone().unwrap_or_else(|| {
                    upload_texture(device, queue, "Default matte specular", 1, &[0, 0, 0, 0])
                }),
            ),
            (
                "lightmap".to_owned(),
                super::asset_texture(
                    device,
                    queue,
                    "Prism lightmap",
                    &[lightmap_image(renderer.sky_subtracted, dimension)],
                ),
            ),
            (
                WHITE.to_owned(),
                upload_texture(device, queue, "Opaque white", 1, &[255; 4]),
            ),
            // What an unbound OpenGL sampler returns.
            (
                BLACK.to_owned(),
                upload_texture(device, queue, "Opaque black", 1, &[0, 0, 0, 255]),
            ),
            ("noisetex".to_owned(), noise(device, queue, pack.noise_size)),
        ]);
        for (name, image) in &pack.textures {
            textures.insert(
                name.clone(),
                super::asset_texture(device, queue, name, std::slice::from_ref(image)),
            );
        }
        let mut descriptors = Vec::new();
        let mut budget = u64::from(size.0) * u64::from(size.1) * 4;
        for name in used {
            if name == SURFACE
                || textures.contains_key(name)
                || pack.loaded_outputs.contains_key(name)
            {
                continue;
            }
            let dims = if name.starts_with("shadow") {
                (shadow_size, shadow_size)
            } else {
                color_index(name).map_or(size, |index| buffer_size(&pack, index, size))
            };
            ensure!(
                dims.0.max(dims.1) <= device.limits().max_texture_dimension_2d,
                "{name} is {}x{}, larger than this GPU allows",
                dims.0,
                dims.1
            );
            let mips = mip_sizes.get(name).copied().unwrap_or(1);
            ensure!(
                mips <= mip_count(dims),
                "Mip {mips} exceeds {name}'s extent"
            );
            let format = *formats
                .get(name)
                .with_context(|| format!("Missing {name} format"))?;
            let bytes = u64::from(
                format
                    .block_copy_size(None)
                    .context("Unsupported attachment size")?,
            );
            for level in 0..mips {
                budget += u64::from((dims.0 >> level).max(1))
                    * u64::from((dims.1 >> level).max(1))
                    * bytes;
            }
            descriptors.push((name, dims, mips, format));
        }
        ensure!(
            budget <= 1024 * 1024 * 1024,
            "Terrain pipeline requires {} MiB of attachments",
            budget.div_ceil(1024 * 1024)
        );
        for (name, dims, mips, format) in descriptors {
            textures.insert(name.into(), texture(device, name, dims, mips, format));
        }
        // What a pack reads of a buffer nothing has drawn to, and what a
        // buffer it never clears holds in the first frame.
        let mut fog_clears = Vec::new();
        let mut encoder = device.create_command_encoder(&Default::default());
        for (name, image) in &textures {
            if !(name.starts_with("color")
                && (name.ends_with("_clear") || name.ends_with("_history")))
            {
                continue;
            }
            let clear = Clear::of(name, &pack.clear_colors);
            for mip in 0..image.mip_level_count() {
                let view = mip_view(image, mip);
                clear_image(&mut encoder, &view, clear.color(fog_color(renderer)));
                if clear == Clear::Fog && name.ends_with("_clear") {
                    fog_clears.push(view);
                }
            }
        }
        queue.submit([encoder.finish()]);
        for (output, previous) in &pack.loaded_outputs {
            let texture = textures.get(previous).context("Missing loaded G-buffer")?;
            textures.insert(output.clone(), texture.clone());
        }
        let terrain_depth = texture(device, "Prism terrain depth", size, 1, DEPTH);
        let mut transfers = Transfers::new(device);
        let mut passes = Vec::new();
        let mut entity_shadow = None;
        let mut water_depth = None;
        let mut entity_program = None;
        let mut hand_program = None;
        let mut label_groups = BTreeMap::new();
        let mut lightning_groups = None;
        let mut sign_text = None;
        let mut eyes_program = None;
        let mut particle_program = None;
        let mut star_saturate = None;
        let star_mesh = crate::sky::stars();
        let star_triangles: Vec<Vec3> = star_mesh
            .indices
            .iter()
            .map(|&index| Vec3::from_array(star_mesh.vertices[index as usize].position))
            .collect();
        let mut weather = None;
        let mut celestial = None;
        let mut entity_shadow_sheets = None;
        let mut terrain_sheets = None;
        let mut shadow_sheets = None;
        let mut generated = BTreeSet::new();
        let mut unsupplied = BTreeSet::new();
        // The narrowest slot any program gives each custom uniform.
        let mut custom_slots = BTreeMap::<String, usize>::new();
        let shadow_depth = &textures[SHADOW_DEPTH];
        let opaque_shadow_copy = transfers.copy_depth(shadow_depth, &textures[SHADOW_RAW]);
        let shadow_mips = transfers
            .mips(shadow_depth, true)
            .into_iter()
            .chain(transfers.mips(&textures[SHADOW_RAW], false))
            .chain(
                pack.shadow
                    .mipmaps
                    .iter()
                    .filter(|name| name.starts_with("shadowcolor") && textures.contains_key(*name))
                    .flat_map(|name| transfers.mips(&textures[name], false))
                    .collect::<Vec<_>>(),
            )
            .collect();
        let opaque_shadow_depth_copy = textures
            .get(SHADOW_DEPTH_OPAQUE)
            .map(|target| transfers.copy_depth(shadow_depth, target));
        let all_shadow_copy = textures
            .get(SHADOW_RAW_ALL)
            .map(|target| transfers.copy_depth(shadow_depth, target));
        // Until a shadow pass draws, and for a pack with none, nothing is
        // nearer the light than the far plane.
        {
            let mut encoder = device.create_command_encoder(&Default::default());
            for name in [
                SHADOW_DEPTH,
                SHADOW_DEPTH_OPAQUE,
                SHADOW_RAW,
                SHADOW_RAW_ALL,
                "shadowcolor0",
                "shadowcolor1",
            ] {
                let Some(image) = textures.get(name) else {
                    continue;
                };
                let view = mip_view(image, 0);
                let depth = image.format() == DEPTH;
                let mut color = color_attachment(&view);
                color.ops.load = wgpu::LoadOp::Clear(wgpu::Color::WHITE);
                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Prism shadow reset"),
                    color_attachments: &[(!depth).then_some(color)],
                    depth_stencil_attachment: depth.then(|| depth_attachment(&view)),
                    ..Default::default()
                });
            }
            queue.submit([encoder.finish()]);
        }
        let opaque_copy = transfers.copy_depth(&terrain_depth, &textures[OPAQUE_DEPTH]);
        let scene_copy = transfers.copy_depth(&terrain_depth, &textures[SCENE_DEPTH]);
        for program in &pack.programs {
            let name = program.info["name"]
                .as_str()
                .context("Missing reflected pass name")?;
            let geometry = matches!(
                name,
                "shadow"
                    | "gbuffers_terrain"
                    | "gbuffers_water"
                    | ENTITIES
                    | SIGN_TEXT
                    | SPIDER_EYES
                    | LABELS_GHOST
                    | LABELS_BACK
                    | LABELS
                    | LIGHTNING
                    | PARTICLES
                    | HAND
                    | WEATHER
            );
            let lines = matches!(name, LINES | LINES_EARLY);
            let outputs = writes(program)?;
            // OpenGL lets a program sample an image it also draws into, and
            // packs do for geometry that blends over the scene. Here the
            // program samples a copy made just before it draws.
            let mut snapshots = Vec::new();
            let all_textures = &textures;
            let mut textures = textures.clone();
            for resource in bindings(program)? {
                if resource["kind"] == "texture" {
                    let read = resource["attachment"]
                        .as_str()
                        .context("Missing texture attachment")?;
                    let image = |name| {
                        pack.loaded_outputs
                            .get(name)
                            .map_or(name, |owner| owner.as_str())
                    };
                    if outputs.iter().any(|&output| image(output) == image(read))
                        && !snapshots.iter().any(|(name, _, _)| *name == read)
                    {
                        let source = all_textures[read].clone();
                        let copy = texture(
                            device,
                            "Prism feedback copy",
                            (source.width(), source.height()),
                            1,
                            source.format(),
                        );
                        textures.insert(read.to_owned(), copy.clone());
                        snapshots.push((read, source, copy));
                    }
                }
            }
            let snapshots: Vec<_> = snapshots
                .into_iter()
                .map(|(_, source, copy)| (source, copy))
                .collect();
            let textures = &textures;
            let attrs = geometry.then(|| terrain_attributes(program)).transpose()?;
            let uniform_bytes = number(&program.info["uniform_bytes"])? as usize;
            let uniforms: Vec<_> = program.info["uniforms"]
                .as_array()
                .context("Missing uniform layout")?
                .iter()
                .map(|field| {
                    let uniform = field["name"].as_str().context("Missing uniform name")?;
                    let start = number(&field["offset"])? as usize;
                    // A uniform the client has no value for, or one the pack
                    // declares narrower than the loaders do, stays zero as an
                    // unset GL uniform would.
                    let slot = field["slot_bytes"].as_u64().unwrap_or(0) as usize;
                    let custom = pack
                        .custom_uniforms
                        .as_ref()
                        .is_some_and(|(names, _)| names.contains(uniform));
                    if custom && start + slot <= uniform_bytes {
                        let narrowest = custom_slots.entry(uniform.to_owned()).or_insert(slot);
                        *narrowest = (*narrowest).min(slot);
                        return Ok(Some((uniform.to_owned(), start)));
                    }
                    let known = uniform_size(uniform)
                        .filter(|&bytes| bytes <= slot && start + bytes <= uniform_bytes);
                    if known.is_none() {
                        unsupplied.insert(uniform.to_owned());
                    }
                    Ok(known.map(|_| (uniform.to_owned(), start)))
                })
                .filter_map(Result::transpose)
                .collect::<Result<_>>()?;
            let state = RenderState::of(name);
            let mut mipmaps = pack.shadow.mipmaps.clone();
            mipmaps.extend(program.sampling.mipmaps.iter().cloned());
            let mut linear = pack.shadow.linear.clone();
            linear.insert("noisetex".into());
            linear.insert("lightmap".into());
            linear.extend(pack.repeat.iter().cloned());
            linear.extend(program.sampling.linear.iter().cloned());
            // The rain and snow sheets scroll, so their UVs run past 1.
            let mut repeat = pack.repeat.clone();
            if name == WEATHER {
                repeat.insert("atlas".into());
            }
            let gpu = prism_link::link(
                device,
                &program.info,
                &program.vertex,
                &program.fragment,
                LinkOptions {
                    formats: &formats,
                    textures: &textures,
                    vertex: attrs.as_ref().map(|attributes| wgpu::VertexBufferLayout {
                        array_stride: size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes,
                    }),
                    // What shows of a name through walls has no depth test.
                    depth: ((geometry || lines) && name != LABELS_GHOST).then_some(DEPTH),
                    // Rain and snow test depth without writing it, and so do
                    // the outline (drawSelectionBox: glDepthMask(false)) and a
                    // sneaking player's name background.
                    // TileEntitySignRenderer draws the text with
                    // glDepthMask(false) too.
                    // RenderLightningBolt leaves the depth mask on, so water
                    // behind a bolt does not draw over it.
                    depth_write: !matches!(name, WEATHER | LABELS_BACK | SIGN_TEXT) && !lines,
                    blend: state.blend,
                    blend_overrides: &program.drawing.blend,
                    cull: state.cull,
                    front_face: PACK_FRONT_FACE,
                    color_writes: wgpu::ColorWrites::ALL,
                    uniform_data: None,
                    mipmaps: &mipmaps,
                    linear: &linear,
                    repeat: &repeat,
                },
            )?;
            if name == "gbuffers_water" {
                // EntityRenderer.renderWorld under Fancy graphics: the
                // translucent pass draws once with glColorMask(false) to prime
                // depth, so only the nearest translucent face blends.
                let gpu = prism_link::link(
                    device,
                    &program.info,
                    &program.vertex,
                    &program.fragment,
                    LinkOptions {
                        formats: &formats,
                        textures: &textures,
                        vertex: attrs.as_ref().map(|attributes| wgpu::VertexBufferLayout {
                            array_stride: size_of::<Vertex>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes,
                        }),
                        depth: Some(DEPTH),
                        depth_write: true,
                        blend: None,
                        blend_overrides: &[],
                        cull: state.cull,
                        front_face: PACK_FRONT_FACE,
                        color_writes: wgpu::ColorWrites::empty(),
                        uniform_data: None,
                        mipmaps: &mipmaps,
                        linear: &linear,
                        repeat: &Default::default(),
                    },
                )?;
                water_depth = Some(Pass {
                    name: name.into(),
                    gpu,
                    uniforms: uniforms.clone(),
                    colors: Vec::new(),
                    vertices: None,
                    viewport: None,
                    before: Vec::new(),
                    snapshots: Vec::new(),
                });
            }
            if matches!(name, "shadow" | "gbuffers_terrain") {
                let sheets = Some(EntityProgram {
                    pass: passes.len(),
                    textures: textures.clone(),
                    mipmaps: mipmaps.clone(),
                    linear: linear.clone(),
                    sheets: Default::default(),
                    overlay_offset: None,
                    id_offset: None,
                    entity_ids: BTreeMap::new(),
                    overlays: Vec::new(),
                    overlays_used: 0,
                });
                if name == "shadow" {
                    shadow_sheets = sheets;
                } else {
                    terrain_sheets = sheets;
                }
            }
            if name == "shadow" && (pack.shadow.draw_entities || pack.shadow.draw_player) {
                // Entity skins live in several texture arrays, so the pack's
                // single `tex` sampler cannot follow them. Bind opaque white:
                // every lit entity vertex casts, whatever its texel alpha.
                let mut opaque = textures.clone();
                opaque.insert("atlas".into(), textures[WHITE].clone());
                let gpu = prism_link::link(
                    device,
                    &program.info,
                    &program.vertex,
                    &program.fragment,
                    LinkOptions {
                        formats: &formats,
                        textures: &opaque,
                        vertex: attrs.as_ref().map(|attributes| wgpu::VertexBufferLayout {
                            array_stride: size_of::<Vertex>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes,
                        }),
                        depth: Some(DEPTH),
                        depth_write: true,
                        blend: None,
                        blend_overrides: &program.drawing.blend,
                        cull: None,
                        front_face: PACK_FRONT_FACE,
                        color_writes: wgpu::ColorWrites::ALL,
                        uniform_data: None,
                        mipmaps: &mipmaps,
                        linear: &linear,
                        repeat: &Default::default(),
                    },
                )?;
                entity_shadow_sheets = Some(EntityProgram {
                    pass: passes.len(),
                    textures: opaque,
                    mipmaps: mipmaps.clone(),
                    linear: linear.clone(),
                    sheets: Default::default(),
                    overlay_offset: None,
                    id_offset: None,
                    entity_ids: BTreeMap::new(),
                    overlays: Vec::new(),
                    overlays_used: 0,
                });
                entity_shadow = Some(Pass {
                    name: SHADOW_ENTITIES.into(),
                    gpu,
                    uniforms: uniforms.clone(),
                    colors: Vec::new(),
                    vertices: None,
                    viewport: None,
                    before: Vec::new(),
                    snapshots: Vec::new(),
                });
            }
            let mut before = Vec::new();
            for buffer in &program.sampling.mipmaps {
                if generated.insert(buffer)
                    && let Some(image) = textures.get(buffer)
                {
                    before.extend(transfers.mips(image, false));
                }
            }
            let target_formats: Vec<_> = outputs
                .iter()
                .filter_map(|&output| formats.get(output).copied())
                .collect();
            let colors = outputs
                .into_iter()
                .filter(|&n| n != SURFACE)
                .map(|n| ColorTarget {
                    view: mip_view(&textures[n], 0),
                    load: pack.loaded_outputs.contains_key(n),
                    clear: Clear::of(n, &pack.clear_colors),
                })
                .collect();
            let viewport = program.drawing.viewport.and_then(|part| {
                let index = color_index(program.info["writes"][0].as_str()?)?;
                Some(viewport_pixels(part, buffer_size(&pack, index, size)))
            });
            let vertices = if geometry {
                None
            } else if name == SKY {
                Some(packed_vertices(device, program, &sky_plane([1.; 4]))?)
            } else if name == SUNRISE {
                // Sixteen fan triangles, each at most a quad once cut.
                Some(packed_vertices(
                    device,
                    program,
                    &[FULLSCREEN[0]; SUNRISE_VERTICES],
                )?)
            } else if name == STARS {
                Some(packed_vertices(
                    device,
                    program,
                    &vec![FULLSCREEN[0]; star_triangles.len().max(3)],
                )?)
            } else if lines {
                Some(packed_vertices(
                    device,
                    program,
                    &[FULLSCREEN[0]; LINE_SEGMENTS * 6],
                )?)
            } else if name == CELESTIAL {
                // Room for both quads after the horizon cuts them.
                Some(packed_vertices(
                    device,
                    program,
                    &[FULLSCREEN[0]; Celestial::VERTICES],
                )?)
            } else {
                Some(packed_vertices(device, program, &FULLSCREEN)?)
            };
            if name == STARS {
                star_saturate = Some(saturate_pipeline(device, &target_formats));
            }
            if name == CELESTIAL {
                let layer = |file: &str| -> Result<Vec<wgpu::BindGroup>> {
                    let layer = crate::assets::UI_FILES
                        .iter()
                        .position(|name| *name == file)
                        .with_context(|| format!("No {file} layer"))?;
                    let view = sheet_view(renderer, Sheet::Ui(layer as u32))
                        .with_context(|| format!("No {file} texture"))?;
                    prism_link::rebind(
                        device,
                        &program.info,
                        &gpu,
                        &BindOptions {
                            textures: &textures,
                            mipmaps: &mipmaps,
                            linear: &linear,
                            repeat: &repeat,
                        },
                        "atlas",
                        &view,
                        None,
                    )
                };
                celestial = Some(Celestial {
                    sun: layer("terrain/sun.png")?,
                    moon: layer("terrain/moon.png")?,
                    counts: [0; 2],
                    saturate: saturate_pipeline(device, &target_formats),
                });
            }
            if name == WEATHER {
                let sheet = |file: &str| -> Result<Vec<wgpu::BindGroup>> {
                    let layer = crate::assets::UI_FILES
                        .iter()
                        .position(|name| *name == file)
                        .with_context(|| format!("No {file} layer"))?;
                    let view = sheet_view(renderer, Sheet::Ui(layer as u32))
                        .with_context(|| format!("No {file} texture"))?;
                    prism_link::rebind(
                        device,
                        &program.info,
                        &gpu,
                        &BindOptions {
                            textures: &textures,
                            mipmaps: &mipmaps,
                            linear: &linear,
                            repeat: &repeat,
                        },
                        "atlas",
                        &view,
                        None,
                    )
                };
                weather = Some([
                    sheet("environment/rain.png")?,
                    sheet("environment/snow.png")?,
                ]);
            }
            if name == SIGN_TEXT {
                sign_text = Some(SignText {
                    pass: passes.len(),
                    textures: textures.clone(),
                    mipmaps: mipmaps.clone(),
                    linear: linear.clone(),
                    matrix: uniforms
                        .iter()
                        .find(|(uniform, _)| uniform == "modelViewMatrix")
                        .map(|(_, start)| *start),
                    slots: Vec::new(),
                });
            }
            if matches!(name, LABELS_GHOST | LABELS_BACK | LABELS | LIGHTNING) {
                // Glyphs read the font sheet. A background has no texture:
                // the program is bound to opaque white for it.
                let font = crate::assets::UI_FILES
                    .iter()
                    .position(|file| *file == "font/default.png")
                    .context("No font layer")?;
                let font = sheet_view(renderer, Sheet::Ui(font as u32)).context("No font")?;
                let white = mip_view(&textures[WHITE], 0);
                let bind = |view: &wgpu::TextureView| {
                    prism_link::rebind(
                        device,
                        &program.info,
                        &gpu,
                        &BindOptions {
                            textures: &textures,
                            mipmaps: &mipmaps,
                            linear: &linear,
                            repeat: &repeat,
                        },
                        "atlas",
                        view,
                        None,
                    )
                };
                if name == LIGHTNING {
                    lightning_groups = Some(bind(&white)?);
                } else {
                    label_groups.insert(name.to_owned(), [bind(&white)?, bind(&font)?]);
                }
            }
            if matches!(name, ENTITIES | SPIDER_EYES | HAND | PARTICLES) {
                let program = Some(EntityProgram {
                    pass: passes.len(),
                    textures: textures.clone(),
                    mipmaps,
                    linear,
                    sheets: Default::default(),
                    // Only the entity hook's draws carry an overlay.
                    overlay_offset: (name == ENTITIES)
                        .then(|| {
                            uniforms
                                .iter()
                                .find(|(uniform, _)| uniform == "entityColor")
                                .map(|(_, start)| *start)
                        })
                        .flatten(),
                    id_offset: (name == ENTITIES)
                        .then(|| {
                            uniforms
                                .iter()
                                .find(|(uniform, _)| uniform == "entityId")
                                .map(|(_, start)| *start)
                        })
                        .flatten(),
                    entity_ids: pack.entity_ids.clone(),
                    overlays: Vec::new(),
                    overlays_used: 0,
                });
                match name {
                    HAND => hand_program = program,
                    SPIDER_EYES => eyes_program = program,
                    PARTICLES => particle_program = program,
                    _ => entity_program = program,
                }
            }
            passes.push(Pass {
                name: name.into(),
                gpu,
                uniforms,
                colors,
                vertices,
                viewport,
                before,
                snapshots,
            });
        }
        let terrain = pack
            .programs
            .iter()
            .find(|program| program.info["name"] == "gbuffers_terrain")
            .context("Missing terrain program")?;
        let entity_gbuffer = EntityGbuffer::new(renderer, terrain, &formats)?;
        let water = passes.iter().any(|pass| pass.name == "gbuffers_water");
        let opaque_end = passes
            .iter()
            .rposition(|pass| {
                matches!(
                    pass.name.as_str(),
                    "gbuffers_terrain" | ENTITIES | SPIDER_EYES | LABELS | PARTICLES | HAND
                )
            })
            .context("Missing terrain pass")?;
        let history = pack
            .history
            .iter()
            .filter_map(|(last, next)| {
                Some((textures.get(last)?.clone(), textures.get(next)?.clone()))
            })
            .collect();
        let lightmap = textures["lightmap"].clone();
        let mut pipeline = Self {
            pack,
            dimension,
            passes,
            shadow_depth: mip_view(shadow_depth, 0),
            terrain_depth: mip_view(&terrain_depth, 0),
            opaque_shadow_copy,
            opaque_shadow_depth_copy,
            all_shadow_copy,
            history,
            fog_clears,
            lightmap,
            lightmap_light: None,
            entity_shadow,
            water_depth,
            entity_program,
            hand_program,
            label_groups,
            lightning_groups,
            sign_text,
            eyes_program,
            particle_program,
            sunrise_count: 0,
            star_count: 0,
            line_count: 0,
            line_view: None,
            sign_view: None,
            star_triangles,
            star_saturate,
            weather,
            opaque_end,
            celestial,
            entity_shadow_sheets,
            terrain_sheets,
            shadow_sheets,
            sheet_error_reported: false,
            entity_uniform: Vec::new(),
            shadow_mips,
            shadow_water_indices: BTreeMap::new(),
            shadow_planes: Vec::new(),
            opaque_copy,
            scene_copy,
            native_depth: NativeDepth::new(device, &textures[OPAQUE_DEPTH], &textures[SCENE_DEPTH]),
            entity_gbuffer,
            water,
            previous: None,
            camera_shift: DVec3::ZERO,
            started: Instant::now(),
            frames: 0,
            unsupplied,
            custom: None,
            custom_slots,
            custom_values: BTreeMap::new(),
            custom_error_reported: false,
            #[cfg(test)]
            debug_sunlight: textures.get("color5_composite1").cloned(),
            #[cfg(test)]
            debug_camera_depths: [
                textures[OPAQUE_DEPTH].clone(),
                textures[SCENE_DEPTH].clone(),
            ],
            #[cfg(test)]
            debug_shadow_depths: [textures[SHADOW_RAW].clone(), shadow_depth.clone()],
            #[cfg(test)]
            debug_attachments: textures.clone(),
            #[cfg(test)]
            debug_attachment_bytes: budget,
            #[cfg(test)]
            debug_pass_limit: None,
            #[cfg(test)]
            pass_timer: None,
        };
        for (&key, entry) in &renderer.water.entries {
            pipeline.update_shadow_water(device, key, Some(&entry.source.mesh.indices));
        }
        Ok(pipeline)
    }

    pub fn clear_world(&mut self) {
        self.reset_history();
        self.shadow_water_indices.clear();
    }

    pub fn update_shadow_water(
        &mut self,
        device: &wgpu::Device,
        key: Option<crate::render_scene::SectionPos>,
        data: Option<&[u32]>,
    ) {
        match data {
            Some(indices) if self.pack.shadow.draw_translucent && !indices.is_empty() => {
                self.shadow_water_indices.insert(
                    key,
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("Prism translucent shadow indices"),
                        contents: bytemuck::cast_slice(indices),
                        usage: wgpu::BufferUsages::INDEX,
                    }),
                );
            }
            _ => {
                self.shadow_water_indices.remove(&key);
            }
        }
    }

    pub fn reset_history(&mut self) {
        self.previous = None;
        self.camera_shift = DVec3::ZERO;
    }

    pub fn update(&mut self, renderer: &Renderer, camera: &Camera) {
        if let Err(error) = self.bind_block_sheets(renderer)
            && !self.sheet_error_reported
        {
            // The sheet's triangles are left out of the pack's passes.
            eprintln!("Shader pack sign texture: {error:#}");
            self.sheet_error_reported = true;
        }
        let light = (renderer.sky_subtracted, crate::lighting::display_gamma());
        if self.lightmap_light != Some(light) {
            self.lightmap_light = Some(light);
            renderer.queue.write_texture(
                self.lightmap.as_image_copy(),
                &lightmap_image(light.0, self.dimension),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(64),
                    rows_per_image: None,
                },
                self.lightmap.size(),
            );
        }
        let (width, height) = (renderer.size.0 as f32, renderer.size.1 as f32);
        let far = renderer.render_distance.max(16.);
        self.native_depth.update(&renderer.queue, far);
        let (view, projection) = camera.prism_matrices(width / height, WORLD_NEAR, far);
        if let Some(entities) = &self.entity_gbuffer {
            entities.update(&renderer.queue, view, projection);
        }
        let current = Transforms {
            view,
            projection,
            position: camera.precise_position(),
        };
        self.camera_shift = DVec3::new(
            camera_shift(self.camera_shift.x, current.position.x),
            0.,
            camera_shift(self.camera_shift.z, current.position.z),
        );
        let previous = self.previous.filter(|history| {
            history
                .transforms
                .position
                .distance_squared(current.position)
                < 64. * 64.
        });
        let environment = renderer.prism_environment;
        let now = Instant::now();
        // Missing chunks carry no light data. Hold the last sample through
        // streaming gaps and begin a fresh Overworld view with open-sky light.
        let eye_light = environment
            .eye_light
            .or(previous.map(|history| history.eye_light))
            .unwrap_or([0, if self.dimension == -1 { 0 } else { 15 }]);
        let eye_target = eye_light.map(|level| f32::from(level) * 16.);
        let (smoothed_eye_light, wetness) =
            previous.map_or((eye_target, environment.rain), |history| {
                let elapsed = now.duration_since(history.at).as_secs_f32();
                let decay = &self.pack.smoothing;
                let eye = std::array::from_fn(|index| {
                    smooth(
                        history.smoothed_eye_light[index],
                        eye_target[index],
                        decay.eye,
                        elapsed,
                    )
                });
                let half_life = if environment.rain > history.wetness {
                    decay.wet
                } else {
                    decay.dry
                };
                (
                    eye,
                    smooth(history.wetness, environment.rain, half_life, elapsed),
                )
            });
        let angle = crate::lighting::celestial_angle(environment.time, self.dimension);
        let sun_angle = (angle + 0.25).fract();
        let tilt = Mat3::from_rotation_z(self.pack.shadow.sun_rotation.to_radians());
        let sun = tilt * Mat3::from_rotation_x(angle * std::f32::consts::TAU) * Vec3::Y;
        self.shadow_planes = if self.pack.shadow.plane_culling {
            shadow_planes(projection * view, if sun_angle < 0.5 { sun } else { -sun })
        } else {
            Vec::new()
        };
        let distance = self.pack.shadow.distance;
        let interval = self.pack.shadow.interval;
        // The loaders' depth range: Iris's ShadowMatrices keeps the eye at the
        // camera with NEAR = -100.05 and FAR = 156, the same span as the older
        // 100 block pull-back with planes at 0.05 and 256. Packs tune their
        // constant depth biases for this 256 block span.
        let shadow_view =
            Mat4::from_mat3(shadow_rotation(sun_angle, self.pack.shadow.sun_rotation))
                * Mat4::from_translation(shadow_snap(camera.precise_position(), interval));
        let shadow_projection = match self.pack.shadow.fov {
            Some(fov) => shadow_perspective(fov),
            None => Mat4::orthographic_rh_gl(
                -distance,
                distance,
                -distance,
                distance,
                SHADOW_NEAR,
                SHADOW_FAR,
            ),
        };
        let mut frame = Frame {
            custom: BTreeMap::new(),
            current,
            previous: previous.map_or(current, |history| history.transforms),
            shift: self.camera_shift,
            shadow_view,
            shadow_projection,
            sun,
            angle: sun_angle,
            time: environment.time.rem_euclid(24000) as i32,
            elapsed: self.started.elapsed().as_secs_f32() % 3600.,
            counter: (self.frames % 720720) as i32,
            delta: previous.map_or(0., |history| now.duration_since(history.at).as_secs_f32()),
            day: environment.time.div_euclid(24000) as i32,
            rain: environment.rain,
            wetness,
            sky: Vec4::from_array(renderer.sky_color).truncate(),
            fog: Vec4::from_array(renderer.fog_color),
            // Iris's HandRenderer scales the projected Z by 0.125 so the hand
            // stays in front of nearby blocks (OptiFine's MC_HAND_DEPTH).
            hand_projection: Mat4::from_scale(Vec3::new(1., 1., HAND_DEPTH))
                * Mat4::perspective_rh_gl(
                    camera.hand_fov_degrees().to_radians(),
                    width / height,
                    WORLD_NEAR,
                    far,
                ),
            entity_offset: renderer
                .entity_origin
                .map_or(-camera.precise_position(), |origin| {
                    origin - camera.precise_position()
                })
                .as_vec3(),
            eye_light: eye_target.map(|value| value as i32),
            smoothed_eye_light: smoothed_eye_light.map(|value| value.round() as i32),
            eye_fluid: i32::from(environment.eye_fluid),
            held_light: i32::from(environment.held_light),
            held_item: self
                .pack
                .item_ids
                .get(&environment.held_item)
                .copied()
                .unwrap_or_default(),
            sign_id: self.pack.sign_id,
            hud_hidden: environment.hud_hidden,
            lightning: environment
                .lightning
                .map(|bolt| (bolt - camera.precise_position()).as_vec3()),
            width,
            height,
            far,
            atlas_size: [
                renderer.atlas_texture.width() as i32,
                renderer.atlas_texture.height() as i32,
            ],
        };
        if let Some((_, command)) = &self.pack.custom_uniforms {
            let report = |error: anyhow::Error, reported: &mut bool| {
                if !*reported {
                    eprintln!("Shader pack custom uniforms: {error:#}");
                    *reported = true;
                }
            };
            if self.custom.is_none() && !self.custom_error_reported {
                match super::prism_uniforms::Server::start(command) {
                    Ok(server) => self.custom = Some(server),
                    Err(error) => report(error, &mut self.custom_error_reported),
                }
            }
            if let Some(server) = &mut self.custom {
                match server.frame(frame.delta, &frame.inputs()) {
                    Ok(values) => {
                        self.custom_values = values
                            .into_iter()
                            .filter_map(|(name, mut bytes)| {
                                bytes.truncate(*self.custom_slots.get(&name)?);
                                Some((name, bytes))
                            })
                            .collect();
                    }
                    // The last good values stay.
                    Err(error) => report(error, &mut self.custom_error_reported),
                }
            }
            frame.custom = self.custom_values.clone();
        }
        for pass in self.entity_shadow.iter().chain(&self.water_depth) {
            frame.write(pass, &renderer.queue);
        }
        // The sun and moon turn with the shadow light: the celestial angle
        // about X, then the pack's sunPathRotation.
        let celestial_vertices = self.celestial.as_mut().map(|celestial| {
            let visible = self.dimension != -1 && renderer.atmosphere.visible > 0.;
            let turn = tilt * Mat3::from_rotation_x(angle * std::f32::consts::TAU);
            let (vertices, counts) = if visible {
                celestial_quads(turn, far, renderer.atmosphere.visible)
            } else {
                Default::default()
            };
            celestial.counts = counts;
            vertices
        });
        // The sunrise fan keeps its compass direction; the stars turn with the
        // sun and moon. Both stop at the horizon and are absent in the Nether.
        let sky_drawn = self.dimension != -1;
        let sunrise_vertices = if sky_drawn {
            sunrise_fan(angle, far)
        } else {
            Vec::new()
        };
        let brightness = renderer.atmosphere.brightness;
        let star_vertices = if sky_drawn && brightness > 0. {
            let turn = tilt * Mat3::from_rotation_x(angle * std::f32::consts::TAU);
            star_field(&self.star_triangles, turn, far, brightness)
        } else {
            Vec::new()
        };
        self.sunrise_count = sunrise_vertices.len() as u32;
        self.star_count = star_vertices.len() as u32;
        self.line_view = Some((current.position, projection * view, height));
        self.write_lines(renderer);
        let mut entity_uniform = None;
        let mut sign_uniform = None;
        for (pass, program) in self.passes.iter().zip(&self.pack.programs) {
            let written = frame.write(pass, &renderer.queue);
            if pass.name == SIGN_TEXT {
                sign_uniform = Some(written.clone());
            }
            if pass.name == ENTITIES {
                entity_uniform = Some(written);
            }
            let own = match pass.name.as_str() {
                SUNRISE => Some(&sunrise_vertices),
                STARS => Some(&star_vertices),
                _ => None,
            };
            if let Some(vertices) = own
                && !vertices.is_empty()
                && let Some((buffer, _)) = &pass.vertices
                && let Ok(data) = packed_vertex_data(program, vertices)
            {
                renderer
                    .queue
                    .write_buffer(buffer, 0, bytemuck::cast_slice(&data));
            }
            if pass.name == CELESTIAL
                && let Some((buffer, _)) = &pass.vertices
                && let Some(vertices) = &celestial_vertices
                && !vertices.is_empty()
                && let Ok(data) = packed_vertex_data(program, vertices)
            {
                renderer
                    .queue
                    .write_buffer(buffer, 0, bytemuck::cast_slice(&data));
            }
            if pass.name == SKY
                && let Some((vertices, _)) = &pass.vertices
                && let Ok(data) = packed_vertex_data(program, &sky_plane(renderer.sky_color))
            {
                renderer
                    .queue
                    .write_buffer(vertices, 0, bytemuck::cast_slice(&data));
            }
        }
        if let Some(written) = entity_uniform {
            self.entity_uniform = written;
            self.write_entity_overlays(&renderer.queue);
        }
        if let Some(written) = sign_uniform {
            self.sign_view = Some((written, view, current.position));
            self.refresh_sign_text(renderer);
        }
        self.frames = self.frames.wrapping_add(1);
        self.previous = Some(History {
            transforms: current,
            at: now,
            eye_light,
            smoothed_eye_light,
            wetness,
        });
    }

    /// Fills each overlay's uniform block: the entity pass's own, with the
    /// overlay as `entityColor`.
    fn write_entity_overlays(&self, queue: &wgpu::Queue) {
        let Some(program) = &self.entity_program else {
            return;
        };
        let fits = |offset: Option<usize>, bytes: usize| {
            offset.filter(|offset| self.entity_uniform.len() >= offset + bytes)
        };
        let mut bytes = self.entity_uniform.clone();
        for slot in &program.overlays[..program.overlays_used] {
            if let Some(offset) = fits(program.overlay_offset, 16) {
                let color = slot.color.map(|channel| f32::from(channel) / 255.);
                bytes[offset..offset + 16].copy_from_slice(bytemuck::cast_slice(&color));
            }
            if let Some(offset) = fits(program.id_offset, 4) {
                bytes[offset..offset + 4].copy_from_slice(&slot.entity.to_ne_bytes());
            }
            queue.write_buffer(&slot.uniform, 0, &bytes);
        }
    }

    /// What the entity mesh's sort does with hurt and flashing triangles.
    pub(super) fn entity_overlays(&self) -> Overlays {
        match &self.entity_program {
            Some(program) if program.overlay_offset.is_some() => Overlays::Grouped(ENTITY_OVERLAYS),
            // The pack's program never reads `entityColor`, or only the
            // shadow program draws the sorted mesh.
            _ => Overlays::Dropped,
        }
    }

    /// Gives each overlay in `draws` a uniform block and bind groups for the
    /// sheets drawn with it.
    pub(super) fn bind_entity_overlays(
        &mut self,
        renderer: &Renderer,
        draws: &[Draw],
    ) -> Result<()> {
        let Some(program) = &mut self.entity_program else {
            return Ok(());
        };
        program.overlays_used = 0;
        let linked = &self.passes[program.pass].gpu;
        let (true, Some(base)) = (
            program.overlay_offset.is_some() || program.id_offset.is_some(),
            &linked.uniform,
        ) else {
            return Ok(());
        };
        for (sheet, overlay, _) in draws {
            let entity = program.entity_id(*sheet);
            if *overlay == [0; 4] && entity == 0 {
                continue;
            }
            let used = program.overlays_used;
            let slot = match program.overlays[..used]
                .iter()
                .position(|slot| slot.color == *overlay && slot.entity == entity)
            {
                Some(slot) => slot,
                None => {
                    if used == program.overlays.len() {
                        program.overlays.push(OverlaySlot {
                            color: *overlay,
                            entity,
                            uniform: renderer.device.create_buffer(&wgpu::BufferDescriptor {
                                label: Some("Prism entity overlay"),
                                size: base.size(),
                                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                                mapped_at_creation: false,
                            }),
                            sheets: Default::default(),
                        });
                    }
                    program.overlays[used].color = *overlay;
                    program.overlays[used].entity = entity;
                    program.overlays_used += 1;
                    used
                }
            };
            if program.overlays[slot].sheets.contains_key(sheet) {
                continue;
            }
            let view = sheet_view(renderer, *sheet)
                .with_context(|| format!("No texture for entity sheet {sheet:?}"))?;
            let groups = prism_link::rebind(
                &renderer.device,
                &self.pack.programs[program.pass].info,
                linked,
                &BindOptions {
                    textures: &program.textures,
                    mipmaps: &program.mipmaps,
                    linear: &program.linear,
                    repeat: &Default::default(),
                },
                "atlas",
                &view,
                Some(&program.overlays[slot].uniform),
            )?;
            program.overlays[slot].sheets.insert(*sheet, groups);
        }
        self.write_entity_overlays(&renderer.queue);
        Ok(())
    }

    /// Vertices the sunrise and star passes draw this frame.
    #[cfg(test)]
    pub(crate) fn sky_counts(&self) -> (u32, u32) {
        (self.sunrise_count, self.star_count)
    }

    /// How many images the terrain and the shadow program are bound to in
    /// place of the atlas.
    #[cfg(test)]
    pub(crate) fn debug_block_sheets(&self) -> [usize; 2] {
        [&self.terrain_sheets, &self.shadow_sheets]
            .map(|program| program.as_ref().map_or(0, |program| program.sheets.len()))
    }

    #[cfg(test)]
    /// Starts timing passes with GPU timestamps. False where the adapter
    /// cannot write them between passes.
    #[cfg(test)]
    pub(crate) fn time_passes(&mut self, device: &wgpu::Device) -> bool {
        let needed =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        if !device.features().contains(needed) {
            return false;
        }
        let count = self.passes.len() as u32 + 1;
        let buffer = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: u64::from(count) * 8,
                usage,
                mapped_at_creation: false,
            })
        };
        self.pass_timer = Some(PassTimer {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("Prism pass times"),
                ty: wgpu::QueryType::Timestamp,
                count,
            }),
            resolved: buffer(
                "Prism pass times",
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            ),
            read: buffer(
                "Prism pass times read",
                wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            ),
        });
        true
    }

    /// Each pass's GPU time in the last encoded frame, in milliseconds, once
    /// that frame has been submitted.
    #[cfg(test)]
    pub(crate) fn pass_times(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<(String, f64)>> {
        let timer = self.pass_timer.as_ref().context("Passes are not timed")?;
        let slice = timer.read.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device.poll(wgpu::PollType::wait_indefinitely())?;
        receiver.recv()??;
        let stamps: Vec<u64> = bytemuck::pod_collect_to_vec(&slice.get_mapped_range()?);
        timer.read.unmap();
        let period = f64::from(queue.get_timestamp_period());
        Ok(self
            .passes
            .iter()
            .zip(stamps.windows(2))
            .map(|(pass, stamps)| {
                (
                    pass.name.clone(),
                    stamps[1].saturating_sub(stamps[0]) as f64 * period / 1e6,
                )
            })
            .collect())
    }

    #[cfg(test)]
    pub(crate) fn pass_names(&self) -> Vec<&str> {
        self.passes.iter().map(|pass| pass.name.as_str()).collect()
    }

    pub(super) fn composes_entities(&self) -> bool {
        self.entity_gbuffer.is_some()
    }

    /// The pack has a program on the entity hook.
    pub(super) fn runs_entity_program(&self) -> bool {
        self.entity_program.is_some()
    }

    /// The pack has a program on the spider-eyes hook.
    pub(super) fn runs_eyes_program(&self) -> bool {
        self.eyes_program.is_some()
    }

    /// The pack has a program on the line hook, which draws the block
    /// outline and the fishing line.
    pub(super) fn runs_line_program(&self) -> bool {
        self.passes
            .iter()
            .any(|pass| matches!(pass.name.as_str(), LINES | LINES_EARLY))
    }

    /// Rebuilds the line passes' vertices from the renderer's segments, around
    /// the last camera. Runs on each camera update and each new set of lines.
    pub(super) fn write_lines(&mut self, renderer: &Renderer) {
        self.line_count = 0;
        let Some((eye, clip, height)) = self.line_view else {
            return;
        };
        let mut vertices = None;
        for (pass, program) in self.passes.iter().zip(&self.pack.programs) {
            if !matches!(pass.name.as_str(), LINES | LINES_EARLY) {
                continue;
            }
            let vertices = vertices
                .get_or_insert_with(|| line_quads(&renderer.prism_lines, eye, clip, height));
            if !vertices.is_empty()
                && let Some((buffer, _)) = &pass.vertices
                && let Ok(data) = packed_vertex_data(program, vertices)
            {
                renderer
                    .queue
                    .write_buffer(buffer, 0, bytemuck::cast_slice(&data));
                self.line_count = vertices.len() as u32;
            }
        }
    }

    /// Places the visible sign text for the last camera. Runs on each camera
    /// update and whenever the set of visible sign chunks is rebuilt.
    pub(super) fn refresh_sign_text(&mut self, renderer: &Renderer) {
        let Some((bytes, view, eye)) = self.sign_view.clone() else {
            return;
        };
        if let Err(error) = self.write_sign_text(renderer, bytes, view, eye)
            && !self.sheet_error_reported
        {
            eprintln!("Shader pack sign text: {error:#}");
            self.sheet_error_reported = true;
        }
    }

    /// Gives each visible chunk of sign text a copy of the pass's uniform
    /// block whose model-view matrix starts at that chunk's origin.
    fn write_sign_text(
        &mut self,
        renderer: &Renderer,
        mut bytes: Vec<u8>,
        view: Mat4,
        eye: DVec3,
    ) -> Result<()> {
        let Some(sign_text) = &mut self.sign_text else {
            return Ok(());
        };
        let linked = &self.passes[sign_text.pass].gpu;
        let (Some(matrix), Some(base)) = (sign_text.matrix, &linked.uniform) else {
            return Ok(());
        };
        ensure!(bytes.len() >= matrix + 64, "Sign text uniform block");
        for (index, key) in renderer.visible_sign_text.iter().enumerate() {
            if index == sign_text.slots.len() {
                let uniform = renderer.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Prism sign text origin"),
                    size: base.size(),
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let font = crate::assets::UI_FILES
                    .iter()
                    .position(|file| *file == "font/default.png")
                    .context("No font layer")?;
                let font = sheet_view(renderer, Sheet::Ui(font as u32)).context("No font")?;
                let groups = prism_link::rebind(
                    &renderer.device,
                    &self.pack.programs[sign_text.pass].info,
                    linked,
                    &BindOptions {
                        textures: &sign_text.textures,
                        mipmaps: &sign_text.mipmaps,
                        linear: &sign_text.linear,
                        repeat: &Default::default(),
                    },
                    "atlas",
                    &font,
                    Some(&uniform),
                )?;
                sign_text.slots.push((uniform, groups));
            }
            let origin = (renderer.sign_text[key].origin - eye).as_vec3();
            let model = view * Mat4::from_translation(origin);
            bytes[matrix..matrix + 64]
                .copy_from_slice(bytemuck::cast_slice(&model.to_cols_array()));
            renderer
                .queue
                .write_buffer(&sign_text.slots[index].0, 0, &bytes);
        }
        Ok(())
    }

    /// The pack's block-entity program draws sign text.
    pub(super) fn runs_sign_program(&self) -> bool {
        self.sign_text
            .as_ref()
            .is_some_and(|sign_text| sign_text.matrix.is_some())
    }

    /// The pack has a program for lightning bolts.
    pub(super) fn runs_lightning_program(&self) -> bool {
        self.lightning_groups.is_some()
    }

    /// The pack's entity program draws name tags.
    pub(super) fn runs_label_program(&self) -> bool {
        self.label_groups.len() == 3
    }

    /// The pack has a program on the hand hook.
    pub(super) fn runs_hand_program(&self) -> bool {
        self.hand_program.is_some()
    }

    /// The pack has a program for particles.
    pub(super) fn runs_particle_program(&self) -> bool {
        self.particle_program.is_some()
    }

    /// The pack has a program on the weather hook.
    pub(super) fn runs_weather_program(&self) -> bool {
        self.weather.is_some()
    }

    fn shadow_cull(&self) -> ShadowCull<'_> {
        ShadowCull {
            range: self.pack.shadow.terrain_range,
            keep: self.pack.shadow.keep_range,
            planes: &self.shadow_planes,
        }
    }

    /// The half-size of the box around the eye inside which entities cast.
    pub(super) fn entity_caster_range(&self) -> Option<f32> {
        self.pack.shadow.entity_range
    }

    /// A pack program draws entity meshes, so they need sorting by texture.
    pub(super) fn sorts_entities(&self) -> bool {
        self.entity_program.is_some() || self.entity_shadow_sheets.is_some()
    }

    /// Makes sure the entity and entity shadow programs have bind groups for
    /// each sheet.
    pub(super) fn bind_entity_sheets(
        &mut self,
        renderer: &Renderer,
        sheets: impl Iterator<Item = Sheet>,
    ) -> Result<()> {
        for sheet in sheets {
            let mut view = None;
            let camera_pass = self.entity_program.as_ref().map(|program| program.pass);
            let hand_pass = self.hand_program.as_ref().map(|program| program.pass);
            let eyes_pass = self.eyes_program.as_ref().map(|program| program.pass);
            let particle_pass = self.particle_program.as_ref().map(|program| program.pass);
            for (program, linked) in [
                (
                    &mut self.particle_program,
                    particle_pass.map(|pass| &self.passes[pass].gpu),
                ),
                (
                    &mut self.entity_program,
                    camera_pass.map(|pass| &self.passes[pass].gpu),
                ),
                (
                    &mut self.hand_program,
                    hand_pass.map(|pass| &self.passes[pass].gpu),
                ),
                (
                    &mut self.eyes_program,
                    eyes_pass.map(|pass| &self.passes[pass].gpu),
                ),
                (
                    &mut self.entity_shadow_sheets,
                    self.entity_shadow.as_ref().map(|pass| &pass.gpu),
                ),
            ] {
                let (Some(program), Some(linked)) = (program, linked) else {
                    continue;
                };
                if program.sheets.contains_key(&sheet) {
                    continue;
                }
                if view.is_none() {
                    view = Some(
                        sheet_view(renderer, sheet)
                            .with_context(|| format!("No texture for entity sheet {sheet:?}"))?,
                    );
                }
                let groups = prism_link::rebind(
                    &renderer.device,
                    &self.pack.programs[program.pass].info,
                    linked,
                    &BindOptions {
                        textures: &program.textures,
                        mipmaps: &program.mipmaps,
                        linear: &program.linear,
                        repeat: &Default::default(),
                    },
                    "atlas",
                    view.as_ref().expect("created above"),
                    None,
                )?;
                program.sheets.insert(sheet, groups);
            }
        }
        Ok(())
    }

    /// Makes sure the terrain and shadow programs have bind groups for each
    /// image that chunk geometry reads in place of the atlas.
    fn bind_block_sheets(&mut self, renderer: &Renderer) -> Result<()> {
        for &sheet in &renderer.prism_block_sheets {
            for program in [&mut self.terrain_sheets, &mut self.shadow_sheets] {
                let Some(program) = program else {
                    continue;
                };
                if program.sheets.contains_key(&sheet) {
                    continue;
                }
                let view = sheet_view(renderer, sheet)
                    .with_context(|| format!("No texture for block sheet {sheet:?}"))?;
                let groups = prism_link::rebind(
                    &renderer.device,
                    &self.pack.programs[program.pass].info,
                    &self.passes[program.pass].gpu,
                    &BindOptions {
                        textures: &program.textures,
                        mipmaps: &program.mipmaps,
                        linear: &program.linear,
                        repeat: &Default::default(),
                    },
                    "atlas",
                    &view,
                    None,
                )?;
                program.sheets.insert(sheet, groups);
            }
        }
        Ok(())
    }

    /// Fills Oxide's depth buffer from one of the pack's camera depths, for
    /// native draws over the pack's image.
    pub(super) fn restore_world_depth(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        depth: WorldDepth,
    ) {
        self.native_depth.encode(encoder, target, depth);
    }

    pub fn encode(
        &self,
        renderer: &Renderer,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) {
        #[cfg(test)]
        let passes = &self.passes[..self
            .debug_pass_limit
            .map_or(self.passes.len(), |limit| limit.min(self.passes.len()))];
        #[cfg(not(test))]
        let passes = &self.passes;
        for view in &self.fog_clears {
            clear_image(encoder, view, fog_color(renderer));
        }
        for (index, pass) in passes.iter().enumerate() {
            #[cfg(test)]
            if let Some(timer) = &self.pass_timer {
                encoder.write_timestamp(&timer.queries, index as u32);
            }
            for (source, copy) in &pass.snapshots {
                encoder.copy_texture_to_texture(
                    source.as_image_copy(),
                    copy.as_image_copy(),
                    copy.size(),
                );
            }
            match pass.name.as_str() {
                "shadow" => {
                    pass.encode(
                        encoder,
                        view,
                        Some(&self.shadow_depth),
                        renderer,
                        SceneDraw::Shadow {
                            terrain: self.pack.shadow.draw_terrain,
                            cull: self.shadow_cull(),
                            // Without their image bound, sign boards and
                            // posts are left out: `shadowBlockEntities=false`.
                            sheets: self
                                .shadow_sheets
                                .as_ref()
                                .filter(|_| self.pack.shadow.draw_block_entities)
                                .map(|program| &program.sheets),
                        },
                    );
                    let entity_casters =
                        self.pack.shadow.draw_entities && renderer.entities.count > 0;
                    if let Some(entities) = &self.entity_shadow
                        && (entity_casters || renderer.prism_shadow_only.count > 0)
                    {
                        let mut casters = pass.begin(
                            encoder,
                            view,
                            Some(&self.shadow_depth),
                            true,
                            fog_color(renderer),
                        );
                        casters.set_pipeline(&entities.gpu.pipeline);
                        let opaque = |casters: &mut wgpu::RenderPass<'_>| {
                            for (index, group) in entities.gpu.bindings.iter().enumerate() {
                                casters.set_bind_group(index as u32, group, &[]);
                            }
                        };
                        match (
                            &renderer.prism_entity_batches,
                            &renderer.prism_entity_indices,
                            &renderer.entities.vertices,
                            &self.entity_shadow_sheets,
                        ) {
                            // Sorted by texture: each group casts through its
                            // own image, so clear texels cast nothing.
                            _ if !entity_casters => {}
                            (Some(batches), Some(indices), Some(vertices), Some(program)) => {
                                casters.set_vertex_buffer(0, vertices.slice(..));
                                casters
                                    .set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                                // Each group lists the triangles within the
                                // pack's entity shadow distance first.
                                for ((sheet, _, range), near) in
                                    batches.draws.iter().zip(&batches.casters)
                                {
                                    let Some(groups) = program.sheets.get(sheet) else {
                                        continue;
                                    };
                                    for (index, group) in groups.iter().enumerate() {
                                        casters.set_bind_group(index as u32, group, &[]);
                                    }
                                    casters.draw_indexed(range.start..range.start + near, 0, 0..1);
                                }
                                // The rest has no single image: opaque white.
                                opaque(&mut casters);
                                let native = &batches.native;
                                casters.draw_indexed(
                                    native.start..native.start + batches.native_casters,
                                    0,
                                    0..1,
                                );
                            }
                            _ => {
                                opaque(&mut casters);
                                draw_dynamic(&mut casters, &renderer.entities);
                            }
                        }
                        opaque(&mut casters);
                        draw_dynamic(&mut casters, &renderer.prism_shadow_only);
                    }
                    self.opaque_shadow_copy.encode(encoder);
                    if let Some(copy) = &self.opaque_shadow_depth_copy {
                        copy.encode(encoder);
                    }
                    if let Some(vertices) = &renderer.water_mesh.vertices
                        && !self.shadow_water_indices.is_empty()
                    {
                        let mut water = pass.begin(
                            encoder,
                            view,
                            Some(&self.shadow_depth),
                            true,
                            fog_color(renderer),
                        );
                        for (key, indices) in &self.shadow_water_indices {
                            let Some(entry) = renderer.water.entries.get(key) else {
                                continue;
                            };
                            if entry.source.bounds.is_some_and(|bounds| {
                                !self.shadow_cull().visible(bounds, renderer.camera_position)
                            }) {
                                continue;
                            }
                            // The arena uses stable vertex offsets. Each source index
                            // buffer stays local, so the shadow draw needs no eye sorting.
                            let start = u64::from(entry.base) * size_of::<Vertex>() as u64;
                            water.set_vertex_buffer(0, vertices.slice(start..));
                            water.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                            water.draw_indexed(0..(indices.size() / 4) as u32, 0, 0..1);
                        }
                    }
                    if let Some(copy) = &self.all_shadow_copy {
                        copy.encode(encoder);
                    }
                    for transfer in &self.shadow_mips {
                        transfer.encode(encoder);
                    }
                }
                "gbuffers_terrain" => {
                    pass.encode(
                        encoder,
                        view,
                        Some(&self.terrain_depth),
                        renderer,
                        SceneDraw::Terrain {
                            entities: self
                                .entity_gbuffer
                                .as_ref()
                                .map(|writer| (writer, self.entity_program.is_some())),
                            sheets: self.terrain_sheets.as_ref().map(|program| &program.sheets),
                        },
                    );
                }
                WEATHER => {
                    let mut draw = pass.begin(
                        encoder,
                        view,
                        Some(&self.terrain_depth),
                        false,
                        fog_color(renderer),
                    );
                    if let (Some(sheets), Some(ranges), Some(vertices), Some(indices)) = (
                        &self.weather,
                        &renderer.prism_weather,
                        &renderer.rain_mesh.vertices,
                        &renderer.prism_weather_indices,
                    ) && renderer.rain_mesh.count > 0
                    {
                        draw.set_vertex_buffer(0, vertices.slice(..));
                        draw.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                        for (groups, range) in sheets.iter().zip(ranges) {
                            if range.is_empty() {
                                continue;
                            }
                            for (group_index, group) in groups.iter().enumerate() {
                                draw.set_bind_group(group_index as u32, group, &[]);
                            }
                            draw.draw_indexed(range.clone(), 0, 0..1);
                        }
                    }
                }
                SIGN_TEXT => {
                    let mut draw = pass.begin(
                        encoder,
                        view,
                        Some(&self.terrain_depth),
                        false,
                        fog_color(renderer),
                    );
                    if let Some(sign_text) = &self.sign_text {
                        for (key, (_, groups)) in
                            renderer.visible_sign_text.iter().zip(&sign_text.slots)
                        {
                            for (group_index, group) in groups.iter().enumerate() {
                                draw.set_bind_group(group_index as u32, group, &[]);
                            }
                            draw_dynamic(&mut draw, &renderer.sign_text[key].mesh);
                        }
                    }
                }
                LIGHTNING => {
                    let mut draw = pass.begin(
                        encoder,
                        view,
                        Some(&self.terrain_depth),
                        false,
                        fog_color(renderer),
                    );
                    if let (Some(groups), true) = (
                        &self.lightning_groups,
                        renderer.prism_lightning_mesh.count > 0,
                    ) {
                        for (group_index, group) in groups.iter().enumerate() {
                            draw.set_bind_group(group_index as u32, group, &[]);
                        }
                        draw_dynamic(&mut draw, &renderer.prism_lightning_mesh);
                    }
                }
                name @ (LABELS_GHOST | LABELS_BACK | LABELS) => {
                    let depth = (name != LABELS_GHOST).then_some(&self.terrain_depth);
                    let mut draw = pass.begin(encoder, view, depth, false, fog_color(renderer));
                    if let (Some([white, font]), Some(ranges), true) = (
                        self.label_groups.get(name),
                        &renderer.prism_labels,
                        self.runs_label_program(),
                    ) && let (Some(vertices), Some(indices)) = (
                        &renderer.prism_label_mesh.vertices,
                        &renderer.prism_label_mesh.indices,
                    ) {
                        draw.set_vertex_buffer(0, vertices.slice(..));
                        draw.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                        let [ghost_back, ghost_glyphs, back, glyphs] = ranges;
                        let draws = match name {
                            LABELS_GHOST => vec![(white, ghost_back), (font, ghost_glyphs)],
                            LABELS_BACK => vec![(white, back)],
                            _ => vec![(font, glyphs)],
                        };
                        for (groups, range) in draws {
                            if range.is_empty() {
                                continue;
                            }
                            for (group_index, group) in groups.iter().enumerate() {
                                draw.set_bind_group(group_index as u32, group, &[]);
                            }
                            draw.draw_indexed(range.clone(), 0, 0..1);
                        }
                    }
                }
                SPIDER_EYES => {
                    let mut draw = pass.begin(
                        encoder,
                        view,
                        Some(&self.terrain_depth),
                        false,
                        fog_color(renderer),
                    );
                    if let (Some(program), Some(batches), Some(vertices), Some(indices)) = (
                        &self.eyes_program,
                        &renderer.prism_entity_batches,
                        &renderer.entities.vertices,
                        &renderer.prism_entity_indices,
                    ) {
                        draw.set_vertex_buffer(0, vertices.slice(..));
                        draw.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                        for (sheet, range) in &batches.eyes {
                            let Some(groups) = program.sheets.get(sheet) else {
                                continue;
                            };
                            for (group_index, group) in groups.iter().enumerate() {
                                draw.set_bind_group(group_index as u32, group, &[]);
                            }
                            draw.draw_indexed(range.clone(), 0, 0..1);
                        }
                    }
                }
                name @ (ENTITIES | HAND | PARTICLES) => {
                    let (program, batches, vertices, indices) = match name {
                        HAND => (
                            &self.hand_program,
                            &renderer.prism_hand_batches,
                            &renderer.hand.vertices,
                            &renderer.prism_hand_indices,
                        ),
                        PARTICLES => (
                            &self.particle_program,
                            &renderer.prism_particle_batches,
                            &renderer.particles.vertices,
                            &renderer.prism_particle_indices,
                        ),
                        _ => (
                            &self.entity_program,
                            &renderer.prism_entity_batches,
                            &renderer.entities.vertices,
                            &renderer.prism_entity_indices,
                        ),
                    };
                    let mut draw = pass.begin(
                        encoder,
                        view,
                        Some(&self.terrain_depth),
                        false,
                        fog_color(renderer),
                    );
                    if let (Some(program), Some(batches), Some(vertices), Some(indices)) =
                        (program, batches, vertices, indices)
                    {
                        draw.set_vertex_buffer(0, vertices.slice(..));
                        draw.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                        for (sheet, overlay, range) in &batches.draws {
                            let Some(groups) = program.groups(*sheet, *overlay) else {
                                continue;
                            };
                            for (group_index, group) in groups.iter().enumerate() {
                                draw.set_bind_group(group_index as u32, group, &[]);
                            }
                            draw.draw_indexed(range.clone(), 0, 0..1);
                        }
                    }
                }
                "gbuffers_water" => {
                    if let Some(prime) = &self.water_depth
                        && renderer.atmosphere.fancy
                        && renderer.water_mesh.count > 0
                    {
                        let mut depth = pass.begin(
                            encoder,
                            view,
                            Some(&self.terrain_depth),
                            false,
                            fog_color(renderer),
                        );
                        depth.set_pipeline(&prime.gpu.pipeline);
                        for (index, group) in prime.gpu.bindings.iter().enumerate() {
                            depth.set_bind_group(index as u32, group, &[]);
                        }
                        draw_dynamic(&mut depth, &renderer.water_mesh);
                    }
                    pass.encode(
                        encoder,
                        view,
                        Some(&self.terrain_depth),
                        renderer,
                        SceneDraw::Water,
                    );
                    self.scene_copy.encode(encoder);
                }
                // Beta draws the outline and the fishing line before its
                // translucent pass with the eye in water, and after it
                // otherwise. The other pass still clears what it owns.
                name @ (LINES | LINES_EARLY) => {
                    let mut draw = pass.begin(
                        encoder,
                        view,
                        Some(&self.terrain_depth),
                        false,
                        fog_color(renderer),
                    );
                    if (name == LINES_EARLY) == renderer.underwater
                        && self.line_count > 0
                        && let Some((vertices, _)) = &pass.vertices
                    {
                        draw.set_vertex_buffer(0, vertices.slice(..));
                        draw.draw(0..self.line_count, 0..1);
                    }
                }
                name @ (SUNRISE | STARS) => {
                    let (count, saturate) = if name == STARS {
                        (self.star_count, self.star_saturate.as_ref())
                    } else {
                        (self.sunrise_count, None)
                    };
                    let mut draw = pass.begin(encoder, view, None, false, fog_color(renderer));
                    if count > 0
                        && let Some((vertices, _)) = &pass.vertices
                    {
                        draw.set_vertex_buffer(0, vertices.slice(..));
                        draw.draw(0..count, 0..1);
                        // The stars add; normalized buffers stop at 1.
                        if let Some(saturate) = saturate {
                            draw.set_pipeline(saturate);
                            draw.draw(0..3, 0..1);
                        }
                    }
                }
                CELESTIAL => {
                    let mut draw = pass.begin(encoder, view, None, false, fog_color(renderer));
                    if let Some(celestial) = &self.celestial
                        && let Some((vertices, _)) = &pass.vertices
                    {
                        let [sun, moon] = celestial.counts;
                        if sun + moon > 0 {
                            draw.set_vertex_buffer(0, vertices.slice(..));
                            for (groups, range) in
                                [(&celestial.sun, 0..sun), (&celestial.moon, sun..sun + moon)]
                            {
                                if range.is_empty() {
                                    continue;
                                }
                                for (index, group) in groups.iter().enumerate() {
                                    draw.set_bind_group(index as u32, group, &[]);
                                }
                                draw.draw(range, 0..1);
                            }
                            // OpenGL's normalized colour buffers stop the
                            // additive blend at 1. These float images do not.
                            draw.set_pipeline(&celestial.saturate);
                            draw.draw(0..3, 0..1);
                        }
                    }
                }
                // Beta draws no sky in the Nether. The pass still clears the
                // images that the terrain pass goes on to load.
                SKY => pass.encode(
                    encoder,
                    view,
                    None,
                    renderer,
                    SceneDraw::Owned(self.dimension != -1),
                ),
                _ => pass.encode(encoder, view, None, renderer, SceneDraw::Owned(true)),
            }
            // Terrain, entities and the solid hand are all in the opaque
            // depth the pack reads as depthtex1.
            if index == self.opaque_end {
                self.opaque_copy.encode(encoder);
                if !self.water {
                    self.scene_copy.encode(encoder);
                }
            }
        }
        if passes.len() == self.passes.len() {
            for (last, next) in &self.history {
                encoder.copy_texture_to_texture(
                    last.as_image_copy(),
                    next.as_image_copy(),
                    next.size(),
                );
            }
        }
        #[cfg(test)]
        if let Some(timer) = &self.pass_timer
            && passes.len() == self.passes.len()
        {
            let count = passes.len() as u32 + 1;
            encoder.write_timestamp(&timer.queries, count - 1);
            encoder.resolve_query_set(&timer.queries, 0..count, &timer.resolved, 0);
            encoder.copy_buffer_to_buffer(&timer.resolved, 0, &timer.read, 0, u64::from(count) * 8);
        }
    }
}

fn bindings(program: &Program) -> Result<&[serde_json::Value]> {
    Ok(program.info["gpu_bindings"]
        .as_array()
        .context("Missing GPU bindings")?)
}

fn writes(program: &Program) -> Result<Vec<&str>> {
    program.info["writes"]
        .as_array()
        .context("Missing program outputs")?
        .iter()
        .map(|name| name.as_str().context("Missing output image name"))
        .collect()
}

fn terrain_attributes(program: &Program) -> Result<Vec<wgpu::VertexAttribute>> {
    use wgpu::VertexFormat::*;
    program.info["attributes"]
        .as_array()
        .context("Missing terrain layout")?
        .iter()
        .map(|attr| {
            let start = offset_of!(Vertex, prism);
            let (format, offset) = match attr["name"].as_str() {
                Some("position") => (Float32x3, offset_of!(Vertex, position)),
                Some("vertexNormal") => (Snorm8x4, start + offset_of!(PrismVertex, normal)),
                Some("vertexColor") => (Unorm8x4, start + offset_of!(PrismVertex, color)),
                Some("texcoord0") => (Float32x2, start + offset_of!(PrismVertex, atlas_uv)),
                Some("lightcoord") => (Unorm8x2, start + offset_of!(PrismVertex, light)),
                Some("mc_Entity") => (Float32, start + offset_of!(PrismVertex, material)),
                // Beta's meshes carry none of these. A sprite's centre reads
                // as the vertex's own texel, the tangent as the normal (a
                // flat normal map then leaves the normal as it is) and the
                // offset to the block's centre as zero.
                Some("mc_midTexCoord") => (Float32x2, start + offset_of!(PrismVertex, atlas_uv)),
                Some("at_tangent") => (Snorm8x4, start + offset_of!(PrismVertex, normal)),
                Some("at_midBlock") => (Unorm8x2, start + offset_of!(PrismVertex, light) + 2),
                _ => bail!("Missing pack vertex attribute {}", attr["name"]),
            };
            Ok(wgpu::VertexAttribute {
                format,
                offset: offset as u64,
                shader_location: number(&attr["location"])?,
            })
        })
        .collect()
}

/// One vertex of a pass that owns its geometry, in the pack's legacy inputs.
#[derive(Clone, Copy)]
struct PackedVertex {
    position: [f32; 4],
    uv: [f32; 2],
    color: [f32; 4],
}

/// One triangle covering the target, for composites and `final`.
const FULLSCREEN: [PackedVertex; 3] = {
    const fn corner(x: f32, y: f32) -> PackedVertex {
        PackedVertex {
            position: [x, y, 0., 1.],
            uv: [x, y],
            color: [1.; 4],
        }
    }
    [corner(0., 0.), corner(2., 0.), corner(0., 2.)]
};

/// RenderGlobal's sky list: a flat plane 16 blocks above the eye, in the sky
/// colour. Fog fades it to the fog colour toward the horizon.
fn sky_plane(color: [f32; 4]) -> [PackedVertex; 6] {
    const EXTENT: f32 = 384.;
    [
        (-1., -1.),
        (1., -1.),
        (1., 1.),
        (-1., -1.),
        (1., 1.),
        (-1., 1.),
    ]
    .map(|(x, z)| PackedVertex {
        position: [x * EXTENT, 16., z * EXTENT, 1.],
        uv: [0.; 2],
        color: [color[0], color[1], color[2], 1.],
    })
}

/// How many line segments a frame's outline and fishing line may have:
/// twelve edges of a selection box and sixteen spans of line, with room.
const LINE_SEGMENTS: usize = 64;

/// One GL line of Beta's: where it starts in the world, the way to its other
/// end, its width in pixels and its colour.
#[derive(Clone, Copy)]
pub(in crate::render) struct Line {
    pub start: DVec3,
    pub span: Vec3,
    pub width: f32,
    pub color: [f32; 4],
}

/// Beta's GL lines keep their width in pixels at any distance, which a
/// pack's `ftransform()` cannot do. Each becomes a ribbon around the eye
/// that faces it and is `width` pixels across at both ends.
fn line_quads(lines: &[Line], eye: DVec3, clip: Mat4, height: f32) -> Vec<PackedVertex> {
    let mut vertices = Vec::with_capacity(lines.len().min(LINE_SEGMENTS) * 6);
    // A pixel's size one block ahead, from the projection's vertical scale.
    let pixel = 2. / (height * clip.row(1).truncate().length().max(1e-6));
    for line in lines.iter().take(LINE_SEGMENTS) {
        let mut a = (line.start - eye).as_vec3();
        let mut b = a + line.span;
        // Keep both ends ahead of the eye, as the native shader clips them.
        let depth = |point: Vec3| (clip * point.extend(1.)).w;
        let (wa, wb) = (depth(a), depth(b));
        const NEAR: f32 = 0.01;
        if wa < NEAR && wb < NEAR {
            continue;
        }
        if wa < NEAR {
            a = b.lerp(a, (wb - NEAR) / (wb - wa));
        } else if wb < NEAR {
            b = a.lerp(b, (wa - NEAR) / (wa - wb));
        }
        let side = (b - a).cross(a + (b - a) * 0.5).normalize_or_zero();
        if side == Vec3::ZERO {
            continue;
        }
        let corner = |point: Vec3, sign: f32| PackedVertex {
            position: (point + side * (sign * line.width * 0.5 * pixel * depth(point).max(NEAR)))
                .extend(1.)
                .to_array(),
            uv: [0.; 2],
            color: line.color,
        };
        let quad = [corner(a, -1.), corner(a, 1.), corner(b, 1.), corner(b, -1.)];
        vertices.extend([0, 1, 2, 0, 2, 3].map(|index| quad[index]));
    }
    vertices
}

fn packed_vertex_data(program: &Program, vertices: &[PackedVertex]) -> Result<Vec<f32>> {
    let (stride, _) = packed_attributes(&program.info)?;
    let attributes = program.info["attributes"]
        .as_array()
        .context("Missing packed vertex layout")?;
    let mut data = Vec::<f32>::with_capacity(vertices.len() * stride as usize / 4);
    for vertex in vertices {
        for attr in attributes {
            match attr["name"].as_str() {
                Some("position") => data.extend(vertex.position),
                Some("texcoord0") => data.extend([vertex.uv[0], vertex.uv[1], 0., 1.]),
                Some("vertexColor") => data.extend(vertex.color),
                Some("vertexNormal") => data.extend([0., 0., 1.]),
                Some("lightcoord") => data.extend([0., 1., 0., 1.]),
                Some("mc_midTexCoord") => data.extend([vertex.uv[0], vertex.uv[1], 0., 1.]),
                Some("at_tangent") => data.extend([1., 0., 0., 1.]),
                Some("mc_Entity" | "at_midBlock") => data.extend([0.; 4]),
                _ => bail!("Unsupported packed attribute {}", attr["name"]),
            }
        }
    }
    Ok(data)
}

fn packed_vertices(
    device: &wgpu::Device,
    program: &Program,
    vertices: &[PackedVertex],
) -> Result<(wgpu::Buffer, u32)> {
    let data = packed_vertex_data(program, vertices)?;
    Ok((
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Prism pass vertices"),
            contents: bytemuck::cast_slice(&data),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        }),
        vertices.len() as u32,
    ))
}

/// The size of a colour buffer's images.
fn buffer_size(pack: &Pack, index: usize, screen: (u32, u32)) -> (u32, u32) {
    pack.sizes.get(&index).map_or(screen, |[width, height]| {
        (width.pixels(screen.0), height.pixels(screen.1))
    })
}

/// Whole pixels, at least one, inside the target. Pack images hold OpenGL's
/// bottom row first, so its offsets apply as they are.
fn viewport_pixels(part: Viewport, (width, height): (u32, u32)) -> [f32; 4] {
    let side = |offset: f32, size: u32| {
        let start = ((size as f32 * offset) as u32).min(size - 1);
        let length = ((size as f32 * part.scale) as u32).clamp(1, size - start);
        (start as f32, length as f32)
    };
    let (x, width) = side(part.offset[0], width);
    let (y, height) = side(part.offset[1], height);
    [x, y, width, height]
}

fn mip_count((w, h): (u32, u32)) -> u32 {
    u32::BITS - w.max(h).leading_zeros()
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    mips: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// The lightmap a legacy program samples: block light across, sky light up,
/// each texel Beta's brightness for the brighter of the two.
fn lightmap_image(sky_subtracted: u8, dimension: i8) -> image::RgbaImage {
    image::RgbaImage::from_fn(16, 16, |block, sky| {
        let level = (block as u8).max((sky as u8).saturating_sub(sky_subtracted));
        let value = (crate::lighting::display_brightness(level, dimension) * 255.).round() as u8;
        image::Rgba([value, value, value, 255])
    })
}

fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    name: &str,
    size: u32,
    bytes: &[u8],
) -> wgpu::Texture {
    let image =
        image::RgbaImage::from_raw(size, size, bytes.to_vec()).expect("Prism texture dimensions");
    super::asset_texture(device, queue, name, &[image])
}

fn noise(device: &wgpu::Device, queue: &wgpu::Queue, size: u32) -> wgpu::Texture {
    let mut state = 0x289e_a93c_u32;
    let mut bytes = Vec::with_capacity((size * size * 4) as usize);
    for _ in 0..(size * size) {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        bytes.extend(state.to_le_bytes());
    }
    upload_texture(device, queue, "Prism generated noise", size, &bytes)
}

fn mip_view(texture: &wgpu::Texture, level: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        base_mip_level: level,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

fn color_attachment(view: &wgpu::TextureView) -> wgpu::RenderPassColorAttachment<'_> {
    wgpu::RenderPassColorAttachment {
        view,
        resolve_target: None,
        depth_slice: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        },
    }
}

fn depth_attachment(view: &wgpu::TextureView) -> wgpu::RenderPassDepthStencilAttachment<'_> {
    wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(1.),
            store: wgpu::StoreOp::Store,
        }),
        stencil_ops: None,
    }
}

/// The pack program on the sun and moon hook, bound to each body's texture.
struct Celestial {
    sun: Vec<wgpu::BindGroup>,
    moon: Vec<wgpu::BindGroup>,
    /// Vertices drawn this frame for the sun, then the moon.
    counts: [u32; 2],
    /// Clamps the pass's colour targets to 1 after the additive draws.
    saturate: wgpu::RenderPipeline,
}

impl Celestial {
    /// Two quads, each at most a pentagon once cut at the horizon.
    const VERTICES: usize = 18;
}

/// RenderGlobal.renderSky's sun (60 wide, 100 away) and moon (40 wide, on the
/// opposite side), turned by `turn` and cut at the horizon as Oxide's native
/// sky shader cuts them. They shrink toward the eye when the far plane is
/// nearer than 100; their angular size stays.
fn celestial_quads(turn: Mat3, far: f32, alpha: f32) -> (Vec<PackedVertex>, [u32; 2]) {
    let reach = (far * 0.9 / 108.7).min(1.);
    let mut vertices = Vec::new();
    let mut counts = [0; 2];
    for (count, (half, height, mirror)) in
        counts.iter_mut().zip([(30., 100., 1.), (20., -100., -1.)])
    {
        let mut polygon: Vec<(Vec3, [f32; 2])> = Vec::new();
        let corners = [(-half, -half), (half, -half), (half, half), (-half, half)].map(|(x, z)| {
            (
                turn * Vec3::new(x, height, z) * reach,
                [0.5 + mirror * x / (2. * half), 0.5 + z / (2. * half)],
            )
        });
        // Keep the part above the horizon.
        for (index, &(position, uv)) in corners.iter().enumerate() {
            let (next, next_uv) = corners[(index + 1) % corners.len()];
            if position.y >= 0. {
                polygon.push((position, uv));
            }
            if (position.y >= 0.) != (next.y >= 0.) {
                let t = position.y / (position.y - next.y);
                polygon.push((
                    position.lerp(next, t),
                    [
                        uv[0] + (next_uv[0] - uv[0]) * t,
                        uv[1] + (next_uv[1] - uv[1]) * t,
                    ],
                ));
            }
        }
        for index in 1..polygon.len().saturating_sub(1) {
            for corner in [0, index, index + 1] {
                let (position, uv) = polygon[corner];
                vertices.push(PackedVertex {
                    position: position.extend(1.).to_array(),
                    uv,
                    color: [1., 1., 1., alpha],
                });
                *count += 1;
            }
        }
    }
    (vertices, counts)
}

/// Sixteen fan triangles, each at most a quad once the horizon cuts it.
const SUNRISE_VERTICES: usize = 16 * 6;

/// The part of a triangle fan polygon above the horizon, as triangles.
fn above_horizon(polygon: &[(Vec3, [f32; 4])], out: &mut Vec<PackedVertex>) {
    let mut kept: Vec<(Vec3, [f32; 4])> = Vec::new();
    for (index, &(position, color)) in polygon.iter().enumerate() {
        let (next, next_color) = polygon[(index + 1) % polygon.len()];
        if position.y >= 0. {
            kept.push((position, color));
        }
        if (position.y >= 0.) != (next.y >= 0.) {
            let t = position.y / (position.y - next.y);
            kept.push((
                position.lerp(next, t),
                std::array::from_fn(|c| color[c] + (next_color[c] - color[c]) * t),
            ));
        }
    }
    for index in 1..kept.len().saturating_sub(1) {
        for corner in [0, index, index + 1] {
            let (position, color) = kept[corner];
            out.push(PackedVertex {
                position: position.extend(1.).to_array(),
                uv: [0.; 2],
                color,
            });
        }
    }
}

/// RenderGlobal.renderSky's sunrise and sunset fan in its colours, cut at the
/// horizon as Oxide's native sky cuts it. It is not turned by the pack's sun
/// path. It shrinks toward the eye when the far plane is nearer than its rim.
fn sunrise_fan(angle: f32, far: f32) -> Vec<PackedVertex> {
    let mesh = crate::sky::sunrise(angle);
    let reach = (far * 0.9 / 127.).min(1.);
    let mut vertices = Vec::new();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let corners = triangle.map(|index| {
            let vertex = &mesh.vertices[index as usize];
            (
                Vec3::from_array(vertex.position) * reach,
                [vertex.tint[0], vertex.tint[1], vertex.tint[2], vertex.shade],
            )
        });
        above_horizon(&corners, &mut vertices);
    }
    vertices
}

/// The star quads above the horizon after the celestial `turn`, in
/// RenderGlobal's colour: brightness in every channel, alpha included.
fn star_field(triangles: &[Vec3], turn: Mat3, far: f32, brightness: f32) -> Vec<PackedVertex> {
    let reach = (far * 0.9 / 101.).min(1.);
    let mut vertices = Vec::new();
    // Each star is two triangles. Whole stars drop below the horizon.
    for star in triangles.as_chunks::<6>().0 {
        let turned = star.map(|corner| turn * corner);
        if turned.iter().map(|corner| corner.y).sum::<f32>() < 0. {
            continue;
        }
        vertices.extend(turned.map(|corner| PackedVertex {
            position: (corner * reach).extend(1.).to_array(),
            uv: [0.; 2],
            color: [brightness; 4],
        }));
    }
    vertices
}

/// One fullscreen draw that leaves `min(target, 1)` in every colour target.
fn saturate_pipeline(
    device: &wgpu::Device,
    formats: &[wgpu::TextureFormat],
) -> wgpu::RenderPipeline {
    let outputs: String = (0..formats.len())
        .map(|index| format!("@location({index}) c{index}: vec4<f32>, "))
        .collect();
    let ones = vec!["vec4<f32>(1.0)"; formats.len()].join(", ");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Prism saturate"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                r#"
            struct Targets {{ {outputs} }}
            @vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {{
                let p = array(vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.))[index];
                return vec4(p, 0., 1.);
            }}
            @fragment fn fs() -> Targets {{ return Targets({ones}); }}
        "#
            )
            .into(),
        ),
    });
    let minimum = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Min,
    };
    let targets: Vec<_> = formats
        .iter()
        .map(|&format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState {
                    color: minimum,
                    alpha: minimum,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })
        })
        .collect();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Prism saturate"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// One pack program's bind groups for each image it draws with.
type BlockSheets = std::collections::HashMap<Sheet, Vec<wgpu::BindGroup>>;

/// A pack program that draws entity meshes, bound once per texture in use:
/// the program on the entity hook, or the shadow program's entity variant.
struct EntityProgram {
    /// Its index in the pack's programs, and for the entity hook also in the
    /// pipeline's passes.
    pass: usize,
    textures: BTreeMap<String, wgpu::Texture>,
    mipmaps: BTreeSet<String>,
    linear: BTreeSet<String>,
    sheets: std::collections::HashMap<Sheet, Vec<wgpu::BindGroup>>,
    /// Where `entityColor` lies in the program's uniform block, if it is
    /// the entity hook's program and declares one.
    overlay_offset: Option<usize>,
    /// Where `entityId` lies in it, and the pack's ID for each entity.
    id_offset: Option<usize>,
    entity_ids: BTreeMap<&'static str, i32>,
    /// Reused from one upload of the entity mesh to the next; the first
    /// `overlays_used` belong to the mesh now uploaded.
    overlays: Vec<OverlaySlot>,
    overlays_used: usize,
}

/// The block-entity hook's program for sign text, whose meshes are each built
/// around their chunk.
struct SignText {
    pass: usize,
    textures: BTreeMap<String, wgpu::Texture>,
    mipmaps: BTreeSet<String>,
    linear: BTreeSet<String>,
    /// Where the model-view matrix lies in the program's uniform block.
    matrix: Option<usize>,
    /// One uniform block and the program bound to it, per visible chunk.
    slots: Vec<(wgpu::Buffer, Vec<wgpu::BindGroup>)>,
}

/// A copy of the entity program's uniform block with one `entityColor`, and
/// the program bound to it once per texture.
struct OverlaySlot {
    color: Overlay,
    /// The `entityId` of what is drawn with it.
    entity: i32,
    uniform: wgpu::Buffer,
    sheets: std::collections::HashMap<Sheet, Vec<wgpu::BindGroup>>,
}

/// Distinct overlays one entity mesh can carry through the pack program.
const ENTITY_OVERLAYS: usize = 16;

impl EntityProgram {
    /// The bind groups for one sheet drawn with one overlay.
    /// The pack's `entityId` for what is drawn from `sheet`; zero for an
    /// entity the pack does not name. Each Beta mob has its own skin.
    fn entity_id(&self, sheet: Sheet) -> i32 {
        if self.id_offset.is_none() {
            return 0;
        }
        let entity = match sheet {
            Sheet::Player(_) | Sheet::Skin(0 | 19..=28) => "player",
            Sheet::Skin(1) => "pig",
            Sheet::Skin(2) => "cow",
            Sheet::Skin(3 | 13) => "sheep",
            Sheet::Skin(4) => "chicken",
            Sheet::Skin(5 | 35) => "creeper",
            Sheet::Skin(6) => "zombie",
            Sheet::Skin(7) => "skeleton",
            Sheet::Skin(8 | 18) => "spider",
            Sheet::Skin(9 | 15 | 16) => "wolf",
            Sheet::Skin(10) => "slime",
            Sheet::Skin(11 | 17) => "ghast",
            Sheet::Skin(12) => "squid",
            Sheet::Skin(14) => "zombie_pigman",
            Sheet::Skin(29) => "boat",
            Sheet::Skin(30) => "minecart",
            Sheet::Skin(31) => "sign",
            Sheet::Skin(32) => "arrow",
            Sheet::Paintings => "painting",
            Sheet::Atlas | Sheet::Ui(2) => "item",
            _ => return 0,
        };
        self.entity_ids.get(entity).copied().unwrap_or_default()
    }

    fn groups(&self, sheet: Sheet, overlay: Overlay) -> Option<&Vec<wgpu::BindGroup>> {
        let entity = self.entity_id(sheet);
        if overlay == [0; 4] && entity == 0 {
            return self.sheets.get(&sheet);
        }
        self.overlays[..self.overlays_used]
            .iter()
            .find(|slot| slot.color == overlay && slot.entity == entity)
            .and_then(|slot| slot.sheets.get(&sheet))
    }
}

/// Level 0 of one layer, as the pack's 2D `texture` sampler binds it.
fn sheet_view(renderer: &Renderer, sheet: Sheet) -> Option<wgpu::TextureView> {
    let (texture, layer) = match sheet {
        Sheet::Atlas => (&renderer.atlas_texture, 0),
        Sheet::Skin(layer) => (&renderer.prism_skins, layer),
        Sheet::Player(layer) => (&renderer.player_textures, layer),
        Sheet::Ui(layer) => (&renderer.ui_texture, layer),
        Sheet::Paintings => (&renderer.prism_sheets[0], 0),
        Sheet::Particles => (&renderer.prism_sheets[1], 0),
    };
    (layer < texture.depth_or_array_layers()).then(|| {
        texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_mip_level: 0,
            mip_level_count: Some(1),
            base_array_layer: layer,
            array_layer_count: Some(1),
            ..Default::default()
        })
    })
}

struct EntityGbuffer {
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    bindings: wgpu::BindGroup,
}

impl EntityGbuffer {
    fn new(
        renderer: &Renderer,
        terrain: &Program,
        formats: &BTreeMap<String, wgpu::TextureFormat>,
    ) -> Result<Option<Self>> {
        let outputs = writes(terrain)?;
        if outputs
            != [
                "color0_gbuffers_terrain",
                "color1_gbuffers_terrain",
                "color2_gbuffers_terrain",
                "color3_gbuffers_terrain",
                "color5_gbuffers_terrain",
            ]
        {
            return Ok(None);
        }
        let device = &renderer.device;
        let native_layout = renderer.terrain_pipeline.get_bind_group_layout(0);
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Prism entity camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(128),
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Prism entity G-buffer"),
            bind_group_layouts: &[Some(&native_layout), Some(&camera_layout)],
            ..Default::default()
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Prism native entity surfaces"),
            source: wgpu::ShaderSource::Wgsl(include_str!("terrain.wgsl").into()),
        });
        let mut attrs = super::WORLD_VERTEX_ATTRIBUTES.to_vec();
        attrs.extend([
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Unorm8x4,
                offset: (offset_of!(Vertex, prism) + offset_of!(PrismVertex, color)) as u64,
                shader_location: 7,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Unorm8x2,
                offset: (offset_of!(Vertex, prism) + offset_of!(PrismVertex, light)) as u64,
                shader_location: 8,
            },
        ]);
        let targets: Vec<_> = outputs
            .iter()
            .enumerate()
            .map(|(index, &name)| {
                Some(wgpu::ColorTargetState {
                    format: formats[name],
                    blend: (index == 0).then_some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })
            })
            .collect();
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Prism entity G-buffer"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_prism_entities"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_prism_entities"),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Prism entity camera"),
            size: 128,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Prism entity camera"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        Ok(Some(Self {
            pipeline,
            camera,
            bindings,
        }))
    }

    fn update(&self, queue: &wgpu::Queue, view: Mat4, projection: Mat4) {
        queue.write_buffer(
            &self.camera,
            0,
            bytemuck::bytes_of(&[view.to_cols_array(), projection.to_cols_array()]),
        );
    }

    /// Draws the entity mesh, or only the part a pack program cannot draw
    /// when `sorted` and the mesh has been sorted for one.
    fn draw(&self, renderer: &Renderer, pass: &mut wgpu::RenderPass<'_>, sorted: bool) {
        if renderer.entities.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &renderer.bindings, &[]);
        pass.set_bind_group(1, &self.bindings, &[]);
        match (
            &renderer.prism_entity_batches,
            &renderer.prism_entity_indices,
        ) {
            (Some(batches), Some(indices)) if sorted => {
                if let Some(vertices) = &renderer.entities.vertices
                    && !batches.native.is_empty()
                {
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(batches.native.clone(), 0, 0..1);
                }
            }
            _ => draw_dynamic(pass, &renderer.entities),
        }
    }
}

struct NativeDepth {
    pipeline: wgpu::RenderPipeline,
    opaque: wgpu::BindGroup,
    scene: wgpu::BindGroup,
    adjustment: wgpu::Buffer,
}

/// Which of the pack's camera depths a native draw over its image tests.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum WorldDepth {
    /// Before translucent terrain: what the pack reads as `depthtex1`.
    Opaque,
    /// With water in it: `depthtex0`.
    Scene,
}

impl NativeDepth {
    fn new(device: &wgpu::Device, opaque: &wgpu::Texture, scene: &wgpu::Texture) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Prism native depth"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
                @group(0) @binding(0) var opaque: texture_2d<f32>;
                @group(0) @binding(1) var<uniform> adjustment: f32;

                @vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
                    let p = array(vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.))[index];
                    return vec4(p, 0., 1.);
                }

                @fragment fn fs(@builtin(position) pixel: vec4<f32>) -> @builtin(frag_depth) f32 {
                    let pos = vec2<i32>(pixel.xy);
                    let row = i32(textureDimensions(opaque).y) - 1 - pos.y;
                    let depth = textureLoad(opaque, vec2(pos.x, row), 0).x;
                    if depth >= 1.0 {
                        return 0.0;
                    }
                    return clamp((1.0 - depth) + depth * adjustment, 0.0, 1.0);
                }
                "#
                .into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Prism native depth bindings"),
            entries: &[
                transfer_source_layout(wgpu::TextureSampleType::Float { filterable: false }),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(4),
                    },
                    count: None,
                },
            ],
        });
        let pipeline = create_transfer_pipeline(device, &module, &layout, DEPTH);
        let adjustment = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Prism depth projection adjustment"),
            size: 4,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let source = |label, depth: &wgpu::Texture| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&mip_view(depth, 0)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: adjustment.as_entire_binding(),
                    },
                ],
            })
        };
        Self {
            pipeline,
            opaque: source("Prism opaque depth for native draws", opaque),
            scene: source("Prism scene depth for native draws", scene),
            adjustment,
        }
    }

    fn update(&self, queue: &wgpu::Queue, pack_far: f32) {
        // The two perspective projections share the near plane. This term
        // remaps forward pack depth to the longer native reversed-Z range.
        let adjustment =
            (WORLD_NEAR / pack_far - WORLD_NEAR / WORLD_FAR) / (1. - WORLD_NEAR / WORLD_FAR);
        queue.write_buffer(&self.adjustment, 0, bytemuck::bytes_of(&adjustment));
    }

    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        depth: WorldDepth,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Restore native world depth"),
            depth_stencil_attachment: Some(depth_attachment(target)),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        let source = match depth {
            WorldDepth::Opaque => &self.opaque,
            WorldDepth::Scene => &self.scene,
        };
        pass.set_bind_group(0, source, &[]);
        pass.draw(0..3, 0..1);
    }
}

struct Transfers<'a> {
    device: &'a wgpu::Device,
    pipelines: std::collections::HashMap<(bool, wgpu::TextureFormat, bool), wgpu::RenderPipeline>,
}

struct Transfer {
    pipeline: wgpu::RenderPipeline,
    source: wgpu::BindGroup,
    target: wgpu::TextureView,
    depth: bool,
}

impl Transfer {
    fn encode(&self, encoder: &mut wgpu::CommandEncoder) {
        let colors = [Some(color_attachment(&self.target))];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Prism attachment transfer"),
            color_attachments: if self.depth { &[] } else { &colors },
            depth_stencil_attachment: self.depth.then(|| depth_attachment(&self.target)),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.source, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl<'a> Transfers<'a> {
    fn new(device: &'a wgpu::Device) -> Self {
        Self {
            device,
            pipelines: Default::default(),
        }
    }

    fn copy_depth(&mut self, source: &wgpu::Texture, target: &wgpu::Texture) -> Transfer {
        self.pass(source, 0, target, 0, true)
    }

    fn mips(&mut self, image: &wgpu::Texture, depth: bool) -> Vec<Transfer> {
        (1..image.mip_level_count())
            .map(|level| self.pass(image, level - 1, image, level, depth))
            .collect()
    }

    fn pass(
        &mut self,
        source: &wgpu::Texture,
        base: u32,
        target: &wgpu::Texture,
        mip: u32,
        depth: bool,
    ) -> Transfer {
        let format = target.format();
        let source_size = [source.width(), source.height()].map(|size| (size >> base).max(1));
        let target_size = [target.width(), target.height()].map(|size| (size >> mip).max(1));
        let exact_2x = source_size == target_size.map(|size| size * 2);
        let pipeline = self
            .pipelines
            .entry((depth, format, exact_2x))
            .or_insert_with(|| transfer_pipeline(self.device, depth, format, exact_2x));
        let source = mip_view(source, base);
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Prism attachment transfer source"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&source),
            }],
        });
        Transfer {
            pipeline: pipeline.clone(),
            source: bindings,
            target: mip_view(target, mip),
            depth: format == DEPTH,
        }
    }
}

fn transfer_pipeline(
    device: &wgpu::Device,
    source_depth: bool,
    target: wgpu::TextureFormat,
    exact_2x: bool,
) -> wgpu::RenderPipeline {
    let source_type = if source_depth {
        "texture_depth_2d"
    } else {
        "texture_2d<f32>"
    };
    let output_type = if target == DEPTH {
        "@builtin(frag_depth) f32"
    } else if target == wgpu::TextureFormat::R32Float {
        "@location(0) f32"
    } else {
        "@location(0) vec4<f32>"
    };
    let (zero, field) = if source_depth {
        ("0.0", "")
    } else if target == wgpu::TextureFormat::R32Float {
        ("0.0", ".x")
    } else {
        ("vec4<f32>(0.0)", "")
    };
    let body = if source_depth && target != DEPTH {
        "return textureLoad(image, vec2<i32>(pixel.xy), 0);".into()
    } else if exact_2x {
        // Power-of-two shadow maps and even camera extents need four fixed
        // samples. Keep the extent-aware box below for odd and one-pixel levels.
        format!(
            r#"
            let p = vec2<i32>(pixel.xy) * 2;
            return (textureLoad(image, p, 0){field}
                + textureLoad(image, p + vec2<i32>(1, 0), 0){field}
                + textureLoad(image, p + vec2<i32>(0, 1), 0){field}
                + textureLoad(image, p + vec2<i32>(1, 1), 0){field}) * 0.25;
            "#
        )
    } else {
        format!(
            r#"
            let size = vec2<i32>(textureDimensions(image));
            let dst = max(size / 2, vec2<i32>(1));
            let texel = vec2<i32>(pixel.xy);
            let lo = texel * size / dst;
            let hi = (texel + vec2<i32>(1)) * size / dst;
            var value = {zero};
            for (var y = lo.y; y < hi.y; y++) {{
                for (var x = lo.x; x < hi.x; x++) {{
                    value += textureLoad(image, vec2<i32>(x, y), 0){field};
                }}
            }}
            return value / f32((hi.x - lo.x) * (hi.y - lo.y));
        "#
        )
    };
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Prism attachment transfer"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                r#"
            @group(0) @binding(0) var image: {source_type};
            @vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {{
                let p = array(vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.))[index];
                return vec4(p, 0., 1.);
            }}
            @fragment fn fs(@builtin(position) pixel: vec4<f32>) -> {output_type} {{ {body} }}
        "#
            )
            .into(),
        ),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Prism attachment transfer layout"),
        entries: &[transfer_source_layout(if source_depth {
            wgpu::TextureSampleType::Depth
        } else {
            wgpu::TextureSampleType::Float { filterable: false }
        })],
    });
    create_transfer_pipeline(device, &module, &layout, target)
}

fn transfer_source_layout(sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn create_transfer_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::BindGroupLayout,
    target: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        bind_group_layouts: &[Some(layout)],
        ..Default::default()
    });
    let color = [Some(wgpu::ColorTargetState {
        format: target,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Prism attachment transfer"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: (target == DEPTH).then_some(wgpu::DepthStencilState {
            format: target,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: if target == DEPTH { &[] } else { &color },
        }),
        multiview_mask: None,
        cache: None,
    })
}
