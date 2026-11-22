use prism_api::{Artifact, ArtifactFormat};
use prism_core::{Error, Result, ShaderStage};
use prism_parser::{ParseOptions, Source, SourceLoader};
use prism_runtime::*;
use std::sync::Arc;
const VERT: &str = "#version 450\nvoid main(){gl_Position=vec4(0,0,0,1);}";
const FRAG: &str = "#version 450\nlayout(location=0) out vec4 color;void main(){color=vec4(1);}";
#[test]
fn worker_delivers_success_and_failure() -> Result<()> {
    let worker = CompileWorker::new(2)?;
    let good = worker.submit(
        Source::inline(VERT),
        ShaderStage::Vertex,
        ParseOptions::default(),
    )?;
    let bad = worker.submit(
        Source::inline("bad"),
        ShaderStage::Vertex,
        ParseOptions::default(),
    )?;
    assert_eq!(good.wait()?.stage(), ShaderStage::Vertex);
    assert!(bad.wait().is_err());
    assert!(CompileWorker::new(0).is_err());
    Ok(())
}
#[test]
fn reload_keeps_bundle_and_both_modules_on_build_failure() -> Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("v"), VERT)?;
    std::fs::write(dir.path().join("f"), FRAG)?;
    let mut cache = ShaderCache::new(8)?;
    let mut live = LiveGraphics::load(
        SourceLoader::new(dir.path())?,
        ["v".into(), "f".into()],
        ParseOptions::default(),
        &mut cache,
        |_, _| Ok(10),
    )?;
    let old = live.modules()[1].clone();
    std::fs::write(dir.path().join("f"), FRAG.replace("vec4(1)", "vec4(0)"))?;
    assert!(
        live.poll(&mut cache, |_, _| Err(Error::new(
            "pipeline",
            "candidate rejected"
        )))
        .is_err()
    );
    assert_eq!(*live.current(), 10);
    assert_eq!(live.revision(), 0);
    assert!(Arc::ptr_eq(&old, &live.modules()[1]));
    assert!(live.poll(&mut cache, |_, _| Ok(20))?);
    assert_eq!(*live.current(), 20);
    assert_eq!(live.revision(), 1);
    assert!(!live.poll(&mut cache, |_, _| panic!("unchanged candidate built"))?);
    Ok(())
}
#[test]
fn disk_cache_restarts_checks_corruption_options_and_eviction() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = Source::inline(VERT);
    let options = ParseOptions::default();
    let key = |variant: &str| {
        ArtifactKey::new(
            &source,
            ShaderStage::Vertex,
            &options,
            ArtifactFormat::Wgsl,
            "naga30.0.1",
            variant,
        )
    };
    let artifact = Artifact {
        format: ArtifactFormat::Wgsl,
        bytes: b"test artifact".to_vec(),
        entry_point: "main".into(),
    };
    DiskCache::new(dir.path(), 1024)?.put(key("A")?, &artifact)?;
    let cache = DiskCache::new(dir.path(), 1024)?;
    assert_eq!(cache.get(key("A")?)?.unwrap().bytes, artifact.bytes);
    assert!(cache.get(key("B")?)?.is_none());
    let path = std::fs::read_dir(dir.path())?.next().unwrap()?.path();
    std::fs::write(path, b"truncated")?;
    assert!(cache.get(key("A")?)?.is_none());
    let cache = DiskCache::new(dir.path(), 100)?;
    cache.put(key("A")?, &artifact)?;
    cache.put(key("B")?, &artifact)?;
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    assert!(
        cache
            .put(
                key("large")?,
                &Artifact {
                    bytes: vec![0; 101],
                    ..artifact
                }
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn described_binding_rejects_undersized_range() -> Result<()> {
    let mut cache = ShaderCache::new(1)?;
    let shader=cache.compile(Source::inline("#version 450\nlayout(set=0,binding=0) uniform Camera {mat4 transform;} camera;void main(){gl_Position=camera.transform*vec4(0,0,0,1);}"),ShaderStage::Vertex,&ParseOptions::default())?;
    let mut resources = ResourceStore::default();
    let small = resources.insert(prism_ir::ResourceKind::UniformBuffer, 32u64)?;
    let describe = |size: &u64| prism_api::BindingDescriptor::Buffer {
        kind: prism_ir::ResourceKind::UniformBuffer,
        bytes: *size,
        read_only: true,
    };
    let binding = prism_core::Binding {
        group: 0,
        binding: 0,
    };
    assert!(
        resources
            .validate_bindings_with(&shader, &[(binding, small)].into(), describe)
            .is_err()
    );
    let large = resources.insert(prism_ir::ResourceKind::UniformBuffer, 128u64)?;
    resources.validate_bindings_with(&shader, &[(binding, large)].into(), describe)?;
    Ok(())
}
