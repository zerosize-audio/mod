//! FORMULA: four formulas, for what no other module does.

use std::{fmt, ops::Range};

use serde::{Deserialize, Serialize};

use super::{Ctx, EVERY_4_BARS, Edge, Input, Memory, OUTPUTS, Out, Reach, TICK, bend, phrase, pulse, seed, travel};
use crate::{
    chance::Dice,
    param::{Param, Span, Table},
    patch::KNOBS,
};

const RANGE: usize = 8;
const RESET: usize = 9;
const SEED: usize = 10;
const RANGES: usize = 11;

/// What a knob can mean.
const KNOB_RANGES: [Span; 4] = [Span::Percent(100.0), Span::Bipolar, Span::Whole(0, 16), Span::Seconds(2.0)];

const fn knob(id: &'static str, name: &'static str) -> Param {
    Param::new(id, name, Span::Percent(100.0), 0.0)
}

const fn range(id: &'static str, name: &'static str) -> Param {
    Param::new(id, name, Span::Choice(&["0 – 100", "± 100", "0 – 16", "TIME"]), 0.0)
}

pub(super) const TABLE: Table = Table::new(&[
    knob("k1", "K1"),
    knob("k2", "K2"),
    knob("k3", "K3"),
    knob("k4", "K4"),
    knob("k5", "K5"),
    knob("k6", "K6"),
    knob("k7", "K7"),
    knob("k8", "K8"),
    Param::new("range", "RANGE", Span::Choice(&["± 1", "0 – 1"]), 0.0),
    phrase(EVERY_4_BARS),
    seed(),
    range("r1", "RANGE OF K1"),
    range("r2", "RANGE OF K2"),
    range("r3", "RANGE OF K3"),
    range("r4", "RANGE OF K4"),
    range("r5", "RANGE OF K5"),
    range("r6", "RANGE OF K6"),
    range("r7", "RANGE OF K7"),
    range("r8", "RANGE OF K8"),
]);

pub(super) fn span(index: usize, values: &[f32]) -> Option<Span> {
    (index < KNOBS).then(|| KNOB_RANGES[TABLE.at(values, RANGES + index) as usize])
}

pub(super) fn is_bipolar(values: &[f32]) -> bool {
    values[RANGE] < 0.5
}

pub(super) fn reach(ctx: &Ctx<'_>) -> Reach {
    travel::reach(ctx, 9)
}

/// A formula as the user writes it. While it has a mistake, the last one without any goes on.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Formula {
    /// What is written.
    pub text: String,
    /// What runs, if that is something else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<String>,
}

impl Formula {
    /// The longest text that there can be.
    pub const LONGEST: usize = 400;

    /// A formula with this text.
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self { text: text.to_owned(), runs: None }
    }

    /// Takes a new text. What ran goes on if it has a mistake.
    pub fn write(&mut self, text: &str) {
        let text: String = text.chars().take(Self::LONGEST).collect();
        let good = Code::new(&self.text).is_ok().then(|| std::mem::take(&mut self.text)).or(self.runs.take());
        self.runs = if Code::new(&text).is_ok() { None } else { good };
        self.text = text;
    }

    /// What is wrong with the text.
    #[must_use]
    pub fn mistake(&self) -> Option<Mistake> {
        Code::new(&self.text).err()
    }

    pub(crate) fn code(&self) -> Code {
        let old = || self.runs.as_deref().and_then(|text| Code::new(text).ok());
        Code::new(&self.text).ok().or_else(old).unwrap_or_default()
    }
}

/// Why a text is no formula.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mistake {
    /// Where, in bytes.
    pub at: Range<usize>,
    /// What, for the user.
    pub what: String,
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.what)
    }
}

