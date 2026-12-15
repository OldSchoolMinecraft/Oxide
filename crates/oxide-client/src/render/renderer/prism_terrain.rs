//! Execute the selected pack's terrain, shadow and post-processing programs.
use super::{Bounds, Renderer, Vertex, draw_dynamic};
use crate::{
    camera::{Camera, WORLD_FAR, WORLD_NEAR},
    debug_shaders::terrain_pack::{
        OPAQUE_DEPTH, Pack, Program, SCENE_DEPTH, SHADOW_DEPTH, SHADOW_RAW, SURFACE,
    },
    mesh::PrismVertex,
};
use anyhow::{Context, Result, bail, ensure};
use glam::{Mat3, Mat4, Vec3, Vec4};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::{offset_of, size_of},
    sync::Arc,
};
use web_time::Instant;
use wgpu::util::DeviceExt;

use super::prism_link::{self, LinkOptions, LinkedPass, number, packed_attributes, texture_format};

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[derive(Clone, Copy, Default)]
pub(super) struct Environment {
    pub time: i64,
    pub rain: f32,
    pub eye_light: Option<[u8; 2]>,
    pub eye_fluid: u8,
    pub held_light: u8,
}

#[derive(Clone, Copy)]
struct Transforms {
    view: Mat4,
    projection: Mat4,
    position: Vec3,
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
    eye_light: [i32; 2],
    smoothed_eye_light: [i32; 2],
    eye_fluid: i32,
    held_light: i32,
    width: f32,
    height: f32,
    far: f32,
    atlas_size: [i32; 2],
}

impl Frame {
    fn write(&self, pass: &Pass, queue: &wgpu::Queue) {
        let Some(buffer) = &pass.gpu.uniform else {
            return;
        };
        let view = self.current.view;
        let projection = self.current.projection;
        let origin = Mat4::from_translation(-self.current.position);
        let (model, clip) = match pass.name.as_str() {
            "shadow" => (self.shadow_view * origin, self.shadow_projection),
            "gbuffers_terrain" | "gbuffers_water" => (view * origin, projection),
            _ => (Mat4::IDENTITY, Mat4::IDENTITY),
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
                "textureMatrix0" | "textureMatrix1" => write(&Mat4::IDENTITY.to_cols_array()),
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
                "cameraPosition" => write(&self.current.position.to_array()),
                "previousCameraPosition" => write(&self.previous.position.to_array()),
                "sunPosition" => write(&view.transform_vector3(self.sun * 100.).to_array()),
                "moonPosition" => write(&view.transform_vector3(-self.sun * 100.).to_array()),
                "upPosition" => write(&view.transform_vector3(Vec3::Y * 100.).to_array()),
                "eyeAltitude" => write(&[self.current.position.y]),
                "aspectRatio" => write(&[self.width / self.height]),
                "near" => write(&[WORLD_NEAR]),
                "far" | "fogEnd" => write(&[self.far]),
                "fogStart" => write(&[self.far * 0.25]),
                "fogScale" => write(&[1. / (self.far * 0.75)]),
                "fogDensity" => write(&[0.1]),
                "fixedFogColor" => write(&self.fog.to_array()),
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
                "fogMode" => {
                    let mode = if self.eye_fluid == 0 { 9729 } else { 2048 };
                    write(&[f32::from_bits(mode)]);
                }
                _ => unreachable!("validated host uniform {name}"),
            };
        }
        queue.write_buffer(buffer, 0, &bytes);
    }
}

fn uniform_size(name: &str) -> Option<usize> {
    Some(match name {
        "modelViewMatrix"
        | "projectionMatrix"
        | "textureMatrix0"
        | "textureMatrix1"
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
        "fixedFogColor" => 16,
        "cameraPosition"
        | "previousCameraPosition"
        | "sunPosition"
        | "moonPosition"
        | "upPosition"
        | "fogColor"
        | "skyColor" => 12,
        "eyeBrightness" | "eyeBrightnessSmooth" | "atlasSize" => 8,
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
        | "fogMode" => 4,
        _ => return None,
    })
}

