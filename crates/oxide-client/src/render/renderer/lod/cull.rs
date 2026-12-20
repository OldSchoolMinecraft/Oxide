//! Finding on the card which of the far land's faces can show, and drawing only those
//! (`lod_cull.wgsl` says how).

use super::{BATCH, Part, entry};
use crate::renderer::*;

/// Faces to a group (`GROUP` in `lod_face.wgsl`), groups to a block, and the most groups to
/// a side of a dispatch.
const GROUP: u32 = 128;
const BLOCK: u32 = 256;
const SIDE: u32 = 65535;
/// The bytes of a `Group` and of what is before a `List`'s entries.
const GROUP_BYTES: u64 = 32;
const LIST_HEAD: u64 = 32;
/// The bytes of a draw's arguments.
const ARGUMENTS: u64 = 20;
/// The steps, in order, and the shader's names for them.
const STEPS: [&str; 4] = ["cull", "count", "total", "list_faces"];

/// Whether the device has what this takes.
pub fn able(device: &wgpu::Device) -> bool {
    device.limits().max_storage_buffers_per_shader_stage >= 6
}

/// Whether the card is one to ask it of. OpenGL's draws are left as they are.
pub fn suits(adapter: &wgpu::Adapter) -> bool {
    adapter.get_info().backend != wgpu::Backend::Gl
        && adapter.get_downlevel_capabilities().flags.contains(
            wgpu::DownlevelFlags::COMPUTE_SHADERS
                | wgpu::DownlevelFlags::INDIRECT_EXECUTION
                | wgpu::DownlevelFlags::VERTEX_STORAGE,
        )
}

/// A run of one tile's faces: the shader's `Run`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Run {
    pub origin: [f32; 4],
    pub first: u32,
    pub count: u32,
    /// The first of its groups.
    pub group: u32,
    pub unused: u32,
}

/// The shader's `Cull`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Info {
    matrix: [[f32; 4]; 4],
    position: [f32; 4],
    position_low: [f32; 4],
    groups: u32,
    runs: u32,
    unused: [u32; 2],
    parts: [u32; 4],
}

/// What the faces are seen through.
pub struct View {
    pub matrix: glam::Mat4,
    pub position: glam::Vec3,
    pub position_low: glam::Vec3,
}

/// The buffers as large as what was last in view needed.
struct Buffers {
    runs: wgpu::Buffer,
    groups: wgpu::Buffer,
    blocks: wgpu::Buffer,
    list: wgpu::Buffer,
}

impl Buffers {
    fn new(device: &wgpu::Device, runs: u32, groups: u32) -> Self {
        let buffer = |label, size, extra| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE | extra,
                mapped_at_creation: false,
            })
        };
        let none = wgpu::BufferUsages::empty();
        // None is empty: a binding may not be.
        let (runs, groups) = (u64::from(runs.max(64)), u64::from(groups.max(256)));
        Self {
            runs: buffer(
                "Far land's runs",
                runs * size_of::<Run>() as u64,
                wgpu::BufferUsages::COPY_DST,
            ),
            groups: buffer("Far land's groups", groups * GROUP_BYTES, none),
            blocks: buffer(
                "Far land's blocks of groups",
                groups.div_ceil(u64::from(BLOCK)) * 4,
                none,
            ),
            list: buffer(
                "Far land's faces that show",
                LIST_HEAD + groups * u64::from(GROUP) * 4,
                none,
            ),
        }
    }
    fn hold(&self, runs: u32, groups: u32) -> bool {
        self.runs.size() >= u64::from(runs) * size_of::<Run>() as u64
            && self.groups.size() >= u64::from(groups) * GROUP_BYTES
    }
}

/// What draws the land: the tiles whose faces are found by the card, by their `Part`, and
/// those drawn as they are.
pub struct Pipelines {
    pub listed: [wgpu::RenderPipeline; 3],
    pub cut: wgpu::RenderPipeline,
    pub whole: wgpu::RenderPipeline,
}

