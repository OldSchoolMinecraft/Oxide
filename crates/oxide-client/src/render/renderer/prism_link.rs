//! GPU linking for Prism's reflected explicit program ABI.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use wgpu::util::DeviceExt;

pub(super) fn texture_format(name: &str) -> Result<wgpu::TextureFormat> {
    Ok(match name {
        "rgba8unorm" => wgpu::TextureFormat::Rgba8Unorm,
        "rgba16float" => wgpu::TextureFormat::Rgba16Float,
        "rg11b10ufloat" => wgpu::TextureFormat::Rg11b10Ufloat,
        "r32float" => wgpu::TextureFormat::R32Float,
        "depth32float" => wgpu::TextureFormat::Depth32Float,
        _ => bail!("Unsupported Prism attachment format {name}"),
    })
}

pub(super) fn number(value: &Value) -> Result<u32> {
    Ok(value
        .as_u64()
        .context("Expected integer field")?
        .try_into()?)
}

pub(super) struct LinkedPass {
    pub pipeline: wgpu::RenderPipeline,
    pub bindings: Vec<wgpu::BindGroup>,
    pub uniform: Option<wgpu::Buffer>,
    layouts: Vec<wgpu::BindGroupLayout>,
}

pub(super) struct LinkOptions<'a> {
    pub formats: &'a BTreeMap<String, wgpu::TextureFormat>,
    pub textures: &'a BTreeMap<String, wgpu::Texture>,
    pub vertex: Option<wgpu::VertexBufferLayout<'a>>,
    pub depth: Option<wgpu::TextureFormat>,
    /// glDepthMask: false tests depth without writing it.
    pub depth_write: bool,
    /// Fixed-function blending. OpenGL 2 applies one blend function to every
    /// draw buffer, each with its own source alpha.
    pub blend: Option<wgpu::BlendState>,
    /// The pack's own blending by output, in place of `blend`. The outer
    /// `None`, and an output past the end, keep `blend`.
    pub blend_overrides: &'a [Option<Option<wgpu::BlendState>>],
    /// Face culling for geometry in the pack's clip space.
    pub cull: Option<wgpu::Face>,
    pub front_face: wgpu::FrontFace,
    /// `ColorWrites::empty()` is glColorMask(false): a depth-only draw.
    pub color_writes: wgpu::ColorWrites,
    pub uniform_data: Option<&'a [u8]>,
    pub mipmaps: &'a BTreeSet<String>,
    pub linear: &'a BTreeSet<String>,
    /// Attachments sampled with GL_REPEAT. `noisetex` always repeats.
    pub repeat: &'a BTreeSet<String>,
}

/// What a bind group needs besides its layout, for binding a linked program
/// again with another image in one sampler.
pub(super) struct BindOptions<'a> {
    pub textures: &'a BTreeMap<String, wgpu::Texture>,
    pub mipmaps: &'a BTreeSet<String>,
    pub linear: &'a BTreeSet<String>,
    pub repeat: &'a BTreeSet<String>,
}

/// One bind group's layout entries and the resources bound to them.
type Group = (Vec<wgpu::BindGroupLayoutEntry>, Vec<OwnedBinding>);