/// What a formula can name, in the groups of the page.
pub const FORMULA_WORDS: [(&str, &[&str]); 3] = [
    ("READS", &["x", "note", "vel", "gate", "beat", "bar", "t", "a", "b", "c", "d", "k1", "k8", "pi"]),
    (
        "SHAPES",
        &[
            "sin", "tri", "saw", "square", "steps", "fold", "curve", "clamp", "min", "max", "abs", "floor", "round",
            "sqrt", "if",
        ],
    ),
    ("TIME", &["slew", "hold", "delay", "rand", "noise", "every"]),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Name {
    X,
    Note,
    Velocity,
    Gate,
    Beat,
    Bar,
    Time,
    Output(u8),
    Knob(u8),
}

const NAMES: [(&str, Name); 11] = [
    ("x", Name::X),
    ("note", Name::Note),
    ("vel", Name::Velocity),
    ("gate", Name::Gate),
    ("beat", Name::Beat),
    ("bar", Name::Bar),
    ("t", Name::Time),
    ("a", Name::Output(0)),
    ("b", Name::Output(1)),
    ("c", Name::Output(2)),
    ("d", Name::Output(3)),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Call {
    Sin,
    Tri,
    Saw,
    Square,
    Steps,
    Fold,
    Curve,
    Clamp,
    Min,
    Max,
    Abs,
    Floor,
    Round,
    Sqrt,
    If,
    Slew,
    Hold,
    Delay,
    Rand,
    Noise,
    Every,
}

/// Each with how many numbers it takes.
const CALLS: [(&str, usize, Call); 21] = [
    ("sin", 1, Call::Sin),
    ("tri", 1, Call::Tri),
    ("saw", 1, Call::Saw),
    ("square", 1, Call::Square),
    ("steps", 2, Call::Steps),
    ("fold", 1, Call::Fold),
    ("curve", 2, Call::Curve),
    ("clamp", 3, Call::Clamp),
    ("min", 2, Call::Min),
    ("max", 2, Call::Max),
    ("abs", 1, Call::Abs),
    ("floor", 1, Call::Floor),
    ("round", 1, Call::Round),
    ("sqrt", 1, Call::Sqrt),
    ("if", 3, Call::If),
    ("slew", 2, Call::Slew),
    ("hold", 2, Call::Hold),
    ("delay", 2, Call::Delay),
    ("rand", 1, Call::Rand),
    ("noise", 1, Call::Noise),
    ("every", 1, Call::Every),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Join {
    Or,
    And,
    Less,
    More,
    AtMost,
    AtLeast,
    Same,
    Other,
    Add,
    Take,
    Times,
    By,
    Rest,
    Power,
}

/// Each with how tightly it binds.
const JOINS: [(&str, u8, Join); 15] = [
    ("or", 1, Join::Or),
    ("and", 2, Join::And),
    ("<=", 3, Join::AtMost),
    (">=", 3, Join::AtLeast),
    ("==", 3, Join::Same),
    ("!=", 3, Join::Other),
    ("<", 3, Join::Less),
    (">", 3, Join::More),
    ("=", 3, Join::Same),
    ("+", 4, Join::Add),
    ("-", 4, Join::Take),
    ("*", 5, Join::Times),
    ("/", 5, Join::By),
    ("%", 5, Join::Rest),
    ("^", 7, Join::Power),
];
/// A minus in front binds tighter than times, but not than a power.
const MINUS: u8 = 6;

/// A step of the calculation. Numbers wait on a stack.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Op {
    Number(f64),
    Name(Name),
    Minus,
    Not,
    Join(Join),
    /// The last number says which memory it has.
    Call(Call, u8),
}

/// A formula that can be computed.
#[derive(Clone, PartialEq, Default, Debug)]
pub(crate) struct Code {
    ops: Vec<Op>,
}

/// The four of a slot.
pub(crate) type Formulas = [Code; OUTPUTS];

/// Numbers that can wait, and calls that can remember something, for each formula.
const STACK: usize = 32;
const CELLS: usize = 8;
/// The longest delay in seconds.
const DELAY: f64 = 2.0;

struct Parser<'a> {
    text: &'a str,
    at: usize,
    ops: Vec<Op>,
    cells: u8,
    delays: u8,
    /// Numbers that wait, at most.
    depth: usize,
    nested: usize,
}

impl Code {
    fn new(text: &str) -> Result<Self, Mistake> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let mut parser = Parser { text, at: 0, ops: Vec::new(), cells: 0, delays: 0, depth: 0, nested: 0 };
        parser.formula(0)?;
        parser.skip();
        if parser.at < text.len() {
            return Err(parser.wrong(parser.word(), "DOES NOT BELONG HERE"));
        }
        Ok(Self { ops: parser.ops })
    }
}

