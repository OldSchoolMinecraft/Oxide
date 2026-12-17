//! Run twice to see the persistent hit. Works without a GPU or graphics backend.
use prism_api::{ArtifactFormat, ShaderBackend};
use prism_core::{Error, Result, ShaderStage};
use prism_parser::{ParseOptions, Source};
use prism_runtime::{ArtifactKey, CompileWorker, DiskCache};
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let root = args.next().ok_or_else(|| {
        Error::new(
            "example",
            "usage: offline_cache CACHE_DIRECTORY OUTPUT.wgsl",
        )
    })?;
    let output = args
        .next()
        .ok_or_else(|| Error::new("example", "missing output path"))?;
    let source = Source::inline(
        "#version 450\nlayout(location=0) out vec4 color;void main(){color=vec4(0.2,0.6,0.3,1.0);}",
    );
    let options = ParseOptions::default();
    let key = ArtifactKey::new(
        &source,
        ShaderStage::Fragment,
        &options,
        ArtifactFormat::Wgsl,
        "prism-wgsl-naga30.0.1-v1",
        "explicit-types;portable-profile-v1",
    )?;
    let cache = DiskCache::new(root, 16 * 1024 * 1024)?;
    let artifact = if let Some(artifact) = cache.get(key)? {
        println!("persistent cache hit");
        artifact
    } else {
        let worker = CompileWorker::new(2)?;
        let task = worker.submit(source, ShaderStage::Fragment, options)?;
        // A windowed application can keep rendering and poll task.try_result().
        let module = task.wait()?;
        let artifact = prism_backend_wgsl::WgslCompiler.compile(&module)?;
        cache.put(key, &artifact)?;
        println!("compiled on worker and stored artifact");
        artifact
    };
    std::fs::write(output, artifact.bytes)?;
    Ok(())
}
