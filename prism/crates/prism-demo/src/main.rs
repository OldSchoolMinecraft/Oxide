//! Headless textured plane + directional light + real depth shadow pass.
mod deferred;
use prism_core::Result;
#[cfg(test)]
use prism_core::ShaderStage;
use prism_gpu::{Backend, Gpu, wgpu};
#[cfg(test)]
use prism_parser::{ParseOptions, SourceLoader};
use wgpu::util::DeviceExt;
fn vertices(gpu: &Gpu, data: &[f32]) -> wgpu::Buffer {
    let bytes: Vec<u8> = data.iter().flat_map(|f| f.to_ne_bytes()).collect();
    gpu.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("geometry"),
            contents: &bytes,
            usage: wgpu::BufferUsages::VERTEX,
        })
}
fn texture(
    gpu: &Gpu,
    size: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Prism target"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}
#[cfg(test)]
fn render_scene(gpu: &Gpu, size: u32, shadows: bool) -> Result<Vec<u8>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/shaders");
    let loader = SourceLoader::new(root)?;
    let options = ParseOptions::default();
    let vertex =
        prism_compiler::compile(loader.load("terrain.vert")?, ShaderStage::Vertex, &options)?;
    let fragment = prism_compiler::compile(
        loader.load("terrain.frag")?,
        ShaderStage::Fragment,
        &options,
    )?;
    let shadow_vertex =
        prism_compiler::compile(loader.load("shadow.vert")?, ShaderStage::Vertex, &options)?;
    let attributes = wgpu::vertex_attr_array![0 => Float32x2];
    let buffers = [wgpu::VertexBufferLayout {
        array_stride: 8,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attributes,
    }];
    let scene_pipeline = gpu.graphics_pipeline(
        &vertex,
        Some(&fragment),
        Some(wgpu::TextureFormat::Rgba8Unorm),
        false,
        &buffers,
    )?;
    let shadow_pipeline = gpu.graphics_pipeline(&shadow_vertex, None, None, true, &buffers)?;
    let plane = vertices(gpu, &[-1., -1., 1., -1., 1., 1., -1., -1., 1., 1., -1., 1.]);
    let occluder = vertices(gpu, &[-0.45, -0.4, 0.45, -0.4, 0., 0.5]);
    let identity: [f32; 16] = [
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
    ];
    let uniform: Vec<_> = identity.iter().flat_map(|f| f.to_ne_bytes()).collect();
    let camera = gpu
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("camera"),
            contents: &uniform,
            usage: wgpu::BufferUsages::UNIFORM,
        });
    let albedo = texture(
        gpu,
        2,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    );
    gpu.queue.write_texture(
        albedo.as_image_copy(),
        &[
            190, 220, 110, 255, 70, 110, 40, 255, 70, 110, 40, 255, 190, 220, 110, 255,
        ],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(8),
            rows_per_image: Some(2),
        },
        albedo.size(),
    );
    let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        ..Default::default()
    });
    let shadow = texture(
        gpu,
        size,
        wgpu::TextureFormat::Depth32Float,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let shadow_view = shadow.create_view(&Default::default());
    let shadow_sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    });
    let albedo_view = albedo.create_view(&Default::default());
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene resources"),
        layout: &scene_pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&albedo_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(&shadow_sampler),
            },
        ],
    });
    let target = texture(
        gpu,
        size,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let target_view = target.create_view(&Default::default());
    let passes = [
        prism_api::Pass {
            name: "shadow".into(),
            after: vec![],
        },
        prism_api::Pass {
            name: "scene".into(),
            after: vec!["shadow".into()],
        },
    ];
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    for pass in prism_api::schedule(&passes)? {
        if pass == 0 {
            let mut render = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow map"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            render.set_pipeline(&shadow_pipeline);
            render.set_vertex_buffer(0, occluder.slice(..));
            if shadows {
                render.draw(0..3, 0..1);
            }
        } else {
            let attachments = [Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })];
            let mut render = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lit textured plane"),
                color_attachments: &attachments,
                ..Default::default()
            });
            render.set_pipeline(&scene_pipeline);
            render.set_bind_group(0, &group, &[]);
            render.set_vertex_buffer(0, plane.slice(..));
            render.draw(0..6, 0..1);
        }
    }
    gpu.queue.submit([encoder.finish()]);
    gpu.read_rgba8(&target)
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let output = args.next().unwrap_or_else(|| "prism-demo.ppm".into());
    let backend = match args.next().as_deref().unwrap_or("vulkan") {
        "vulkan" => Backend::Vulkan,
        "dx12" => Backend::Dx12,
        _ => {
            return Err(prism_core::Error::new(
                "demo",
                "usage: prism-demo [OUTPUT.ppm] [vulkan|dx12]",
            ));
        }
    };
    if args.next().is_some() {
        return Err(prism_core::Error::new("demo", "unexpected arguments"));
    }
    let gpu = Gpu::request(backend)?;
    let pixels = deferred::render(&gpu, 256, true, true)?;
    let mut ppm = b"P6\n256 256\n255\n".to_vec();
    ppm.extend(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| p[..3].iter().copied()),
    );
    std::fs::write(&output, ppm)?;
    println!(
        "Rendered heightfield terrain, G-buffer, shadow map, HDR lighting and tone mapping on {} ({:?}) to {output}",
        gpu.adapter_info.name, gpu.adapter_info.backend
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a Vulkan device (hardware or software)"]
    fn vulkan_texturing_lighting_and_shadow_readback() -> Result<()> {
        let gpu = Gpu::request(Backend::Vulkan)?;
        let lit = render_scene(&gpu, 64, false)?;
        let shadowed = render_scene(&gpu, 64, true)?;
        assert_eq!(lit.len(), 64 * 64 * 4);
        let unaligned = render_scene(&gpu, 65, false)?;
        assert_eq!(unaligned.len(), 65 * 65 * 4);
        assert!(unaligned.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        assert!(
            lit.as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 255 && p[1] > 60)
        );
        let darker = lit
            .as_chunks::<4>()
            .0
            .iter()
            .zip(shadowed.as_chunks::<4>().0.iter())
            .filter(|(a, b)| b[1] + 20 < a[1])
            .count();
        assert!(
            (200..1200).contains(&darker),
            "expected localized triangle shadow, got {darker} pixels"
        );
        assert_eq!(&lit[..4], &shadowed[..4]);
        assert!(lit.as_chunks::<4>().0.iter().any(|p| p != &lit[..4]));
        println!(
            "Verified {:?} on {}, shadow covers {darker} pixels",
            gpu.adapter_info.backend, gpu.adapter_info.name
        );
        Ok(())
    }
}
