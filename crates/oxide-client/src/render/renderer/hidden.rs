//! Leaving out the sections hidden behind nearer ones, found on the card in the frame itself
//! (`hidden.wgsl` says how). The walk through open sections (`section_walk`) leaves out what no
//! way leads to; hills hide far more than that.

use super::*;

/// The sections in the nearest so many of `order`'s bands are drawn as they are, and the rest
/// held against them: with fewer they hide less, and with more there is less to leave out.
const BANDS: u32 = 6;
/// How many triangles the rest are to have for that to be worth its while. It takes the game
/// about 0.1 ms a frame, which at 16 chunks is as much as it saves the card.
const WORTH: u32 = 1_000_000;
/// Pixels to a side of a tile, and tiles to a side of a group (`shrink`).
const TILE: u32 = 8;
const GROUP: u32 = 8;
/// Sections to a group of `test`.
const SECTIONS: u32 = 64;

/// The shader's `Section`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Section {
    low: [f32; 3],
    unused: u32,
    high: [f32; 3],
    /// Where its draws are, by what draws them (`chunk_pages::Place`).
    draws: [chunk_pages::Place; crate::mesh::COATS],
    unused_too: u32,
}

/// The shader's `Info`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Info {
    matrix: [[f32; 4]; 4],
    size: [f32; 2],
    sections: u32,
    unused: u32,
}

/// The depth last held against and its size, and what the steps read and write of it.
type Held = Option<(wgpu::TextureView, [wgpu::BindGroup; 2], [u32; 2])>;

pub(super) struct Hidden {
    shrink: wgpu::ComputePipeline,
    test: wgpu::ComputePipeline,
    layouts: [wgpu::BindGroupLayout; 3],
    info: wgpu::Buffer,
    sections: Option<wgpu::Buffer>,
    /// The binding of `sections` and of the draws, which are in the first.
    bindings: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    held: std::cell::RefCell<Held>,
    /// `BANDS` and `WORTH`, but in a test that asks for others.
    pub bands: u32,
    pub worth: u32,
    list: Vec<Section>,
    matrix: glam::Mat4,
}

fn buffer(kind: wgpu::BufferBindingType) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: kind,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

fn texture(sample_type: wgpu::TextureSampleType) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}

