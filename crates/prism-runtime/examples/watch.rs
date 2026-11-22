//! Watch a shader and its includes without initializing a graphics device.
use prism_core::{Error, Result, ShaderStage};
use prism_parser::{ParseOptions, SourceLoader};
use prism_runtime::{LiveShader, ShaderCache};
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let root = args
        .next()
        .ok_or_else(|| Error::new("watch", "usage: watch ROOT FILE STAGE"))?;
    let path = args
        .next()
        .ok_or_else(|| Error::new("watch", "missing FILE"))?;
    let stage: ShaderStage = args
        .next()
        .ok_or_else(|| Error::new("watch", "missing STAGE"))?
        .parse()?;
    let mut cache = ShaderCache::new(16)?;
    let mut shader = LiveShader::load(
        SourceLoader::new(root)?,
        path,
        stage,
        ParseOptions::default(),
        &mut cache,
    )?;
    println!(
        "Loaded {:?}; edit source/includes to reload. Ctrl+C exits.",
        stage
    );
    let mut previous_error = String::new();
    loop {
        match shader.poll(&mut cache) {
            Ok(true) => {
                println!("Reloaded; {} resources", shader.current().resources().len());
                previous_error.clear();
            }
            Ok(false) => {
                previous_error.clear();
            }
            Err(error) => {
                let diagnostic = error.to_string();
                if diagnostic != previous_error {
                    eprintln!("{diagnostic}\nRetaining last valid shader.");
                    previous_error = diagnostic;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}
