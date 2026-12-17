//! Shared device-independent identifiers and diagnostics.
use std::{fmt, path::PathBuf};

/// Extensible stage set: backend support is checked when compiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ShaderStage {
    Vertex,
    Fragment,
    Compute,
}

impl std::str::FromStr for ShaderStage {
    type Err = Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "vert" | "vertex" => Ok(Self::Vertex),
            "frag" | "fragment" => Ok(Self::Fragment),
            "comp" | "compute" => Ok(Self::Compute),
            _ => Err(Error::new("stage", format!("unsupported stage: {value}"))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Binding {
    pub group: u32,
    pub binding: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceLocation {
    pub path: PathBuf,
    pub line: usize,
}

/// Diagnostics retain the compilation phase and upstream source annotations.
#[derive(Clone, Debug)]
pub struct Error {
    pub phase: &'static str,
    pub message: String,
}
impl Error {
    pub fn new(phase: &'static str, message: impl ToString) -> Self {
        Self {
            phase,
            message: message.to_string(),
        }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.phase, self.message)
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::new("io", error)
    }
}
pub type Result<T> = std::result::Result<T, Error>;
