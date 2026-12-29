//! Opening the device and building the renderer's pipelines, textures and buffers.

use super::*;

impl Renderer {
    #[cfg(test)]
    pub async fn new(
        window: Option<Arc<Window>>,
        mesh: &Mesh,
        atlas: &Atlas,
        size: (u32, u32),
    ) -> Result<Self> {
        Self::new_with_backend(window, mesh, atlas, size, GraphicsBackend::Auto, false).await
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub async fn new_with_backend(
        window: Option<Arc<Window>>,
        mesh: &Mesh,
        atlas: &Atlas,
        size: (u32, u32),
        backend: GraphicsBackend,
        prefer_integrated: bool,
    ) -> Result<Self> {
        Self::build(window, mesh, atlas, size, backend, prefer_integrated, None).await
    }

    pub async fn new_for_window(
        window: Arc<Window>,
        mesh: &Mesh,
        atlas: &Atlas,
        size: (u32, u32),
        backend: GraphicsBackend,
        prefer_integrated: bool,
        retry_vulkan: bool,
    ) -> Result<Self> {
        let path = crate::settings::root().join("vulkan-startup");
        let startup = VulkanStartup::open(&path, retry_vulkan).unwrap_or_else(|error| {
            eprintln!("Could not open Vulkan startup recovery state: {error}");
            None
        });
        Self::build(
            Some(window),
            mesh,
            atlas,
            size,
            backend,
            prefer_integrated,
            startup,
        )
        .await
    }

    async fn build(
        window: Option<Arc<Window>>,
        mesh: &Mesh,
        atlas: &Atlas,
        size: (u32, u32),
        backend: GraphicsBackend,
        prefer_integrated: bool,
        mut startup: Option<VulkanStartup>,
    ) -> Result<Self> {
        let (instance, surface, adapter, device, queue) = open_gpu(
            window.as_ref(),
            backend,
            prefer_integrated,
            startup.as_mut(),
        )
        .await?;
        let startup = startup.filter(VulkanStartup::attempting);
        let adapter_type = adapter.get_info().device_type;
        let mut config = surface
            .as_ref()
            .map(|s| {
                s.get_default_config(&adapter, size.0, size.1)
                    .context("Unsupported window surface")
            })
            .transpose()?;
        let present_modes = surface
            .as_ref()
            .map(|s| s.get_capabilities(&adapter).present_modes)
            .unwrap_or_default();
        if let (Some(surface), Some(config)) = (&surface, &mut config) {
            let capabilities = surface.get_capabilities(&adapter);
            let view_formats = adapter
                .get_downlevel_capabilities()
                .flags
                .contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS);
            if let Some((format, view)) = surface_formats(&capabilities.formats, view_formats) {
                config.format = format;
                if view != format {
                    config.view_formats = vec![view];
                }
            }
            config.present_mode = wgpu::PresentMode::AutoNoVsync;
            surface.configure(&device, config);
        }
        // The format the pipelines render through, which is the non-sRGB view
        // when the surface itself only offers sRGB formats.
        let format = config
            .as_ref()
            .map_or(wgpu::TextureFormat::Rgba8Unorm, |c| {
                c.view_formats.first().copied().unwrap_or(c.format)
            });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Camera"),
            size: size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let atlas_texture = asset_texture(
            &device,
            &queue,
            "Local Beta terrain atlas",
            std::slice::from_ref(&atlas.pixels),
        );
        let skins = asset_texture(&device, &queue, "Classic entity skins", &atlas.skins);
        #[cfg(debug_assertions)]
        let prism_material_maps = super::material_maps(&device, &queue, atlas);
        let ui_texture = asset_texture(
            &device,
            &queue,
            "Beta GUI, icons, items, font",
            &crate::creative_inventory::with_textures(crate::lang::with_glyph_pages(
                &atlas.ui.layers,
            )),
        );
        let (paintings, particles) = sheet_textures(&device, &queue, atlas);
        let player_textures = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Player skins and capes, server icons, emote models"),
            size: wgpu::Extent3d {
                width: 64,
                height: 64,
                // Skins and capes, the server list's icons, then emotes' models.
                depth_or_array_layers: crate::emote::model::layers::FIRST
                    + crate::emote::model::layers::SLOTS as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let minimap_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Minimap terrain"),
            size: wgpu::Extent3d {
                width: crate::minimap::TEXTURE_SIDE,
                height: crate::minimap::TEXTURE_SIDE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let layout = scene_layout(&device);
        let light_table = light_table_texture(&device);
        write_light_table(&queue, &light_table, 0);
        let make_bindings = |uniform: &wgpu::Buffer| {
            asset_bindings(
                &device,
                &layout,
                uniform,
                [
                    &atlas_texture,
                    &skins,
                    &ui_texture,
                    &player_textures,
                    &paintings,
                    &particles,
                    &minimap_texture,
                    &light_table,
                ],
            )
        };
        let bindings = make_bindings(&uniform);
        let stereo_uniforms = std::array::from_fn(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Stereo camera"),
                size: size_of::<CameraUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let stereo_bindings = std::array::from_fn(|i| make_bindings(&stereo_uniforms[i]));
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Oxide terrain and sky"),
            source: wgpu::ShaderSource::Wgsl(include_str!("terrain.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Oxide layout"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let sign_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Sign chunk origin"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: std::num::NonZeroU64::new(16),
                },
                count: None,
            }],
        });
        let sign_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Cached sign text"),
            bind_group_layouts: &[Some(&layout), Some(&sign_layout)],
            ..Default::default()
        });
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &WORLD_VERTEX_ATTRIBUTES,
        })];
        let make = ScenePipelines {
            device: &device,
            module: &shader,
            layout: &pipeline_layout,
            sign_layout: &sign_pipeline_layout,
            format,
            glow: false,
        };
        let create_pipeline = |kind: u8| make.create(kind);
        let water_pipeline = create_pipeline(6);
        let water_depth_pipeline = create_pipeline(15);
        let view_overlay_pipeline = create_pipeline(16);
        let (opaque, water_static) = mesh.split_water();
        let mut water = WaterBatch::default();
        water.insert(None, WaterSource::new(water_static));
        let mesh = &opaque;
        let effects_pipeline = create_pipeline(5);
        let particles_pipeline = create_pipeline(8);
        let shadow_pipeline = create_pipeline(13);
        let breaking_pipeline = create_pipeline(14);
        #[cfg(debug_assertions)]
        let prism_breaking_pipeline = create_pipeline(18);
        let label_pipeline = create_pipeline(11);
        let ghost_label_pipeline = create_pipeline(10);
        let sign_pipeline = create_pipeline(9);
        #[cfg(debug_assertions)]
        let prism_sign_pipeline = create_pipeline(24);
        let sign_stride = device.limits().min_uniform_buffer_offset_alignment;
        let terrain_pipeline = create_pipeline(0);
        let chunk_pipeline = create_pipeline(19);
        let chunk_opaque_pipeline = create_pipeline(20);
        let chunk_holed_pipeline = create_pipeline(25);
        let entity_pipeline = create_pipeline(7);
        let lightning_pipeline = create_pipeline(17);
        let sky_pipeline = create_pipeline(1);
        let rain_pipeline = create_pipeline(12);
        let atmosphere = Atmosphere::new(&device, &queue, &layout, &shader, &buffers, format);
        #[cfg(not(target_arch = "wasm32"))]
        let lod = lod::Tiles::new(&adapter, &device, &queue, &layout, format, atlas);
        let hand_pipeline = create_pipeline(2);
        let hud_pipeline = create_pipeline(3);
        let crosshair_pipeline = create_pipeline(4);
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Chunk vertices"),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Chunk indices"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let (depth, depth_view) = depth_texture(&device, size);
        #[cfg(not(target_arch = "wasm32"))]
        let mod_draw = mod_draw::ModDraw::new(&device, &queue, &layout, format);
        let chunk_pages = ChunkPages::new(&adapter);
        let batched = chunk_pages.batched(&device);
        #[cfg(not(target_arch = "wasm32"))]
        let hidden = hidden::Hidden::new(&adapter, &device).filter(|_| batched);
        let mut renderer = Self {
            #[cfg(debug_assertions)]
            prism_final: None,
            #[cfg(debug_assertions)]
            debug_pipeline: None,
            #[cfg(debug_assertions)]
            prism_terrain: None,
            #[cfg(debug_assertions)]
            prism_environment: Default::default(),
            #[cfg(debug_assertions)]
            prism_chunk_meshes: false,
            #[cfg(debug_assertions)]
            prism_pages: prism_pages::PrismPages::new(
                adapter
                    .get_downlevel_capabilities()
                    .flags
                    .contains(wgpu::DownlevelFlags::BASE_VERTEX),
            ),
            #[cfg(debug_assertions)]
            prism_keep_chunk_meshes: cfg!(test),
            #[cfg(debug_assertions)]
            debug_dimension: 0,
            startup,
            #[cfg(test)]
            counting: None,
            render_distance: 256.,
            frustum_culling: true,
            animations: true,
            anaglyph: false,
            stereo_uniforms,
            stereo_bindings,
            stereo: None,
            sky_color: [0.5, 0.65, 1., 1.],
            fog_color: [0.75, 0.85, 1., 1.],
            storm: (0., 0),
            mod_weather: None,
            weather_fog: 1.,
            mod_fog: None,
            nether: false,
            fog_light: (1., web_time::Instant::now()),
            hand_brightness: 1.,
            hand_view: glam::Mat4::IDENTITY,
            instance,
            window,
            surface,
            config,
            present_modes,
            device,
            queue,
            format,
            effects_pipeline,
            effects: DynamicMesh::default(),
            shadow_pipeline,
            breaking_pipeline,
            #[cfg(debug_assertions)]
            prism_breaking_pipeline,
            breaking_count: 0,
            effect_indices: Vec::new(),
            #[cfg(debug_assertions)]
            prism_lines: Vec::new(),
            label_indices: Vec::new(),
            shadows: DynamicMesh::default(),
            #[cfg(debug_assertions)]
            prism_shadow_only: DynamicMesh::default(),
            #[cfg(debug_assertions)]
            prism_entity_batches: None,
            #[cfg(debug_assertions)]
            prism_entity_indices: None,
            #[cfg(debug_assertions)]
            prism_hand_batches: None,
            #[cfg(debug_assertions)]
            prism_hand_indices: None,
            #[cfg(debug_assertions)]
            prism_particle_batches: None,
            #[cfg(debug_assertions)]
            prism_block_sheets: Default::default(),
            #[cfg(debug_assertions)]
            prism_particle_indices: None,
            #[cfg(debug_assertions)]
            prism_weather: None,
            #[cfg(debug_assertions)]
            prism_weather_indices: None,
            #[cfg(debug_assertions)]
            prism_labels: None,
            #[cfg(debug_assertions)]
            prism_label_mesh: DynamicMesh::default(),
            #[cfg(debug_assertions)]
            prism_lightning_mesh: DynamicMesh::default(),
            #[cfg(debug_assertions)]
            prism_skins: skins.clone(),
            #[cfg(debug_assertions)]
            prism_material_maps,
            #[cfg(debug_assertions)]
            prism_sheets: [paintings.clone(), particles.clone()],
            particles_pipeline,
            particles: DynamicMesh::default(),
            player_textures,
            server_icons: std::array::from_fn(|_| None),
            local_look: None,
            label_pipeline,
            ghost_label_pipeline,
            labels: DynamicMesh::default(),
            label_background_count: 0,
            ghost_labels: DynamicMesh::default(),
            sign_pipeline,
            #[cfg(debug_assertions)]
            prism_sign_pipeline,
            sign_layout,
            sign_uniform: None,
            sign_uniform_data: Vec::new(),
            sign_stride,
            sign_text: BTreeMap::new(),
            visible_sign_text: Vec::new(),
            hand_sprite_sizes: [
                atlas.ui.item_size.map(|side| side / 16),
                [atlas.pixels.width() / 16; 2],
            ],
            sign_font: atlas.ui.glyph_widths,
            terrain_pipeline,
            chunk_pipeline,
            chunk_opaque_pipeline,
            chunk_holed_pipeline,
            entity_pipeline,
            lightning_pipeline,
            entity_origin: None,
            water_pipeline,
            water_depth_pipeline,
            underwater: false,
            water_mesh: DynamicMesh::default(),
            water_indices: None,
            water_draws: None,
            water,
            portals: Default::default(),
            water_full_reported: false,
            water_texture_initialized: false,
            water_animation: crate::fluid::Water::default(),
            lava_animation: crate::lava::Lava::default(),
            special_animation: crate::texture_animation::Animated::default(),
            pack_animations: atlas.animations.clone(),
            pack_animation_tick: 0,
            instruments: crate::item_animation::Instruments::new(&atlas.ui),
            ui_texture,
            minimap_texture,
            light_table,
            light_table_dimension: 0,
            light_table_gamma: crate::lighting::display_gamma(),
            light_table_shading: crate::lighting::shading(),
            sky_subtracted: 0,
            sky_baked_chunks: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            glow: None,
            #[cfg(not(target_arch = "wasm32"))]
            flat_light: false,
            water_last_tick: web_time::Instant::now(),
            atlas_texture,
            sky_pipeline,
            atmosphere,
            #[cfg(not(target_arch = "wasm32"))]
            lod,
            rain_pipeline,
            rain_mesh: DynamicMesh::default(),
            hand_pipeline,
            view_overlay_pipeline,
            view_overlays: DynamicMesh::default(),
            hud_pipeline,
            crosshair_pipeline,
            #[cfg(not(target_arch = "wasm32"))]
            mod_draw,
            #[cfg(not(target_arch = "wasm32"))]
            ui_split: u32::MAX,
            bindings,
            uniform,
            vertices,
            indices,
            index_count: mesh.indices.len() as u32,
            chunks: BTreeMap::new(),
            chunk_pages,
            arrivals: Default::default(),
            batched,
            batches: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            hidden,
            octree: SectionOctree::default(),
            unbounded: Default::default(),
            section_graphs: BTreeMap::new(),
            columns_changed: 0,
            graphs_changed: 0,
            drawn: Vec::new(),
            ways: Vec::new(),
            section_walk: Default::default(),
            visible_chunks: Vec::new(),
            visibility_settings: None,
            entities: DynamicMesh::default(),
            lightning_mesh: DynamicMesh::default(),
            hand: DynamicMesh::default(),
            hud: DynamicMesh::default(),
            crosshair: DynamicMesh::default(),
            _depth: depth,
            depth_view,
            render_scale: 100,
            scaled_scene: None,
            size,
            frustum: None,
            camera_position: glam::DVec3::ZERO,
            seen_from: None,
            in_leaves: false,
            // A big card is through the faces it need not draw sooner than the game is with
            // another draw, unless there are thousands of them, as in a forest's crowns.
            draw_gap: match adapter_type {
                wgpu::DeviceType::DiscreteGpu => 12_000,
                _ => 6 * 64,
            },
            stats: FrameStats::default(),
        };
        renderer.atmosphere.texture_size = atlas.ui.cloud_size;
        crate::equipment::set_sprite_pixels(renderer.hand_sprite_sizes);
        renderer.upload_water_source(None);
        #[cfg(debug_assertions)]
        if let Some(path) = std::env::var_os("OXIDE_PRISM_FINAL")
            && let Err(error) = renderer.install_prism_final(Path::new(&path))
        {
            eprintln!("Experimental Prism final disabled; retaining normal rendering: {error:#}");
        }
        Ok(renderer)
    }
}