/// Builds every group's resources from the reflected bindings. `uniform` is
/// created on first use and reused after that. `replace` swaps the view of
/// one attachment's texture bindings.
fn groups(
    device: &wgpu::Device,
    info: &Value,
    options: &BindOptions<'_>,
    uniform: &mut Option<wgpu::Buffer>,
    uniform_data: Option<&[u8]>,
    replace: Option<(&str, &wgpu::TextureView)>,
) -> Result<Vec<Group>> {
    use wgpu::{BindingType, SamplerBindingType};
    let name = info["name"].as_str().context("Missing pass name")?;
    let mut by_group = BTreeMap::<u32, Vec<&Value>>::new();
    for resource in info["gpu_bindings"]
        .as_array()
        .context("Missing GPU bindings")?
    {
        by_group
            .entry(number(&resource["group"])?)
            .or_default()
            .push(resource);
    }
    let uniform_bytes = number(&info["uniform_bytes"])?;
    let group_count = by_group.last_key_value().map_or(0, |(group, _)| group + 1);
    ensure!(
        group_count <= device.limits().max_bind_groups,
        "Too many bind groups"
    );
    let mut result = Vec::new();
    for group in 0..group_count {
        let mut layout_entries = Vec::new();
        let mut resources = Vec::new();
        for resource in by_group.get(&group).into_iter().flatten() {
            let mut visibility = wgpu::ShaderStages::empty();
            for stage in resource["stages"]
                .as_array()
                .context("Missing stage visibility")?
            {
                visibility |= match stage.as_str() {
                    Some("vertex") => wgpu::ShaderStages::VERTEX,
                    Some("fragment") => wgpu::ShaderStages::FRAGMENT,
                    _ => bail!("Invalid stage visibility"),
                };
            }
            let binding = number(&resource["binding"])?;
            let (ty, gpu) = if resource["kind"] == "uniform" {
                let size = std::num::NonZeroU64::new(u64::from(uniform_bytes))
                    .context("Missing uniform size")?;
                let buffer = uniform.get_or_insert_with(|| {
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some(name),
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        contents: uniform_data.unwrap_or(&vec![0; uniform_bytes as usize]),
                    })
                });
                (
                    BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: Some(size),
                    },
                    OwnedBinding::Uniform(buffer.clone()),
                )
            } else {
                let attachment = resource["attachment"]
                    .as_str()
                    .context("Missing resource attachment")?;
                let texture = options
                    .textures
                    .get(attachment)
                    .with_context(|| format!("Missing {attachment} texture"))?;
                let sample_type = texture
                    .format()
                    .sample_type(None, Some(device.features()))
                    .context("Unsampleable texture")?;
                match resource["kind"].as_str() {
                    Some("texture") => {
                        let mip = resource
                            .get("mip_level")
                            .map(number)
                            .transpose()?
                            .or_else(|| (!options.mipmaps.contains(attachment)).then_some(0));
                        let view = match replace {
                            Some((replaced, view)) if replaced == attachment => view.clone(),
                            _ => texture.create_view(&wgpu::TextureViewDescriptor {
                                base_mip_level: mip.unwrap_or_default(),
                                mip_level_count: mip.map(|_| 1),
                                ..Default::default()
                            }),
                        };
                        (
                            BindingType::Texture {
                                sample_type,
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            OwnedBinding::Texture(view),
                        )
                    }
                    Some("sampler") => {
                        let compare = resource["comparison"]
                            .as_bool()
                            .context("Missing comparison mode")?;
                        let filterable =
                            sample_type == wgpu::TextureSampleType::Float { filterable: true };
                        let linear = options.linear.contains(attachment) && (compare || filterable);
                        let filter = if linear {
                            wgpu::FilterMode::Linear
                        } else {
                            wgpu::FilterMode::Nearest
                        };
                        let address =
                            if attachment == "noisetex" || options.repeat.contains(attachment) {
                                wgpu::AddressMode::Repeat
                            } else {
                                wgpu::AddressMode::ClampToEdge
                            };
                        let descriptor = wgpu::SamplerDescriptor {
                            address_mode_u: address,
                            address_mode_v: address,
                            mag_filter: filter,
                            min_filter: filter,
                            mipmap_filter: if linear {
                                wgpu::MipmapFilterMode::Linear
                            } else {
                                wgpu::MipmapFilterMode::Nearest
                            },
                            compare: compare.then_some(wgpu::CompareFunction::LessEqual),
                            ..Default::default()
                        };
                        let kind = if compare {
                            SamplerBindingType::Comparison
                        } else if filterable {
                            SamplerBindingType::Filtering
                        } else {
                            SamplerBindingType::NonFiltering
                        };
                        (
                            BindingType::Sampler(kind),
                            OwnedBinding::Sampler(device.create_sampler(&descriptor)),
                        )
                    }
                    _ => bail!("Invalid pack binding kind"),
                }
            };
            layout_entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility,
                ty,
                count: None,
            });
            resources.push(gpu);
        }
        result.push((layout_entries, resources));
    }
    Ok(result)
}

fn bind(
    device: &wgpu::Device,
    name: &str,
    layout: &wgpu::BindGroupLayout,
    (entries, resources): &Group,
) -> wgpu::BindGroup {
    let entries: Vec<_> = entries
        .iter()
        .zip(resources)
        .map(|(entry, resource)| wgpu::BindGroupEntry {
            binding: entry.binding,
            resource: match resource {
                OwnedBinding::Uniform(buffer) => buffer.as_entire_binding(),
                OwnedBinding::Texture(view) => wgpu::BindingResource::TextureView(view),
                OwnedBinding::Sampler(sampler) => wgpu::BindingResource::Sampler(sampler),
            },
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(name),
        layout,
        entries: &entries,
    })
}

