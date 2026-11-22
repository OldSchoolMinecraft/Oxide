//! Procedural heightfield -> three G-buffer attachments -> HDR light -> tone map.
use super::{texture, vertices};
use prism_core::{Result, ShaderStage};
use prism_gpu::{Gpu, wgpu};
use prism_parser::{ParseOptions, SourceLoader};
use wgpu::util::DeviceExt;
fn height(x: f32, z: f32) -> f32 {
    0.15 + 0.85 * (-2.8 * ((x + 0.15).powi(2) + (z - 0.1).powi(2))).exp()
        + 0.1 * (x * 7.).sin() * (z * 5.).cos()
}
fn mesh() -> Vec<f32> {
    let mut out = Vec::new();
    for z in 0..32 {
        for x in 0..32 {
            for (dx, dz) in [(0, 0), (0, 1), (1, 1), (0, 0), (1, 1), (1, 0)] {
                let x = (x + dx) as f32 / 16. - 1.;
                let z = (z + dz) as f32 / 16. - 1.;
                let e = 0.002;
                let n = normalize([
                    height(x - e, z) - height(x + e, z),
                    2. * e,
                    height(x, z - e) - height(x, z + e),
                ]);
                out.extend([
                    x,
                    height(x, z),
                    z,
                    n[0],
                    n[1],
                    n[2],
                    (x + 1.) * 0.5,
                    (z + 1.) * 0.5,
                ]);
            }
        }
    }
    out
}
fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.map(|x| x / l)
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
/// Column-major orthographic view with Vulkan's 0..1 depth convention.
fn projection(eye: [f32; 3], center: [f32; 3], extent: f32) -> [f32; 16] {
    let f = normalize(std::array::from_fn(|i| center[i] - eye[i]));
    let r = normalize(cross(f, [0., 1., 0.]));
    let u = cross(r, f);
    let far = 10.;
    [
        r[0] / extent,
        u[0] / extent,
        f[0] / far,
        0.,
        r[1] / extent,
        u[1] / extent,
        f[1] / far,
        0.,
        r[2] / extent,
        u[2] / extent,
        f[2] / far,
        0.,
        -dot(r, eye) / extent,
        -dot(u, eye) / extent,
        -dot(f, eye) / far,
        1.,
    ]
}
fn uniform(gpu: &Gpu, data: &[f32]) -> wgpu::Buffer {
    gpu.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Prism dynamic uniforms"),
            contents: &data
                .iter()
                .flat_map(|f| f.to_ne_bytes())
                .collect::<Vec<_>>(),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        })
}
fn group(
    gpu: &Gpu,
    pipeline: &wgpu::RenderPipeline,
    entries: &[wgpu::BindGroupEntry<'_>],
) -> wgpu::BindGroup {
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Prism deferred resources"),
        layout: &pipeline.get_bind_group_layout(0),
        entries,
    })
}
fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}
fn attachment(view: &wgpu::TextureView) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        },
    })
}
pub(super) fn render(gpu: &Gpu, size: u32, shadows: bool, post: bool) -> Result<Vec<u8>> {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/shaders/deferred");
    let loader = SourceLoader::new(&root)?;
    let options = ParseOptions::default();
    let compile = |name: &str, stage| prism_compiler::compile(loader.load(name)?, stage, &options);
    let vs = compile("terrain.vert", ShaderStage::Vertex)?;
    let fs = compile("terrain.frag", ShaderStage::Fragment)?;
    let shadow_vs = compile("shadow.vert", ShaderStage::Vertex)?;
    let fullscreen = compile("fullscreen.vert", ShaderStage::Vertex)?;
    let lighting = compile("lighting.frag", ShaderStage::Fragment)?;
    let attributes = wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2];
    let buffers = [wgpu::VertexBufferLayout {
        array_stride: 32,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attributes,
    }];
    let formats = [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureFormat::Rgba16Float,
    ];
    let terrain = gpu.graphics_pipeline_targets(&vs, Some(&fs), &formats, true, &buffers)?;
    let shadow = gpu.graphics_pipeline(&shadow_vs, None, None, true, &buffers)?;
    let light = gpu.graphics_pipeline(
        &fullscreen,
        Some(&lighting),
        Some(wgpu::TextureFormat::Rgba16Float),
        false,
        &[],
    )?;
    // The runtime owns the pipeline and layout-dependent bindings as one bundle.
    let mut cache = prism_runtime::ShaderCache::new(8)?;
    let post_uniform = uniform(gpu, &[if post { 1. } else { 0. }, 0., 0., 0.]);
    let scene_usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    let gbuffer = formats.map(|format| texture(gpu, size, format, scene_usage));
    let views = gbuffer
        .each_ref()
        .map(|t| t.create_view(&Default::default()));
    let depth = texture(gpu, size, wgpu::TextureFormat::Depth32Float, scene_usage);
    let depth_view = depth.create_view(&Default::default());
    let shadow_map = texture(gpu, size, wgpu::TextureFormat::Depth32Float, scene_usage);
    let shadow_view = shadow_map.create_view(&Default::default());
    let hdr = texture(gpu, size, wgpu::TextureFormat::Rgba16Float, scene_usage);
    let hdr_view = hdr.create_view(&Default::default());
    let output = texture(
        gpu,
        size,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let output_view = output.create_view(&Default::default());
    let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        ..Default::default()
    });
    let compare = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    });
    let camera = uniform(gpu, &projection([2.8, 2.6, 3.2], [0., 0.25, 0.], 1.55));
    let light_matrix = projection([-3.2, 4.8, -2.4], [0., 0.2, 0.], 1.7);
    let light_camera = uniform(gpu, &light_matrix);
    let mut light_data = light_matrix.to_vec();
    light_data.extend([if shadows { 1. } else { 0. }, 0., 0., 0.]);
    let light_uniform = uniform(gpu, &light_data);
    let albedo = texture(
        gpu,
        2,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    );
    gpu.queue.write_texture(
        albedo.as_image_copy(),
        &[
            110, 160, 65, 255, 70, 110, 35, 255, 70, 110, 35, 255, 110, 160, 65, 255,
        ],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(8),
            rows_per_image: Some(2),
        },
        albedo.size(),
    );
    let albedo_view = albedo.create_view(&Default::default());
    let terrain_group = group(
        gpu,
        &terrain,
        &[
            entry(0, camera.as_entire_binding()),
            entry(1, wgpu::BindingResource::TextureView(&albedo_view)),
            entry(2, wgpu::BindingResource::Sampler(&sampler)),
        ],
    );
    let shadow_group = group(gpu, &shadow, &[entry(0, light_camera.as_entire_binding())]);
    let light_group = group(
        gpu,
        &light,
        &[
            entry(0, wgpu::BindingResource::TextureView(&views[0])),
            entry(1, wgpu::BindingResource::TextureView(&views[1])),
            entry(2, wgpu::BindingResource::TextureView(&views[2])),
            entry(3, wgpu::BindingResource::Sampler(&sampler)),
            entry(4, wgpu::BindingResource::TextureView(&shadow_view)),
            entry(5, wgpu::BindingResource::Sampler(&compare)),
            entry(6, light_uniform.as_entire_binding()),
        ],
    );
    let build_post = |vertex: &prism_ir::ShaderModule, fragment: &prism_ir::ShaderModule| {
        let pipeline = gpu.graphics_pipeline(
            vertex,
            Some(fragment),
            Some(wgpu::TextureFormat::Rgba8Unorm),
            false,
            &[],
        )?;
        let bindings = group(
            gpu,
            &pipeline,
            &[
                entry(0, wgpu::BindingResource::TextureView(&hdr_view)),
                entry(1, wgpu::BindingResource::Sampler(&sampler)),
                entry(2, post_uniform.as_entire_binding()),
            ],
        );
        Ok((pipeline, bindings))
    };
    let mut live = prism_runtime::LiveGraphics::load(
        loader,
        ["fullscreen.vert".into(), "post.frag".into()],
        options,
        &mut cache,
        build_post,
    )?;
    // No-change polling exercises the same transaction applications call each frame.
    assert!(!live.poll(&mut cache, build_post)?);
    let data = mesh();
    let geometry = vertices(gpu, &data);
    let count = (data.len() / 8) as u32;
    let passes = [
        prism_api::Pass {
            name: "shadow".into(),
            after: vec![],
        },
        prism_api::Pass {
            name: "terrain".into(),
            after: vec![],
        },
        prism_api::Pass {
            name: "lighting".into(),
            after: vec!["shadow".into(), "terrain".into()],
        },
        prism_api::Pass {
            name: "post".into(),
            after: vec!["lighting".into()],
        },
    ];
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    for index in prism_api::schedule(&passes)? {
        let colors = match index {
            1 => views.iter().map(attachment).collect::<Vec<_>>(),
            2 => vec![attachment(&hdr_view)],
            3 => vec![attachment(&output_view)],
            _ => vec![],
        };
        let depth = match index {
            0 => Some(&shadow_view),
            1 => Some(&depth_view),
            _ => None,
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(&passes[index].name),
            color_attachments: &colors,
            depth_stencil_attachment: depth.map(|view| wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        let (pipeline, bindings) = match index {
            0 => (&shadow, &shadow_group),
            1 => (&terrain, &terrain_group),
            2 => (&light, &light_group),
            _ => (&live.current().0, &live.current().1),
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bindings, &[]);
        if index < 2 {
            pass.set_vertex_buffer(0, geometry.slice(..));
            pass.draw(0..count, 0..1);
        } else {
            pass.draw(0..3, 0..1);
        }
    }
    gpu.queue.submit([encoder.finish()]);
    gpu.read_rgba8(&output)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires Vulkan device"]
    fn heightfield_deferred_post_and_shadows() -> Result<()> {
        let gpu = Gpu::request(prism_gpu::Backend::Vulkan)?;
        let plain = render(&gpu, 96, false, false)?;
        let mapped = render(&gpu, 96, false, true)?;
        let shadowed = render(&gpu, 96, true, true)?;
        assert_eq!(plain.len(), 96 * 96 * 4);
        assert!(shadowed.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        let changed = plain.iter().zip(&mapped).filter(|(a, b)| a != b).count();
        let darkened = mapped
            .as_chunks::<4>()
            .0
            .iter()
            .zip(shadowed.as_chunks::<4>().0)
            .filter(|(a, b)| a[1] > b[1].saturating_add(8))
            .count();
        assert!(changed > 1000, "postprocessing had no visible effect");
        assert!(darkened > 10, "terrain shadows absent: {darkened}");
        assert!(
            shadowed.as_chunks::<4>().0.iter().any(|p| p[1] > p[2] + 20),
            "terrain not visible"
        );
        println!(
            "Deferred heightfield: post changed {changed} channels, shadows darkened {darkened} pixels on {}",
            gpu.adapter_info.name
        );
        Ok(())
    }
}

#[cfg(test)]
mod reload_tests {
    use super::*;
    #[test]
    #[ignore = "requires Vulkan"]
    fn failed_gpu_reload_preserves_pixels_and_retries() -> Result<()> {
        let gpu = Gpu::request(prism_gpu::Backend::Vulkan)?;
        let dir = tempfile::tempdir()?;
        let vertex = "#version 450\nvoid main(){vec2 p=vec2(float((gl_VertexIndex<<1)&2),float(gl_VertexIndex&2));gl_Position=vec4(p*2.0-1.0,0,1);}";
        let fragment =
            "#version 450\nlayout(location=0) out vec4 color;void main(){color=vec4(1,0,0,1);}";
        std::fs::write(dir.path().join("v"), vertex)?;
        std::fs::write(dir.path().join("f"), fragment)?;
        let mut cache = prism_runtime::ShaderCache::new(8)?;
        let build = |v: &prism_ir::ShaderModule, f: &prism_ir::ShaderModule| {
            gpu.graphics_pipeline(
                v,
                Some(f),
                Some(wgpu::TextureFormat::Rgba8Unorm),
                false,
                &[],
            )
        };
        let mut live = prism_runtime::LiveGraphics::load(
            SourceLoader::new(dir.path())?,
            ["v".into(), "f".into()],
            ParseOptions::default(),
            &mut cache,
            build,
        )?;
        let draw = |pipeline: &wgpu::RenderPipeline| -> Result<Vec<u8>> {
            let target = texture(
                &gpu,
                8,
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            );
            let view = target.create_view(&Default::default());
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            {
                let attachments = [attachment(&view)];
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &attachments,
                    ..Default::default()
                });
                pass.set_pipeline(pipeline);
                pass.draw(0..3, 0..1);
            }
            gpu.queue.submit([encoder.finish()]);
            gpu.read_rgba8(&target)
        };
        let red = draw(live.current())?;
        assert_eq!(&red[..4], &[255, 0, 0, 255]);
        std::fs::write(
            dir.path().join("f"),
            "#version 450\nlayout(location=1) in vec3 missing;layout(location=0) out vec4 color;void main(){color=vec4(missing,1);}",
        )?;
        assert!(live.poll(&mut cache, build).is_err());
        assert_eq!(live.revision(), 0);
        assert_eq!(draw(live.current())?, red);
        std::fs::write(
            dir.path().join("f"),
            fragment.replace("vec4(1,0,0,1)", "vec4(0,1,0,1)"),
        )?;
        assert!(live.poll(&mut cache, build)?);
        assert_eq!(live.revision(), 1);
        assert_eq!(&draw(live.current())?[..4], &[0, 255, 0, 255]);
        Ok(())
    }
}
