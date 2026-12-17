//! Prism's shader tools, as a library and as the `prism-cli` binary.
pub mod abi;
mod import;
mod plan;
mod preview;
mod uniforms;
use prism_api::ShaderBackend;
use prism_core::{Error, Result, ShaderStage};
use prism_parser::{ParseOptions, SourceLoader};
use std::{
    io::{BufRead, Write},
    path::PathBuf,
};
fn parse_option(assignment: &str) -> Result<(String, Option<String>)> {
    let (name, value) = assignment.split_once('=').ok_or_else(|| {
        Error::new(
            "cli",
            "option requires NAME=VALUE (true/false for booleans)",
        )
    })?;
    let value = match value {
        "false" => None,
        "true" => Some(String::new()),
        value => Some(value.into()),
    };
    Ok((name.into(), value))
}
/// Runs one `prism-cli` command: `args` are the words after the program's name, `input`
/// stands for standard input (read only by `pack-uniforms`) and `output` for standard
/// output. A host can call this in its own process, as Oxide does, instead of starting the
/// binary; the binary is this function on the process's own streams.
pub fn run(args: Vec<String>, input: &mut dyn BufRead, output: &mut dyn Write) -> Result<()> {
    let mut args = args.into_iter();
    let Some(command) = args.next() else {
        usage(output)?;
        return Ok(());
    };
    if command == "--help" || command == "help" {
        usage(output)?;
        return Ok(());
    }
    if command == "abi" {
        abi::print(output)?;
        return Ok(());
    }
    if command == "pack-preview" {
        return preview::run(args.collect());
    }
    if command == "pack-plan" {
        return plan::run(args.collect(), output);
    }
    if command == "pack-uniforms" {
        return uniforms::run(args.collect(), input, output);
    }
    if command == "pack-import" {
        return import::run(args.collect(), output);
    }
    if matches!(command.as_str(), "pack-report" | "pack-final") {
        return pack_tools(&command, args.collect(), output);
    }
    if !["validate", "compile", "inspect"].contains(&command.as_str()) {
        return Err(Error::new("cli", "expected validate, compile, or inspect"));
    }
    let root = PathBuf::from(
        args.next()
            .ok_or_else(|| Error::new("cli", "missing shader root"))?,
    );
    let file = args
        .next()
        .ok_or_else(|| Error::new("cli", "missing source path relative to root"))?;
    let stage: ShaderStage = args
        .next()
        .ok_or_else(|| Error::new("cli", "missing stage"))?
        .parse()?;
    let mut options = ParseOptions::default();
    let mut target = "spirv".to_owned();
    let mut destination = None;
    let mut dxc = PathBuf::from("dxc");
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| Error::new("cli", format!("missing value for {arg}")))?;
        match arg.as_str() {
            "--target" => target = value,
            "--output" => destination = Some(PathBuf::from(value)),
            "--dxc" => dxc = value.into(),
            "--define" => {
                let (name, value) = value.split_once('=').unwrap_or((&value, "1"));
                options.defines.insert(name.into(), value.into());
            }
            _ => return Err(Error::new("cli", format!("unknown option: {arg}"))),
        }
    }
    let source = SourceLoader::new(root)?.load_with_options(file, &options)?;
    let module = prism_compiler::compile(source, stage, &options)?;
    match command.as_str() {
        "validate" => writeln!(output, "valid {stage:?} shader")?,
        "inspect" => {
            writeln!(output, "{stage:?} entry {}", module.entry_point())?;
            writeln!(
                output,
                "inputs: {:?}\noutputs: {:?}",
                module.inputs(),
                module.outputs()
            )?;
            for r in module.resources() {
                writeln!(
                    output,
                    "{:?} {:?} {} {:?}",
                    r.binding, r.kind, r.name, r.layout
                )?;
            }
        }
        _ => {
            let artifact = match target.as_str() {
                "spirv" => prism_backend_vulkan::VulkanCompiler.compile(&module)?,
                "wgsl" => prism_backend_wgsl::WgslCompiler.compile(&module)?,
                "hlsl" => prism_backend_dx12::Dx12Compiler.compile(&module)?,
                "dxil" => prism_backend_dx12::Dxc::new(dxc).compile(&module)?,
                _ => {
                    return Err(Error::new(
                        "cli",
                        "target must be spirv, wgsl, hlsl, or dxil",
                    ));
                }
            };
            let destination =
                destination.ok_or_else(|| Error::new("cli", "compile requires --output PATH"))?;
            std::fs::write(&destination, &artifact.bytes)?;
            writeln!(
                output,
                "wrote {:?}, {} bytes, entry {} to {}",
                artifact.format,
                artifact.bytes.len(),
                artifact.entry_point,
                destination.display()
            )?;
        }
    }
    Ok(())
}
fn usage(output: &mut dyn Write) -> Result<()> {
    writeln!(
        output,
        "prism-cli pack-preview PACK.zip OUTPUT_DIRECTORY [--dimension world0|world-1|world1] [--profile NAME] [--option NAME=VALUE]\nprism-cli pack-plan PACK.zip [--profile NAME] [--option NAME=VALUE] [--define NAME=VALUE] [--output report.json]\nprism-cli pack-report PACK.zip [--output report.json] [--define NAME=VALUE]\nprism-cli pack-final PACK.zip PROGRAM OUTPUT.wgsl [--glsl OUTPUT.glsl] [--define NAME=VALUE]"
    )?;
    writeln!(
        output,
        "prism-cli pack-import PACK.zip MANIFEST.json OUTPUT_DIRECTORY\nprism-cli pack-uniforms PACK.zip [--profile NAME] [--option NAME=VALUE] [--define NAME=VALUE]\n  (serves custom uniform values: one JSON frame a line on stdin)\nprism-cli abi\nPrism shader tools\nprism-cli <validate|inspect|compile> ROOT FILE <vert|frag|comp>\n  [--define NAME=VALUE] [--target spirv|wgsl|hlsl|dxil] [--output PATH] [--dxc PATH]"
    )?;
    Ok(())
}

