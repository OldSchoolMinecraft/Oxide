use super::*;

const SHADOW_RES: u32 = 64;
const SHADOW_LEVELS: u32 = 5;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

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

fn mip_view(texture: &wgpu::Texture, level: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        base_mip_level: level,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

fn fullscreen_pipeline(
    device: &wgpu::Device,
    fragment: &str,
    color: Option<wgpu::TextureFormat>,
) -> wgpu::RenderPipeline {
    let vertex = r#"
        @vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
            return vec4(f32((index << 1u) & 2u) * 2.0 - 1.0, f32(index & 2u) * 2.0 - 1.0, 0.0, 1.0);
        }"#;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Shadow depth fixture"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                "{vertex}
{fragment}"
            )
            .into(),
        ),
    });
    let targets: Vec<_> = color
        .map(|format| Some(wgpu::ColorTargetState::from(format)))
        .into_iter()
        .collect();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Shadow depth fixture"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: color.is_none().then_some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn generate_depth_mips(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    shadow_depth: &wgpu::Texture,
) {
    let downsample = fullscreen_pipeline(
        device,
        r#"
        @group(0) @binding(0) var source: texture_depth_2d;
        @fragment fn fs(@builtin(position) pixel: vec4<f32>) -> @builtin(frag_depth) f32 {
            let p = vec2<i32>(pixel.xy) * 2;
            return 0.25 * (textureLoad(source, p, 0) +
                textureLoad(source, p + vec2(1, 0), 0) +
                textureLoad(source, p + vec2(0, 1), 0) +
                textureLoad(source, p + vec2(1, 1), 0));
        }"#,
        None,
    );
    for level in 1..shadow_depth.mip_level_count() {
        let source = mip_view(shadow_depth, level - 1);
        let target = mip_view(shadow_depth, level);
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &downsample.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&source),
            }],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            depth_stencil_attachment: Some(depth_attachment(&target)),
            ..Default::default()
        });
        pass.set_pipeline(&downsample);
        pass.set_bind_group(0, &bindings, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn probe_shadow(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
    shadow: &wgpu::Texture,
    colors: &[wgpu::Texture],
) -> Result<Vec<[u8; 4]>> {
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let output = test_texture(device, "Shadow comparison readback", SHADOW_RES, 1, format);
    let base = mip_view(shadow, 0);
    let mip = mip_view(shadow, 4);
    let comparison = device.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    });
    let shadow_color = colors[0].create_view(&Default::default());
    let shadow_normal = colors[1].create_view(&Default::default());
    let fragment = format!(
        r#"
        @group(0) @binding(0) var base: texture_depth_2d;
        @group(0) @binding(1) var mip: texture_depth_2d;
        @group(0) @binding(2) var cmp: sampler_comparison;
        @group(0) @binding(3) var shadow_color: texture_2d<f32>;
        @group(0) @binding(4) var shadow_normal: texture_2d<f32>;
        @fragment fn fs(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {{
            let uv = pixel.xy / {SHADOW_RES}.0;
            let pos = vec2<i32>(pixel.xy);
            let wrote_colors = textureLoad(shadow_color, pos, 0).a > 0.5 &&
                               textureLoad(shadow_normal, pos, 0).a > 0.5;
            return vec4(textureSampleCompareLevel(base, cmp, uv, 0.8),
                        textureSampleCompareLevel(mip, cmp, uv, 0.999),
                        textureSampleCompareLevel(base, cmp, uv, 0.6),
                        select(0.0, 1.0, wrote_colors));
        }}"#
    );
    let probe = fullscreen_pipeline(device, &fragment, Some(format));
    let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &probe.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&base),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&mip),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&comparison),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&shadow_color),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&shadow_normal),
            },
        ],
    });
    let view = output.create_view(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(color_attachment(&view))],
            ..Default::default()
        });
        pass.set_pipeline(&probe);
        pass.set_bind_group(0, &bindings, &[]);
        pass.draw(0..3, 0..1);
    }
    read_32bit_texels(device, queue, encoder, &output)
}

