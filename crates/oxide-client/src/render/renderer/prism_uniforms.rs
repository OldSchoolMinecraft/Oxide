//! A pack's custom uniforms (`uniform.float.name=expression` in
//! shaders.properties), evaluated each frame by `prism-cli pack-uniforms`.
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

pub(super) struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    /// Starts the evaluator and reads which uniforms it serves.
    pub fn start(command: &[std::ffi::OsString]) -> Result<Self> {
        let (program, arguments) = command.split_first().context("No evaluator command")?;
        let mut child = Command::new(program)
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().context("No evaluator input")?;
        let stdout = BufReader::new(child.stdout.take().context("No evaluator output")?);
        let mut server = Self {
            child,
            stdin,
            stdout,
        };
        server.read()?;
        Ok(server)
    }

    fn read(&mut self) -> Result<Value> {
        let mut line = String::new();
        if self.stdout.read_line(&mut line)? == 0 {
            bail!("The custom uniform evaluator stopped");
        }
        Ok(serde_json::from_str(&line)?)
    }

    /// One frame's values, as the bytes of each uniform.
    pub fn frame(&mut self, elapsed: f32, inputs: &Value) -> Result<BTreeMap<String, Vec<u8>>> {
        writeln!(
            self.stdin,
            "{}",
            json!({"elapsed":elapsed, "inputs":inputs})
        )?;
        self.stdin.flush()?;
        let answer = self.read()?;
        if let Some(error) = answer["error"].as_str() {
            bail!("{error}");
        }
        let mut values = BTreeMap::new();
        for (name, value) in answer["values"].as_object().context("No values")? {
            let mut bytes = Vec::new();
            if let Some(flag) = value["b"].as_bool() {
                bytes.extend(u32::from(flag).to_le_bytes());
            }
            for number in value["f"].as_array().into_iter().flatten() {
                bytes.extend((number.as_f64().unwrap_or(0.) as f32).to_le_bytes());
            }
            for number in value["i"].as_array().into_iter().flatten() {
                bytes.extend((number.as_i64().unwrap_or(0) as i32).to_le_bytes());
            }
            values.insert(name.clone(), bytes);
        }
        Ok(values)
    }
}