/// The pipelines that draw the scene, by a number each. A shader module of the same names
/// makes the same pipelines; `glow` takes glow.wgsl's shaders where it has its own.
pub(super) struct ScenePipelines<'a> {
    pub device: &'a wgpu::Device,
    pub module: &'a wgpu::ShaderModule,
    pub layout: &'a wgpu::PipelineLayout,
    pub sign_layout: &'a wgpu::PipelineLayout,
    pub format: wgpu::TextureFormat,
    pub glow: bool,
}

impl ScenePipelines<'_> {
    pub fn create(&self, kind: u8) -> wgpu::RenderPipeline {
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &WORLD_VERTEX_ATTRIBUTES,
        })];
        let chunk_buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<crate::mesh::ChunkVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &CHUNK_VERTEX_ATTRIBUTES,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 16,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &CHUNK_ORIGIN_ATTRIBUTES,
            }),
        ];
        let sky = kind == 1;
        let hand = matches!(kind, 2 | 16 | 23);
        let hud = kind == 3 || kind == 4;
        let breaking = matches!(kind, 14 | 18);
        // 21 to 23 draw again what was blended, for how much of it glows: into the
        // scene's alpha alone, where nothing has come before it since.
        let only_glow = matches!(kind, 21..=23);
        // 19 draws chunks with the alpha test, 20 the faces that need none, and 25 those that
        // need nothing else.
        let chunk = matches!(kind, 19 | 20 | 25);
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if sky { "Sky" } else { "Terrain" }),
                // 24 is sign text through a shader pack's block-entity program.
                layout: Some(if matches!(kind, 9 | 24) {
                    self.sign_layout
                } else {
                    self.layout
                }),
                vertex: wgpu::VertexState {
                    module: self.module,
                    entry_point: Some(if self.glow && chunk {
                        "vs_glow_chunk"
                    } else if self.glow && matches!(kind, 0 | 6 | 21) {
                        "vs_glow_terrain"
                    } else if self.glow && matches!(kind, 7 | 8 | 22) {
                        "vs_glow_entities"
                    } else if self.glow && hand {
                        "vs_glow_hand"
                    } else if kind == 12 {
                        "vs_weather"
                    } else if kind == 15 {
                        "vs_water_depth"
                    } else if kind == 18 {
                        "vs_prism_crack"
                    } else if kind == 9 {
                        "vs_sign_text"
                    } else if kind == 24 {
                        "vs_prism_sign_text"
                    } else if matches!(kind, 7 | 8 | 10 | 11 | 13 | 17) {
                        "vs_entities"
                    } else if sky {
                        "vs_sky"
                    } else if hand {
                        "vs_hand"
                    } else if hud {
                        "vs_hud"
                    } else if kind == 19 {
                        "vs_chunk_any"
                    } else if chunk {
                        "vs_chunk"
                    } else {
                        "vs_terrain"
                    }),
                    compilation_options: Default::default(),
                    buffers: if sky {
                        &[]
                    } else if chunk {
                        &chunk_buffers
                    } else {
                        &buffers
                    },
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: if sky
                        || hud
                        || matches!(kind, 6 | 7 | 8 | 10 | 11 | 12 | 13 | 15 | 16 | 17 | 21 | 22)
                    {
                        None
                    } else {
                        Some(wgpu::Face::Back)
                    },
                    ..Default::default()
                },
                depth_stencil: if hud || kind == 16 {
                    None
                } else {
                    Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        // RenderLiving.renderLivingLabel: the visible glyph pass writes depth.
                        depth_write_enabled: Some(
                            !sky && !breaking
                                && !only_glow
                                && !matches!(kind, 5 | 9 | 10 | 12 | 13 | 24),
                        ),
                        depth_compare: Some(if sky {
                            wgpu::CompareFunction::GreaterEqual
                        } else if kind == 10 {
                            wgpu::CompareFunction::Always
                        } else if kind == 6 || kind == 15 || only_glow {
                            wgpu::CompareFunction::GreaterEqual
                        } else {
                            wgpu::CompareFunction::Greater
                        }),
                        stencil: Default::default(),
                        bias: if breaking {
                            // Reversed depth: Java's glPolygonOffset(-3,-3).
                            wgpu::DepthBiasState {
                                constant: 3,
                                slope_scale: 3.,
                                clamp: 0.,
                            }
                        } else {
                            Default::default()
                        },
                    })
                },
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: self.module,
                    entry_point: Some(if matches!(kind, 21 | 22) {
                        "fs_glow_only"
                    } else if kind == 23 {
                        "fs_glow_only_hand"
                    } else if self.glow && kind == 20 {
                        "fs_glow_chunk_opaque"
                    } else if self.glow && kind == 19 {
                        "fs_glow_chunk"
                    } else if self.glow && matches!(kind, 0 | 6 | 7 | 8) {
                        "fs_glow_terrain"
                    } else if self.glow && hand {
                        "fs_glow_hand"
                    } else if kind == 12 {
                        "fs_weather"
                    } else if kind == 15 {
                        "fs_water_depth"
                    } else if sky {
                        "fs_sky"
                    } else if hand || hud || kind == 5 || breaking {
                        "fs_overlay"
                    } else if kind == 20 {
                        "fs_chunk_opaque"
                    } else if kind == 25 {
                        "fs_chunk_holed"
                    } else {
                        "fs_terrain"
                    }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: if kind == 17 {
                            Some(wgpu::BlendState {
                                color: wgpu::BlendComponent {
                                    src_factor: wgpu::BlendFactor::SrcAlpha,
                                    dst_factor: wgpu::BlendFactor::One,
                                    operation: wgpu::BlendOperation::Add,
                                },
                                alpha: wgpu::BlendComponent::OVER,
                            })
                        } else if breaking {
                            Some(wgpu::BlendState {
                                color: wgpu::BlendComponent {
                                    src_factor: wgpu::BlendFactor::Dst,
                                    dst_factor: wgpu::BlendFactor::Src,
                                    operation: wgpu::BlendOperation::Add,
                                },
                                alpha: if self.glow {
                                    // Cracks say nothing of how much the block glows.
                                    wgpu::BlendComponent {
                                        src_factor: wgpu::BlendFactor::Zero,
                                        dst_factor: wgpu::BlendFactor::One,
                                        operation: wgpu::BlendOperation::Add,
                                    }
                                } else {
                                    wgpu::BlendComponent::REPLACE
                                },
                            })
                        } else if only_glow {
                            None
                        } else if kind == 4 {
                            Some(wgpu::BlendState {
                                color: wgpu::BlendComponent {
                                    src_factor: wgpu::BlendFactor::OneMinusDst,
                                    dst_factor: wgpu::BlendFactor::OneMinusSrc,
                                    operation: wgpu::BlendOperation::Add,
                                },
                                alpha: wgpu::BlendComponent::REPLACE,
                            })
                        } else if hand || hud || matches!(kind, 5..=13 | 24) {
                            Some(wgpu::BlendState::ALPHA_BLENDING)
                        } else {
                            None
                        },
                        write_mask: if kind == 15 {
                            wgpu::ColorWrites::empty()
                        } else if only_glow {
                            wgpu::ColorWrites::ALPHA
                        } else {
                            wgpu::ColorWrites::ALL
                        },
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
    }
}

