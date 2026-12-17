//! Prism, the shader pack converter, run inside the client.
//!
//! Prism is built with Oxide (`prism/` in this repository) and its commands are those of
//! `prism-cli`, given the same words. Each runs on a thread of its own with a large stack,
//! since the GLSL front end recurses with a shader's nesting, and a panic in it is an error
//! for the pack, not the game's end. `pack-uniforms` keeps running beside the pack, reading
//! frames from a pipe as it read them from standard input in a process of its own.
use anyhow::{Context, Result, anyhow, bail};
use std::{
    ffi::{OsStr, OsString},
    io::{BufReader, PipeReader, PipeWriter, Write},
};

/// The stack of a converter thread. Address space only until the converter uses it.
const STACK: usize = 256 * 1024 * 1024;

/// A converter command, built as `std::process::Command` builds a process's.
#[derive(Clone, Debug, Default)]
pub(crate) struct Command {
    args: Vec<OsString>,
}

/// What a finished command wrote, and whether it succeeded. On failure `stderr` holds the
/// converter's error as `prism-cli` would have printed it.
pub(crate) struct Output {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Command {
    /// A command whose first word names what to do (`pack-plan`, `pack-import`...).
    pub fn new(command: &str) -> Self {
        Self {
            args: vec![command.into()],
        }
    }

    pub fn arg(&mut self, arg: impl AsRef<OsStr>) -> &mut Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    fn words(&self) -> Result<Vec<String>> {
        self.args
            .iter()
            .map(|word| {
                word.to_str()
                    .map(str::to_owned)
                    .with_context(|| format!("Shader pack path is not Unicode: {word:?}"))
            })
            .collect()
    }

    /// Runs the command to its end.
    pub fn output(&self) -> Result<Output> {
        let words = self.words()?;
        let thread = std::thread::Builder::new()
            .name("Prism converter".into())
            .stack_size(STACK)
            .spawn(move || {
                let mut stdout = Vec::new();
                let result = prism_cli::run(words, &mut std::io::empty(), &mut stdout);
                (result, stdout)
            })
            .context("Starting the shader pack converter")?;
        Ok(match thread.join() {
            Ok((Ok(()), stdout)) => Output {
                success: true,
                stdout,
                stderr: Vec::new(),
            },
            Ok((Err(error), stdout)) => Output {
                success: false,
                stdout,
                stderr: error.to_string().into_bytes(),
            },
            Err(panic) => Output {
                success: false,
                stdout: Vec::new(),
                stderr: format!("the converter failed: {}", panic_message(&*panic)).into_bytes(),
            },
        })
    }

    /// Runs the command beside the caller, which writes its input and reads its output.
    pub fn spawn(&self) -> Result<Running> {
        let words = self.words()?;
        let (input, stdin) = std::io::pipe()?;
        let (stdout, output) = std::io::pipe()?;
        std::thread::Builder::new()
            .name("Prism uniforms".into())
            .stack_size(STACK)
            .spawn(move || {
                let mut input = BufReader::new(input);
                let mut output = output;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    prism_cli::run(words, &mut input, &mut output)
                }));
                // The reader sees the end of the output either way; an error line first
                // says why, where the host is still reading.
                let error = match result {
                    Ok(Ok(())) => return,
                    Ok(Err(error)) => error.to_string(),
                    Err(panic) => panic_message(&*panic),
                };
                let _ = writeln!(output, "{}", serde_json::json!({ "error": error }));
            })
            .context("Starting the shader pack converter")?;
        Ok(Running {
            stdin,
            stdout: BufReader::new(stdout),
        })
    }
}

/// A command running beside its host. Dropping it closes its input, and the command ends
/// once it reads that.
pub(crate) struct Running {
    pub stdin: PipeWriter,
    pub stdout: BufReader<PipeReader>,
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "it panicked".into())
}

/// Runs `command` and fails with the converter's error if it does.
pub(crate) fn run(command: &Command) -> Result<Output> {
    let output = command.output()?;
    if !output.success {
        bail!(
            "Prism compilation failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output)
}

/// The error of a failed `output`, for callers that keep the stderr text themselves.
pub(crate) fn failure(output: &Output) -> anyhow::Error {
    anyhow!("{}", String::from_utf8_lossy(&output.stderr).trim())
}