impl Parser<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn skip(&mut self) {
        self.at = self.text.len() - self.rest().trim_start().len();
    }

    /// The word, the number or the sign that comes next.
    fn word(&self) -> Range<usize> {
        let rest = self.rest();
        let first = rest.chars().next();
        let length = match first {
            Some(c) if c.is_alphanumeric() || c == '.' || c == '_' => {
                rest.find(|c: char| !c.is_alphanumeric() && c != '.' && c != '_').unwrap_or(rest.len())
            }
            Some(c) => c.len_utf8(),
            None => 0,
        };
        self.at..self.at + length
    }

    fn wrong(&self, at: Range<usize>, what: &str) -> Mistake {
        let word = self.text[at.clone()].to_uppercase();
        let what =
            if word.is_empty() { "SOMETHING IS MISSING AT THE END".to_owned() } else { format!("{word} {what}") };
        Mistake { at, what }
    }

    fn push(&mut self, op: Op, waiting: usize) -> Result<(), Mistake> {
        self.ops.push(op);
        self.depth = self.depth.max(waiting);
        if self.depth >= STACK || self.ops.len() > 128 {
            return Err(Mistake { at: 0..self.text.len(), what: "THIS IS TOO LONG".to_owned() });
        }
        Ok(())
    }

    fn sign(&mut self, sign: char) -> Result<(), Mistake> {
        self.skip();
        if !self.rest().starts_with(sign) {
            let at = self.word();
            let what = if at.is_empty() {
                format!("{sign} IS MISSING")
            } else {
                self.wrong(at.clone(), &format!("COMES WHERE {sign} SHOULD BE")).what
            };
            return Err(Mistake { at, what });
        }
        self.at += 1;
        Ok(())
    }

    fn formula(&mut self, waiting: usize) -> Result<(), Mistake> {
        self.joined(0, waiting)
    }

    /// Everything that binds at least this tightly. `waiting` numbers are on the stack before it.
    fn joined(&mut self, tight: u8, waiting: usize) -> Result<(), Mistake> {
        self.nested += 1;
        if self.nested > 64 {
            return Err(Mistake { at: 0..self.text.len(), what: "THIS IS TOO LONG".to_owned() });
        }
        self.single(waiting)?;
        loop {
            self.skip();
            let rest = self.rest().to_lowercase();
            let is_word = |sign: &str| {
                let after = rest[sign.len()..].chars().next();
                !sign.starts_with(char::is_alphabetic) || !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
            };
            let found = JOINS.iter().find(|(sign, ..)| rest.starts_with(sign) && is_word(sign));
            let Some((sign, binds, join)) = found.filter(|(_, binds, _)| *binds >= tight.max(1)) else { break };
            self.at += sign.len();
            // Powers go from right to left, everything else from left to right.
            self.joined(if *join == Join::Power { *binds } else { binds + 1 }, waiting + 1)?;
            self.push(Op::Join(*join), waiting + 2)?;
        }
        self.nested -= 1;
        Ok(())
    }

    fn single(&mut self, waiting: usize) -> Result<(), Mistake> {
        self.skip();
        let at = self.word();
        let word = self.text[at.clone()].to_lowercase();
        match word.as_str() {
            "-" => {
                self.at = at.end;
                self.joined(MINUS, waiting)?;
                return self.push(Op::Minus, waiting + 1);
            }
            "not" => {
                self.at = at.end;
                self.joined(3, waiting)?;
                return self.push(Op::Not, waiting + 1);
            }
            "(" => {
                self.at = at.end;
                self.formula(waiting)?;
                return self.sign(')');
            }
            "pi" => {
                self.at = at.end;
                return self.push(Op::Number(std::f64::consts::PI), waiting + 1);
            }
            _ => {}
        }
        if word.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            let number = word.parse::<f64>().ok().filter(|n| n.is_finite());
            let number = number.ok_or_else(|| self.wrong(at.clone(), "IS NO NUMBER"))?;
            self.at = at.end;
            return self.push(Op::Number(number), waiting + 1);
        }
        if let Some((_, name)) = NAMES.iter().find(|(name, _)| *name == word) {
            self.at = at.end;
            return self.push(Op::Name(*name), waiting + 1);
        }
        if let Some(number) = word.strip_prefix('k').and_then(|n| n.parse::<u8>().ok()) {
            if (1..=KNOBS as u8).contains(&number) {
                self.at = at.end;
                return self.push(Op::Name(Name::Knob(number - 1)), waiting + 1);
            }
            return Err(Mistake { at, what: format!("THERE IS NO K{number}") });
        }
        if let Some((name, count, call)) = CALLS.iter().find(|(name, ..)| *name == word) {
            self.at = at.end;
            self.sign('(')?;
            for i in 0..*count {
                if i > 0 {
                    self.sign(',')?;
                }
                self.formula(waiting + i)?;
            }
            self.sign(')')?;
            let cell = match call {
                Call::Slew | Call::Hold => &mut self.cells,
                Call::Delay => &mut self.delays,
                _ => return self.push(Op::Call(*call, 0), waiting + count),
            };
            let most = if *call == Call::Delay { 1 } else { CELLS as u8 };
            if *cell >= most {
                return Err(Mistake { at, what: format!("ONLY {most} {} IN ONE FORMULA", name.to_uppercase()) });
            }
            *cell += 1;
            let op = Op::Call(*call, *cell - 1);
            return self.push(op, waiting + count);
        }
        if word.chars().next().is_some_and(char::is_alphabetic) {
            return Err(Mistake { what: format!("THERE IS NO {}", word.to_uppercase()), at });
        }
        Err(self.wrong(at, "DOES NOT BELONG HERE"))
    }
}