pub(super) fn read_32bit_texels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
    texture: &wgpu::Texture,
) -> Result<Vec<[u8; 4]>> {
    ensure!(
        matches!(
            texture.format(),
            wgpu::TextureFormat::Rgba8Unorm
                | wgpu::TextureFormat::R32Float
                | wgpu::TextureFormat::Depth32Float
        ),
        "Expected a 32-bit texture"
    );
    let row_bytes = texture.width() * 4;
    let stride = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(stride * texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut source = texture.as_image_copy();
    if texture.format() == wgpu::TextureFormat::Depth32Float {
        source.aspect = wgpu::TextureAspect::DepthOnly;
    }
    encoder.copy_texture_to_buffer(
        source,
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(texture.height()),
            },
        },
        texture.size(),
    );
    let submission = queue.submit([encoder.finish()]);
    let (sender, receiver) = mpsc::sync_channel(1);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    let timeout = Duration::from_secs(20);
    device.poll(wgpu::PollType::Wait {
        submission_index: Some(submission),
        timeout: Some(timeout),
    })?;
    receiver.recv_timeout(timeout)??;
    let mapped = slice.get_mapped_range()?;
    Ok(mapped
        .chunks_exact(stride as usize)
        .flat_map(|row| {
            bytemuck::cast_slice::<u8, [u8; 4]>(&row[..row_bytes as usize])
                .iter()
                .copied()
        })
        .collect())
}

const NEAR: f32 = 0.01;
const FAR: f32 = 60.;

fn scene_matrices() -> (glam::Mat4, glam::Mat4) {
    use glam::{Mat4, Vec3};
    (
        Mat4::look_at_rh(Vec3::Y * 20., Vec3::ZERO, Vec3::Z),
        Mat4::orthographic_rh_gl(-16., 16., -16., 16., NEAR, FAR),
    )
}

fn scene_uniforms(pass: &Value, origin: glam::Vec3, fullscreen: bool) -> Result<Vec<u8>> {
    use glam::{Mat3, Mat4, Vec3};
    let (view, projection) = scene_matrices();
    let mut data = vec![0; number(&pass["uniform_bytes"])? as usize];
    for uniform in pass["uniforms"]
        .as_array()
        .context("Missing shadow uniforms")?
    {
        let start = number(&uniform["offset"])? as usize;
        let values = match uniform["name"].as_str().context("Missing uniform name")? {
            "cameraPosition" => origin.to_array().to_vec(),
            "modelViewMatrix" | "projectionMatrix" if fullscreen => {
                Mat4::IDENTITY.to_cols_array().to_vec()
            }
            "modelViewMatrix" | "shadowModelView" | "gbufferModelView" => {
                view.to_cols_array().to_vec()
            }
            "shadowModelViewInverse" | "gbufferModelViewInverse" => {
                view.inverse().to_cols_array().to_vec()
            }
            "normalMatrix" => Mat3::from_mat4(view)
                .to_cols_array_2d()
                .into_iter()
                .flat_map(|[x, y, z]| [x, y, z, 0.])
                .collect(),
            "projectionMatrix" | "shadowProjection" | "gbufferProjection" => {
                projection.to_cols_array().to_vec()
            }
            "shadowProjectionInverse" | "gbufferProjectionInverse" => {
                projection.inverse().to_cols_array().to_vec()
            }
            "textureMatrix0" | "textureMatrix1" => Mat4::IDENTITY.to_cols_array().to_vec(),
            "eyeAltitude" => vec![origin.y],
            "aspectRatio" => vec![1.],
            "near" => vec![NEAR],
            "far" => vec![FAR],
            "viewWidth" | "viewHeight" => vec![SHADOW_RES as f32],
            "sunPosition" | "upPosition" => Vec3::Z.to_array().to_vec(),
            "moonPosition" => Vec3::NEG_Z.to_array().to_vec(),
            "skyColor" => vec![0.5, 0.7, 1.],
            "eyeBrightness" | "eyeBrightnessSmooth" => vec![f32::from_bits(0), f32::from_bits(240)],
            "worldTime" => vec![f32::from_bits(6000)],
            "sunAngle" | "wetness" | "isEyeInWater" | "heldBlockLightValue" | "fogMode" => continue,
            "frameTimeCounter" | "rainStrength" | "fixedFogColor" | "fogStart" | "fogEnd"
            | "fogScale" | "fogDensity" => continue,
            name => bail!("Unexpected shadow uniform {name}"),
        };
        let bytes = bytemuck::cast_slice(&values);
        data[start..start + bytes.len()].copy_from_slice(bytes);
    }
    Ok(data)
}

