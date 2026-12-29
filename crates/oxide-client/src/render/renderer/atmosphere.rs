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
            // A mod's sky: its colours come multiplied by their strength, so that one
            // pipeline both adds light (alpha 0) and covers what is behind (alpha 1).
            mod_sky_pipeline: pipeline(
                "Mod sky",
                "vs_mod_sky",
                "fs_mod_sky",
                wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: keep_alpha,
                },
                true,
                false,
            ),
            mod_stars: DynamicMesh::default(),
            mod_stars_replace: false,
            mod_sky: None,
            mod_sprites: DynamicMesh::default(),
            uniform,
            bindings,
            stars,
            sun_and_moon,
            sunrise: DynamicMesh::default(),
            clouds: DynamicMesh::default(),
            show_clouds: true,
            dimension_clouds: None,
            cloud_topology: None,
            volume: cloud_volume::Volume::new(device, &pipeline_layout, shader, format),
            volume_glow: 0.,
            started: web_time::Instant::now(),
            texture_size: [256; 2],
            enabled: false,
            fancy: true,
            fancy_clouds: true,
            height: 108.,
            angle: 0.,
            brightness: 0.,
            visible: 1.,
            color: [1.; 3],
            glow_sky: 0.,
        }
    }
    /// Whether clouds are drawn: the player's choice, and not in a mod's dimension that
    /// has none.
    pub(super) fn clouds_shown(&self) -> bool {
        self.show_clouds && self.dimension_clouds != Some(None)
    }
    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &Camera,
        size: (u32, u32),
        ticks: f64,
        view: f32,
    ) -> usize {
        if !self.enabled {
            return 0;
        }
        let clouds = crate::sky::CloudPlacement::new(
            camera.position,
            ticks,
            self.fancy_clouds,
            self.dimension_clouds.flatten().unwrap_or(self.height),
            self.texture_size,
            view,
        );
        // A mod's sky: its stars turned as it says, or as the game turns its own.
        let default_sky;
        let sky = match &self.mod_sky {
            Some(sky) => sky,
            None => {
                default_sky = ModSky {
                    latitude: 0.,
                    sidereal: None,
                    stars: None,
                    twinkle: 0.,
                    lines: 0.,
                    line_color: [0.; 3],
                    sun: true,
                    moon: true,
                    darkness: 0.,
                    glow: 0.,
                    sprites: std::sync::Arc::new(|_| Mesh::default()),
                };
                &default_sky
            }
        };
        let sky_rotation = crate::sky::star_rotation(
            sky.latitude,
            sky.sidereal.unwrap_or(self.angle.to_degrees()),
        );
        upload_mesh(
            device,
            queue,
            &mut self.mod_sprites,
            &(sky.sprites)(sky_rotation),
        );
        let hidden = u32::from(!sky.sun) | u32::from(!sky.moon) << 1;
        // The low sun on a mod's clouds: none in the rain, which hides the sun, and from
        // where the glow is, which a mod's sky may have turned (`vs_sunrise`).
        let turns = self.angle / std::f32::consts::TAU;
        let glow = crate::sky::cloud_glow(turns, self.volume_glow * self.visible);
        let side = if turns > 0.5 { -1. } else { 1. };
        let (glow_sin, glow_cos) = sky.glow.to_radians().sin_cos();
        let data = AtmosphereUniform {
            matrix: camera
                .sky_matrix(size.0 as f32 / size.1 as f32)
                .to_cols_array_2d(),
            cloud: [self.color[0], self.color[1], self.color[2], 0.8],
            stars: [self.angle, self.brightness, self.visible, self.glow_sky],
            celestial: [
                crate::assets::UI_FILES
                    .iter()
                    .position(|f| *f == "terrain/sun.png")
                    .unwrap() as u32,
                crate::assets::UI_FILES
                    .iter()
                    .position(|f| *f == "terrain/moon.png")
                    .unwrap() as u32,
                hidden,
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
                -side * glow_sin,
                side * glow_cos,
            ],
            volume_glow: glow.toward,
            volume_blush: glow.across,
            sky_rotation: glam::Mat4::from_mat3(sky_rotation).to_cols_array_2d(),
            sky: [
                // The game's own stars are drawn at half their light at most.
                sky.stars
                    .unwrap_or((self.brightness * 2.).min(1.) / self.visible.max(1e-3)),
                sky.twinkle,
                (self.started.elapsed().as_secs_f64() % 3600.) as f32,
                sky.lines,
            ],
            sky_line: [
                sky.line_color[0],
                sky.line_color[1],
                sky.line_color[2],
                sky.glow.to_radians(),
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
        if !self.clouds_shown() || self.cloud_topology == Some(clouds.topology) {
            return 0;
        }
        let mesh = crate::sky::cloud_mesh(clouds.topology);
        upload_mesh(device, queue, &mut self.clouds, &mesh);
        self.cloud_topology = Some(clouds.topology);
        mesh.upload_bytes()
    }
}
