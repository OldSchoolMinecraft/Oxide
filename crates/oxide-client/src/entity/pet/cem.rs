//! OptiFine's custom entity models (`.jem`), as a resource pack brings them: an independent
//! reader of that published format, for the pet dogs (`dog`), whose models and textures are a
//! pack's and none of this client's.
//!
//! A model is a list of parts, each hung on one of the entity's own (`part`: a wolf's `head`,
//! `body`, `mane`, `leg1` to `leg4` and `tail`), with a tree of submodels under it. Every node
//! has a place (`translate`), a turn (`rotate`, degrees) and boxes (`coordinates` as
//! `[x, y, z, width, height, depth]`, `textureOffset`, `sizeAdd`); `mirrorTexture` with a `u`
//! in it mirrors a node's boxes. The file counts with X and Y the other way round from
//! Minecraft's model (`invertAxis` is always `"xy"` in what Blockbench writes), so everything
//! is turned into Minecraft's on reading: a place and a box have their X and Y negated, and a
//! turn its X and Y angles.
//!
//! In Minecraft's terms a node is then a ModelPart: `translate` is where it is from its
//! parent's own place, its boxes are counted from there, and it turns about there. A part's
//! own node is a child of the entity's part, so its `translate` is how far the model's origin
//! is from that part's pivot, and its boxes are counted from the model's origin.
//!
//! `animations` are lists of `"node.property": "expression"`. A property is a turn (`rx`,
//! `ry`, `rz`, radians), a place (`tx`, `ty`, `tz`, pixels) or a size (`sx`, `sy`, `sz`), of
//! a node by its `id` or of one of the entity's own parts by its name. An expression is
//! arithmetic over numbers, the entity's state (`limb_swing`, `limb_speed`, `age`, `time`,
//! `head_yaw`, `head_pitch`, `is_child`, ...), other nodes' properties and a few functions
//! (`sin`, `if`, `torad`, `clamp`, ...). They are worked out each frame, in the file's order,
//! after the entity's own model has posed its parts (`Jem::animate`).

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

/// The most nodes and boxes a model is read with, and the deepest its submodels go.
const MAX_NODES: usize = 8192;
const MAX_CUBES: usize = 16384;
const MAX_DEPTH: usize = 32;
const MAX_COORDINATE: f32 = 4096.;
/// The longest expression read, and the deepest it nests.
const MAX_EXPRESSION: usize = 2048;
const MAX_NESTING: usize = 64;

/// A node's place from its parent's, its turn about it in radians, and its size, all in
/// Minecraft's model coordinates: a ModelPart's x, y, z, xRot, yRot, zRot and scales.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub t: [f32; 3],
    pub r: [f32; 3],
    pub s: [f32; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            t: [0.; 3],
            r: [0.; 3],
            s: [1.; 3],
        }
    }
}

impl Transform {
    fn get(&self, property: Property) -> f32 {
        let axis = property as usize % 3;
        match property as usize / 3 {
            0 => self.t[axis],
            1 => self.r[axis],
            _ => self.s[axis],
        }
    }

    fn set(&mut self, property: Property, value: f32) {
        let axis = property as usize % 3;
        match property as usize / 3 {
            0 => self.t[axis] = value,
            1 => self.r[axis] = value,
            _ => self.s[axis] = value,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    Tx,
    Ty,
    Tz,
    Rx,
    Ry,
    Rz,
    Sx,
    Sy,
    Sz,
}

impl Property {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "tx" => Self::Tx,
            "ty" => Self::Ty,
            "tz" => Self::Tz,
            "rx" => Self::Rx,
            "ry" => Self::Ry,
            "rz" => Self::Rz,
            "sx" => Self::Sx,
            "sy" => Self::Sy,
            "sz" => Self::Sz,
            _ => return None,
        })
    }
}

/// A box of a node, in Minecraft's model coordinates from the node's own place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cube {
    /// The corner with the smallest coordinates.
    pub min: [f32; 3],
    pub size: [f32; 3],
    pub inflate: f32,
    pub mirror: bool,
    /// Where ModelBox's layout is unfolded from, in the texture's pixels.
    pub uv: [f32; 2],
}

