//! The Molang an animation's values may be written in: one expression of numbers, the clip's
//! own time, arithmetic, comparisons, `?:` and the `math` functions.
//!
//! `query.anim_time` (and `query.life_time`) is the clip's time in seconds. What else a game
//! would be asked (`query.` anything, a `variable.`) is nought here, as nothing has set it.
//! Angles are in degrees, as Molang's are. Statements (`;`, `=`, `return`) are not read.

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f32),
    /// The clip's time in seconds.
    Time,
    Negate(Box<Expr>),
    Not(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    /// `a ? b : c`; without its `: c`, nought.
    Choose(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Function, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Add,
    Subtract,
    Multiply,
    Divide,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Equal,
    NotEqual,
    And,
    Or,
    /// `a ?? b`: nothing is ever unset here, so `a`.
    Else,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Function {
    Abs,
    Sin,
    Cos,
    Asin,
    Acos,
    Atan,
    Atan2,
    Exp,
    Ln,
    Sqrt,
    Floor,
    Ceil,
    Round,
    Trunc,
    Min,
    Max,
    Mod,
    Pow,
    Clamp,
    Lerp,
    LerpRotate,
    HermiteBlend,
    /// A random number is its range's middle, so a clip is the same each time it plays.
    Random,
    Pi,
}

impl Function {
    fn named(name: &str) -> Option<(Self, usize)> {
        Some(match name {
            "abs" => (Self::Abs, 1),
            "sin" => (Self::Sin, 1),
            "cos" => (Self::Cos, 1),
            "asin" => (Self::Asin, 1),
            "acos" => (Self::Acos, 1),
            "atan" => (Self::Atan, 1),
            "atan2" => (Self::Atan2, 2),
            "exp" => (Self::Exp, 1),
            "ln" => (Self::Ln, 1),
            "sqrt" => (Self::Sqrt, 1),
            "floor" => (Self::Floor, 1),
            "ceil" => (Self::Ceil, 1),
            "round" => (Self::Round, 1),
            "trunc" => (Self::Trunc, 1),
            "min" => (Self::Min, 2),
            "max" => (Self::Max, 2),
            "mod" => (Self::Mod, 2),
            "pow" => (Self::Pow, 2),
            "clamp" => (Self::Clamp, 3),
            "lerp" => (Self::Lerp, 3),
            "lerprotate" => (Self::LerpRotate, 3),
            "hermite_blend" => (Self::HermiteBlend, 1),
            "random" | "random_integer" | "die_roll" | "die_roll_integer" => (Self::Random, 0),
            "pi" => (Self::Pi, 0),
            _ => return None,
        })
    }
}

impl Expr {
    pub fn is_constant(&self) -> bool {
        match self {
            Self::Number(_) => true,
            Self::Time => false,
            Self::Negate(a) | Self::Not(a) => a.is_constant(),
            Self::Binary(_, a, b) => a.is_constant() && b.is_constant(),
            Self::Choose(a, b, c) => a.is_constant() && b.is_constant() && c.is_constant(),
            Self::Call(_, arguments) => arguments.iter().all(Self::is_constant),
        }
    }

    /// The value `seconds` into the clip; one that is no number (a nought divided) is nought.
    pub fn eval(&self, seconds: f32) -> f32 {
        let value = self.value(seconds);
        if value.is_finite() { value } else { 0. }
    }

    fn value(&self, t: f32) -> f32 {
        let truth = |value: bool| f32::from(u8::from(value));
        match self {
            Self::Number(number) => *number,
            Self::Time => t,
            Self::Negate(a) => -a.value(t),
            Self::Not(a) => truth(a.value(t) == 0.),
            Self::Choose(a, b, c) => {
                if a.value(t) != 0. {
                    b.value(t)
                } else {
                    c.value(t)
                }
            }
            Self::Binary(op, a, b) => {
                let (a, b) = (a.value(t), b.value(t));
                match op {
                    Op::Add => a + b,
                    Op::Subtract => a - b,
                    Op::Multiply => a * b,
                    Op::Divide => a / b,
                    Op::Less => truth(a < b),
                    Op::LessOrEqual => truth(a <= b),
                    Op::Greater => truth(a > b),
                    Op::GreaterOrEqual => truth(a >= b),
                    Op::Equal => truth(a == b),
                    Op::NotEqual => truth(a != b),
                    Op::And => truth(a != 0. && b != 0.),
                    Op::Or => truth(a != 0. || b != 0.),
                    Op::Else => a,
                }
            }
            Self::Call(function, arguments) => {
                let at = |i: usize| arguments.get(i).map_or(0., |argument| argument.value(t));
                let (a, b, c) = (at(0), at(1), at(2));
                match function {
                    Function::Abs => a.abs(),
                    Function::Sin => a.to_radians().sin(),
                    Function::Cos => a.to_radians().cos(),
                    Function::Asin => a.asin().to_degrees(),
                    Function::Acos => a.acos().to_degrees(),
                    Function::Atan => a.atan().to_degrees(),
                    Function::Atan2 => a.atan2(b).to_degrees(),
                    Function::Exp => a.exp(),
                    Function::Ln => a.ln(),
                    Function::Sqrt => a.sqrt(),
                    Function::Floor => a.floor(),
                    Function::Ceil => a.ceil(),
                    Function::Round => a.round(),
                    Function::Trunc => a.trunc(),
                    Function::Min => a.min(b),
                    Function::Max => a.max(b),
                    Function::Mod => a % b,
                    Function::Pow => a.powf(b),
                    Function::Clamp => a.max(b).min(c),
                    Function::Lerp => a + (b - a) * c,
                    // The short way round from one angle to the other.
                    Function::LerpRotate => a + ((b - a + 180.).rem_euclid(360.) - 180.) * c,
                    Function::HermiteBlend => 3. * a * a - 2. * a * a * a,
                    Function::Random => (a + b) / 2.,
                    Function::Pi => std::f32::consts::PI,
                }
            }
        }
    }
}

/// The expression `text` is, if it is one this reads.
pub fn parse(text: &str) -> Option<Expr> {
    let text = text.trim().to_ascii_lowercase();
    let mut parser = Parser {
        text: text.as_bytes(),
        at: 0,
        depth: 0,
    };
    let expression = parser.choice()?;
    parser.space();
    (parser.at == parser.text.len()).then_some(expression)
}

struct Parser<'a> {
    text: &'a [u8],
    at: usize,
    /// How far in the brackets go: a file may not nest them without end.
    depth: usize,
}
impl Parser<'_> {
    fn space(&mut self) {
        while self.text.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    /// Takes `symbol` if it is next.
    fn take(&mut self, symbol: &str) -> bool {
        self.space();
        let found = self.text[self.at..].starts_with(symbol.as_bytes());
        if found {
            self.at += symbol.len();
        }
        found
    }

    fn choice(&mut self) -> Option<Expr> {
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let condition = self.binary(0)?;
        let expression = if self.take("?") {
            // `??` was taken as an operator already, so this is the conditional's.
            let then = self.choice()?;
            let otherwise = if self.take(":") {
                self.choice()?
            } else {
                Expr::Number(0.)
            };
            Expr::Choose(Box::new(condition), Box::new(then), Box::new(otherwise))
        } else {
            condition
        };
        self.depth -= 1;
        Some(expression)
    }

    /// The operators of one rank and those that bind tighter, loosest first.
    fn binary(&mut self, rank: usize) -> Option<Expr> {
        const RANKS: [&[(&str, Op)]; 6] = [
            &[("??", Op::Else)],
            &[("||", Op::Or)],
            &[("&&", Op::And)],
            &[
                ("==", Op::Equal),
                ("!=", Op::NotEqual),
                ("<=", Op::LessOrEqual),
                (">=", Op::GreaterOrEqual),
                ("<", Op::Less),
                (">", Op::Greater),
            ],
            &[("+", Op::Add), ("-", Op::Subtract)],
            &[("*", Op::Multiply), ("/", Op::Divide)],
        ];
        let Some(operators) = RANKS.get(rank) else {
            return self.unary();
        };
        let mut left = self.binary(rank + 1)?;
        while let Some((_, op)) = operators.iter().find(|(symbol, _)| self.take(symbol)) {
            let right = self.binary(rank + 1)?;
            left = Expr::Binary(*op, Box::new(left), Box::new(right));
        }
        Some(left)
    }

    fn unary(&mut self) -> Option<Expr> {
        if self.take("-") {
            return Some(Expr::Negate(Box::new(self.unary()?)));
        }
        if self.take("+") {
            return self.unary();
        }
        if self.take("!") {
            return Some(Expr::Not(Box::new(self.unary()?)));
        }
        if self.take("(") {
            let inner = self.choice()?;
            return self.take(")").then_some(inner);
        }
        self.space();
        let start = self.at;
        let word = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'.';
        while self.text.get(self.at).is_some_and(word) {
            self.at += 1;
        }
        let name = std::str::from_utf8(&self.text[start..self.at]).ok()?;
        if name.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            // A number, which Molang may end in an `f`.
            let number: f32 = name.strip_suffix('f').unwrap_or(name).parse().ok()?;
            return number.is_finite().then_some(Expr::Number(number));
        }
        let (scope, field) = name.split_once('.').unwrap_or(("", name));
        match scope {
            "math" => {
                let (function, count) = Function::named(field)?;
                let mut arguments = Vec::new();
                if self.take("(") {
                    while !self.take(")") {
                        if !arguments.is_empty() && !self.take(",") {
                            return None;
                        }
                        arguments.push(self.choice()?);
                    }
                }
                // What a function was not given is nought, as Molang has it.
                (arguments.len() <= count.max(2)).then_some(Expr::Call(function, arguments))
            }
            "query" | "q" => {
                // A query's own brackets, if it has them, ask nothing this can answer.
                if self.take("(") {
                    while !self.take(")") {
                        self.take(",");
                        self.choice()?;
                    }
                }
                Some(match field {
                    "anim_time" | "life_time" => Expr::Time,
                    _ => Expr::Number(0.),
                })
            }
            "variable" | "v" | "temp" | "t" | "context" | "c" => Some(Expr::Number(0.)),
            "" if field == "true" => Some(Expr::Number(1.)),
            "" if field == "false" => Some(Expr::Number(0.)),
            _ => None,
        }
    }
}