struct Pass {
    name: String,
    gpu: LinkedPass,
    uniforms: Vec<(String, usize)>,
    colors: Vec<(wgpu::TextureView, bool)>,
    vertices: Option<wgpu::Buffer>,
    before: Vec<Transfer>,
}

#[derive(Clone, Copy)]
enum SceneDraw<'a> {
    Shadow { terrain: bool, range: Option<f32> },
    Terrain(Option<&'a EntityGbuffer>),
    Water,
    Fullscreen,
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
        let mut pass = self.begin(encoder, surface, depth, false);
        if let Some(vertices) = &self.vertices {
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.draw(0..3, 0..1);
        } else if matches!(draw, SceneDraw::Water) {
            draw_dynamic(&mut pass, &renderer.water_mesh);
        } else if !matches!(draw, SceneDraw::Shadow { terrain: false, .. }) {
            if renderer.index_count != 0 {
                pass.set_vertex_buffer(0, renderer.vertices.slice(..));
                pass.set_index_buffer(renderer.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..renderer.index_count, 0, 0..1);
            }
            if let SceneDraw::Shadow { range, .. } = draw {
                for chunk in renderer.chunks.values().filter(|chunk| {
                    chunk.count != 0
                        && range.is_none_or(|distance| {
                            chunk.bounds.is_none_or(|bounds| {
                                shadow_chunk_visible(bounds, renderer.camera_position, distance)
                            })
                        })
                }) {
                    draw_dynamic(&mut pass, &chunk.full);
                }
            } else {
                for chunk in renderer.visible_chunks_in_depth_order().iter() {
                    draw_dynamic(&mut pass, &renderer.chunks[&chunk.key].full);
                }
            }
            if let SceneDraw::Terrain(Some(entities)) = draw {
                entities.draw(renderer, &mut pass);
            }
        }
    }
    fn begin<'encoder>(
        &self,
        encoder: &'encoder mut wgpu::CommandEncoder,
        surface: &wgpu::TextureView,
        depth: Option<&wgpu::TextureView>,
        load_existing: bool,
    ) -> wgpu::RenderPass<'encoder> {
        let attachments: Vec<_> = if self.name == "final" {
            vec![Some(color_attachment(surface))]
        } else {
            self.colors
                .iter()
                .map(|(view, load)| {
                    let mut attachment = color_attachment(view);
                    if *load || load_existing {
                        attachment.ops.load = wgpu::LoadOp::Load;
                    }
                    Some(attachment)
                })
                .collect()
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(&self.name),
            color_attachments: &attachments,
            depth_stencil_attachment: depth.map(|view| {
                let mut attachment = depth_attachment(view);
                if load_existing || self.name == "gbuffers_water" {
                    attachment.depth_ops.as_mut().unwrap().load = wgpu::LoadOp::Load;
                }
                attachment
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.gpu.pipeline);
        for (index, group) in self.gpu.bindings.iter().enumerate() {
            pass.set_bind_group(index as u32, group, &[]);
        }
        pass
    }
}

fn shadow_chunk_visible(bounds: Bounds, camera: glam::DVec3, distance: f32) -> bool {
    // Frustum-culled terrain can still cast onto visible receivers. Keep a
    // conservative neighborhood around the light frustum, including tall casters.
    let center = bounds.center().as_dvec3() - camera;
    let extents = (bounds.max - bounds.min).as_dvec3() * 0.5;
    (center.abs() - extents).max_element() <= f64::from(distance) * 2.
}