fn shadow_vertices(mesh: &Mesh, pass: &Value, origin: glam::Vec3) -> Result<Vec<f32>> {
    let attributes = pass["attributes"]
        .as_array()
        .context("Missing shadow inputs")?;
    let mut data = Vec::new();
    let (quads, remainder) = mesh.vertices.as_chunks::<4>();
    ensure!(remainder.is_empty(), "Expected quads for the stone fixture");
    for quad in quads {
        let relative = |index: usize| {
            (glam::Vec3::from_array(quad[index].position) - origin)
                + glam::Vec3::from_array(quad[index].position_low)
        };
        let normal = (relative(1) - relative(0))
            .cross(relative(2) - relative(0))
            .normalize();
        for (index, vertex) in quad.iter().enumerate() {
            let shade = vertex.lit_shade(0, 0);
            for attribute in attributes {
                match attribute["name"]
                    .as_str()
                    .context("Missing attribute name")?
                {
                    "position" => data.extend(relative(index).extend(1.).to_array()),
                    "vertexNormal" => data.extend(normal.to_array()),
                    "vertexColor" => data.extend([
                        vertex.tint[0] * shade,
                        vertex.tint[1] * shade,
                        vertex.tint[2] * shade,
                        1.,
                    ]),
                    "mc_Entity" => data.extend([f32::from(crate::block::STONE), 0., 0., 1.]),
                    "lightcoord" => data.extend([0., 1., 0., 1.]),
                    "texcoord0" => data.extend([
                        (vertex.atlas_tile() as f32 % 16. + vertex.uv[0]) / 16.,
                        ((vertex.atlas_tile() / 16) as f32 + vertex.uv[1]) / 16.,
                        0.,
                        1.,
                    ]),
                    name => bail!("Unexpected shadow attribute {name}"),
                }
            }
        }
    }
    Ok(data)
}