/// Bind groups for an already linked program with `view` in place of
/// `attachment`. The pipeline is shared, and so is the uniform buffer unless
/// `uniform` gives another of the same size.
pub(super) fn rebind(
    device: &wgpu::Device,
    info: &Value,
    linked: &LinkedPass,
    options: &BindOptions<'_>,
    attachment: &str,
    view: &wgpu::TextureView,
    uniform: Option<&wgpu::Buffer>,
) -> Result<Vec<wgpu::BindGroup>> {
    let name = info["name"].as_str().context("Missing pass name")?;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut uniform = uniform.cloned().or_else(|| linked.uniform.clone());
    let result = groups(
        device,
        info,
        options,
        &mut uniform,
        None,
        Some((attachment, view)),
    )
    .map(|groups| {
        groups
            .iter()
            .zip(&linked.layouts)
            .map(|(group, layout)| bind(device, name, layout, group))
            .collect()
    });
    if let Some(error) = pollster::block_on(scope.pop()) {
        bail!("{name}: {error}");
    }
    result
}

pub(super) fn link(
    device: &wgpu::Device,
    info: &Value,
    vertex_source: &str,
    fragment_source: &str,
    options: LinkOptions<'_>,
) -> Result<LinkedPass> {
    let name = info["name"].as_str().context("Missing pass name")?;
    let color_targets: Vec<_> = info["writes"]
        .as_array()
        .context("Missing write attachments")?
        .iter()
        .enumerate()
        .map(|(output, attachment)| {
            let attachment = attachment
                .as_str()
                .context("Expected color attachment name")?;
            Ok(Some(wgpu::ColorTargetState {
                format: *options
                    .formats
                    .get(attachment)
                    .context("Missing write attachment format")?,
                blend: options
                    .blend_overrides
                    .get(output)
                    .copied()
                    .flatten()
                    .unwrap_or(options.blend),
                write_mask: options.color_writes,
            }))
        })
        .collect::<Result<_>>()?;
    let (stride, attributes) = packed_attributes(info)?;
    let packed = wgpu::VertexBufferLayout {
        array_stride: stride,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attributes,
    };
    let vertex_buffers = [Some(options.vertex.unwrap_or(packed))];
    let uniform_bytes = number(&info["uniform_bytes"])?;
    ensure!(
        options
            .uniform_data
            .is_none_or(|data| data.len() == uniform_bytes as usize),
        "Wrong uniform data size"
    );
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = (|| -> Result<LinkedPass> {
        let vertex = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(name),
            source: wgpu::ShaderSource::Wgsl(vertex_source.into()),
        });
        let fragment = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(name),
            source: wgpu::ShaderSource::Wgsl(fragment_source.into()),
        });
        let mut uniform = None;
        let groups = groups(
            device,
            info,
            &BindOptions {
                textures: options.textures,
                mipmaps: options.mipmaps,
                linear: options.linear,
                repeat: options.repeat,
            },
            &mut uniform,
            options.uniform_data,
            None,
        )?;
        let layouts: Vec<_> = groups
            .iter()
            .map(|(entries, _)| {
                device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some(name),
                    entries,
                })
            })
            .collect();
        let bind_groups = groups
            .iter()
            .zip(&layouts)
            .map(|(group, layout)| bind(device, name, layout, group))
            .collect();
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(name),
            bind_group_layouts: &layouts.iter().map(Some).collect::<Vec<_>>(),
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(name),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &vertex,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                buffers: if attributes.is_empty() {
                    &[]
                } else {
                    &vertex_buffers
                },
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: options.cull,
                front_face: options.front_face,
                ..Default::default()
            },
            depth_stencil: options.depth.map(|format| wgpu::DepthStencilState {
                format,
                depth_write_enabled: Some(options.depth_write),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &fragment,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                targets: &color_targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        Ok(LinkedPass {
            pipeline,
            bindings: bind_groups,
            uniform,
            layouts,
        })
    })();
    if let Some(error) = pollster::block_on(scope.pop()) {
        bail!("{name}: {error}");
    }
    result
}

enum OwnedBinding {
    Uniform(wgpu::Buffer),
    Texture(wgpu::TextureView),
    Sampler(wgpu::Sampler),
}

pub(super) fn packed_attributes(info: &Value) -> Result<(u64, Vec<wgpu::VertexAttribute>)> {
    let mut stride = 0;
    let attributes: Vec<_> = info["attributes"]
        .as_array()
        .context("Missing vertex attributes")?
        .iter()
        .map(|attribute| {
            let format = match attribute["type"].as_str() {
                Some("float") => wgpu::VertexFormat::Float32,
                Some("vec2") => wgpu::VertexFormat::Float32x2,
                Some("vec3") => wgpu::VertexFormat::Float32x3,
                Some("vec4") => wgpu::VertexFormat::Float32x4,
                _ => bail!("Unsupported vertex attribute type"),
            };
            let offset = stride;
            stride += format.size();
            Ok(wgpu::VertexAttribute {
                format,
                offset,
                shader_location: number(&attribute["location"])?,
            })
        })
        .collect::<Result<_>>()?;
    Ok((stride, attributes))
}
