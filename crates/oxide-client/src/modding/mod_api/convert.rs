//! Plain data across the boundary: Lua values to JSON and back, for storage now and for
//! messages between mods and servers later. Only numbers, text, booleans and tables of those
//! cross, within limits, so nothing a script builds can be large or endless here.

use mlua::{Lua, Value};

const MAX_DEPTH: usize = 16;
const MAX_NODES: usize = 10_000;
const MAX_TEXT: usize = 64 * 1024;

pub fn to_json(value: &Value) -> mlua::Result<serde_json::Value> {
    let mut nodes = 0;
    lua_to_json(value, 0, &mut nodes)
}

fn refuse(what: &str) -> mlua::Error {
    mlua::Error::runtime(format!("only plain data can be kept: {what}"))
}

fn number(value: f64) -> mlua::Result<serde_json::Value> {
    if value.fract() == 0. && value.abs() < 9_007_199_254_740_992. {
        return Ok(serde_json::Value::from(value as i64));
    }
    serde_json::Number::from_f64(value)
        .map(serde_json::Value::Number)
        .ok_or_else(|| refuse("a number that is not finite"))
}

fn lua_to_json(value: &Value, depth: usize, nodes: &mut usize) -> mlua::Result<serde_json::Value> {
    *nodes += 1;
    if *nodes > MAX_NODES {
        return Err(refuse("more than 10000 values"));
    }
    Ok(match value {
        Value::Nil => serde_json::Value::Null,
        Value::Boolean(value) => serde_json::Value::Bool(*value),
        Value::Integer(value) => serde_json::Value::from(*value),
        Value::Number(value) => number(*value)?,
        Value::String(text) => {
            let text = text
                .to_str()
                .map_err(|_| refuse("text that is not UTF-8"))?;
            if text.len() > MAX_TEXT {
                return Err(refuse("text longer than 65536 bytes"));
            }
            serde_json::Value::String(text.to_owned())
        }
        Value::Table(table) => {
            if depth >= MAX_DEPTH {
                return Err(refuse(
                    "tables nested more than 16 deep, or inside themselves",
                ));
            }
            let length = table.raw_len();
            let mut list = Vec::new();
            let mut object = serde_json::Map::new();
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                let value = lua_to_json(&value, depth + 1, nodes)?;
                match key {
                    // A sequence comes in order; anything else makes the table an object.
                    Value::Integer(index)
                        if object.is_empty() && index as usize == list.len() + 1 =>
                    {
                        list.push(value);
                    }
                    Value::Number(index)
                        if object.is_empty() && index == (list.len() + 1) as f64 =>
                    {
                        list.push(value);
                    }
                    Value::String(key) => {
                        let key = key
                            .to_str()
                            .map_err(|_| refuse("a key that is not UTF-8"))?;
                        if !list.is_empty() {
                            return Err(refuse("a table with both a list and named keys"));
                        }
                        object.insert(key.to_owned(), value);
                    }
                    _ => {
                        return Err(refuse(
                            "a table key that is neither text nor a list's index",
                        ));
                    }
                }
            }
            if list.len() != length || (!list.is_empty() && !object.is_empty()) {
                return Err(refuse("a table with both a list and named keys"));
            }
            if object.is_empty() {
                serde_json::Value::Array(list)
            } else {
                serde_json::Value::Object(object)
            }
        }
        other => return Err(refuse(&format!("not a {}", other.type_name()))),
    })
}

pub fn from_json(lua: &Lua, value: &serde_json::Value) -> mlua::Result<Value> {
    Ok(match value {
        serde_json::Value::Null => Value::Nil,
        serde_json::Value::Bool(value) => Value::Boolean(*value),
        serde_json::Value::Number(value) => Value::Number(value.as_f64().unwrap_or(0.)),
        serde_json::Value::String(text) => Value::String(lua.create_string(text)?),
        serde_json::Value::Array(values) => {
            let table = lua.create_table()?;
            for (index, value) in values.iter().enumerate() {
                table.raw_seti(index + 1, from_json(lua, value)?)?;
            }
            Value::Table(table)
        }
        serde_json::Value::Object(values) => {
            let table = lua.create_table()?;
            for (key, value) in values {
                table.raw_set(key.as_str(), from_json(lua, value)?)?;
            }
            Value::Table(table)
        }
    })
}

/// How many bytes JSON has written out, without writing it.
pub fn length(json: &serde_json::Value) -> usize {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    let _ = serde_json::to_writer(&mut count, json);
    count.0
}