#[test]
#[ignore = "GPU/converter: set OXIDE_TEST_SEUS_ZIP, or OXIDE_TEST_SEUS_SHADOW and OXIDE_TEST_SEUS_COMPOSITE to existing imports"]
fn seus_shadow_maps_feed_composite1() -> Result<()> {
    // The shadow import uses offscreen GL clip space and the legacy alpha
    // cutoff. composite1 reads raw depth copies and writes 8-bit sunlight.
    let existing = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let generated;
    let (artifact, composite) = match (
        existing("OXIDE_TEST_SEUS_SHADOW"),
        existing("OXIDE_TEST_SEUS_COMPOSITE"),
    ) {
        (Some(shadow), Some(composite)) => (shadow, composite),
        _ => {
            generated = imports::Imports::from_environment("shadow")?;
            (
                generated.import(
                    "",
                    "shadow",
                    &[],
                    serde_json::json!({"clip_space":"opengl_offscreen","alpha_cutoff":0.1}),
                )?,
                generated.import(
                    "",
                    "composite1",
                    &[
                        ("depthtex1", "r32float"),
                        ("shadowtex1", "r32float"),
                        ("output3", "rgba8unorm"),
                    ],
                    serde_json::json!({"clip_space":"opengl_offscreen"}),
                )?,
            )
        }
    };
    let manifest: Value = serde_json::from_slice(&std::fs::read(artifact.join("manifest.json"))?)?;
    let pass = &manifest["passes"][0];
    assert_eq!(pass["name"], "shadow");
    let (_, _, _, device, queue) =
        pollster::block_on(open_gpu(None, GraphicsBackend::Vulkan, false, None))?;
    let mut terrain = crate::terrain::Terrain::empty();
    terrain.chunks.insert((0, 0), crate::chunk::Chunk::new());
    let caster = glam::IVec3::new(8, 64, 8);
    terrain.set_remote_block(caster, crate::block::STONE, 0);
    let mesh = Mesh::build(&terrain);
    assert_eq!(mesh.indices.len(), 36);
    let origin = caster.as_vec3() + glam::Vec3::new(0.5, 0., -0.5);
    let uniform_data = scene_uniforms(pass, origin, false)?;
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Beta terrain shadow caster"),
        usage: wgpu::BufferUsages::VERTEX,
        contents: bytemuck::cast_slice(&shadow_vertices(&mesh, pass, origin)?),
    });
    let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        usage: wgpu::BufferUsages::INDEX,
        contents: bytemuck::cast_slice(&mesh.indices),
    });
    let depth = test_texture(&device, "SEUS shadow map", SHADOW_RES, SHADOW_LEVELS, DEPTH);
    let color_textures: Vec<_> = pass["writes"]
        .as_array()
        .context("Missing shadow color targets")?
        .iter()
        .map(|write| -> Result<_> {
            let name = write
                .as_str()
                .context("Expected shadow color attachment name")?;
            let format = texture_format(
                manifest["attachments"][name]
                    .as_str()
                    .context("Missing shadow color format")?,
            )?;
            Ok(test_texture(&device, name, SHADOW_RES, 1, format))
        })
        .collect::<Result<_>>()?;
    assert_eq!(color_textures.len(), 2);
    let colors: Vec<_> = color_textures
        .iter()
        .map(|texture| texture.create_view(&Default::default()))
        .collect();
    let atlas = Atlas::load(None, true)?;
    let noise = image::RgbaImage::new(64, 64);
    let transparent_atlas = image::RgbaImage::new(atlas.pixels.width(), atlas.pixels.height());
    let render = |tex: &image::RgbaImage| -> Result<wgpu::CommandEncoder> {
        let textures = [
            (
                "tex".to_owned(),
                asset_texture(&device, &queue, "Atlas fixture", std::slice::from_ref(tex)),
            ),
            (
                "noisetex".to_owned(),
                asset_texture(
                    &device,
                    &queue,
                    "Noise fixture",
                    std::slice::from_ref(&noise),
                ),
            ),
        ]
        .into();
        let linked = link_pass(
            &device,
            &artifact,
            pass,
            &manifest["attachments"],
            &textures,
            Some(DEPTH),
            Some(&uniform_data),
        )?;
        let mut encoder = device.create_command_encoder(&Default::default());
        let depth_view = mip_view(&depth, 0);
        let color_attachments: Vec<_> = colors
            .iter()
            .map(|view| Some(color_attachment(view)))
            .collect();
        {
            let mut render = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &color_attachments,
                depth_stencil_attachment: Some(depth_attachment(&depth_view)),
                ..Default::default()
            });
            render.set_pipeline(&linked.pipeline);
            for (index, group) in linked.bindings.iter().enumerate() {
                render.set_bind_group(index as u32, group, &[]);
            }
            render.set_vertex_buffer(0, vertices.slice(..));
            render.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            render.draw_indexed(0..mesh.indices.len() as u32, 0, 0..1);
        }
        generate_depth_mips(&device, &mut encoder, &depth);
        Ok(encoder)
    };
    let shadow = probe_shadow(
        &device,
        &queue,
        render(&atlas.pixels)?,
        &depth,
        &color_textures,
    )?;
    let empty = probe_shadow(
        &device,
        &queue,
        render(&transparent_atlas)?,
        &depth,
        &color_textures,
    )?;
    let (upper, lower) = shadow.split_at((SHADOW_RES * SHADOW_RES / 2) as usize);
    if upper.iter().any(|pixel| pixel[0] == 0) {
        bail!("Caster appeared in the wrong half of the GL-oriented image");
    }
    let occluded = lower
        .iter()
        .filter(|pixel| pixel[0] == 0 && pixel[2] == 255 && pixel[3] == 255)
        .count();
    let coarse = shadow.iter().filter(|pixel| pixel[1] == 0).count();
    assert!(
        occluded > 25,
        "Expected a caster between depths 0.6 and 0.8, got {occluded} pixels"
    );
    assert!(
        coarse > occluded,
        "Mip 4 must retain a coarser caster footprint"
    );
    assert!(
        empty.iter().all(|pixel| *pixel == [255, 255, 255, 0]),
        "Transparent atlas must leave depth clear"
    );
    println!("SEUS shadow caster covered {occluded} base pixels and {coarse} mip-4 pixels");
    {
        let input =
            CompositeFixture::new(&device, &queue, &composite, &depth, &color_textures, origin)?;
        let shadowed = input.render(&device, &queue, render(&atlas.pixels)?, &depth)?;
        let lit = input.render(&device, &queue, render(&transparent_atlas)?, &depth)?;
        let affected = shadowed
            .iter()
            .zip(&lit)
            .filter(|(shadow, lit)| shadow[0] < 64 && lit[0] > 200)
            .count();
        let minimum = shadowed.iter().map(|pixel| pixel[0]).min();
        let maximum = lit.iter().map(|pixel| pixel[0]).max();
        let biggest_delta = shadowed
            .iter()
            .zip(&lit)
            .map(|(shadow, lit)| i32::from(lit[0]) - i32::from(shadow[0]))
            .max();
        ensure!(
            affected > 0,
            "SEUS composite1 must report reduced sunlight with the caster present; min={minimum:?}, max={maximum:?}, delta={biggest_delta:?}; center {:?} -> {:?}",
            shadowed[SHADOW_RES as usize * SHADOW_RES as usize / 2 + SHADOW_RES as usize / 2],
            lit[SHADOW_RES as usize * SHADOW_RES as usize / 2 + SHADOW_RES as usize / 2],
        );
        println!(
            "SEUS composite1 measured {affected} pixels of reduced sunlight from the live shadow pass"
        );
    }

    Ok(())
}

