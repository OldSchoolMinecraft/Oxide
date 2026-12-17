//! CPU expressions over host-provided frame values.
use super::PackProperties;
use crate::{UniformType, UniformValue};
use prism_core::{Error, Result};
use prism_parser::{TokenKind, lex};
use std::collections::{BTreeMap, BTreeSet};

use UniformValue::{Bool, Float, Int, Vec2, Vec3, Vec4};

impl UniformValue {
    fn number(&self) -> Result<f32> {
        match self {
            Float(value) => Ok(*value),
            Int(value) => Ok(*value as f32),
            _ => Err(error("expected a number")),
        }
    }

    fn boolean(&self) -> Result<bool> {
        match self {
            Bool(value) => Ok(*value),
            _ => Err(error("expected a boolean")),
        }
    }

    fn component(&self, index: usize) -> Result<Self> {
        let values: &[f32] = match self {
            UniformValue::Mat4(columns) => {
                return columns
                    .get(index)
                    .map(|column| Vec4(*column))
                    .ok_or_else(|| error("matrix column out of range"));
            }
            UniformValue::Mat3(columns) => {
                return columns
                    .get(index)
                    .map(|column| Vec3(*column))
                    .ok_or_else(|| error("matrix column out of range"));
            }
            Vec2(values) => values,
            Vec3(values) => values,
            Vec4(values) => values,
            UniformValue::IVec2(values) => {
                return values
                    .get(index)
                    .copied()
                    .map(Int)
                    .ok_or_else(|| error("vector component out of range"));
            }
            _ => return Err(error("expected a vector")),
        };
        values
            .get(index)
            .map(|value| Float(*value))
            .ok_or_else(|| error("vector component out of range"))
    }

    fn finite(&self) -> bool {
        match self {
            Float(value) => value.is_finite(),
            Vec2(value) => value.iter().all(|v| v.is_finite()),
            Vec3(value) => value.iter().all(|v| v.is_finite()),
            Vec4(value) => value.iter().all(|v| v.is_finite()),
            _ => true,
        }
    }
}

fn declaration_type(name: &str) -> Result<UniformType> {
    Ok(match name {
        "bool" => UniformType::Bool,
        "int" => UniformType::Int,
        "float" => UniformType::Float,
        "vec2" => UniformType::Vec2,
        "vec3" => UniformType::Vec3,
        "vec4" => UniformType::Vec4,
        _ => return Err(error(format!("unsupported type {name}"))),
    })
}

fn declared_value(ty: UniformType, value: UniformValue) -> Result<UniformValue> {
    match value {
        value if value.ty() == ty => Ok(value),
        Int(value) if ty == UniformType::Float => Ok(Float(value as f32)),
        _ => Err(error("expression does not match the declared type")),
    }
}

#[derive(Debug)]
enum Expr {
    Literal(UniformValue),
    Name(String),
    Component(Box<Self>, usize),
    Unary(String, Box<Self>),
    Binary(String, Box<Self>, Box<Self>),
    Call(String, Vec<Self>, usize),
}

struct Parser<'a> {
    words: std::iter::Peekable<std::vec::IntoIter<(&'a str, TokenKind)>>,
    references: BTreeSet<String>,
    next_call: usize,
}

fn error(message: impl std::fmt::Display) -> Error {
    Error::new("custom-uniform", message)
}

