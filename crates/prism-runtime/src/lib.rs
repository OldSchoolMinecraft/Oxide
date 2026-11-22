//! Device-independent content cache, transactional reload, and resource ownership.
mod async_compile;
mod disk_cache;
mod live_graphics;
pub use async_compile::*;
pub use disk_cache::*;
pub use live_graphics::*;
use prism_core::{Binding, Error, Result, ShaderStage};
use prism_ir::{ResourceKind, ShaderModule};
use prism_parser::{ParseOptions, Source, SourceLoader};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    path::PathBuf,
    sync::Arc,
};

/// Bounded process-local IR cache. Emitted backend binaries are intentionally not
/// cached here: each backend has its own options/toolchain identity.
pub struct ShaderCache {
    capacity: usize,
    modules: HashMap<[u8; 32], Arc<ShaderModule>>,
    order: VecDeque<[u8; 32]>,
}
impl ShaderCache {
    pub fn new(capacity: usize) -> Result<Self> {
        if capacity == 0 {
            return Err(Error::new("cache", "capacity must be nonzero"));
        }
        Ok(Self {
            capacity,
            modules: HashMap::new(),
            order: VecDeque::new(),
        })
    }
    pub fn compile(
        &mut self,
        source: Source,
        stage: ShaderStage,
        options: &ParseOptions,
    ) -> Result<Arc<ShaderModule>> {
        let key = fingerprint(&source, stage, options);
        if let Some(module) = self.modules.get(&key) {
            return Ok(module.clone());
        }
        let module = Arc::new(prism_compiler::compile(source, stage, options)?);
        if self.modules.len() == self.capacity
            && let Some(old) = self.order.pop_front()
        {
            self.modules.remove(&old);
        }
        self.order.push_back(key);
        self.modules.insert(key, module.clone());
        Ok(module)
    }
    pub fn len(&self) -> usize {
        self.modules.len()
    }
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }
}
fn fingerprint(source: &Source, stage: ShaderStage, options: &ParseOptions) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"prism-ir-v2-naga30.0.1\0");
    // Length framing makes define names/values unambiguous.
    for value in std::iter::once(format!("{stage:?}"))
        .chain(
            options
                .defines
                .iter()
                .flat_map(|(k, v)| [k.clone(), v.clone()]),
        )
        .chain(std::iter::once(source.text.clone()))
    {
        hash.update(&(value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }
    *hash.finalize().as_bytes()
}

/// Polls expanded content, including transitive includes. Failed loads/compiles
/// return diagnostics and preserve the last valid IR and fingerprint for retry.
pub struct LiveShader {
    loader: SourceLoader,
    path: PathBuf,
    stage: ShaderStage,
    options: ParseOptions,
    key: [u8; 32],
    current: Arc<ShaderModule>,
}
impl LiveShader {
    pub fn load(
        loader: SourceLoader,
        path: impl Into<PathBuf>,
        stage: ShaderStage,
        options: ParseOptions,
        cache: &mut ShaderCache,
    ) -> Result<Self> {
        let path = path.into();
        let source = loader.load_with_options(&path, &options)?;
        let key = fingerprint(&source, stage, &options);
        let current = cache.compile(source, stage, &options)?;
        Ok(Self {
            loader,
            path,
            stage,
            options,
            key,
            current,
        })
    }
    pub fn current(&self) -> Arc<ShaderModule> {
        self.current.clone()
    }
    pub fn poll(&mut self, cache: &mut ShaderCache) -> Result<bool> {
        let source = self.loader.load_with_options(&self.path, &self.options)?;
        let key = fingerprint(&source, self.stage, &self.options);
        if key == self.key {
            return Ok(false);
        }
        let replacement = cache.compile(source, self.stage, &self.options)?;
        self.current = replacement;
        self.key = key;
        Ok(true)
    }
}

/// IDs are never reused, so removed resources cannot alias new allocations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResourceId(u64);
pub struct ResourceStore<T> {
    next: u64,
    entries: BTreeMap<ResourceId, (ResourceKind, T)>,
}
impl<T> Default for ResourceStore<T> {
    fn default() -> Self {
        Self {
            next: 0,
            entries: BTreeMap::new(),
        }
    }
}
impl<T> ResourceStore<T> {
    pub fn insert(&mut self, kind: ResourceKind, value: T) -> Result<ResourceId> {
        let id = ResourceId(self.next);
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| Error::new("resource", "ID space exhausted"))?;
        self.entries.insert(id, (kind, value));
        Ok(id)
    }
    pub fn get(&self, id: ResourceId) -> Option<&T> {
        self.entries.get(&id).map(|(_, v)| v)
    }
    pub fn remove(&mut self, id: ResourceId) -> Option<T> {
        self.entries.remove(&id).map(|(_, v)| v)
    }
    /// Validate the actual bound range and image/sampler metadata in addition
    /// to resource identity. The host describes its own backend objects.
    pub fn validate_bindings_with(
        &self,
        shader: &ShaderModule,
        bindings: &BTreeMap<Binding, ResourceId>,
        describe: impl Fn(&T) -> prism_api::BindingDescriptor,
    ) -> Result<()> {
        self.validate_bindings(shader, bindings)?;
        for resource in shader.resources() {
            let value = self
                .get(bindings[&resource.binding])
                .expect("validated resource");
            describe(value).validate(resource)?;
        }
        Ok(())
    }
    /// Validate resource existence and kind before backend binding creation.
    /// Buffer sizes, texture sample types and visibility are backend checks.
    pub fn validate_bindings(
        &self,
        shader: &ShaderModule,
        bindings: &BTreeMap<Binding, ResourceId>,
    ) -> Result<()> {
        for resource in shader.resources() {
            let id = bindings
                .get(&resource.binding)
                .ok_or_else(|| Error::new("binding", format!("missing {:?}", resource.binding)))?;
            let (kind, _) = self
                .entries
                .get(id)
                .ok_or_else(|| Error::new("binding", "stale resource ID"))?;
            if *kind != resource.kind {
                return Err(Error::new("binding", "resource kind mismatch"));
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const VERT: &str = "#version 450\n#include \"body\"\n";
    const BODY: &str = "void main() { gl_Position=vec4(0,0,0,1); }";
    #[test]
    fn cache_and_transactional_include_reload() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("main"), VERT)?;
        std::fs::write(dir.path().join("body"), BODY)?;
        let mut cache = ShaderCache::new(1)?;
        let mut live = LiveShader::load(
            SourceLoader::new(dir.path())?,
            "main",
            ShaderStage::Vertex,
            ParseOptions::default(),
            &mut cache,
        )?;
        let old = live.current();
        assert!(!live.poll(&mut cache)?);
        let same = cache.compile(
            Source::inline(format!("#version 450\n{BODY}\n")),
            ShaderStage::Vertex,
            &ParseOptions::default(),
        )?;
        assert!(Arc::ptr_eq(&old, &same));
        std::fs::write(dir.path().join("body"), "broken")?;
        assert!(live.poll(&mut cache).is_err());
        assert!(Arc::ptr_eq(&old, &live.current()));
        std::fs::write(dir.path().join("body"), BODY.replace("0,0,0,1", "1,0,0,1"))?;
        assert!(live.poll(&mut cache)?);
        assert!(!Arc::ptr_eq(&old, &live.current()));
        assert_eq!(cache.len(), 1);
        std::fs::remove_file(dir.path().join("body"))?;
        assert!(live.poll(&mut cache).is_err());
        Ok(())
    }
    #[test]
    fn removed_resources_are_stale() -> Result<()> {
        let mut resources = ResourceStore::default();
        let a = resources.insert(ResourceKind::Texture, 42)?;
        assert_eq!(resources.remove(a), Some(42));
        let b = resources.insert(ResourceKind::Texture, 7)?;
        assert_ne!(a, b);
        assert_eq!(resources.get(a), None);
        Ok(())
    }
    #[test]
    fn variants_have_distinct_cache_keys_and_bindings_are_checked() -> Result<()> {
        let mut cache = ShaderCache::new(4)?;
        let text = "#version 450\nlayout(set=0,binding=0) uniform Camera { mat4 transform; } camera;\nvoid main() { gl_Position=camera.transform*vec4(0,0,0,1); }";
        let mut options = ParseOptions::default();
        let a = cache.compile(Source::inline(text), ShaderStage::Vertex, &options)?;
        options.defines.insert("VARIANT".into(), "1".into());
        let b = cache.compile(Source::inline(text), ShaderStage::Vertex, &options)?;
        assert!(!Arc::ptr_eq(&a, &b));
        assert_eq!(cache.len(), 2);
        let mut resources = ResourceStore::default();
        let mut bindings = BTreeMap::new();
        assert!(resources.validate_bindings(&a, &bindings).is_err());
        let binding = Binding {
            group: 0,
            binding: 0,
        };
        let wrong = resources.insert(ResourceKind::Texture, ())?;
        bindings.insert(binding, wrong);
        assert!(resources.validate_bindings(&a, &bindings).is_err());
        let valid = resources.insert(ResourceKind::UniformBuffer, ())?;
        bindings.insert(binding, valid);
        resources.validate_bindings(&a, &bindings)?;
        resources.remove(valid);
        assert!(resources.validate_bindings(&a, &bindings).is_err());
        Ok(())
    }
}