struct CompositeFixture {
    pass: LinkedPass,
    receiver_vertices: wgpu::Buffer,
    targets: Vec<wgpu::Texture>,
    raw_shadow: wgpu::Texture,
    raw_depth_copy: wgpu::RenderPipeline,
}

impl CompositeFixture {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        artifact: &Path,
        shadow: &wgpu::Texture,
        shadow_colors: &[wgpu::Texture],
        origin: glam::Vec3,
    ) -> Result<Self> {
        let manifest: Value =
            serde_json::from_slice(&std::fs::read(artifact.join("manifest.json"))?)?;
        let pass = &manifest["passes"][0];
        ensure!(
            pass["name"] == "composite1",
            "Expected the SEUS lighting pass"
        );
        let formats = &manifest["attachments"];
        let raw_format = wgpu::TextureFormat::R32Float;
        let raw_shadow = test_texture(
            device,
            "Raw shadow depth",
            SHADOW_RES,
            SHADOW_LEVELS,
            raw_format,
        );
        let raw_depth_copy = fullscreen_pipeline(
            device,
            r#"
            @group(0) @binding(0) var source: texture_depth_2d;
            @fragment fn fs(@builtin(position) pixel: vec4<f32>) -> @location(0) f32 {
                return textureLoad(source, vec2<i32>(pixel.xy), 0);
            }"#,
            Some(raw_format),
        );

        let (view, projection) = scene_matrices();
        let receiver_depth =
            (projection * view).project_point3(glam::Vec3::NEG_Y * 8.).z * 0.5 + 0.5;
        // The receiver's G-buffer is controlled fixture data. Its depth is the GL
        // window depth of a horizontal plane below the real terrain caster.
        let mut textures = BTreeMap::from([
            ("shadow".to_owned(), shadow.clone()),
            ("shadowtex1".to_owned(), raw_shadow.clone()),
            ("shadowcolor".to_owned(), shadow_colors[0].clone()),
            ("shadowcolor1".to_owned(), shadow_colors[1].clone()),
        ]);
        let mut initialize = device.create_command_encoder(&Default::default());
        for (name, [r, g, b, a]) in [
            ("gcolor", [0.65, 0.65, 0.65, 1.]),
            ("gdepth", [1. / 255., 0., 1., 1.]),
            ("gaux2", [0.5, 0.5, 1., 1.]),
            ("gnormal", [0.5, 0.5, 1., 1.]),
            ("gaux1", [0.; 4]),
            ("gaux3", [0.; 4]),
            ("composite", [0.; 4]),
            ("gdepthtex", [f64::from(receiver_depth), 0., 0., 1.]),
            ("depthtex1", [f64::from(receiver_depth), 0., 0., 1.]),
            ("noisetex", [0.5, 0.6, 0.7, 1.]),
        ] {
            let format = texture_format(
                formats[name]
                    .as_str()
                    .context("Missing composite input format")?,
            )?;
            let levels = if name == "gaux1" { SHADOW_LEVELS } else { 1 };
            let texture = test_texture(device, name, SHADOW_RES, levels, format);
            for level in 0..levels {
                let view = mip_view(&texture, level);
                let mut color = color_attachment(&view);
                color.ops.load = wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a });
                initialize.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(color)],
                    ..Default::default()
                });
            }
            textures.insert(name.to_owned(), texture);
        }
        queue.submit([initialize.finish()]);

        let linked = link_pass(
            device,
            artifact,
            pass,
            formats,
            &textures,
            None,
            Some(&scene_uniforms(pass, origin, true)?),
        )?;
        let attributes = pass["attributes"]
            .as_array()
            .context("Missing fullscreen vertex attributes")?;
        let mut data = Vec::<f32>::new();
        for (x, y) in [(0., 0.), (2., 0.), (0., 2.)] {
            for attribute in attributes {
                match attribute["name"]
                    .as_str()
                    .context("Missing attribute name")?
                {
                    "position" => data.extend([x * 2. - 1., y * 2. - 1., 0., 1.]),
                    "texcoord0" => data.extend([x, y, 0., 1.]),
                    "vertexColor" => data.extend([1.; 4]),
                    "vertexNormal" => data.extend([0., 0., 1.]),
                    "lightcoord" => data.extend([0., 1., 0., 1.]),
                    name => bail!("Unexpected composite vertex attribute {name}"),
                }
            }
        }
        let receiver_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("SEUS composite fullscreen vertices"),
            contents: bytemuck::cast_slice(&data),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let targets: Vec<_> = pass["writes"]
            .as_array()
            .context("Missing composite outputs")?
            .iter()
            .map(|attachment| -> Result<_> {
                let name = attachment
                    .as_str()
                    .context("Expected composite output name")?;
                let format = texture_format(
                    formats[name]
                        .as_str()
                        .context("Missing composite output format")?,
                )?;
                Ok(test_texture(device, name, SHADOW_RES, 1, format))
            })
            .collect::<Result<_>>()?;
        ensure!(
            targets.len() == 4 && targets[3].format() == wgpu::TextureFormat::Rgba8Unorm,
            "Expected linear sunlight visibility in the fourth RGBA8 output"
        );
        Ok(Self {
            pass: linked,
            receiver_vertices,
            targets,
            raw_shadow,
            raw_depth_copy,
        })
    }

    fn render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut encoder: wgpu::CommandEncoder,
        shadow: &wgpu::Texture,
    ) -> Result<Vec<[u8; 4]>> {
        for level in 0..shadow.mip_level_count() {
            let source = mip_view(shadow, level);
            let target = mip_view(&self.raw_shadow, level);
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.raw_depth_copy.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&source),
                }],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(color_attachment(&target))],
                ..Default::default()
            });
            pass.set_pipeline(&self.raw_depth_copy);
            pass.set_bind_group(0, &bindings, &[]);
            pass.draw(0..3, 0..1);
        }

        let views: Vec<_> = self
            .targets
            .iter()
            .map(|texture| texture.create_view(&Default::default()))
            .collect();
        let colors: Vec<_> = views
            .iter()
            .map(|view| Some(color_attachment(view)))
            .collect();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &colors,
                ..Default::default()
            });
            pass.set_pipeline(&self.pass.pipeline);
            for (group, bindings) in self.pass.bindings.iter().enumerate() {
                pass.set_bind_group(group as u32, bindings, &[]);
            }
            pass.set_vertex_buffer(0, self.receiver_vertices.slice(..));
            pass.draw(0..3, 0..1);
        }
        read_32bit_texels(device, queue, encoder, &self.targets[3])
    }
}
