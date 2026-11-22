//! Device-independent memory layouts and entry-point interfaces.
use prism_core::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalarType {
    Float,
    Sint,
    Uint,
    Bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueType {
    Numeric {
        scalar: ScalarType,
        width: u8,
        columns: u8,
        rows: u8,
    },
    Array {
        element: Box<ValueType>,
        count: Option<u32>,
        stride: u32,
    },
    Struct {
        size: u32,
        members: Vec<Member>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub offset: u32,
    pub ty: ValueType,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageDimension {
    D1,
    D2,
    D3,
    Cube,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageClass {
    Sampled {
        scalar: ScalarType,
        multisampled: bool,
    },
    Depth {
        multisampled: bool,
    },
    Storage {
        format: String,
        read: bool,
        write: bool,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceLayout {
    Buffer {
        size: u32,
        ty: ValueType,
        read: bool,
        write: bool,
    },
    Image {
        dimension: ImageDimension,
        arrayed: bool,
        class: ImageClass,
    },
    Sampler {
        comparison: bool,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceVariable {
    pub location: u32,
    pub ty: ValueType,
    pub interpolation: Option<String>,
    pub sampling: Option<String>,
    pub blend_source: Option<u32>,
    pub per_primitive: bool,
}

fn scalar(kind: naga::ScalarKind) -> Result<ScalarType> {
    Ok(match kind {
        naga::ScalarKind::Float => ScalarType::Float,
        naga::ScalarKind::Sint => ScalarType::Sint,
        naga::ScalarKind::Uint => ScalarType::Uint,
        naga::ScalarKind::Bool => ScalarType::Bool,
        _ => return Err(Error::new("reflect", "abstract scalar in validated module")),
    })
}
pub(crate) fn value(module: &naga::Module, handle: naga::Handle<naga::Type>) -> Result<ValueType> {
    Ok(match &module.types[handle].inner {
        naga::TypeInner::Scalar(s) => ValueType::Numeric {
            scalar: scalar(s.kind)?,
            width: s.width,
            columns: 1,
            rows: 1,
        },
        naga::TypeInner::Vector { size, scalar: s } => ValueType::Numeric {
            scalar: scalar(s.kind)?,
            width: s.width,
            columns: 1,
            rows: *size as u8,
        },
        naga::TypeInner::Matrix {
            columns,
            rows,
            scalar: s,
        } => ValueType::Numeric {
            scalar: scalar(s.kind)?,
            width: s.width,
            columns: *columns as u8,
            rows: *rows as u8,
        },
        naga::TypeInner::Array { base, size, stride } => ValueType::Array {
            element: Box::new(value(module, *base)?),
            count: match size {
                naga::ArraySize::Constant(n) => Some(n.get()),
                naga::ArraySize::Dynamic => None,
                _ => return Err(Error::new("reflect", "unresolved array size")),
            },
            stride: *stride,
        },
        naga::TypeInner::Struct { members, span } => ValueType::Struct {
            size: *span,
            members: members
                .iter()
                .map(|m| {
                    Ok(Member {
                        name: m.name.clone().unwrap_or_default(),
                        offset: m.offset,
                        ty: value(module, m.ty)?,
                    })
                })
                .collect::<Result<_>>()?,
        },
        _ => return Err(Error::new("reflect", "unsupported interface value type")),
    })
}
pub(crate) fn layout(
    module: &naga::Module,
    global: &naga::GlobalVariable,
    layouter: &naga::proc::Layouter,
) -> Result<ResourceLayout> {
    if matches!(
        global.space,
        naga::AddressSpace::Uniform | naga::AddressSpace::Storage { .. }
    ) {
        let (read, write) = match global.space {
            naga::AddressSpace::Storage { access } => (
                access.contains(naga::StorageAccess::LOAD),
                access.contains(naga::StorageAccess::STORE),
            ),
            _ => (true, false),
        };
        return Ok(ResourceLayout::Buffer {
            size: layouter[global.ty].size,
            ty: value(module, global.ty)?,
            read,
            write,
        });
    }
    Ok(match &module.types[global.ty].inner {
        naga::TypeInner::Sampler { comparison } => ResourceLayout::Sampler {
            comparison: *comparison,
        },
        naga::TypeInner::Image {
            dim,
            arrayed,
            class,
        } => ResourceLayout::Image {
            dimension: match dim {
                naga::ImageDimension::D1 => ImageDimension::D1,
                naga::ImageDimension::D2 => ImageDimension::D2,
                naga::ImageDimension::D3 => ImageDimension::D3,
                naga::ImageDimension::Cube => ImageDimension::Cube,
            },
            arrayed: *arrayed,
            class: match class {
                naga::ImageClass::Sampled { kind, multi } => ImageClass::Sampled {
                    scalar: scalar(*kind)?,
                    multisampled: *multi,
                },
                naga::ImageClass::Depth { multi } => ImageClass::Depth {
                    multisampled: *multi,
                },
                naga::ImageClass::Storage { format, access } => ImageClass::Storage {
                    format: format!("{format:?}"),
                    read: access.contains(naga::StorageAccess::LOAD),
                    write: access.contains(naga::StorageAccess::STORE),
                },
                _ => return Err(Error::new("reflect", "unsupported image class")),
            },
        },
        _ => return Err(Error::new("reflect", "unsupported resource layout")),
    })
}
pub(crate) fn interface(
    module: &naga::Module,
    ty: naga::Handle<naga::Type>,
    binding: Option<&naga::Binding>,
    out: &mut Vec<InterfaceVariable>,
) -> Result<()> {
    match binding {
        Some(naga::Binding::Location {
            location,
            interpolation,
            sampling,
            blend_src,
            per_primitive,
        }) => out.push(InterfaceVariable {
            location: *location,
            ty: value(module, ty)?,
            interpolation: interpolation.map(|v| format!("{v:?}")),
            sampling: sampling.map(|v| format!("{v:?}")),
            blend_source: *blend_src,
            per_primitive: *per_primitive,
        }),
        Some(naga::Binding::BuiltIn(_)) => (),
        None => {
            if let naga::TypeInner::Struct { ref members, .. } = module.types[ty].inner {
                for member in members {
                    interface(module, member.ty, member.binding.as_ref(), out)?;
                }
            }
        }
    }
    Ok(())
}

impl ValueType {
    /// Buffer member names are source metadata, not part of the memory ABI.
    pub fn compatible(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Struct {
                    size: a,
                    members: am,
                },
                Self::Struct {
                    size: b,
                    members: bm,
                },
            ) => {
                a == b
                    && am.len() == bm.len()
                    && am
                        .iter()
                        .zip(bm)
                        .all(|(a, b)| a.offset == b.offset && a.ty.compatible(&b.ty))
            }
            (
                Self::Array {
                    element: a,
                    count: ac,
                    stride: ast,
                },
                Self::Array {
                    element: b,
                    count: bc,
                    stride: bst,
                },
            ) => ac == bc && ast == bst && a.compatible(b),
            _ => self == other,
        }
    }
}
impl ResourceLayout {
    pub fn compatible(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Buffer {
                    size: a,
                    ty: at,
                    read: ar,
                    write: aw,
                },
                Self::Buffer {
                    size: b,
                    ty: bt,
                    read: br,
                    write: bw,
                },
            ) => a == b && ar == br && aw == bw && at.compatible(bt),
            _ => self == other,
        }
    }
}