/// What the formulas read at one frame.
struct Now {
    x: f64,
    note: f64,
    velocity: f64,
    gate: f64,
    beat: f64,
    bar: f64,
    time: f64,
    knobs: [f64; KNOBS],
    dice: Dice,
    rate: f64,
    /// Beats in which a trigger is high.
    pulse: f64,
    fresh: bool,
}

/// What a formula remembers.
#[derive(Clone, Copy, Default, Debug)]
struct Cell {
    value: f64,
    edge: Edge,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Formulae {
    travel: travel::Travel,
    values: [f64; OUTPUTS],
    cells: [[Cell; CELLS]; OUTPUTS],
    note: f64,
    velocity: f64,
    held: u128,
    /// Frames until the delays take the next point.
    until: usize,
}

impl Default for Formulae {
    fn default() -> Self {
        Self {
            travel: travel::Travel::default(),
            values: [0.0; OUTPUTS],
            cells: [[Cell::default(); CELLS]; OUTPUTS],
            note: 60.0,
            velocity: 0.0,
            held: 0,
            until: 0,
        }
    }
}

/// Points of the line that each formula has for its delay.
const LINE: usize = Memory::SIZE / OUTPUTS;

impl Formulae {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out, memory: &mut Memory) {
        let hop = (DELAY * ctx.song.rate / (LINE - 2) as f64).ceil() as usize;
        if ctx.fresh {
            self.values = [0.0; OUTPUTS];
            self.cells = Default::default();
            memory.line.fill(0.0);
            (memory.at, self.until) = (0, 0);
            if ctx.played {
                self.held = ctx.held.keys;
                if self.held != 0 {
                    let key = 127 - self.held.leading_zeros() as usize;
                    (self.note, self.velocity) = (key as f64, ctx.held.velocity[key].into());
                }
            }
        }
        let way = self.travel.run(ctx, ctx.phrase(RESET), false);
        let beat_seconds = ctx.song.frames(1.0) / ctx.song.rate;
        let low = if is_bipolar(ctx.heard) { -1.0 } else { 0.0 };
        let mut now = Now {
            x: 0.0,
            note: self.note,
            velocity: self.velocity,
            gate: 0.0,
            beat: 0.0,
            bar: 0.0,
            time: 0.0,
            knobs: std::array::from_fn(|i| {
                let span = span(i, ctx.heard).unwrap_or(Span::Percent(100.0));
                f64::from(span.at(ctx.heard[i]))
            }),
            dice: ctx.dice(SEED, ctx.frame),
            rate: ctx.song.rate,
            pulse: pulse(&ctx.song) as f64 / ctx.song.frames(1.0),
            fresh: false,
        };
        let sample = ctx.input(Input::Sample);
        let mut events = ctx.notes.iter().peekable();
        for i in 0..TICK {
            while let Some(event) = events.next_if(|e| usize::from(e.at) <= i) {
                let bit = 1 << event.key;
                if event.on {
                    self.held |= bit;
                    (self.note, self.velocity) = (event.key.into(), event.velocity.into());
                } else {
                    self.held &= !bit;
                }
            }
            (now.note, now.velocity) = (self.note, self.velocity);
            now.gate = f64::from(u8::from(self.held != 0));
            now.x = sample.map_or(0.0, |lane| lane[i].into());
            // The smallest part of a frame, as beats are rounded.
            now.beat = way.at[i] + 1e-3 / ctx.song.frames(1.0);
            now.bar = now.beat / ctx.song.bar();
            now.time = now.beat * beat_seconds;
            now.fresh = ctx.fresh && i == 0;
            let takes = self.until == 0;
            self.until = if takes { hop - 1 } else { self.until - 1 };
            let age = (hop - 1 - self.until) as f64 / hop as f64;
            for output in 0..OUTPUTS {
                let line = &mut memory.line[output * LINE..(output + 1) * LINE];
                let delay = Delay { line, at: memory.at, takes, age, hop: hop as f64 };
                let y = compute(
                    &ctx.formulas[output].ops,
                    &now,
                    &self.values,
                    Remembered { cells: &mut self.cells[output], delay },
                );
                self.values[output] = if y.is_finite() { y.clamp(-1e6, 1e6) } else { 0.0 };
                out.lanes[output][i] = (self.values[output] as f32).clamp(low, 1.0);
            }
            if takes {
                memory.at = (memory.at + 1) % LINE;
            }
        }
        out.end_with_last();
    }
}