impl<'a> Parser<'a> {
    fn peek(&mut self) -> Option<&'a str> {
        self.words.peek().map(|(word, _)| *word)
    }

    fn eat(&mut self, word: &str) -> bool {
        self.words.next_if(|(next, _)| *next == word).is_some()
    }

    fn require(&mut self, word: &str) -> Result<()> {
        if self.eat(word) {
            Ok(())
        } else {
            Err(error(format!("expected {word}")))
        }
    }

    fn expression(&mut self, minimum: u8, depth: usize) -> Result<Expr> {
        if depth >= 64 {
            return Err(error("expression nesting exceeds 64"));
        }
        let (word, kind) = self
            .words
            .next()
            .ok_or_else(|| error("expected expression"))?;
        let mut left = match word {
            "(" => {
                let expr = self.expression(0, depth + 1)?;
                self.require(")")?;
                expr
            }
            "+" | "-" | "!" => Expr::Unary(word.into(), Box::new(self.expression(7, depth + 1)?)),
            "true" | "false" => Expr::Literal(Bool(word == "true")),
            "pi" => Expr::Literal(Float(std::f32::consts::PI)),
            _ if kind == TokenKind::Number => {
                let value = if let Ok(value) = word.parse::<i32>() {
                    Int(value)
                } else {
                    Float(
                        word.parse()
                            .map_err(|_| error(format!("invalid number {word}")))?,
                    )
                };
                if !value.finite() {
                    return Err(error(format!("invalid number {word}")));
                }
                Expr::Literal(value)
            }
            _ if kind == TokenKind::Identifier && self.eat("(") => {
                let mut args = Vec::new();
                if !self.eat(")") {
                    loop {
                        args.push(self.expression(0, depth + 1)?);
                        if self.eat(")") {
                            break;
                        }
                        self.require(",")?;
                    }
                }
                let count = args.len();
                let valid = match word {
                    "if" => count >= 3 && count % 2 == 1,
                    "in" => count >= 2,
                    "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "frac" | "abs" | "floor"
                    | "ceil" | "round" | "signum" | "sqrt" | "exp" | "log" | "exp2" | "log2"
                    | "exp10" | "log10" | "torad" | "todeg" => count == 1,
                    "pow" | "vec2" | "atan2" | "fmod" => count == 2,
                    "min" | "max" => count >= 2,
                    "clamp" | "between" | "vec3" | "mix" => count == 3,
                    "vec4" => count == 4,
                    // smooth([id], value, [fadeUp, [fadeDown]]). An integer
                    // literal in front is the OptiFine ID; Iris keeps
                    // separate history for each call site either way.
                    "smooth" => (1..=4).contains(&count),
                    _ => false,
                };
                if !valid {
                    return Err(error(format!(
                        "unsupported call {word} with {count} arguments"
                    )));
                }
                let site = self.next_call;
                self.next_call += usize::from(word == "smooth");
                Expr::Call(word.into(), args, site)
            }
            _ if kind == TokenKind::Identifier => {
                self.references.insert(word.into());
                Expr::Name(word.into())
            }
            _ => return Err(error(format!("unexpected token {word}"))),
        };
        // `matrix.column.row`: the lexer reads `.0` as a number.
        while let Some(indices) = self
            .words
            .next_if(|(word, kind)| {
                *kind == TokenKind::Number
                    && word.starts_with('.')
                    && word[1..]
                        .split('.')
                        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            })
            .map(|(word, _)| word)
        {
            for index in indices[1..].split('.') {
                let index = index
                    .parse::<usize>()
                    .ok()
                    .filter(|index| *index < 4)
                    .ok_or_else(|| error("matrix index out of range"))?;
                left = Expr::Component(Box::new(left), index);
            }
        }
        while self.eat(".") {
            let index = match self.words.next().map(|(word, _)| word) {
                Some("x" | "r") => 0,
                Some("y" | "g") => 1,
                Some("z" | "b") => 2,
                Some("w" | "a") => 3,
                _ => return Err(error("unsupported vector component")),
            };
            left = Expr::Component(Box::new(left), index);
        }
        while let Some(op) = self.peek() {
            let priority = match op {
                "||" => 1,
                "&&" => 2,
                "==" | "!=" => 3,
                "<" | ">" | "<=" | ">=" => 4,
                "+" | "-" => 5,
                "*" | "/" | "%" => 6,
                _ => break,
            };
            if priority < minimum {
                break;
            }
            self.words.next();
            left = Expr::Binary(
                op.into(),
                Box::new(left),
                Box::new(self.expression(priority + 1, depth + 1)?),
            );
        }
        Ok(left)
    }
}

#[derive(Debug)]
struct Declaration {
    expr: Expr,
    ty: UniformType,
    uniform: bool,
    references: BTreeSet<String>,
}

