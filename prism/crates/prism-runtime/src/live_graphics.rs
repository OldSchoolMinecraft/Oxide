//! Compile both stages and build a complete host-owned candidate before commit.
use crate::{ShaderCache, fingerprint};
use prism_core::{Result, ShaderStage};
use prism_ir::ShaderModule;
use prism_parser::{ParseOptions, SourceLoader};
use std::{path::PathBuf, sync::Arc};
/// `T` may own a GPU pipeline, bind groups and any layout-dependent resources.
/// The builder must return the whole replacement. Failures preserve both stages,
/// the revision and the live bundle. No GPU dependency is introduced here.
pub struct LiveGraphics<T> {
    loader: SourceLoader,
    paths: [PathBuf; 2],
    options: ParseOptions,
    keys: [[u8; 32]; 2],
    modules: [Arc<ShaderModule>; 2],
    current: T,
    revision: u64,
}
impl<T> LiveGraphics<T> {
    pub fn load(
        loader: SourceLoader,
        paths: [PathBuf; 2],
        options: ParseOptions,
        cache: &mut ShaderCache,
        build: impl FnOnce(&ShaderModule, &ShaderModule) -> Result<T>,
    ) -> Result<Self> {
        let sources = [
            loader.load_with_options(&paths[0], &options)?,
            loader.load_with_options(&paths[1], &options)?,
        ];
        let keys = [
            fingerprint(&sources[0], ShaderStage::Vertex, &options),
            fingerprint(&sources[1], ShaderStage::Fragment, &options),
        ];
        let [vertex, fragment] = sources;
        let modules = [
            cache.compile(vertex, ShaderStage::Vertex, &options)?,
            cache.compile(fragment, ShaderStage::Fragment, &options)?,
        ];
        let current = build(&modules[0], &modules[1])?;
        Ok(Self {
            loader,
            paths,
            options,
            keys,
            modules,
            current,
            revision: 0,
        })
    }
    pub fn current(&self) -> &T {
        &self.current
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn modules(&self) -> &[Arc<ShaderModule>; 2] {
        &self.modules
    }
    pub fn poll(
        &mut self,
        cache: &mut ShaderCache,
        build: impl FnOnce(&ShaderModule, &ShaderModule) -> Result<T>,
    ) -> Result<bool> {
        let sources = [
            self.loader
                .load_with_options(&self.paths[0], &self.options)?,
            self.loader
                .load_with_options(&self.paths[1], &self.options)?,
        ];
        let keys = [
            fingerprint(&sources[0], ShaderStage::Vertex, &self.options),
            fingerprint(&sources[1], ShaderStage::Fragment, &self.options),
        ];
        if self.keys == keys {
            return Ok(false);
        }
        let [vertex, fragment] = sources;
        let modules = [
            cache.compile(vertex, ShaderStage::Vertex, &self.options)?,
            cache.compile(fragment, ShaderStage::Fragment, &self.options)?,
        ];
        let candidate = build(&modules[0], &modules[1])?;
        self.current = candidate;
        self.modules = modules;
        self.keys = keys;
        self.revision += 1;
        Ok(true)
    }
}