/// The line of a formula.
struct Delay<'a> {
    line: &'a mut [f32],
    /// The place that is written next, and whether that is now.
    at: usize,
    takes: bool,
    /// How old the newest point is, in points.
    age: f64,
    hop: f64,
}

impl Delay<'_> {
    fn run(&mut self, x: f64, seconds: f64, rate: f64) -> f64 {
        let mut next = self.at;
        if self.takes {
            self.line[self.at] = x as f32;
            next = (self.at + 1) % LINE;
        }
        let back = (seconds.clamp(0.0, DELAY) * rate / self.hop - self.age).clamp(0.0, (LINE - 2) as f64);
        let point = |back: usize| f64::from(self.line[(next + 2 * LINE - 1 - back) % LINE]);
        let (a, b) = (point(back as usize), point(back as usize + 1));
        a + (b - a) * back.fract()
    }
}

fn truth(x: bool) -> f64 {
    f64::from(u8::from(x))
}

/// The cells and the line of a formula.
struct Remembered<'a> {
    cells: &'a mut [Cell; CELLS],
    delay: Delay<'a>,
}

fn compute(ops: &[Op], now: &Now, values: &[f64; OUTPUTS], mut memory: Remembered<'_>) -> f64 {
    let (mut stack, mut len) = ([0.0_f64; STACK], 0_usize);
    for op in ops {
        let count = match op {
            Op::Number(_) | Op::Name(_) => 0,
            Op::Minus | Op::Not => 1,
            Op::Join(_) => 2,
            Op::Call(call, _) => CALLS[*call as usize].1,
        };
        len = len.saturating_sub(count);
        let numbers = [0, 1, 2].map(|i| stack.get(len + i).copied().unwrap_or(0.0));
        let [x, y, _] = numbers;
        stack[len.min(STACK - 1)] = match *op {
            Op::Number(number) => number,
            Op::Name(Name::Output(i)) => values[usize::from(i)],
            Op::Name(name) => now.read(name),
            Op::Minus => -x,
            Op::Not => truth(!is_true(x)),
            Op::Join(join) => joined(join, x, y),
            Op::Call(call, own) => shaped(call, numbers).unwrap_or_else(|| memory.run(call, own, x, y, now)),
        };
        len += 1;
    }
    if len == 0 { 0.0 } else { stack[0] }
}

