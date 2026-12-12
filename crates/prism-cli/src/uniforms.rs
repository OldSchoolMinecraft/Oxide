//! Serves a pack's custom uniform expressions to a host, one frame a line.
//!
//! The first line written names what the pack declares and what it reads.
//! Each line read after that is one frame, `{"elapsed": seconds, "inputs":
//! {name: value}}`, and is answered with `{"values": {name: value}}` or
//! `{"error": text}`. A value is `{"f": [..]}` for floats and float vectors,
//! `{"i": [..]}` for integers and integer vectors, and `{"b": bool}`.
use prism_core::{Error, Result};
use prism_minecraft::{UniformValue, shaderpack::Shaderpack};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, Write},
};

fn decode(value: &Value) -> Option<UniformValue> {
    if let Some(flag) = value.get("b") {
        return flag.as_bool().map(UniformValue::Bool);
    }
    let floats = |list: &Value| -> Option<Vec<f32>> {
        list.as_array()?
            .iter()
            .map(|n| n.as_f64().map(|n| n as f32))
            .collect()
    };
    if let Some(list) = value.get("i") {
        let list: Vec<i32> = list
            .as_array()?
            .iter()
            .map(|n| n.as_i64().and_then(|n| i32::try_from(n).ok()))
            .collect::<Option<_>>()?;
        return match list.as_slice() {
            [n] => Some(UniformValue::Int(*n)),
            [a, b] => Some(UniformValue::IVec2([*a, *b])),
            _ => None,
        };
    }
    match floats(value.get("f")?)?.as_slice() {
        [n] => Some(UniformValue::Float(*n)),
        [a, b] => Some(UniformValue::Vec2([*a, *b])),
        [a, b, c] => Some(UniformValue::Vec3([*a, *b, *c])),
        [a, b, c, d] => Some(UniformValue::Vec4([*a, *b, *c, *d])),
        // Matrices arrive column by column.
        m if m.len() == 9 => Some(UniformValue::Mat3(std::array::from_fn(|column| {
            std::array::from_fn(|row| m[column * 3 + row])
        }))),
        m if m.len() == 16 => Some(UniformValue::Mat4(std::array::from_fn(|column| {
            std::array::from_fn(|row| m[column * 4 + row])
        }))),
        _ => None,
    }
}

fn encode(value: &UniformValue) -> Value {
    match value {
        UniformValue::Float(n) => json!({"f":[n]}),
        UniformValue::Int(n) => json!({"i":[n]}),
        UniformValue::Bool(flag) => json!({"b":flag}),
        UniformValue::Vec2(v) => json!({"f":v}),
        UniformValue::IVec2(v) => json!({"i":v}),
        UniformValue::Vec3(v) => json!({"f":v}),
        UniformValue::Vec4(v) => json!({"f":v}),
        UniformValue::Mat3(_) | UniformValue::Mat4(_) => Value::Null,
    }
}

pub fn run(args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    let archive = args
        .next()
        .ok_or_else(|| Error::new("cli", "missing ZIP path"))?;
    let mut environment = crate::abi::environment();
    let mut profile = None;
    let mut options = BTreeMap::new();
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| Error::new("cli", format!("missing value for {arg}")))?;
        match arg.as_str() {
            "--define" => {
                let (k, v) = value.split_once('=').unwrap_or((&value, "1"));
                environment.insert(k.into(), v.into());
            }
            "--option" => {
                let (name, value) = crate::parse_option(&value)?;
                options.insert(name, value);
            }
            "--profile" => profile = Some(value),
            _ => return Err(Error::new("cli", format!("unknown option {arg}"))),
        }
    }
    let pack = Shaderpack::open(&archive)?;
    let settings = pack.resolve_settings(environment, profile.as_deref(), options)?;
    let mut expressions = pack.properties(&settings)?.custom_uniforms()?;
    // What the host does not send reads as the loaders' "nothing here":
    // false for a flag, a biome ID no biome has, and zero otherwise.
    let defaults: BTreeMap<String, UniformValue> = expressions
        .inputs()
        .enumerate()
        .map(|(index, name)| {
            let value = if name.starts_with("is_") || name == "hideGUI" {
                UniformValue::Bool(false)
            } else if name.starts_with("BIOME_") || name.starts_with("CAT_") {
                UniformValue::Int(-2 - index as i32)
            } else if name.starts_with("PPT_") {
                UniformValue::Int(-2 - index as i32)
            } else {
                UniformValue::Float(0.0)
            };
            (name.to_owned(), value)
        })
        .collect();
    let mut output = std::io::stdout().lock();
    let mut reply = |value: Value| -> Result<()> {
        writeln!(output, "{value}")?;
        output.flush()?;
        Ok(())
    };
    reply(json!({
        "uniforms": expressions.uniforms().collect::<Vec<_>>(),
        "inputs": expressions.inputs().collect::<Vec<_>>(),
    }))?;
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let mut frame = || -> Result<Value> {
            let request: Value =
                serde_json::from_str(&line).map_err(|e| Error::new("uniforms", e))?;
            if request.get("reset") == Some(&Value::Bool(true)) {
                expressions.reset();
            }
            let mut inputs = defaults.clone();
            for (name, value) in request["inputs"].as_object().into_iter().flatten() {
                let value = decode(value)
                    .ok_or_else(|| Error::new("uniforms", format!("invalid input {name}")))?;
                inputs.insert(name.clone(), value);
            }
            let elapsed = request["elapsed"].as_f64().unwrap_or(0.0) as f32;
            let values = expressions.evaluate(&inputs, elapsed)?;
            Ok(json!({"values": values
                .iter()
                .map(|(name, value)| (name.clone(), encode(value)))
                .collect::<serde_json::Map<_, _>>()}))
        };
        let answer = frame().unwrap_or_else(|e| json!({"error": e.message}));
        reply(answer)?;
    }
    Ok(())
}