impl Cube {
    /// The six faces' rectangles `[u, v, width, height]` on the texture, in the order +X, -X,
    /// up, down, -Z, +Z, as a ModelPart.Cube lays them out. The underside's is read from its
    /// far row up: its height is negative.
    pub fn faces(&self) -> [[f32; 4]; 6] {
        let ([u, v], [w, h, d]) = (self.uv, self.size);
        [
            [u + d + w, v + d, d, h],
            [u, v + d, d, h],
            [u + d, v, w, d],
            [u + d + w, v + d, w, -d],
            [u + d, v + d, w, h],
            [u + d + w + d, v + d, w, h],
        ]
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: String,
    /// An earlier node, or none for a part's own node.
    pub parent: Option<usize>,
    /// The entity's part a part's own node hangs on (`Jem::parts`).
    pub part: Option<usize>,
    pub rest: Transform,
    pub cubes: Vec<Cube>,
}

/// What an expression reads or an animation sets: one of the entity's own parts, or a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Part(usize),
    Node(usize),
}

#[derive(Clone, Debug)]
pub struct Animation {
    pub place: Place,
    pub property: Property,
    pub value: Expr,
}

/// The entity's state an expression may ask for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// How far through its walk it is, and how fast it walks, as a model's limbSwing and
    /// limbSwingAmount are.
    pub limb_swing: f32,
    pub limb_speed: f32,
    /// Its age in ticks, and the world's time in ticks.
    pub age: f32,
    pub time: f32,
    /// Its head's turn from its body and its pitch, in degrees.
    pub head_yaw: f32,
    pub head_pitch: f32,
    pub is_child: bool,
    pub is_sitting: bool,
    pub is_tamed: bool,
    pub is_on_ground: bool,
    /// What tells this entity from another: `random` is drawn from it.
    pub id: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variable {
    LimbSwing,
    LimbSpeed,
    Age,
    Time,
    HeadYaw,
    HeadPitch,
    IsChild,
    IsSitting,
    IsTamed,
    IsOnGround,
    Id,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Equal,
    NotEqual,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Torad,
    Todeg,
    Min,
    Max,
    Clamp,
    Abs,
    Floor,
    Ceil,
    Round,
    Frac,
    Exp,
    Log,
    Pow,
    Sqrt,
    Signum,
    Fmod,
    Lerp,
    If,
    Random,
    Between,
    Equals,
    In,
}

impl Function {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "sin" => Self::Sin,
            "cos" => Self::Cos,
            "tan" => Self::Tan,
            "asin" => Self::Asin,
            "acos" => Self::Acos,
            "atan" => Self::Atan,
            "atan2" => Self::Atan2,
            "torad" => Self::Torad,
            "todeg" => Self::Todeg,
            "min" => Self::Min,
            "max" => Self::Max,
            "clamp" => Self::Clamp,
            "abs" => Self::Abs,
            "floor" => Self::Floor,
            "ceil" => Self::Ceil,
            "round" => Self::Round,
            "frac" => Self::Frac,
            "exp" => Self::Exp,
            "log" => Self::Log,
            "pow" => Self::Pow,
            "sqrt" => Self::Sqrt,
            "signum" => Self::Signum,
            "fmod" => Self::Fmod,
            "lerp" => Self::Lerp,
            "if" => Self::If,
            "random" => Self::Random,
            "between" => Self::Between,
            "equals" => Self::Equals,
            "in" => Self::In,
            _ => return None,
        })
    }
}

/// An expression, read once and worked out each frame. A truth is 1 and a falsehood 0.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f32),
    Variable(Variable),
    Property(Place, Property),
    Negate(Box<Expr>),
    Not(Box<Expr>),
    Binary(Operator, Box<Expr>, Box<Expr>),
    Call(Function, Vec<Expr>),
}

/// The parts and nodes an expression is worked out against.
pub struct Pose<'a> {
    pub parts: &'a [Transform],
    pub nodes: &'a [Transform],
}

impl Pose<'_> {
    fn get(&self, place: Place, property: Property) -> f32 {
        let transform = match place {
            Place::Part(index) => self.parts.get(index),
            Place::Node(index) => self.nodes.get(index),
        };
        transform.map_or(0., |transform| transform.get(property))
    }
}

/// OptiFine's `random(seed)`: a number from 0 up to 1 that is the same for the same seed.
fn random(seed: f32) -> f32 {
    let mut x = seed.to_bits().wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / (1_u32 << 24) as f32
}

