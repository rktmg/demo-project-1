// SPDX-License-Identifier: GPL-3.0-or-later
//! Small formulas, as in the Custom Tool: numbers, names, functions, comparisons.

#[derive(Clone, Copy, Debug)]
enum Op {
    Number(f32),
    Name(u8),
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Neg,
    Not,
    Less,
    More,
    LessEq,
    MoreEq,
    Equal,
    Other,
    And,
    Or,
    /// Condition, then, else: all three are worked out.
    If,
    One(fn(f32) -> f32),
    Two(fn(f32, f32) -> f32),
    Three(fn(f32, f32, f32) -> f32),
    /// A channel of a picture at a place.
    Pixel(u8),
}

/// A formula made ready.
#[derive(Clone, Debug)]
pub struct Formula {
    ops: Vec<Op>,
    depth: usize,
}

type Named<F> = [(&'static str, F)];

const ONE: &Named<fn(f32) -> f32> = &[
    ("sin", f32::sin),
    ("cos", f32::cos),
    ("tan", f32::tan),
    ("asin", f32::asin),
    ("acos", f32::acos),
    ("atan", f32::atan),
    ("sqrt", |v| v.max(0.0).sqrt()),
    ("abs", f32::abs),
    ("floor", f32::floor),
    ("ceil", f32::ceil),
    ("round", f32::round),
    ("frac", |v| v - v.floor()),
    ("exp", f32::exp),
    ("log", |v| v.max(1e-20).ln()),
    ("sign", |v| if v == 0.0 { 0.0 } else { v.signum() }),
];

const TWO: &Named<fn(f32, f32) -> f32> = &[
    ("min", f32::min),
    ("max", f32::max),
    ("pow", power),
    ("mod", remainder),
    ("atan2", f32::atan2),
    ("rand", |x, y| {
        let v = (x * 127.1 + y * 311.7).sin() * 43758.547;
        v - v.floor()
    }),
];

const THREE: &Named<fn(f32, f32, f32) -> f32> = &[
    ("clamp", |v, a, b| v.max(a).min(b.max(a))),
    ("lerp", |a, b, t| a + (b - a) * t),
    ("smooth", |a, b, x| {
        let t = ((x - a) / if b == a { 1e-6 } else { b - a }).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }),
];

fn power(a: f32, b: f32) -> f32 {
    if a < 0.0 && b.fract() != 0.0 { 0.0 } else { a.powf(b) }
}

fn remainder(a: f32, b: f32) -> f32 {
    if b == 0.0 { 0.0 } else { a - b * (a / b).floor() }
}

struct Parser<'a> {
    text: &'a [u8],
    at: usize,
    names: &'a [&'a str],
    pixels: &'a [&'a str],
    ops: Vec<Op>,
    deep: usize,
}

impl Formula {
    /// Reads a formula. `names` are the values it may use; `pixels` the ones that can also be
    /// asked for at another place, as in `r1(x + 0.1, y)`.
    pub fn parse(text: &str, names: &[&str], pixels: &[&str]) -> Result<Self, String> {
        let mut p = Parser { text: text.as_bytes(), at: 0, names, pixels, ops: Vec::new(), deep: 0 };
        p.choice()?;
        p.space();
        if p.at < p.text.len() {
            return Err(format!("“{}” is not expected here", text[p.at..].chars().take(12).collect::<String>()));
        }
        let mut depth = 0i32;
        let mut most = 0;
        for o in &p.ops {
            depth += match o {
                Op::Number(_) | Op::Name(_) => 1,
                Op::Neg | Op::Not | Op::One(_) => 0,
                Op::If | Op::Three(_) => -2,
                _ => -1,
            };
            most = most.max(depth);
        }
        Ok(Self { ops: p.ops, depth: most as usize })
    }