/// The bindings every scene pipeline shares: the camera uniform, the texture arrays and sheets,
/// their samplers and the light table.
fn scene_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Terrain bindings"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 8,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 9,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    })
}

/// Picks the swapchain format and the format the pipelines render through.
///
/// Every pass writes display-encoded colour, so the target has to be an 8-bit
/// non-sRGB format. A float format is presented as linear scRGB and an sRGB
/// format encodes a second time, and either one washes the whole frame out.
pub(super) fn surface_formats(
    formats: &[wgpu::TextureFormat],
    view_formats: bool,
) -> Option<(wgpu::TextureFormat, wgpu::TextureFormat)> {
    use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgba8Unorm, Rgba8UnormSrgb};
    let find = |wanted: [wgpu::TextureFormat; 2]| formats.iter().find(|f| wanted.contains(f));
    if let Some(&format) = find([Bgra8Unorm, Rgba8Unorm]) {
        return Some((format, format));
    }
    // An sRGB-only surface still takes display-encoded writes through a
    // non-sRGB view.
    if view_formats && let Some(&format) = find([Bgra8UnormSrgb, Rgba8UnormSrgb]) {
        return Some((format, format.remove_srgb_suffix()));
    }
    let format = *formats.iter().find(|f| !f.is_srgb())?;
    Some((format, format))
}