pub(super) struct Pipeline {
    pub pack: Arc<Pack>,
    pub dimension: i8,
    passes: Vec<Pass>,
    shadow_depth: wgpu::TextureView,
    terrain_depth: wgpu::TextureView,
    // Copies are made immediately after the producing draw, before later passes sample them.
    opaque_shadow_copy: Transfer,
    shadow_mips: Vec<Transfer>,
    shadow_water_indices: BTreeMap<Option<crate::render_scene::SectionPos>, wgpu::Buffer>,
    opaque_copy: Transfer,
    scene_copy: Transfer,
    native_depth: NativeDepth,
    entity_gbuffer: Option<EntityGbuffer>,
    water: bool,
    previous: Option<History>,
    started: Instant,
    #[cfg(test)]
    pub(crate) debug_sunlight: Option<wgpu::Texture>,
    #[cfg(test)]
    pub(crate) debug_camera_depths: [wgpu::Texture; 2],
    #[cfg(test)]
    pub(crate) debug_shadow_depths: [wgpu::Texture; 2],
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
                && pack.shadow.fov.is_none(),
            "Unsupported terrain shadow projection or resolution"
        );
        ensure!(
            (1..=256).contains(&pack.noise_size),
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
                mip_sizes.insert(name, mip_count(size));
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
                upload_texture(
                    device,
                    queue,
                    "Default flat normal",
                    1,
                    &[128, 128, 255, 255],
                ),
            ),
            (
                "specular".to_owned(),
                upload_texture(device, queue, "Default matte specular", 1, &[0, 0, 0, 0]),
            ),
            (
                "lightmap".to_owned(),
                upload_texture(device, queue, "Default white lightmap", 1, &[255; 4]),
            ),
            ("noisetex".to_owned(), noise(device, queue, pack.noise_size)),
        ]);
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
                size
            };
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
            budget <= 512 * 1024 * 1024,
            "Terrain pipeline requires {} MiB of attachments",
            budget.div_ceil(1024 * 1024)
        );
        for (name, dims, mips, format) in descriptors {
            textures.insert(name.into(), texture(device, name, dims, mips, format));
        }
        for (output, previous) in &pack.loaded_outputs {
            let texture = textures.get(previous).context("Missing loaded G-buffer")?;
            textures.insert(output.clone(), texture.clone());
        }
        let terrain_depth = texture(device, "Prism terrain depth", size, 1, DEPTH);
        let mut transfers = Transfers::new(device);
        let mut passes = Vec::new();
        let mut generated = BTreeSet::new();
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
        let opaque_copy = transfers.copy_depth(&terrain_depth, &textures[OPAQUE_DEPTH]);
        let scene_copy = transfers.copy_depth(&terrain_depth, &textures[SCENE_DEPTH]);
        for program in &pack.programs {
            let name = program.info["name"]
                .as_str()
                .context("Missing reflected pass name")?;
            let geometry = matches!(name, "shadow" | "gbuffers_terrain" | "gbuffers_water");
            let outputs = writes(program)?;
            for resource in bindings(program)? {
                if resource["kind"] == "texture" {
                    let read = resource["attachment"]
                        .as_str()
                        .context("Missing texture attachment")?;
                    ensure!(
                        outputs.iter().all(|&output| output != read
                            && pack
                                .loaded_outputs
                                .get(output)
                                .is_none_or(|previous| previous != read)),
                        "{name} samples a live render target"
                    );
                }
            }
            let attrs = geometry.then(|| terrain_attributes(program)).transpose()?;
            let uniform_bytes = number(&program.info["uniform_bytes"])? as usize;
            let uniforms: Vec<_> = program.info["uniforms"]
                .as_array()
                .context("Missing uniform layout")?
                .iter()
                .map(|field| {
                    let uniform = field["name"].as_str().context("Missing uniform name")?;
                    let start = number(&field["offset"])? as usize;
                    let bytes = uniform_size(uniform)
                        .with_context(|| format!("Missing host input {name}.{uniform}"))?;
                    ensure!(
                        bytes <= number(&field["slot_bytes"])? as usize
                            && start + bytes <= uniform_bytes,
                        "Invalid reflected uniform slot {name}.{uniform}"
                    );
                    Ok((uniform.to_owned(), start))
                })
                .collect::<Result<_>>()?;
            let mut mipmaps = pack.shadow.mipmaps.clone();
            mipmaps.extend(program.sampling.mipmaps.iter().cloned());
            let mut linear = pack.shadow.linear.clone();
            linear.insert("noisetex".into());
            linear.extend(program.sampling.linear.iter().cloned());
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
                    depth: geometry.then_some(DEPTH),
                    blend_first: name == "gbuffers_water",
                    uniform_data: None,
                    mipmaps: &mipmaps,
                    linear: &linear,
                },
            )?;
            let mut before = Vec::new();
            for buffer in &program.sampling.mipmaps {
                if generated.insert(buffer)
                    && let Some(image) = textures.get(buffer)
                {
                    before.extend(transfers.mips(image, false));
                }
            }
            let colors = outputs
                .into_iter()
                .filter(|&n| n != SURFACE)
                .map(|n| {
                    (
                        mip_view(&textures[n], 0),
                        pack.loaded_outputs.contains_key(n),
                    )
                })
                .collect();
            let vertices = if geometry {
                None
            } else {
                Some(fullscreen_vertices(device, program)?)
            };
            passes.push(Pass {
                name: name.into(),
                gpu,
                uniforms,
                colors,
                vertices,
                before,
            });
        }
        let terrain = pack
            .programs
            .iter()
            .find(|program| program.info["name"] == "gbuffers_terrain")
            .context("Missing terrain program")?;
        let entity_gbuffer = EntityGbuffer::new(renderer, terrain, &formats)?;
        let water = passes.iter().any(|pass| pass.name == "gbuffers_water");
        let mut pipeline = Self {
            pack,
            dimension,
            passes,
            shadow_depth: mip_view(shadow_depth, 0),
            terrain_depth: mip_view(&terrain_depth, 0),
            opaque_shadow_copy,
            shadow_mips,
            shadow_water_indices: BTreeMap::new(),
            opaque_copy,
            scene_copy,
            native_depth: NativeDepth::new(device, &textures[OPAQUE_DEPTH]),
            entity_gbuffer,
            water,
            previous: None,
            started: Instant::now(),
            #[cfg(test)]
            debug_sunlight: textures.get("color5_composite1").cloned(),
            #[cfg(test)]
            debug_camera_depths: [
                textures[OPAQUE_DEPTH].clone(),
                textures[SCENE_DEPTH].clone(),
            ],
            #[cfg(test)]
            debug_shadow_depths: [textures[SHADOW_RAW].clone(), shadow_depth.clone()],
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
    }

    pub fn update(&mut self, renderer: &Renderer, camera: &Camera) {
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
            position: camera.precise_position().as_vec3(),
        };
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
        let light = if sun_angle < 0.5 { sun } else { -sun };
        let distance = self.pack.shadow.distance;
        let interval = self.pack.shadow.interval;
        let correction = if interval > 0. {
            let origin = camera.precise_position();
            ((origin / f64::from(interval)).round() * f64::from(interval) - origin).as_vec3()
        } else {
            Vec3::ZERO
        };
        let shadow_view = Mat4::look_to_rh(light * 256., -light, tilt * Vec3::X)
            * Mat4::from_translation(-correction);
        let shadow_projection =
            Mat4::orthographic_rh_gl(-distance, distance, -distance, distance, -256., 768.);
        let frame = Frame {
            current,
            previous: previous.map_or(current, |history| history.transforms),
            shadow_view,
            shadow_projection,
            sun,
            angle: sun_angle,
            time: environment.time.rem_euclid(24000) as i32,
            elapsed: self.started.elapsed().as_secs_f32() % 3600.,
            rain: environment.rain,
            wetness,
            sky: Vec4::from_array(renderer.sky_color).truncate(),
            fog: Vec4::from_array(renderer.fog_color),
            eye_light: eye_target.map(|value| value as i32),
            smoothed_eye_light: smoothed_eye_light.map(|value| value.round() as i32),
            eye_fluid: i32::from(environment.eye_fluid),
            held_light: i32::from(environment.held_light),
            width,
            height,
            far,
            atlas_size: [
                renderer.atlas_texture.width() as i32,
                renderer.atlas_texture.height() as i32,
            ],
        };
        for pass in &self.passes {
            frame.write(pass, &renderer.queue);
        }
        self.previous = Some(History {
            transforms: current,
            at: now,
            eye_light,
            smoothed_eye_light,
            wetness,
        });
    }

    pub(super) fn composes_entities(&self) -> bool {
        self.entity_gbuffer.is_some()
    }

    pub(super) fn restore_world_depth(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
    ) {
        self.native_depth.encode(encoder, target);
    }

    pub fn encode(
        &self,
        renderer: &Renderer,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) {
        for pass in &self.passes {
            match pass.name.as_str() {
                "shadow" => {
                    pass.encode(
                        encoder,
                        view,
                        Some(&self.shadow_depth),
                        renderer,
                        SceneDraw::Shadow {
                            terrain: self.pack.shadow.draw_terrain,
                            range: self
                                .pack
                                .shadow
                                .cull_terrain
                                .then_some(self.pack.shadow.distance),
                        },
                    );
                    self.opaque_shadow_copy.encode(encoder);
                    if let Some(vertices) = &renderer.water_mesh.vertices
                        && !self.shadow_water_indices.is_empty()
                    {
                        let mut water = pass.begin(encoder, view, Some(&self.shadow_depth), true);
                        for (key, indices) in &self.shadow_water_indices {
                            let Some(entry) = renderer.water.entries.get(key) else {
                                continue;
                            };
                            if self.pack.shadow.cull_terrain
                                && entry.source.bounds.is_some_and(|bounds| {
                                    !shadow_chunk_visible(
                                        bounds,
                                        renderer.camera_position,
                                        self.pack.shadow.distance,
                                    )
                                })
                            {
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
                        SceneDraw::Terrain(self.entity_gbuffer.as_ref()),
                    );
                    self.opaque_copy.encode(encoder);
                    if !self.water {
                        self.scene_copy.encode(encoder);
                    }
                }
                "gbuffers_water" => {
                    pass.encode(
                        encoder,
                        view,
                        Some(&self.terrain_depth),
                        renderer,
                        SceneDraw::Water,
                    );
                    self.scene_copy.encode(encoder);
                }
                _ => pass.encode(encoder, view, None, renderer, SceneDraw::Fullscreen),
            }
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

fn fullscreen_vertices(device: &wgpu::Device, program: &Program) -> Result<wgpu::Buffer> {
    let (stride, _) = packed_attributes(&program.info)?;
    let attributes = program.info["attributes"]
        .as_array()
        .context("Missing fullscreen layout")?;
    let mut data = Vec::<f32>::with_capacity(3 * stride as usize / 4);
    for (x, y) in [(0., 0.), (2., 0.), (0., 2.)] {
        for attr in attributes {
            match attr["name"].as_str() {
                Some("position") => data.extend([x * 2. - 1., y * 2. - 1., 0., 1.]),
                Some("texcoord0") => data.extend([x, y, 0., 1.]),
                Some("vertexColor") => data.extend([1.; 4]),
                Some("vertexNormal") => data.extend([0., 0., 1.]),
                Some("lightcoord") => data.extend([0., 1., 0., 1.]),
                _ => bail!("Unsupported fullscreen attribute {}", attr["name"]),
            }
        }
    }
    Ok(
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Prism fullscreen triangle"),
            contents: bytemuck::cast_slice(&data),
            usage: wgpu::BufferUsages::VERTEX,
        }),
    )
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
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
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

    fn draw(&self, renderer: &Renderer, pass: &mut wgpu::RenderPass<'_>) {
        if renderer.entities.count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &renderer.bindings, &[]);
            pass.set_bind_group(1, &self.bindings, &[]);
            draw_dynamic(pass, &renderer.entities);
        }
    }
}

struct NativeDepth {
    pipeline: wgpu::RenderPipeline,
    source: wgpu::BindGroup,
    adjustment: wgpu::Buffer,
}

impl NativeDepth {
    fn new(device: &wgpu::Device, opaque: &wgpu::Texture) -> Self {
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
        let source = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Prism opaque depth for native draws"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&mip_view(opaque, 0)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: adjustment.as_entire_binding(),
                },
            ],
        });
        Self {
            pipeline,
            source,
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

    fn encode(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Restore native world depth"),
            depth_stencil_attachment: Some(depth_attachment(target)),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.source, &[]);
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
