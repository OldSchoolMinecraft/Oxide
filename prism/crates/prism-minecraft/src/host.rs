//! Explicit host values with std140 packing. No engine or world-state dependency.
use prism_core::{Error, Result};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UniformType {
    Float,
    Int,
    Bool,
    Vec2,
    IVec2,
    IVec3,
    IVec4,
    Vec3,
    Vec4,
    Mat3,
    Mat4,
    // Stage interface types only: these have no host uniform layout.
    Mat2,
    Mat2x3,
    Mat2x4,
    Mat3x2,
    Mat3x4,
    Mat4x2,
    Mat4x3,
}
impl UniformType {
    pub fn glsl(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Int => "int",
            Self::Bool => "bool",
            Self::Vec2 => "vec2",
            Self::IVec2 => "ivec2",
            Self::IVec3 => "ivec3",
            Self::IVec4 => "ivec4",
            Self::Vec3 => "vec3",
            Self::Vec4 => "vec4",
            Self::Mat3 => "mat3",
            Self::Mat4 => "mat4",
            Self::Mat2 => "mat2",
            Self::Mat2x3 => "mat2x3",
            Self::Mat2x4 => "mat2x4",
            Self::Mat3x2 => "mat3x2",
            Self::Mat3x4 => "mat3x4",
            Self::Mat4x2 => "mat4x2",
            Self::Mat4x3 => "mat4x3",
        }
    }
    /// Columns and rows of a matrix type.
    pub fn matrix(self) -> Option<(u32, u32)> {
        Some(match self {
            Self::Mat3 => (3, 3),
            Self::Mat4 => (4, 4),
            Self::Mat2 => (2, 2),
            Self::Mat2x3 => (2, 3),
            Self::Mat2x4 => (2, 4),
            Self::Mat3x2 => (3, 2),
            Self::Mat3x4 => (3, 4),
            Self::Mat4x2 => (4, 2),
            Self::Mat4x3 => (4, 3),
            _ => return None,
        })
    }
    /// Whether a host uniform block can hold the type.
    pub fn uniform(self) -> bool {
        self.matrix().is_none() || matches!(self, Self::Mat3 | Self::Mat4)
    }
    pub fn size(self) -> usize {
        match self {
            Self::Mat3 => 48,
            Self::Mat4 => 64,
            _ => 16,
        }
    }
}
#[derive(Clone, Debug)]
pub enum UniformValue {
    Float(f32),
    Int(i32),
    Bool(bool),
    Vec2([f32; 2]),
    IVec2([i32; 2]),
    Vec3([f32; 3]),
    Vec4([f32; 4]),
    Mat3([[f32; 3]; 3]),
    Mat4([[f32; 4]; 4]),
}
impl UniformValue {
    pub fn ty(&self) -> UniformType {
        match self {
            Self::Float(_) => UniformType::Float,
            Self::Int(_) => UniformType::Int,
            Self::Bool(_) => UniformType::Bool,
            Self::Vec2(_) => UniformType::Vec2,
            Self::IVec2(_) => UniformType::IVec2,
            Self::Vec3(_) => UniformType::Vec3,
            Self::Vec4(_) => UniformType::Vec4,
            Self::Mat3(_) => UniformType::Mat3,
            Self::Mat4(_) => UniformType::Mat4,
        }
    }
    fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Float(v) => v.to_ne_bytes().to_vec(),
            Self::Int(v) => v.to_ne_bytes().to_vec(),
            Self::Bool(v) => u32::from(*v).to_ne_bytes().to_vec(),
            Self::Vec2(v) => v.iter().flat_map(|f| f.to_ne_bytes()).collect(),
            Self::IVec2(v) => v.iter().flat_map(|i| i.to_ne_bytes()).collect(),
            Self::Vec3(v) => v.iter().flat_map(|f| f.to_ne_bytes()).collect(),
            Self::Vec4(v) => v.iter().flat_map(|f| f.to_ne_bytes()).collect(),
            Self::Mat3(v) => v
                .iter()
                .flat_map(|&[a, b, c]| [a, b, c, 0.0])
                .flat_map(f32::to_ne_bytes)
                .collect(),
            Self::Mat4(v) => v.iter().flatten().flat_map(|f| f.to_ne_bytes()).collect(),
        }
    }
}
/// Fields are sorted by name and deliberately aligned to 16 bytes, including
/// scalars. The generated GLSL uses explicit offsets; matrices are column-major.
#[derive(Clone, Debug, Default)]
pub struct HostLayout {
    pub fields: BTreeMap<String, UniformType>,
}
impl HostLayout {
    pub fn glsl(&self) -> Result<String> {
        self.glsl_block(" prism_host")
    }

    pub(crate) fn glsl_block(&self, instance: &str) -> Result<String> {
        let mut out = String::from("layout(set=0,binding=0,std140) uniform PrismHost {\n");
        for (index, (name, ty)) in self.fields.iter().enumerate() {
            if !identifier(name) {
                return Err(Error::new("host", "invalid uniform identifier"));
            }
            if *ty == UniformType::Bool {
                out.push_str(&format!("uint prism_bool_{name};\n"));
            } else {
                out.push_str(&format!("{} {name};\n", ty.glsl()));
            }
            let components = match ty {
                UniformType::Float | UniformType::Int | UniformType::Bool => 1,
                UniformType::Vec2 | UniformType::IVec2 => 2,
                UniformType::Vec3 | UniformType::IVec3 => 3,
                _ => 4,
            };
            for component in components..4 {
                out.push_str(&format!("float prism_padding_{index}_{component};\n"));
            }
        }
        out.push_str(&format!("}}{instance};\n"));
        if self.fields.is_empty() {
            return Ok(String::new());
        }
        Ok(out)
    }
    /// Missing or mistyped values fail rather than silently inventing world state.
    pub fn pack(&self, values: &BTreeMap<String, UniformValue>) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        for (name, ty) in &self.fields {
            let value = values
                .get(name)
                .ok_or_else(|| Error::new("host", format!("missing {name}")))?;
            if value.ty() != *ty {
                return Err(Error::new("host", format!("type mismatch for {name}")));
            }
            let start = out.len();
            out.extend(value.bytes());
            out.resize(start + ty.size(), 0);
        }
        Ok(out)
    }
}
pub(crate) fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !name.starts_with("prism_")
        && !name.starts_with("gl_")
}
