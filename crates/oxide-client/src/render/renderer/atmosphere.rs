//! The sky's GPU side: stars, sun and moon, sunrise and clouds.

use super::*;

impl Atmosphere {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &wgpu::BindGroupLayout,
        shader: &wgpu::ShaderModule,
        buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
        format: wgpu::TextureFormat,
    ) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Sky environment"),
            size: size_of::<AtmosphereUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Sky environment"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Sky environment"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Stars and clouds"),
            bind_group_layouts: &[Some(scene), Some(&layout)],
            ..Default::default()
        });
        // Sky pieces pass only over cleared depth and leave it intact; clouds test and write depth.
        let pipeline = |label: &str,
                        vs: &str,
                        fs: &str,
                        blend: wgpu::BlendState,
                        sky: bool,
                        depth_only: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(vs),
                    buffers: if vs == "vs_celestial" { &[] } else { buffers },
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(!sky),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(blend),
                        write_mask: if depth_only {
                            wgpu::ColorWrites::empty()
                        } else {
                            wgpu::ColorWrites::ALL
                        },
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        };
        let alpha = wgpu::BlendState::ALPHA_BLENDING;
        let keep_alpha = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let mut stars = DynamicMesh::default();
        upload_mesh(device, queue, &mut stars, &crate::sky::stars());
        let mut sun_and_moon = DynamicMesh::default();
        upload_mesh(
            device,
            queue,
            &mut sun_and_moon,
            &crate::sky::sun_and_moon(),
        );
        Self {
            // The stars add their light and leave the target's alpha alone, as the sun and the
            // moon do: their own alpha is their brightness, which is next to nothing at dusk,
            // and written to the target it made a hole of every star in a screenshot.
            star_pipeline: pipeline(
                "Stars",
                "vs_stars",
                "fs_stars",
                wgpu::BlendState {
                    alpha: keep_alpha,
                    ..additive
                },
                true,
                false,
            ),
            celestial_pipeline: pipeline(
                "Sun and moon",
                "vs_celestial",
                "fs_celestial",
                wgpu::BlendState {
                    alpha: keep_alpha,
                    ..additive
                },
                true,
                false,
            ),
            sunrise_pipeline: pipeline("Sunrise", "vs_sunrise", "fs_sunrise", alpha, true, false),
            cloud_pipeline: pipeline("Clouds", "vs_clouds", "fs_clouds", alpha, false, false),
            cloud_depth: pipeline("Clouds", "vs_clouds", "fs_clouds", alpha, false, true),
            uniform,
            bindings,
            stars,
            sun_and_moon,
            sunrise: DynamicMesh::default(),
            clouds: DynamicMesh::default(),
            show_clouds: true,
            cloud_topology: None,
            volume: cloud_volume::Volume::new(device, &pipeline_layout, shader, format),
            started: web_time::Instant::now(),
            texture_size: [256; 2],
            enabled: false,
            fancy: true,
            height: 108.,
            angle: 0.,
            brightness: 0.,
            visible: 1.,
            color: [1.; 3],
        }
    }
    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &Camera,
        size: (u32, u32),
        ticks: f64,
    ) -> usize {
        if !self.enabled {
            return 0;
        }
        let clouds = crate::sky::CloudPlacement::new(
            camera.position,
            ticks,
            self.fancy,
            self.height,
            self.texture_size,
        );
        let data = AtmosphereUniform {
            matrix: camera
                .sky_matrix(size.0 as f32 / size.1 as f32)
                .to_cols_array_2d(),
            cloud: [self.color[0], self.color[1], self.color[2], 0.8],
            stars: [self.angle, self.brightness, self.visible, 0.],
            celestial: [
                crate::assets::UI_FILES
                    .iter()
                    .position(|f| *f == "terrain/sun.png")
                    .unwrap() as u32,
                crate::assets::UI_FILES
                    .iter()
                    .position(|f| *f == "terrain/moon.png")
                    .unwrap() as u32,
                0,
                0,
            ],
            cloud_origin: clouds.origin,
            cloud_uv: clouds.uv,
            volume_origin: [
                self.volume.origin[0],
                self.volume.origin[1],
                self.volume.origin[2],
                2.,
            ],
            volume_tile: [
                f32::from(self.volume.tile % 16),
                f32::from(self.volume.tile / 16),
                0.,
                0.,
            ],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&data));
        upload_mesh(
            device,
            queue,
            &mut self.sunrise,
            &crate::sky::sunrise(self.angle / std::f32::consts::TAU),
        );
        // A mod's clouds stand in for the game's, which are not built while they do.
        if self.volume.active {
            if self.cloud_topology.is_some() {
                self.cloud_topology = None;
                self.clouds = DynamicMesh::default();
            }
            return 0;
        }
        if !self.show_clouds || self.cloud_topology == Some(clouds.topology) {
            return 0;
        }
        let mesh = crate::sky::cloud_mesh(clouds.topology);
        upload_mesh(device, queue, &mut self.clouds, &mesh);
        self.cloud_topology = Some(clouds.topology);
        mesh.upload_bytes()
    }
}