impl Hidden {
    /// `None` where the device cannot do it, or is not one to ask it of.
    pub fn new(adapter: &wgpu::Adapter, device: &wgpu::Device) -> Option<Self> {
        let limits = device.limits();
        if !lod::suits(adapter)
            || limits.max_storage_buffers_per_shader_stage < 2
            || limits.max_storage_textures_per_shader_stage < 1
        {
            return None;
        }
        let shader = device.create_shader_module(wgpu::include_wgsl!("hidden.wgsl"));
        let layout = |first: u32, types: &[wgpu::BindingType]| {
            let entries: Vec<_> = (first..)
                .zip(types)
                .map(|(binding, &ty)| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty,
                    count: None,
                })
                .collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Hidden sections"),
                entries: &entries,
            })
        };
        use wgpu::{BufferBindingType as Kind, TextureSampleType as Sample};
        let layouts = [
            layout(
                0,
                &[
                    buffer(Kind::Uniform),
                    buffer(Kind::Storage { read_only: true }),
                    buffer(Kind::Storage { read_only: false }),
                ],
            ),
            layout(0, &[texture(Sample::Float { filterable: false })]),
            layout(
                3,
                &[
                    texture(Sample::Depth),
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ],
            ),
        ];
        let step = |name, layouts: &[Option<&wgpu::BindGroupLayout>]| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(name),
                bind_group_layouts: layouts,
                ..Default::default()
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Some(Self {
            shrink: step("shrink", &[Some(&layouts[2])]),
            test: step("test", &[Some(&layouts[0]), Some(&layouts[1])]),
            layouts,
            info: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Hidden sections' view"),
                size: size_of::<Info>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sections: None,
            bindings: None,
            held: Default::default(),
            bands: BANDS,
            worth: WORTH,
            list: Vec::new(),
            matrix: glam::Mat4::IDENTITY,
        })
    }

    /// Takes the sections to test, each one's box and where its draws are among `draws`.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (matrix, eye): (glam::Mat4, glam::DVec3),
        sections: impl Iterator<Item = (Bounds, [chunk_pages::Place; crate::mesh::COATS])>,
        draws: Option<&wgpu::Buffer>,
    ) {
        self.list.clear();
        self.matrix = matrix;
        let Some(draws) = draws else {
            return;
        };
        // More than taking the eye's place from the box's can be off by.
        const OFF: f64 = 1. / 256.;
        self.list
            .extend(sections.map(|(bounds, draws)| Section {
                low: (bounds.min.as_dvec3() - eye - OFF).as_vec3().to_array(),
                unused: 0,
                high: (bounds.max.as_dvec3() - eye + OFF).as_vec3().to_array(),
                draws,
                unused_too: 0,
            }));
        let bytes: &[u8] = bytemuck::cast_slice(&self.list);
        if bytes.is_empty() {
            return;
        }
        let size = bytes.len() as u64;
        if self.sections.as_ref().is_none_or(|held| held.size() < size) {
            self.sections = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Sections that may be hidden"),
                size: size * 2,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.bindings = None;
        }
        let held = self.sections.as_ref().expect("just made");
        queue.write_buffer(held, 0, bytes);
        if self.bindings.as_ref().is_none_or(|(of, _)| of != draws) {
            let entry = |binding, buffer: &wgpu::Buffer| (binding, buffer.clone());
            let buffers = [entry(0, &self.info), entry(1, held), entry(2, draws)];
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Hidden sections"),
                layout: &self.layouts[0],
                entries: &buffers
                    .each_ref()
                    .map(|(binding, buffer)| wgpu::BindGroupEntry {
                        binding: *binding,
                        resource: buffer.as_entire_binding(),
                    }),
            });
            self.bindings = Some((draws.clone(), bindings));
        }
    }

    /// Whether there is nothing to test.
    pub fn idle(&self) -> bool {
        self.list.is_empty()
    }

    /// Has the card leave out the draws of the sections behind what is drawn, whose depth
    /// this is.
    pub fn encode(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
    ) {
        let Some((_, bindings)) = self.bindings.as_ref().filter(|_| !self.idle()) else {
            return;
        };
        let mut held = self.held.borrow_mut();
        if held.as_ref().is_none_or(|(of, ..)| of != depth) {
            *held = Some(self.hold(device, depth));
        }
        let (_, [shrink, tiles], size) = held.as_ref().expect("just made");
        let info = Info {
            matrix: self.matrix.to_cols_array_2d(),
            size: size.map(|side| side as f32),
            sections: self.list.len() as u32,
            unused: 0,
        };
        queue.write_buffer(&self.info, 0, bytemuck::bytes_of(&info));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Hidden sections"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.shrink);
        pass.set_bind_group(0, shrink, &[]);
        let [across, down] = size.map(|side| side.div_ceil(TILE * GROUP));
        pass.dispatch_workgroups(across, down, 1);
        pass.set_pipeline(&self.test);
        pass.set_bind_group(0, bindings, &[]);
        pass.set_bind_group(1, tiles, &[]);
        pass.dispatch_workgroups((self.list.len() as u32).div_ceil(SECTIONS), 1, 1);
    }

    /// Makes the tiles of a depth of another size, or another's.
    fn hold(
        &self,
        device: &wgpu::Device,
        depth: &wgpu::TextureView,
    ) -> (wgpu::TextureView, [wgpu::BindGroup; 2], [u32; 2]) {
        let size = depth.texture().size();
        let tiles = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Hidden sections' depth"),
                size: wgpu::Extent3d {
                    width: size.width.div_ceil(TILE),
                    height: size.height.div_ceil(TILE),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R32Float,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let group = |layout, entries: &[(u32, &wgpu::TextureView)]| {
            let entries: Vec<_> = entries
                .iter()
                .map(|&(binding, view)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Hidden sections' depth"),
                layout,
                entries: &entries,
            })
        };
        let groups = [
            group(&self.layouts[2], &[(3, depth), (4, &tiles)]),
            group(&self.layouts[1], &[(0, &tiles)]),
        ];
        (depth.clone(), groups, [size.width, size.height])
    }
}

#[cfg(test)]
impl Renderer {
    /// How many sections the last picture left out, and of how many looked at.
    pub(super) fn sections_left_out(&self) -> Result<(usize, usize)> {
        let Some(draws) = self.batches.buffer() else {
            return Ok((0, 0));
        };
        let back = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: draws.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(draws, 0, &back, 0, draws.size());
        self.queue.submit([encoder.finish()]);
        back.slice(..)
            .map_async(wgpu::MapMode::Read, |result| result.unwrap());
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let bytes = back.slice(..).get_mapped_range()?;
        let words: &[u32] = bytemuck::cast_slice(&bytes);
        let draws = words.as_chunks::<5>().0;
        let places = self.batches.places();
        let out = places.iter().filter(|places| {
            let mut places = places.iter().flat_map(|&place| chunk_pages::Batches::draws_at(place));
            places.all(|place| draws[place][1] == 0)
        });
        Ok((out.count(), places.len()))
    }
}