pub struct Cull {
    steps: [wgpu::ComputePipeline; 4],
    pipelines: Pipelines,
    info: wgpu::Buffer,
    draws: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::BindGroupLayout,
    buffers: Buffers,
    /// For the steps and for the draws, until a buffer of theirs is another.
    bindings: Option<[wgpu::BindGroup; 2]>,
    /// The depth that was last read, and its binding.
    depth: std::cell::RefCell<Option<(wgpu::TextureView, wgpu::BindGroup)>>,
    groups: u32,
    /// Those whose faces are to be found, and after them those drawn as they are. Kept from
    /// frame to frame for its room.
    runs: Vec<Run>,
    /// Whether some of each of the latter's tile is left out.
    plain: Vec<bool>,
}

/// The depth of what is drawn, apart from the buffers: it is another when the window is.
fn depth_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Far land's depth"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    })
}

impl Cull {
    pub fn new(
        device: &wgpu::Device,
        pipelines: Pipelines,
        draw_layout: wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Far land's faces that show"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../lod_face.wgsl"),
                    include_str!("../lod_cull.wgsl")
                )
                .into(),
            ),
        });
        let entries = std::array::from_fn::<_, 7, _>(|binding| wgpu::BindGroupLayoutEntry {
            binding: binding as u32,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: match binding {
                    0 => wgpu::BufferBindingType::Uniform,
                    binding => wgpu::BufferBindingType::Storage {
                        read_only: binding <= 2,
                    },
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Far land's faces that show"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Far land's faces that show"),
            bind_group_layouts: &[Some(&layout), Some(&depth_layout(device))],
            ..Default::default()
        });
        let steps = STEPS.map(|step| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(step),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(step),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let info = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Far land's view"),
            size: size_of::<Info>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let draws = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Far land's draws"),
            size: ARGUMENTS * 3,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        Self {
            steps,
            pipelines,
            info,
            draws,
            layout,
            draw_layout,
            buffers: Buffers::new(device, 64, 256),
            bindings: None,
            depth: Default::default(),
            groups: 0,
            runs: Vec::new(),
            plain: Vec::new(),
        }
    }

    pub fn forget_bindings(&mut self) {
        self.bindings = None;
    }

    /// Takes the runs in view: those whose faces are to be found, each part's together and in
    /// the parts' order, and those to draw as they are. `shared` is what the land is drawn
    /// with beside its faces.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &View,
        runs: impl Iterator<Item = (Part, Run)>,
        plain: impl Iterator<Item = (Part, Run)>,
        faces: &wgpu::Buffer,
        shared: [wgpu::BindingResource<'_>; 3],
    ) {
        self.runs.clear();
        let mut groups = 0;
        let mut parts = [0; 4];
        for (part, run) in runs {
            self.runs.push(Run {
                group: groups,
                ..run
            });
            groups += run.count.div_ceil(GROUP);
            // Where the parts after this one begin, as far as is known.
            parts[part as usize + 1..].fill(groups);
        }
        self.groups = groups;
        let found = self.runs.len() as u32;
        self.plain.clear();
        for (part, run) in plain {
            self.runs.push(run);
            self.plain.push(part != Part::Whole);
        }
        let count = self.runs.len() as u32;
        if !self.buffers.hold(count, groups) {
            self.buffers = Buffers::new(device, count + count / 2, groups + groups / 2);
            self.bindings = None;
        }
        let Buffers {
            runs,
            groups: marked,
            blocks,
            list,
        } = &self.buffers;
        if self.bindings.is_none() {
            let all = [&self.info, faces, runs, marked, blocks, list, &self.draws];
            let steps = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Far land's faces that show"),
                layout: &self.layout,
                entries: &std::array::from_fn::<_, 7, _>(|binding| {
                    entry(binding as u32, all[binding].as_entire_binding())
                }),
            });
            let [light, mask, averages] = shared;
            let draw = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Far land"),
                layout: &self.draw_layout,
                entries: &[
                    entry(2, light),
                    entry(3, mask),
                    entry(4, averages),
                    entry(5, faces.as_entire_binding()),
                    entry(6, runs.as_entire_binding()),
                    entry(7, marked.as_entire_binding()),
                    entry(8, list.as_entire_binding()),
                ],
            });
            self.bindings = Some([steps, draw]);
        }
        queue.write_buffer(runs, 0, bytemuck::cast_slice(&self.runs));
        let info = Info {
            matrix: view.matrix.to_cols_array_2d(),
            position: view.position.extend(1.).to_array(),
            position_low: view.position_low.extend(0.).to_array(),
            groups,
            runs: found,
            unused: [0; 2],
            parts,
        };
        queue.write_buffer(&self.info, 0, bytemuck::bytes_of(&info));
    }

    /// Whether there is nothing to find.
    pub fn idle(&self) -> bool {
        self.groups == 0
    }

    /// The binding of the depth the faces are held against, kept while it is the same.
    fn depth(&self, device: &wgpu::Device, depth: &wgpu::TextureView) -> wgpu::BindGroup {
        let mut held = self.depth.borrow_mut();
        if let Some((view, bindings)) = &*held
            && view == depth
        {
            return bindings.clone();
        }
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Far land's depth"),
            layout: &self.steps[0].get_bind_group_layout(1),
            entries: &[entry(0, wgpu::BindingResource::TextureView(depth))],
        });
        *held = Some((depth.clone(), bindings.clone()));
        bindings
    }

    /// Finds the faces that show; `depth` is of what is drawn already.
    pub fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
    ) {
        let Some([bindings, _]) = self.bindings.as_ref().filter(|_| !self.idle()) else {
            return;
        };
        let depth = self.depth(device, depth);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Far land's faces that show"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, bindings, &[]);
        pass.set_bind_group(1, &depth, &[]);
        for (step, (x, y)) in self.steps.iter().zip(self.dispatches()) {
            pass.set_pipeline(step);
            pass.dispatch_workgroups(x, y, 1);
        }
    }

    /// The draws' arguments, to be read once what is encoded is done.
    #[cfg(test)]
    pub fn read_draws(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) -> wgpu::Buffer {
        let back = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: ARGUMENTS * 3,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(&self.draws, 0, &back, 0, ARGUMENTS * 3);
        back
    }

    /// How many groups of invocations each step takes.
    fn dispatches(&self) -> [(u32, u32); 4] {
        let each = (self.groups.min(SIDE), self.groups.div_ceil(SIDE));
        [each, (self.groups.div_ceil(BLOCK), 1), (1, 1), each]
    }

    /// Draws the runs that are drawn as they are, the index buffer being already set.
    pub fn draw_plain(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some([_, bindings]) = &self.bindings else {
            return;
        };
        pass.set_bind_group(1, bindings, &[]);
        let found = self.runs.len() - self.plain.len();
        let mut last = None;
        for (at, (run, &cut)) in self.runs[found..].iter().zip(&self.plain).enumerate() {
            if last != Some(cut) {
                last = Some(cut);
                pass.set_pipeline(if cut {
                    &self.pipelines.cut
                } else {
                    &self.pipelines.whole
                });
            }
            let instance = (found + at) as u32;
            for from in (0..run.count).step_by(BATCH as usize) {
                let faces = (run.count - from).min(BATCH);
                let vertex = ((run.first + from) * 4) as i32;
                pass.draw_indexed(0..faces * 6, vertex, instance..instance + 1);
            }
        }
    }

    /// Draws what was found, the index buffer being already set.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some([_, bindings]) = self.bindings.as_ref().filter(|_| !self.idle()) else {
            return;
        };
        const { assert!(BATCH * 4 <= 1 << 16) };
        pass.set_bind_group(1, bindings, &[]);
        for (part, pipeline) in self.pipelines.listed.iter().enumerate() {
            pass.set_pipeline(pipeline);
            pass.draw_indexed_indirect(&self.draws, part as u64 * ARGUMENTS);
        }
    }
}