/// One compiled expression set per configured pack. Own separate instances for
/// independent views or worlds, or reset history on transitions.
#[derive(Debug)]
pub struct CustomUniforms {
    ordered: Vec<(String, Declaration)>,
    inputs: BTreeSet<String>,
    history: Vec<Option<f32>>,
}

impl PackProperties {
    pub fn custom_uniforms(&self) -> Result<CustomUniforms> {
        let mut pending = BTreeMap::new();
        let mut next_call = 0;
        for (key, expression) in &self.values {
            let (uniform, suffix) = if let Some(suffix) = key.strip_prefix("uniform.") {
                (true, suffix)
            } else if let Some(suffix) = key.strip_prefix("variable.") {
                (false, suffix)
            } else {
                continue;
            };
            let mut compile = || -> Result<_> {
                let (ty, name) = suffix
                    .split_once('.')
                    .filter(|(_, name)| crate::host::identifier(name))
                    .ok_or_else(|| error("expected type and name"))?;
                let ty = declaration_type(ty)?;
                let tokens = lex(expression)?;
                if tokens.len() > 512 || pending.len() >= 1024 {
                    return Err(error("expression budget exceeded"));
                }
                let words: Vec<_> = tokens
                    .into_iter()
                    .map(|token| (&expression[token.span], token.kind))
                    .collect();
                let mut parser = Parser {
                    words: words.into_iter().peekable(),
                    references: BTreeSet::new(),
                    next_call,
                };
                let expr = parser.expression(0, 0)?;
                if parser.peek().is_some() {
                    return Err(error("trailing expression tokens"));
                }
                next_call = parser.next_call;
                Ok((
                    name.to_owned(),
                    Declaration {
                        expr,
                        ty,
                        uniform,
                        references: parser.references,
                    },
                ))
            };
            let (name, declaration) =
                compile().map_err(|e| error(format!("{key}: {}", e.message)))?;
            if pending.contains_key(&name) {
                return Err(error(format!("duplicate declaration {name}")));
            }
            pending.insert(name, declaration);
        }

        let inputs = pending
            .values()
            .flat_map(|declaration| declaration.references.iter().cloned())
            .filter(|name| !pending.contains_key(name))
            .collect();
        let mut ordered = Vec::with_capacity(pending.len());
        while !pending.is_empty() {
            let ready: Vec<_> = pending
                .iter()
                .filter(|(_, decl)| {
                    decl.references
                        .iter()
                        .all(|name| !pending.contains_key(name))
                })
                .map(|(name, _)| name.clone())
                .collect();
            if ready.is_empty() {
                return Err(error(format!(
                    "cyclic declarations: {}",
                    pending
                        .keys()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
            for name in ready {
                let declaration = pending.remove(&name).expect("ready declaration");
                ordered.push((name, declaration));
            }
        }
        Ok(CustomUniforms {
            ordered,
            inputs,
            history: vec![None; next_call],
        })
    }
}

impl CustomUniforms {
    pub fn inputs(&self) -> impl Iterator<Item = &str> + '_ {
        self.inputs.iter().map(String::as_str)
    }

    pub fn uniforms(&self) -> impl Iterator<Item = &str> + '_ {
        self.ordered
            .iter()
            .filter(|(_, decl)| decl.uniform)
            .map(|(name, _)| name.as_str())
    }

    pub fn reset(&mut self) {
        self.history.fill(None);
    }

    /// Evaluate once per frame. A failed evaluation leaves smoothing history intact.
    pub fn evaluate(
        &mut self,
        inputs: &BTreeMap<String, UniformValue>,
        elapsed_seconds: f32,
    ) -> Result<BTreeMap<String, UniformValue>> {
        if !elapsed_seconds.is_finite() || elapsed_seconds < 0.0 {
            return Err(error("invalid elapsed time"));
        }
        let mut frame = Evaluation {
            inputs,
            locals: BTreeMap::new(),
            history: self.history.clone(),
            elapsed_seconds,
        };
        let mut uniforms = BTreeMap::new();
        for (name, declaration) in &self.ordered {
            let value = frame
                .eval(&declaration.expr)
                .and_then(|value| declared_value(declaration.ty, value))
                .map_err(|e| error(format!("{name}: {}", e.message)))?;
            if declaration.uniform {
                uniforms.insert(name.clone(), value.clone());
            }
            frame.locals.insert(name.as_str(), value);
        }
        self.history = frame.history;
        Ok(uniforms)
    }
}

struct Evaluation<'a, 'b> {
    inputs: &'a BTreeMap<String, UniformValue>,
    locals: BTreeMap<&'b str, UniformValue>,
    history: Vec<Option<f32>>,
    elapsed_seconds: f32,
}

impl Evaluation<'_, '_> {
    fn eval(&mut self, expr: &Expr) -> Result<UniformValue> {
        let value = match expr {
            Expr::Literal(value) => value.clone(),
            Expr::Name(name) => self
                .locals
                .get(name.as_str())
                .or_else(|| self.inputs.get(name))
                .cloned()
                .ok_or_else(|| error(format!("missing host input {name}")))?,
            Expr::Component(expr, index) => self.eval(expr)?.component(*index)?,
            Expr::Unary(op, expr) => match (op.as_str(), self.eval(expr)?) {
                ("!", value) => Bool(!value.boolean()?),
                ("-", Int(n)) => Int(n.wrapping_neg()),
                ("-", value) => Float(-value.number()?),
                ("+", value) => {
                    value.number()?;
                    value
                }
                _ => unreachable!(),
            },
            Expr::Binary(op, left, right) if op == "&&" => {
                Bool(self.eval(left)?.boolean()? && self.eval(right)?.boolean()?)
            }
            Expr::Binary(op, left, right) if op == "||" => {
                Bool(self.eval(left)?.boolean()? || self.eval(right)?.boolean()?)
            }
            Expr::Binary(op, left, right) => binary(op, self.eval(left)?, self.eval(right)?)?,
            Expr::Call(name, args, _) if name == "if" => {
                let (fallback, pairs) = args.split_last().expect("validated if arity");
                for pair in pairs.as_chunks::<2>().0 {
                    if self.eval(&pair[0])?.boolean()? {
                        return self.eval(&pair[1]);
                    }
                }
                return self.eval(fallback);
            }
            Expr::Call(name, args, _) if name == "in" => {
                let (needle, candidates) = args.split_first().expect("validated in arity");
                let needle = self.eval(needle)?;
                for candidate in candidates {
                    if binary("==", needle.clone(), self.eval(candidate)?)?.boolean()? {
                        return Ok(Bool(true));
                    }
                }
                return Ok(Bool(false));
            }
            Expr::Call(name, args, site) if name == "smooth" => {
                let args = match args.as_slice() {
                    [Expr::Literal(Int(_)), rest @ ..] if !rest.is_empty() => rest,
                    [_, rest @ ..] if rest.len() == 3 => rest,
                    args => args,
                };
                let mut numbers = [1.0; 3];
                for (number, expr) in numbers.iter_mut().zip(args) {
                    *number = self.eval(expr)?.number()?;
                }
                let [target, up, mut down] = numbers;
                // One fade time serves both directions.
                if args.len() == 2 {
                    down = up;
                }
                if up < 0.0 || down < 0.0 {
                    return Err(error("negative smoothing half-life"));
                }
                let value = self.history[*site].map_or(target, |previous| {
                    let half_life = if target > previous { up } else { down };
                    if half_life == 0.0 {
                        return target;
                    }
                    let retained = (-self.elapsed_seconds / (0.1 * half_life)).exp2();
                    previous * retained + target * (1.0 - retained)
                });
                self.history[*site] = Some(value);
                Float(value)
            }
            Expr::Call(name, args, _) => {
                let args = args
                    .iter()
                    .map(|expr| self.eval(expr))
                    .collect::<Result<Vec<_>>>()?;
                call(name, &args)?
            }
        };
        if !value.finite() {
            return Err(error("non-finite expression value"));
        }
        Ok(value)
    }
}

fn binary(op: &str, left: UniformValue, right: UniformValue) -> Result<UniformValue> {
    if let (Bool(a), Bool(b)) = (&left, &right) {
        return match op {
            "==" => Ok(Bool(a == b)),
            "!=" => Ok(Bool(a != b)),
            _ => Err(error("invalid boolean operation")),
        };
    }
    if let (Int(a), Int(b)) = (&left, &right) {
        return Ok(match op {
            "+" => Int(a.wrapping_add(*b)),
            "-" => Int(a.wrapping_sub(*b)),
            "*" => Int(a.wrapping_mul(*b)),
            "%" if *b != 0 => Int(a.wrapping_rem(*b)),
            "%" => return Err(error("integer remainder by zero")),
            "<" => Bool(a < b),
            ">" => Bool(a > b),
            "<=" => Bool(a <= b),
            ">=" => Bool(a >= b),
            "==" => Bool(a == b),
            "!=" => Bool(a != b),
            "/" => Float(*a as f32 / *b as f32),
            _ => unreachable!(),
        });
    }
    let (a, b) = (left.number()?, right.number()?);
    Ok(match op {
        "+" => Float(a + b),
        "-" => Float(a - b),
        "*" => Float(a * b),
        "/" => Float(a / b),
        "%" => Float(a % b),
        "<" => Bool(a < b),
        ">" => Bool(a > b),
        "<=" => Bool(a <= b),
        ">=" => Bool(a >= b),
        "==" => Bool(a == b),
        "!=" => Bool(a != b),
        _ => unreachable!(),
    })
}

fn call(name: &str, args: &[UniformValue]) -> Result<UniformValue> {
    match (name, args) {
        ("abs", [Int(n)]) => return Ok(Int(n.wrapping_abs())),
        ("min", [Int(a), Int(b)]) => return Ok(Int(*a.min(b))),
        ("max", [Int(a), Int(b)]) => return Ok(Int(*a.max(b))),
        ("signum", [Int(n)]) => return Ok(Int(n.signum())),
        ("clamp", [Int(n), Int(lo), Int(hi)]) if lo <= hi => {
            return Ok(Int((*n).clamp(*lo, *hi)));
        }
        _ => {}
    }
    let args = args
        .iter()
        .map(UniformValue::number)
        .collect::<Result<Vec<_>>>()?;
    Ok(match (name, args.as_slice()) {
        ("vec2", [x, y]) => Vec2([*x, *y]),
        ("vec3", [x, y, z]) => Vec3([*x, *y, *z]),
        ("vec4", [x, y, z, w]) => Vec4([*x, *y, *z, *w]),
        ("sin", [n]) => Float(n.sin()),
        ("cos", [n]) => Float(n.cos()),
        ("frac", [n]) => Float(n - n.floor()),
        ("abs", [n]) => Float(n.abs()),
        ("floor", [n]) => Float(n.floor()),
        ("ceil", [n]) => Float(n.ceil()),
        ("sqrt", [n]) => Float(n.sqrt()),
        ("pow", [a, b]) => Float(a.powf(*b)),
        ("min", [first, rest @ ..]) => Float(rest.iter().fold(*first, |a, b| a.min(*b))),
        ("max", [first, rest @ ..]) => Float(rest.iter().fold(*first, |a, b| a.max(*b))),
        ("tan", [n]) => Float(n.tan()),
        ("asin", [n]) => Float(n.asin()),
        ("acos", [n]) => Float(n.acos()),
        ("atan", [n]) => Float(n.atan()),
        ("atan2", [y, x]) => Float(y.atan2(*x)),
        ("round", [n]) => Float(n.round()),
        ("signum", [n]) => Float(if *n == 0.0 { 0.0 } else { n.signum() }),
        ("exp", [n]) => Float(n.exp()),
        ("log", [n]) => Float(n.ln()),
        ("exp2", [n]) => Float(n.exp2()),
        ("log2", [n]) => Float(n.log2()),
        ("exp10", [n]) => Float(10f32.powf(*n)),
        ("log10", [n]) => Float(n.log10()),
        ("torad", [n]) => Float(n.to_radians()),
        ("todeg", [n]) => Float(n.to_degrees()),
        ("fmod", [a, b]) => Float(a - b * (a / b).floor()),
        ("mix", [a, b, t]) => Float(a + (b - a) * t),
        ("clamp", [n, lo, hi]) if lo <= hi => Float(n.clamp(*lo, *hi)),
        ("between", [n, lo, hi]) => Bool(lo <= n && n <= hi),
        _ => return Err(error(format!("invalid arguments for {name}"))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_forward_references_and_conditional_biome_values() -> Result<()> {
        let properties = PackProperties::parse(
            concat!(
                "uniform.float.brightness=max(sin(angle * 2.0 * pi),0.0)\n",
                "uniform.float.isCold=if(in(biome, BIOME_TAIGA, BIOME_TUNDRA) && cameraPosition.y >= 93.0, 1, 0)\n",
                "variable.float.angle=frac(sunAngle - 0.125)\n",
                "uniform.int.frame=frameCounter % 8\n",
                "uniform.vec3.position=vec3(cameraPosition.x, cameraPosition.y, cameraPosition.z)\n",
            ),
            &BTreeMap::new(),
        )?;
        let mut expression = properties.custom_uniforms()?;
        assert_eq!(
            expression.inputs().collect::<Vec<_>>(),
            [
                "BIOME_TAIGA",
                "BIOME_TUNDRA",
                "biome",
                "cameraPosition",
                "frameCounter",
                "sunAngle"
            ]
        );
        let inputs = BTreeMap::from([
            ("sunAngle".into(), Float(0.375)),
            ("biome".into(), Int(1)),
            ("BIOME_TAIGA".into(), Int(1)),
            ("BIOME_TUNDRA".into(), Int(2)),
            ("cameraPosition".into(), Vec3([1.0, 94.0, 2.0])),
            ("frameCounter".into(), Int(11)),
        ]);
        let result = expression.evaluate(&inputs, 0.0)?;
        assert!(matches!(result["brightness"], Float(1.0)));
        assert!(matches!(result["isCold"], Float(1.0)));
        assert!(matches!(result["frame"], Int(3)));
        assert!(matches!(result["position"], Vec3([1.0, 94.0, 2.0])));
        assert!(!result.contains_key("angle"));
        Ok(())
    }

    #[test]
    fn smooth_uses_per_call_history_and_failed_frames_do_not_advance_it() -> Result<()> {
        let properties = PackProperties::parse(
            concat!(
                "uniform.float.a=smooth(2, input, 10, 20)\n",
                "uniform.float.b=smooth(2, 1.0 - input, 10, 20)\n",
                "uniform.bool.valid=flag || absent\n",
            ),
            &BTreeMap::new(),
        )?;
        let mut expression = properties.custom_uniforms()?;
        let mut inputs =
            BTreeMap::from([("input".into(), Float(0.0)), ("flag".into(), Bool(true))]);
        assert!(matches!(
            expression.evaluate(&inputs, 0.0)?["a"],
            Float(0.0)
        ));
        inputs.insert("input".into(), Float(1.0));
        inputs.insert("flag".into(), Bool(false));
        assert!(expression.evaluate(&inputs, 1.0).is_err());
        inputs.insert("flag".into(), Bool(true));
        let result = expression.evaluate(&inputs, 1.0)?;
        assert_eq!(result["a"].number()?, 0.5);
        assert!((result["b"].number()? - 0.5f32.sqrt()).abs() < 1e-6);
        expression.reset();
        assert_eq!(expression.evaluate(&inputs, 0.0)?["a"].number()?, 1.0);
        Ok(())
    }

    #[test]
    fn rejects_cycles_and_mistyped_results() -> Result<()> {
        let props =
            PackProperties::parse("variable.float.a=b\nvariable.float.b=a\n", &BTreeMap::new())?;
        assert!(
            props
                .custom_uniforms()
                .unwrap_err()
                .message
                .contains("cyclic")
        );
        let props = PackProperties::parse("uniform.bool.a=1\n", &BTreeMap::new())?;
        let mut uniforms = props.custom_uniforms()?;
        assert!(uniforms.evaluate(&BTreeMap::new(), 0.0).is_err());
        Ok(())
    }
}