    /// `values` in the order of the names; `pixel` gives a channel of a picture at a place.
    pub fn run(&self, values: &[f32], pixel: &dyn Fn(u8, f32, f32) -> f32) -> f32 {
        let mut few = [0.0f32; 24];
        let mut many;
        let s: &mut [f32] = if self.depth <= 24 {
            &mut few
        } else {
            many = vec![0.0; self.depth];
            &mut many
        };
        let mut n = 0;
        for o in &self.ops {
            match *o {
                Op::Number(v) => {
                    s[n] = v;
                    n += 1;
                }
                Op::Name(i) => {
                    s[n] = values.get(i as usize).copied().unwrap_or(0.0);
                    n += 1;
                }
                Op::Neg => s[n - 1] = -s[n - 1],
                Op::Not => s[n - 1] = (s[n - 1] == 0.0) as u8 as f32,
                Op::One(f) => s[n - 1] = f(s[n - 1]),
                Op::If => {
                    s[n - 3] = if s[n - 3] != 0.0 { s[n - 2] } else { s[n - 1] };
                    n -= 2;
                }
                Op::Three(f) => {
                    s[n - 3] = f(s[n - 3], s[n - 2], s[n - 1]);
                    n -= 2;
                }
                o => {
                    let (a, b) = (s[n - 2], s[n - 1]);
                    let yes = |v: bool| v as u8 as f32;
                    s[n - 2] = match o {
                        Op::Add => a + b,
                        Op::Sub => a - b,
                        Op::Mul => a * b,
                        Op::Div => if b == 0.0 { 0.0 } else { a / b },
                        Op::Mod => remainder(a, b),
                        Op::Pow => power(a, b),
                        Op::Less => yes(a < b),
                        Op::More => yes(a > b),
                        Op::LessEq => yes(a <= b),
                        Op::MoreEq => yes(a >= b),
                        Op::Equal => yes((a - b).abs() < 1e-6),
                        Op::Other => yes((a - b).abs() >= 1e-6),
                        Op::And => yes(a != 0.0 && b != 0.0),
                        Op::Or => yes(a != 0.0 || b != 0.0),
                        Op::Two(f) => f(a, b),
                        Op::Pixel(c) => pixel(c, a, b),
                        _ => 0.0,
                    };
                    n -= 1;
                }
            }
        }
        if s[0].is_finite() { s[0] } else { 0.0 }
    }
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    fn take(&mut self, word: &str) -> bool {
        self.space();
        if self.text[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            return true;
        }
        false
    }

    fn need(&mut self, word: &str) -> Result<(), String> {
        if self.take(word) { Ok(()) } else { Err(format!("“{word}” is missing")) }
    }

    fn choice(&mut self) -> Result<(), String> {
        self.deep += 1;
        if self.deep > 60 {
            return Err("The formula is too deep".into());
        }
        self.binary(0)?;
        if self.take("?") {
            self.choice()?;
            self.need(":")?;
            self.choice()?;
            self.ops.push(Op::If);
        }
        self.deep -= 1;
        Ok(())
    }

    fn binary(&mut self, level: usize) -> Result<(), String> {
        const LEVELS: &[&[(&str, Op)]] = &[
            &[("||", Op::Or)],
            &[("&&", Op::And)],
            &[("==", Op::Equal), ("!=", Op::Other), ("<=", Op::LessEq), (">=", Op::MoreEq), ("<", Op::Less), (">", Op::More)],
            &[("+", Op::Add), ("-", Op::Sub)],
            &[("*", Op::Mul), ("/", Op::Div), ("%", Op::Mod)],
        ];
        let Some(ops) = LEVELS.get(level) else { return self.unary() };
        self.binary(level + 1)?;
        while let Some(o) = ops.iter().find(|o| self.take(o.0)).map(|o| o.1) {
            self.binary(level + 1)?;
            self.ops.push(o);
        }
        Ok(())
    }

    fn unary(&mut self) -> Result<(), String> {
        if self.take("-") {
            self.unary()?;
            self.ops.push(Op::Neg);
            return Ok(());
        }
        if self.text.get(self.at..self.at + 2) != Some(b"!=") && self.take("!") {
            self.unary()?;
            self.ops.push(Op::Not);
            return Ok(());
        }
        self.value()?;
        if self.take("^") {
            self.unary()?;
            self.ops.push(Op::Pow);
        }
        Ok(())
    }