fn is_true(x: f64) -> bool {
    x > 0.5
}

impl Now {
    fn read(&self, name: Name) -> f64 {
        match name {
            Name::X => self.x,
            Name::Note => self.note,
            Name::Velocity => self.velocity,
            Name::Gate => self.gate,
            Name::Beat => self.beat,
            Name::Bar => self.bar,
            Name::Time => self.time,
            Name::Output(_) => 0.0,
            Name::Knob(i) => self.knobs[usize::from(i)],
        }
    }
}

fn joined(join: Join, x: f64, y: f64) -> f64 {
    match join {
        Join::Or => truth(is_true(x) || is_true(y)),
        Join::And => truth(is_true(x) && is_true(y)),
        Join::Less => truth(x < y),
        Join::More => truth(x > y),
        Join::AtMost => truth(x <= y),
        Join::AtLeast => truth(x >= y),
        Join::Same => truth((x - y).abs() < 1e-9),
        Join::Other => truth((x - y).abs() >= 1e-9),
        Join::Add => x + y,
        Join::Take => x - y,
        Join::Times => x * y,
        // What is divided by nothing is nothing, not a hole in the sound.
        Join::By | Join::Rest if y == 0.0 => 0.0,
        Join::By => x / y,
        Join::Rest => x.rem_euclid(y),
        Join::Power => x.powf(y),
    }
}

/// The calls that need nothing but their numbers.
fn shaped(call: Call, [x, y, z]: [f64; 3]) -> Option<f64> {
    Some(match call {
        Call::Sin => (x.rem_euclid(1.0) * std::f64::consts::TAU).sin(),
        Call::Tri => 1.0 - 4.0 * ((x + 0.25).rem_euclid(1.0) - 0.5).abs(),
        Call::Saw => 2.0 * x.rem_euclid(1.0) - 1.0,
        Call::Square => 1.0 - 2.0 * truth(x.rem_euclid(1.0) >= 0.5),
        Call::Steps if y < 1.5 => x,
        Call::Steps => {
            let parts = y.round() - 1.0;
            (f64::midpoint(x, 1.0) * parts).round() / parts * 2.0 - 1.0
        }
        Call::Fold => 1.0 - ((x + 1.0).rem_euclid(4.0) - 2.0).abs(),
        Call::Curve => bend(x.abs().min(1.0), y.clamp(-1.0, 1.0)).copysign(x),
        Call::Clamp => x.max(y.min(z)).min(z.max(y)),
        Call::Min => x.min(y),
        Call::Max => x.max(y),
        Call::Abs => x.abs(),
        Call::Floor => x.floor(),
        Call::Round => x.round(),
        Call::Sqrt => x.max(0.0).sqrt(),
        Call::If if is_true(x) => y,
        Call::If => z,
        _ => return None,
    })
}