fn pack_tools(command: &str, args: Vec<String>, stdout: &mut dyn Write) -> Result<()> {
    use prism_minecraft::shaderpack::Shaderpack;
    let mut args = args.into_iter();
    let archive = args
        .next()
        .ok_or_else(|| Error::new("cli", "missing ZIP path"))?;
    let program = if command == "pack-final" {
        Some(
            args.next()
                .ok_or_else(|| Error::new("cli", "missing final.fsh path relative to shaders/"))?,
        )
    } else {
        None
    };
    let output = if command == "pack-final" {
        Some(PathBuf::from(args.next().ok_or_else(|| {
            Error::new("cli", "missing WGSL output path")
        })?))
    } else {
        None
    };
    // Explicit host environment, not a claim to implement all Iris macros.
    let mut defines = crate::abi::environment();
    let mut report_output = None;
    let mut glsl_output = None;
    let mut preprocessed_output = None;
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| Error::new("cli", "missing option value"))?;
        match arg.as_str() {
            "--define" => {
                let (k, v) = value.split_once('=').unwrap_or((&value, "1"));
                defines.insert(k.into(), v.into());
            }
            "--output" if command == "pack-report" => report_output = Some(PathBuf::from(value)),
            "--glsl" if command == "pack-final" => glsl_output = Some(PathBuf::from(value)),
            "--preprocessed" if command == "pack-final" => {
                preprocessed_output = Some(PathBuf::from(value))
            }
            _ => return Err(Error::new("cli", format!("unknown pack option {arg}"))),
        }
    }
    let pack = Shaderpack::open(&archive)?;
    if let Some(program) = program {
        if let Some(path) = preprocessed_output {
            std::fs::write(path, pack.preprocess(&program, &defines)?)?;
        }
        let converted = pack.convert_final(&program, &defines)?;
        if let Some(path) = glsl_output {
            std::fs::write(path, &converted.glsl)?;
        }
        let module = prism_compiler::compile(
            prism_parser::Source::inline(converted.glsl),
            ShaderStage::Fragment,
            &ParseOptions::default(),
        )?;
        let artifact = prism_backend_wgsl::WgslCompiler.compile(&module)?;
        let mut bytes = abi::final_header();
        bytes.extend(artifact.bytes);
        std::fs::write(output.expect("pack-final output parsed"), bytes)?;
        writeln!(
            stdout,
            "Exported {program}: {} dependencies; scene alias {:?}. Only this final pass is executed; upstream pack passes are not implemented.",
            converted.dependencies.len(),
            converted.scene_texture
        )?;
    } else {
        let mut programs = Vec::new();
        for path in pack.final_fragments() {
            let attempt = pack.convert_final(path,&defines).and_then(|converted| {
                let module = prism_compiler::compile(prism_parser::Source::inline(converted.glsl),ShaderStage::Fragment,&ParseOptions::default())?;
                let artifact = prism_backend_wgsl::WgslCompiler.compile(&module)?;
                Ok(serde_json::json!({"program":path,"status":"compiled-final-only","dependencies":converted.dependencies,"scene_alias":converted.scene_texture,"wgsl_bytes":artifact.bytes.len()}))
            });
            programs.push(attempt.unwrap_or_else(|e| serde_json::json!({"program":path,"status":"blocked","phase":e.phase,"diagnostic":e.message})));
        }
        let report = serde_json::json!({"schema":abi::PACK_REPORT,"archive":archive,"text_files":pack.files().count(),"environment":defines,"scope":"single scene-input final fragments only; no upstream pass replay or shaderpack visual compatibility claim","programs":programs});
        let text = serde_json::to_string_pretty(&report).map_err(|e| Error::new("report", e))?;
        if let Some(path) = report_output {
            std::fs::write(path, text)?;
        } else {
            writeln!(stdout, "{text}")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn commands_run_in_process_on_given_streams() {
        let mut output = Vec::new();
        super::run(vec!["abi".into()], &mut std::io::empty(), &mut output).unwrap();
        let table: serde_json::Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(table["final"], super::abi::FINAL);
        assert_eq!(table["mc_version"], super::abi::MC_VERSION);
        let error = super::run(
            vec!["nonsense".into()],
            &mut std::io::empty(),
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("expected validate"), "{error}");
    }
}