impl Expr {
    pub fn eval(&self, state: &State, pose: &Pose<'_>) -> f32 {
        let truth = |value: bool| f32::from(u8::from(value));
        match self {
            Self::Number(value) => *value,
            Self::Variable(variable) => match variable {
                Variable::LimbSwing => state.limb_swing,
                Variable::LimbSpeed => state.limb_speed,
                Variable::Age => state.age,
                Variable::Time => state.time,
                Variable::HeadYaw => state.head_yaw,
                Variable::HeadPitch => state.head_pitch,
                Variable::IsChild => truth(state.is_child),
                Variable::IsSitting => truth(state.is_sitting),
                Variable::IsTamed => truth(state.is_tamed),
                Variable::IsOnGround => truth(state.is_on_ground),
                Variable::Id => state.id,
            },
            Self::Property(place, property) => pose.get(*place, *property),
            Self::Negate(value) => -value.eval(state, pose),
            Self::Not(value) => truth(value.eval(state, pose) == 0.),
            Self::Binary(operator, left, right) => {
                let a = left.eval(state, pose);
                // The two that need not look at their right side.
                match operator {
                    Operator::And if a == 0. => return 0.,
                    Operator::Or if a != 0. => return 1.,
                    _ => {}
                }
                let b = right.eval(state, pose);
                match operator {
                    Operator::Add => a + b,
                    Operator::Subtract => a - b,
                    Operator::Multiply => a * b,
                    Operator::Divide => a / b,
                    Operator::Remainder => a % b,
                    Operator::Less => truth(a < b),
                    Operator::LessEqual => truth(a <= b),
                    Operator::Greater => truth(a > b),
                    Operator::GreaterEqual => truth(a >= b),
                    Operator::Equal => truth(a == b),
                    Operator::NotEqual => truth(a != b),
                    Operator::And | Operator::Or => truth(b != 0.),
                }
            }
            Self::Call(function, arguments) => {
                let arg = |index: usize| {
                    arguments
                        .get(index)
                        .map_or(0., |argument| argument.eval(state, pose))
                };
                match function {
                    Function::Sin => arg(0).sin(),
                    Function::Cos => arg(0).cos(),
                    Function::Tan => arg(0).tan(),
                    Function::Asin => arg(0).asin(),
                    Function::Acos => arg(0).acos(),
                    Function::Atan => arg(0).atan(),
                    Function::Atan2 => arg(0).atan2(arg(1)),
                    Function::Torad => arg(0).to_radians(),
                    Function::Todeg => arg(0).to_degrees(),
                    Function::Min => {
                        (1..arguments.len()).fold(arg(0), |least, i| least.min(arg(i)))
                    }
                    Function::Max => (1..arguments.len()).fold(arg(0), |most, i| most.max(arg(i))),
                    Function::Clamp => arg(0).max(arg(1)).min(arg(2)),
                    Function::Abs => arg(0).abs(),
                    Function::Floor => arg(0).floor(),
                    Function::Ceil => arg(0).ceil(),
                    Function::Round => arg(0).round(),
                    Function::Frac => arg(0).fract(),
                    Function::Exp => arg(0).exp(),
                    Function::Log => arg(0).ln(),
                    Function::Pow => arg(0).powf(arg(1)),
                    Function::Sqrt => arg(0).sqrt(),
                    Function::Signum => arg(0).signum(),
                    Function::Fmod => arg(0).rem_euclid(arg(1)),
                    Function::Lerp => {
                        let share = arg(0);
                        arg(1) * (1. - share) + arg(2) * share
                    }
                    // if(condition, value, [condition, value, ...] otherwise).
                    Function::If => {
                        let mut index = 0;
                        while index + 1 < arguments.len() {
                            if arg(index) != 0. {
                                return arg(index + 1);
                            }
                            index += 2;
                        }
                        arg(index)
                    }
                    Function::Random => random(if arguments.is_empty() {
                        state.id
                    } else {
                        arg(0)
                    }),
                    Function::Between => truth(arg(0) >= arg(1) && arg(0) <= arg(2)),
                    Function::Equals => truth((arg(0) - arg(1)).abs() <= arg(2)),
                    Function::In => truth((1..arguments.len()).any(|i| arg(i) == arg(0))),
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f32),
    Name(String),
    Symbol(&'static str),
}

fn tokens(text: &str) -> Result<Vec<Token>> {
    ensure!(text.len() <= MAX_EXPRESSION, "the expression is too long");
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        if c.is_ascii_whitespace() {
            at += 1;
        } else if c.is_ascii_digit()
            || (c == b'.' && bytes.get(at + 1).is_some_and(u8::is_ascii_digit))
        {
            let start = at;
            while at < bytes.len() && (bytes[at].is_ascii_digit() || bytes[at] == b'.') {
                at += 1;
            }
            let number = text[start..at]
                .parse()
                .with_context(|| format!("{} is not a number", &text[start..at]))?;
            out.push(Token::Number(number));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = at;
            while at < bytes.len()
                && (bytes[at].is_ascii_alphanumeric() || matches!(bytes[at], b'_' | b'.' | b':'))
            {
                at += 1;
            }
            out.push(Token::Name(text[start..at].to_owned()));
        } else {
            let symbol = ["<=", ">=", "==", "!=", "&&", "||"]
                .into_iter()
                .find(|symbol| text[at..].starts_with(symbol))
                .or_else(|| {
                    ["+", "-", "*", "/", "%", "<", ">", "!", "(", ")", ","]
                        .into_iter()
                        .find(|symbol| text[at..].starts_with(symbol))
                })
                .with_context(|| format!("unexpected {:?}", &text[at..]))?;
            at += symbol.len();
            out.push(Token::Symbol(symbol));
        }
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
    /// What a name such as `body.rx` means: its place, if the model has one of that name.
    resolve: &'a dyn Fn(&str) -> Option<Place>,
}

impl Parser<'_> {
    fn take(&mut self, symbol: &str) -> bool {
        let found = matches!(self.tokens.get(self.at), Some(Token::Symbol(s)) if *s == symbol);
        self.at += usize::from(found);
        found
    }

    fn binary(&mut self, level: usize) -> Result<Expr> {
        const LEVELS: [&[(&str, Operator)]; 5] = [
            &[("||", Operator::Or)],
            &[("&&", Operator::And)],
            &[
                ("<=", Operator::LessEqual),
                (">=", Operator::GreaterEqual),
                ("==", Operator::Equal),
                ("!=", Operator::NotEqual),
                ("<", Operator::Less),
                (">", Operator::Greater),
            ],
            &[("+", Operator::Add), ("-", Operator::Subtract)],
            &[
                ("*", Operator::Multiply),
                ("/", Operator::Divide),
                ("%", Operator::Remainder),
            ],
        ];
        let Some(operators) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1)?;
        while let Some(&(_, operator)) = operators.iter().find(|(symbol, _)| self.take(symbol)) {
            let right = self.binary(level + 1)?;
            left = Expr::Binary(operator, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr> {
        self.depth += 1;
        ensure!(self.depth <= MAX_NESTING, "the expression nests too deep");
        let value = if self.take("-") {
            Expr::Negate(Box::new(self.unary()?))
        } else if self.take("+") {
            self.unary()?
        } else if self.take("!") {
            Expr::Not(Box::new(self.unary()?))
        } else {
            self.atom()?
        };
        self.depth -= 1;
        Ok(value)
    }

    fn atom(&mut self) -> Result<Expr> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        match token {
            Some(Token::Number(value)) => Ok(Expr::Number(value)),
            Some(Token::Symbol("(")) => {
                let inner = self.binary(0)?;
                ensure!(self.take(")"), "a bracket is not closed");
                Ok(inner)
            }
            Some(Token::Name(name)) if self.take("(") => {
                let function = Function::named(&name.to_ascii_lowercase())
                    .with_context(|| format!("unknown function {name}"))?;
                let mut arguments = Vec::new();
                if !self.take(")") {
                    loop {
                        arguments.push(self.binary(0)?);
                        if self.take(")") {
                            break;
                        }
                        ensure!(self.take(","), "a function's bracket is not closed");
                    }
                }
                Ok(Expr::Call(function, arguments))
            }
            Some(Token::Name(name)) => Ok(self.name(&name)),
            other => bail!("unexpected {other:?}"),
        }
    }

    /// A name by itself: a constant, something of the entity's state, or a node's property. A
    /// name this client has nothing for is nothing: 0, as a part a model lacks is to OptiFine.
    fn name(&self, name: &str) -> Expr {
        let variable = match name {
            "pi" => return Expr::Number(std::f32::consts::PI),
            "true" => return Expr::Number(1.),
            "false" => return Expr::Number(0.),
            "limb_swing" => Variable::LimbSwing,
            "limb_speed" => Variable::LimbSpeed,
            "age" => Variable::Age,
            "time" => Variable::Time,
            "head_yaw" => Variable::HeadYaw,
            "head_pitch" => Variable::HeadPitch,
            "is_child" => Variable::IsChild,
            "is_sitting" => Variable::IsSitting,
            "is_tamed" => Variable::IsTamed,
            "is_on_ground" => Variable::IsOnGround,
            "id" => Variable::Id,
            _ => {
                let place = name.rsplit_once('.').and_then(|(node, property)| {
                    Some(((self.resolve)(node)?, Property::named(property)?))
                });
                return match place {
                    Some((place, property)) => Expr::Property(place, property),
                    None => Expr::Number(0.),
                };
            }
        };
        Expr::Variable(variable)
    }
}

impl Expr {
    /// Reads an expression. `resolve` says where a node or part of a given name is.
    pub fn parse(text: &str, resolve: &dyn Fn(&str) -> Option<Place>) -> Result<Self> {
        let mut parser = Parser {
            tokens: tokens(text)?,
            at: 0,
            depth: 0,
            resolve,
        };
        let value = parser.binary(0)?;
        ensure!(
            parser.at == parser.tokens.len(),
            "something is left over after the expression"
        );
        Ok(value)
    }
}

/// A model as its file has it.
#[derive(Clone, Debug)]
pub struct Jem {
    /// The entity's parts the model hangs on, by name: `Node::part` and `Place::Part` count
    /// into these.
    pub parts: Vec<String>,
    /// Parents before their children.
    pub nodes: Vec<Node>,
    pub animations: Vec<Animation>,
    pub texture_size: [f32; 2],
}

fn numbers<const N: usize>(value: &Value) -> Option<[f32; N]> {
    let list = value.as_array().filter(|list| list.len() == N)?;
    let mut out = [0.; N];
    for (slot, number) in out.iter_mut().zip(list) {
        *slot = number
            .as_f64()
            .map(|value| value as f32)
            .filter(|value| value.is_finite() && value.abs() <= MAX_COORDINATE)?;
    }
    Some(out)
}

impl Jem {
    /// Reads a model. `parts` are the entity's own parts' names, which a part of the model
    /// must be one of to be kept.
    pub fn parse(text: &str, parts: &[&str]) -> Result<Self> {
        let file: Value = serde_json::from_str(text).context("The model is not JSON")?;
        let texture_size =
            numbers::<2>(&file["textureSize"]).context("The model has no textureSize")?;
        ensure!(
            texture_size[0] >= 1. && texture_size[1] >= 1.,
            "The model's textureSize is nothing"
        );
        let mut jem = Self {
            parts: parts.iter().map(|part| (*part).to_owned()).collect(),
            nodes: Vec::new(),
            animations: Vec::new(),
            texture_size,
        };
        let models = file["models"]
            .as_array()
            .context("The model has no models")?;
        let mut cubes = 0;
        // Each part's animations, with the first node of the part: a name is looked for in
        // its own part before the others.
        let mut animated: Vec<(usize, usize, &Value)> = Vec::new();
        for model in models {
            let Some(part) = model["part"]
                .as_str()
                .and_then(|name| parts.iter().position(|part| *part == name))
            else {
                continue;
            };
            let first = jem.nodes.len();
            jem.node(model, None, Some(part), 0, &mut cubes)?;
            animated.push((first, jem.nodes.len(), &model["animations"]));
        }
        for (first, end, animations) in animated {
            let resolve = |name: &str| jem.place(name, first..end);
            let mut read = Vec::new();
            // A list's entries are taken in the order of their names, not the file's: it
            // matters only to an expression that reads what another of the same list sets.
            for list in animations.as_array().into_iter().flatten() {
                for (target, value) in list.as_object().into_iter().flatten() {
                    let Some((place, property)) = target
                        .rsplit_once('.')
                        .and_then(|(node, p)| Some((resolve(node)?, Property::named(p)?)))
                    else {
                        continue;
                    };
                    // A number is written as one as often as in quotes.
                    let text = match value {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    };
                    // One that cannot be read leaves its node as it is at rest: the rest
                    // of the model is none the worse for it.
                    let value = match Expr::parse(&text, &resolve) {
                        Ok(value) => value,
                        Err(error) => {
                            eprintln!("Pet model: {target} = {text:?} is skipped: {error:#}");
                            continue;
                        }
                    };
                    read.push(Animation {
                        place,
                        property,
                        value,
                    });
                }
            }
            jem.animations.extend(read);
        }
        Ok(jem)
    }

    /// Where a name is: one of the entity's parts first, as OptiFine has it, then a node of
    /// the part the name was written in (`own`), then one of any other.
    fn place(&self, name: &str, own: std::ops::Range<usize>) -> Option<Place> {
        if let Some(part) = self.parts.iter().position(|part| part == name) {
            return Some(Place::Part(part));
        }
        let named = |index: &usize| self.nodes[*index].id == name;
        own.clone()
            .find(named)
            .or_else(|| (0..self.nodes.len()).find(named))
            .map(Place::Node)
    }

    fn node(
        &mut self,
        value: &Value,
        parent: Option<usize>,
        part: Option<usize>,
        depth: usize,
        cubes: &mut usize,
    ) -> Result<()> {
        ensure!(depth <= MAX_DEPTH, "The model's submodels nest too deep");
        ensure!(self.nodes.len() < MAX_NODES, "The model has too many parts");
        let invert = value["invertAxis"].as_str().unwrap_or("");
        let sign = |axis: char| if invert.contains(axis) { -1. } else { 1. };
        let (ix, iy, iz) = (sign('x'), sign('y'), sign('z'));
        let [tx, ty, tz] = numbers::<3>(&value["translate"]).unwrap_or_default();
        let [rx, ry, rz] = numbers::<3>(&value["rotate"]).unwrap_or_default();
        // Turning an axis about turns the two angles about the other two.
        let rest = Transform {
            t: [tx * ix, ty * iy, tz * iz],
            r: [
                (rx * iy * iz).to_radians(),
                (ry * ix * iz).to_radians(),
                (rz * ix * iy).to_radians(),
            ],
            s: [value["scale"].as_f64().map_or(1., |scale| scale as f32); 3],
        };
        let mirror = value["mirrorTexture"]
            .as_str()
            .is_some_and(|mirror| mirror.contains('u'));
        let mut node = Node {
            id: value["id"].as_str().unwrap_or_default().to_owned(),
            parent,
            part,
            rest,
            cubes: Vec::new(),
        };
        for cube in value["boxes"].as_array().into_iter().flatten() {
            // A box with each face's own rectangle is none of Blockbench's box UV: it is
            // left out rather than guessed at.
            let (Some([x, y, z, w, h, d]), Some(uv)) = (
                numbers::<6>(&cube["coordinates"]),
                numbers::<2>(&cube["textureOffset"]),
            ) else {
                continue;
            };
            ensure!(*cubes < MAX_CUBES, "The model has too many boxes");
            *cubes += 1;
            let flip = |sign: f32, at: f32, size: f32| if sign < 0. { -at - size } else { at };
            node.cubes.push(Cube {
                min: [flip(ix, x, w), flip(iy, y, h), flip(iz, z, d)],
                size: [w, h, d],
                inflate: cube["sizeAdd"].as_f64().map_or(0., |add| add as f32),
                mirror,
                uv,
            });
        }
        let index = self.nodes.len();
        self.nodes.push(node);
        let single = value
            .get("submodel")
            .filter(|submodel| submodel.is_object());
        let children = value["submodels"].as_array().into_iter().flatten();
        for child in single.into_iter().chain(children) {
            self.node(child, Some(index), None, depth + 1, cubes)?;
        }
        Ok(())
    }

    /// Works out the animations in their order: `parts` are the entity's own parts as its
    /// model posed them, `nodes` every node's transform, at rest to begin with. An animation
    /// may set either.
    pub fn animate(
        &self,
        animations: &[Animation],
        state: &State,
        parts: &mut [Transform],
        nodes: &mut [Transform],
    ) {
        for animation in animations {
            let value = animation.value.eval(state, &Pose { parts, nodes });
            if !value.is_finite() {
                continue;
            }
            let transform = match animation.place {
                Place::Part(index) => parts.get_mut(index),
                Place::Node(index) => nodes.get_mut(index),
            };
            if let Some(transform) = transform {
                transform.set(animation.property, value);
            }
        }
    }
}

#[cfg(test)]
mod tests;