impl Remembered<'_> {
    /// The calls that have to do with time and chance.
    fn run(&mut self, call: Call, number: u8, x: f64, y: f64, now: &Now) -> f64 {
        let kept = &mut self.cells[usize::from(number) % CELLS];
        match call {
            Call::Slew => {
                let frames = y * now.rate;
                let part = if now.fresh || frames < 1.0 { 1.0 } else { 1.0 - (-frames.recip()).exp() };
                kept.value += part * (if x.is_finite() { x } else { 0.0 } - kept.value);
                kept.value
            }
            Call::Hold => {
                if kept.edge.rises(y as f32) || now.fresh {
                    kept.value = x;
                }
                kept.value
            }
            Call::Delay => self.delay.run(x, y, now.rate),
            Call::Rand => now.dice.both([x.floor() as i64, 0, 0]).into(),
            Call::Noise => {
                let (i, part) = (x.floor() as i64, x - x.floor());
                let [from, to] = [i, i + 1].map(|i| f64::from(now.dice.both([i, 1, 0])));
                from + (to - from) * part * part * (3.0 - 2.0 * part)
            }
            Call::Every => truth(x > 0.0 && now.beat.rem_euclid(x) < now.pulse),
            _ => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> f64 {
        let code = Code::new(text).unwrap_or_else(|m| panic!("{text}: {m}"));
        let now = Now {
            x: 0.25,
            note: 60.0,
            velocity: 0.5,
            gate: 1.0,
            beat: 5.0,
            bar: 1.25,
            time: 2.5,
            knobs: [0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7],
            dice: Dice { of: [0; 4] },
            rate: 48_000.0,
            pulse: 0.01,
            fresh: true,
        };
        let mut line = [0.0; LINE];
        let delay = Delay { line: &mut line, at: 0, takes: true, age: 0.0, hop: 96.0 };
        compute(&code.ops, &now, &[1.0, 2.0, 3.0, 4.0], Remembered { cells: &mut [Cell::default(); CELLS], delay })
    }

    #[test]
    fn it_calculates_as_one_learns_it() {
        let expected = [
            ("1 + 2 * 3", 7.0),
            ("(1 + 2) * 3", 9.0),
            ("10 - 4 - 3", 3.0),
            ("2 ^ 3 ^ 2", 512.0),
            ("-2 ^ 2", -4.0),
            ("2 * -3", -6.0),
            ("2 ^ -1", 0.5),
            ("7 % 4 / 2", 1.5),
            ("-1 % 4", 3.0),
            ("1 / 0", 0.0),
            ("a + b * c - d", 3.0),
            ("K3 + k8", 0.9),
            ("x > 0.2 and x < 0.3", 1.0),
            ("not x > 0.2 or gate", 1.0),
            ("1 <= 1 and 1 >= 1 and 1 != 2", 1.0),
            ("sin(x)", 1.0),
            ("tri(0.25) + saw(0.5) + square(0.75)", 0.0),
            ("steps(0.3, 3)", 0.0),
            ("fold(1.5)", 0.5),
            ("fold(-1.5)", -0.5),
            ("clamp(5, -1, 1)", 1.0),
            ("min(1, 2) + max(1, 2)", 3.0),
            ("if(gate, 5, 6)", 5.0),
            ("slew(3, 1) + hold(4, 0)", 7.0),
            ("every(5)", 1.0),
            ("every(2)", 0.0),
            ("beat / bar", 4.0),
            ("sqrt(16) + abs(-1) + floor(1.9) + round(1.9)", 8.0),
            ("", 0.0),
        ];
        for (text, y) in expected {
            assert!((value(text) - y).abs() < 1e-6, "{text} is {}, not {y}", value(text));
        }
    }

    #[test]
    fn mistakes_say_what_and_where() {
        let expected = [
            ("slew(x, k9)", 8..10, "THERE IS NO K9"),
            ("sin(", 4..4, "SOMETHING IS MISSING AT THE END"),
            ("sin(x", 5..5, ") IS MISSING"),
            ("min(x)", 5..6, ") COMES WHERE , SHOULD BE"),
            ("x y", 2..3, "Y DOES NOT BELONG HERE"),
            ("hello + 1", 0..5, "THERE IS NO HELLO"),
            ("1.2.3", 0..5, "1.2.3 IS NO NUMBER"),
            ("3 * * 4", 4..5, "* DOES NOT BELONG HERE"),
            ("x ö", 2..4, "Ö DOES NOT BELONG HERE"),
            ("delay(x, 1) + delay(x, 2)", 14..19, "ONLY 1 DELAY IN ONE FORMULA"),
        ];
        for (text, at, what) in expected {
            assert_eq!(Code::new(text), Err(Mistake { at, what: what.to_owned() }), "{text}");
        }
        for text in ["(".repeat(500), "-".repeat(300) + "1", "1+".repeat(300) + "1"] {
            assert_eq!(Code::new(&text).unwrap_err().what, "THIS IS TOO LONG");
        }
    }

    #[test]
    fn the_last_good_one_goes_on() {
        let mut formula = Formula::new("x * 2");
        formula.write("x * ");
        assert_eq!((formula.runs.as_deref(), formula.mistake().is_some()), (Some("x * 2"), true));
        formula.write("x * k");
        assert_eq!(formula.runs.as_deref(), Some("x * 2"));
        assert_eq!(formula.code(), Formula::new("x * 2").code());
        formula.write("x * k1");
        assert_eq!((formula.runs.as_deref(), formula.mistake()), (None, None));
    }
}