    fn list(&mut self, n: usize, name: &str) -> Result<(), String> {
        for i in 0..n {
            if i > 0 && !self.take(",") {
                return Err(format!("“{name}” needs {n} values"));
            }
            self.choice()?;
        }
        if self.take(")") { Ok(()) } else { Err(format!("“{name}” needs {n} values and “)”")) }
    }

    fn value(&mut self) -> Result<(), String> {
        self.space();
        let from = self.at;
        let Some(c) = self.text.get(self.at) else { return Err("The formula ends too early".into()) };
        if self.take("(") {
            self.choice()?;
            return self.need(")");
        }
        if c.is_ascii_digit() || *c == b'.' {
            while self.text.get(self.at).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
                self.at += 1;
            }
            let t = std::str::from_utf8(&self.text[from..self.at]).unwrap_or("");
            self.ops.push(Op::Number(t.parse().map_err(|_| format!("“{t}” is not a number"))?));
            return Ok(());
        }
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
            self.at += 1;
        }
        let word = String::from_utf8_lossy(&self.text[from..self.at]).into_owned();
        if word.is_empty() {
            let rest = String::from_utf8_lossy(&self.text[from..]).chars().take(8).collect::<String>();
            return Err(format!("“{rest}” is not expected here"));
        }
        if self.take("(") {
            if word == "if" {
                self.list(3, &word)?;
                self.ops.push(Op::If);
            } else if let Some(f) = ONE.iter().find(|f| f.0 == word) {
                self.list(1, &word)?;
                self.ops.push(Op::One(f.1));
            } else if let Some(f) = TWO.iter().find(|f| f.0 == word) {
                self.list(2, &word)?;
                self.ops.push(Op::Two(f.1));
            } else if let Some(f) = THREE.iter().find(|f| f.0 == word) {
                self.list(3, &word)?;
                self.ops.push(Op::Three(f.1));
            } else if let Some(i) = self.pixels.iter().position(|p| *p == word) {
                self.list(2, &word)?;
                self.ops.push(Op::Pixel(i as u8));
            } else {
                return Err(format!("There is no function “{word}”"));
            }
            return Ok(());
        }
        if word == "pi" {
            self.ops.push(Op::Number(std::f32::consts::PI));
            return Ok(());
        }
        let i = self.names.iter().position(|n| *n == word).ok_or_else(|| format!("“{word}” is not known"))?;
        self.ops.push(Op::Name(i as u8));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(t: &str) -> f32 {
        Formula::parse(t, &["x", "y"], &["r1"]).unwrap().run(&[2.0, 5.0], &|c, x, y| c as f32 + x * 10.0 + y)
    }

    #[test]
    fn formulas_follow_the_usual_order() {
        assert_eq!(run("1 + x * 3 - y / 5"), 6.0);
        assert_eq!(run("-(x - y) ^ 2"), -9.0);
        assert_eq!(run("2 ^ 3 ^ 2"), 512.0);
        assert_eq!(run("x < y && !(y == 4) ? 7 : 8"), 7.0);
        assert_eq!(run("if(x >= 3, 1, clamp(y, 0, 4))"), 4.0);
        assert_eq!(run("max(min(x, 1), 0.5) + 7 % 4"), 4.0);
        assert_eq!(run("r1(x, 1)"), 21.0);
        assert!((run("sin(pi / 2) + sqrt(16)") - 5.0).abs() < 1e-6);
        assert_eq!(run("1 / 0 + log(0) * 0"), 0.0);
        assert_eq!(run("x != 2 || 0"), 0.0);
    }

    #[test]
    fn mistakes_are_explained() {
        let e = |t: &str| Formula::parse(t, &["x"], &[]).unwrap_err();
        assert!(e("1 +").contains("too early") && e("z").contains("z") && e("foo(1)").contains("foo"));
        assert!(e("min(1)").contains("2 values") && e("(1").contains(")") && e("1 2").contains("2"));
        assert!(e(&"(".repeat(500)).contains("deep"));
        // Deep ones that are allowed do not overflow.
        let long = (0..40).map(|_| "1+(").collect::<String>() + "x" + &")".repeat(40);
        assert_eq!(Formula::parse(&long, &["x"], &[]).unwrap().run(&[1.0], &|_, _, _| 0.0), 41.0);
    }
}
