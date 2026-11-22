//! Typed shaders.properties resource declarations. Allocation is the host's job;
//! parsing a format string never asserts device support.
use super::{PackProperties, normalize};
use prism_core::{Error, Result};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageDeclaration {
    pub sampler: String,
    pub pixel_format: String,
    pub internal_format: String,
    pub pixel_type: String,
    pub clear: bool,
    pub relative: bool,
    /// Unscaled tokens are preserved: relative dimensions may be fractional.
    pub dimensions: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferDeclaration {
    pub bytes: u64,
    pub relative: bool,
    pub scale: Option<[String; 2]>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureDeclaration {
    pub path: String,
    pub kind: Option<String>,
    pub internal_format: Option<String>,
    pub dimensions: Vec<u32>,
    pub pixel_format: Option<String>,
    pub pixel_type: Option<String>,
}
#[derive(Clone, Debug, Default)]
pub struct PackResources {
    pub images: BTreeMap<String, ImageDeclaration>,
    pub buffers: BTreeMap<u32, BufferDeclaration>,
    /// Keys preserve stage and texture-unit suffixes, e.g. deferred.colortex10.1.
    pub textures: BTreeMap<String, TextureDeclaration>,
    pub required_features: Vec<String>,
    pub optional_features: Vec<String>,
}
fn bad(key: &str) -> Error {
    Error::new("pack-resource", format!("invalid declaration for {key}"))
}
fn boolean(value: &str, key: &str) -> Result<bool> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(bad(key)),
    }
}
fn positive(value: &str, key: &str) -> Result<f64> {
    let n = value.parse::<f64>().map_err(|_| bad(key))?;
    if !n.is_finite() || n <= 0.0 {
        return Err(bad(key));
    }
    Ok(n)
}
impl PackProperties {
    pub fn resources(&self) -> Result<PackResources> {
        let mut out = PackResources::default();
        for (key, value) in &self.values {
            let fields: Vec<_> = value.split_whitespace().collect();
            if let Some(name) = key.strip_prefix("image.") {
                if !(7..=9).contains(&fields.len())
                    || !crate::host::identifier(name)
                    || !crate::host::identifier(fields[0])
                {
                    return Err(bad(key));
                }
                let relative = boolean(fields[5], key)?;
                for dimension in &fields[6..] {
                    positive(dimension, key)?;
                    if !relative && dimension.parse::<u32>().is_err() {
                        return Err(bad(key));
                    }
                }
                out.images.insert(
                    name.into(),
                    ImageDeclaration {
                        sampler: fields[0].into(),
                        pixel_format: fields[1].into(),
                        internal_format: fields[2].into(),
                        pixel_type: fields[3].into(),
                        clear: boolean(fields[4], key)?,
                        relative,
                        dimensions: fields[6..].iter().map(|s| (*s).into()).collect(),
                    },
                );
            } else if let Some(index) = key.strip_prefix("bufferObject.") {
                let index = index.parse::<u32>().map_err(|_| bad(key))?;
                if !matches!(fields.len(), 1 | 2 | 4) {
                    return Err(bad(key));
                }
                let bytes = fields[0].parse::<u64>().map_err(|_| bad(key))?;
                if bytes == 0 {
                    return Err(bad(key));
                }
                let relative = if fields.len() > 1 {
                    boolean(fields[1], key)?
                } else {
                    false
                };
                if relative && fields.len() != 4 || !relative && fields.len() == 4 {
                    return Err(bad(key));
                }
                let scale = if relative {
                    positive(fields[2], key)?;
                    positive(fields[3], key)?;
                    Some([fields[2].into(), fields[3].into()])
                } else {
                    None
                };
                out.buffers.insert(
                    index,
                    BufferDeclaration {
                        bytes,
                        relative,
                        scale,
                    },
                );
            } else if let Some(name) = key
                .strip_prefix("texture.")
                .or_else(|| key.strip_prefix("customTexture."))
            {
                let Some(path) = fields.first() else {
                    return Err(bad(key));
                };
                // Resource-pack references are host-resolved. Archive paths are
                // normalized and confined before a host can read their bytes.
                let path = if path.contains(':') {
                    (*path).to_owned()
                } else {
                    normalize("", path)?
                };
                let mut texture = TextureDeclaration {
                    path,
                    kind: None,
                    internal_format: None,
                    dimensions: Vec::new(),
                    pixel_format: None,
                    pixel_type: None,
                };
                if fields.len() != 1 {
                    let dimensions = match fields.get(1) {
                        Some(&"TEXTURE_1D") => 1,
                        Some(&"TEXTURE_2D") => 2,
                        Some(&"TEXTURE_3D") => 3,
                        _ => return Err(bad(key)),
                    };
                    if fields.len() != 5 + dimensions {
                        return Err(bad(key));
                    }
                    texture.kind = Some(fields[1].into());
                    texture.internal_format = Some(fields[2].into());
                    texture.dimensions = fields[3..3 + dimensions]
                        .iter()
                        .map(|v| {
                            let n = v.parse::<u32>().map_err(|_| bad(key))?;
                            if n == 0 { Err(bad(key)) } else { Ok(n) }
                        })
                        .collect::<Result<_>>()?;
                    texture.pixel_format = Some(fields[3 + dimensions].into());
                    texture.pixel_type = Some(fields[4 + dimensions].into());
                }
                // Do not collapse customTexture.x and texture.x into one binding.
                out.textures.insert(
                    if key.starts_with("customTexture.") {
                        format!("custom:{name}")
                    } else {
                        name.into()
                    },
                    texture,
                );
            } else if key == "iris.features.required" {
                out.required_features = fields.iter().map(|s| (*s).into()).collect();
            } else if key == "iris.features.optional" {
                out.optional_features = fields.iter().map(|s| (*s).into()).collect();
            }
        }
        Ok(out)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resources_preserve_integer_3d_images_raw_volumes_and_storage() -> Result<()> {
        let props = PackProperties {
            values: [
                (
                    "image.voxels".into(),
                    "voxelSampler red_integer r8ui unsigned_int true false 128 64 128".into(),
                ),
                (
                    "texture.deferred.depthtex2".into(),
                    "image/noise.dat TEXTURE_3D RGB8 128 128 128 RGB UNSIGNED_BYTE".into(),
                ),
                ("bufferObject.0".into(), "4".into()),
                ("bufferObject.1".into(), "176".into()),
                (
                    "iris.features.required".into(),
                    "SSBO COMPUTE_SHADERS".into(),
                ),
            ]
            .into(),
            ..Default::default()
        };
        let resources = props.resources()?;
        assert_eq!(resources.images["voxels"].internal_format, "r8ui");
        assert_eq!(resources.images["voxels"].dimensions, ["128", "64", "128"]);
        assert_eq!(resources.buffers[&1].bytes, 176);
        assert_eq!(
            resources.textures["deferred.depthtex2"].dimensions,
            [128, 128, 128]
        );
        assert_eq!(resources.required_features, ["SSBO", "COMPUTE_SHADERS"]);
        Ok(())
    }
    #[test]
    fn malformed_resources_fail_explicitly() {
        for (key, value) in [
            ("image.a", "sam rgba rgba8 byte true maybe 16 16"),
            ("texture.noise", "../../escape.png"),
            (
                "texture.x",
                "x.dat TEXTURE_3D RGB8 16 0 16 RGB UNSIGNED_BYTE",
            ),
            ("bufferObject.0", "0"),
            ("bufferObject.1", "4 true NaN 1"),
        ] {
            let props = PackProperties {
                values: [(key.into(), value.into())].into(),
                ..Default::default()
            };
            assert!(props.resources().is_err(), "{key}: {value}");
        }
    }
}
