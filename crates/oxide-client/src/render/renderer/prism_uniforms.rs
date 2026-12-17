//! A pack's custom uniforms (`uniform.float.name=expression` in
//! shaders.properties), evaluated each frame by Prism's `pack-uniforms`, which
//! runs beside the pack on a thread of its own (`debug_shaders::prism`).
use crate::debug_shaders::prism;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, Write},
};

/// Dropping it closes the evaluator's input, and the evaluator ends.
pub(super) struct Server {
    running: prism::Running,
}

impl Server {
    /// Starts the evaluator and reads which uniforms it serves.
    pub fn start(command: &prism::Command) -> Result<Self> {
        let mut server = Self {
            running: command.spawn()?,
        };
        let first = server.read()?;
        if let Some(error) = first["error"].as_str() {
            bail!("{error}");
        }
        Ok(server)
    }

    fn read(&mut self) -> Result<Value> {
        let mut line = String::new();
        if self.running.stdout.read_line(&mut line)? == 0 {
            bail!("The custom uniform evaluator stopped");
        }
        serde_json::from_str(&line).context("Reading the custom uniform evaluator")
    }

    /// One frame's values, as the bytes of each uniform.
    pub fn frame(&mut self, elapsed: f32, inputs: &Value) -> Result<BTreeMap<String, Vec<u8>>> {
        let stdin = &mut self.running.stdin;
        writeln!(stdin, "{}", json!({"elapsed":elapsed, "inputs":inputs}))?;
        stdin.flush()?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A ZIP holding only `shaders/` files, in the tests' own folder.
    fn pack(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/shaderpack-tests");
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join(format!("{name}-{}.zip", std::process::id()));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (file, text) in files {
            zip.start_file(*file, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    #[test]
    fn custom_uniforms_are_served_in_process_frame_by_frame() {
        let archive = pack(
            "custom-uniforms",
            &[
                ("shaders/final.fsh", "void main(){gl_FragColor=vec4(1);}"),
                (
                    "shaders/shaders.properties",
                    "uniform.float.doubled=sunAngle * 2.0\n",
                ),
            ],
        );
        let mut command = prism::Command::new("pack-uniforms");
        command.arg(&archive);
        let mut server = Server::start(&command).unwrap();
        for angle in [0.25f32, 0.125] {
            let values = server
                .frame(0.05, &json!({"sunAngle": {"f": [angle]}}))
                .unwrap();
            assert_eq!(values["doubled"], (angle * 2.).to_le_bytes());
        }
        drop(server);
        std::fs::remove_file(archive).unwrap();
    }

    #[test]
    fn an_evaluator_that_cannot_start_says_why() {
        let archive = pack("no-shaders", &[("readme.txt", "not a pack")]);
        let mut command = prism::Command::new("pack-uniforms");
        command.arg(&archive);
        let error = Server::start(&command).err().unwrap();
        assert!(format!("{error:#}").contains("shaders/"), "{error:#}");
        std::fs::remove_file(archive).unwrap();
    }
}
