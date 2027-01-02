//! What all modules have in common.

mod arp;
mod cells;
mod chaos;
mod chords;
mod curve;
mod divide;
mod drift;
mod echo;
mod env;
mod euclid;
mod follow;
mod formula;
mod hold;
mod keys;
mod lfo;
mod math;
mod melody;
mod steps;
mod travel;
mod turing;
mod voices;

use serde::{Deserialize, Serialize};

use crate::{
    chance::Dice,
    midi::Midi,
    param::{Param, Span, Table},
    scale::Scale,
    time::{Grid, Song, Step},
};

pub use cells::rows;
pub use chaos::{BODIES, orbits};
pub use chords::{Chord, QUALITIES, chord_of};
pub use curve::{POINTS, curve};
pub use env::bend;
pub use follow::{BANDS, band_hertz};
pub(crate) use formula::Formulas;
pub use formula::{FORMULA_WORDS, Formula, Mistake};
pub use melody::{LENGTHS, Phrase, phrases};
pub use turing::tape;

/// Frames that are computed at a time. Ticks begin at multiples of this, counted from the start of the song.
pub const TICK: usize = 16;

/// Value outputs of a module.
pub const OUTPUTS: usize = 4;

/// One output for the length of a tick.
pub(crate) type Lane = [f32; TICK];

/// The types of modules.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Waves.
    Lfo,
    /// An envelope.
    Env,
    /// A curve that is drawn.
    Curve,
    /// Follows a sound.
    Follow,
    /// Random values that are held: S+H.
    Hold,
    /// Random values that wander.
    Drift,
    /// A step sequencer.
    Steps,
    /// Four rings of evenly spread hits.
    Euclid,
    /// Plays the keys that are held one after the other.
    Arp,
    /// Makes up melodies.
    Melody,
    /// What is played on keys.
    Keys,
    /// Joins other values.
    Math,
    /// Bodies that attract each other, and other systems that never repeat.
    Chaos,
    /// A loop of bits that changes little by little.
    Turing,
    /// Rows of cells that grow out of each other.
    Cells,
    /// A progression, or a chord for each key.
    Chords,
    /// Repeats notes and values.
    Echo,
    /// Slower and faster clocks.
    Divide,
    /// What no other module does.
    Formula,
}

impl Kind {
    /// All types, in the order of the menu.
    pub const ALL: [Self; 19] = [
        Self::Lfo,
        Self::Env,
        Self::Curve,
        Self::Follow,
        Self::Hold,
        Self::Drift,
        Self::Steps,
        Self::Euclid,
        Self::Arp,
        Self::Melody,
        Self::Keys,
        Self::Math,
        Self::Chaos,
        Self::Turing,
        Self::Cells,
        Self::Chords,
        Self::Echo,
        Self::Divide,
        Self::Formula,
    ];

    /// On the page.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Lfo => "LFO",
            Self::Env => "ENV",
            Self::Curve => "CURVE",
            Self::Follow => "FOLLOW",
            Self::Hold => "S+H",
            Self::Drift => "DRIFT",
            Self::Steps => "STEPS",
            Self::Euclid => "EUCLID",
            Self::Arp => "ARP",
            Self::Melody => "MELODY",
            Self::Keys => "KEYS",
            Self::Math => "MATH",
            Self::Chaos => "CHAOS",
            Self::Turing => "TURING",
            Self::Cells => "CELLS",
            Self::Chords => "CHORDS",
            Self::Echo => "ECHO",
            Self::Divide => "DIVIDE",
            Self::Formula => "FORMULA",
        }
    }

    /// What can be set.
    #[must_use]
    pub const fn table(self) -> &'static Table {
        match self {
            Self::Lfo => &lfo::TABLE,
            Self::Env => &env::TABLE,
            Self::Curve => &curve::TABLE,
            Self::Follow => &follow::TABLE,
            Self::Hold => &hold::TABLE,
            Self::Drift => &drift::TABLE,
            Self::Steps => &steps::TABLE,
            Self::Euclid => &euclid::TABLE,
            Self::Arp => &arp::TABLE,
            Self::Melody => &melody::TABLE,
            Self::Keys => &keys::TABLE,
            Self::Math => &math::TABLE,
            Self::Chaos => &chaos::TABLE,
            Self::Turing => &turing::TABLE,
            Self::Cells => &cells::TABLE,
            Self::Chords => &chords::TABLE,
            Self::Echo => &echo::TABLE,
            Self::Divide => &divide::TABLE,
            Self::Formula => &formula::TABLE,
        }
    }

    /// What the parameter at `index` means now. A few depend on a choice: RATE is in Hertz or in notes.
    #[must_use]
    pub fn span(self, index: usize, values: &[f32]) -> Option<Span> {
        let plain = self.table().get(index)?.0.span;
        let special = match self {
            Self::Lfo => lfo::span(index, values),
            Self::Env => env::span(index, values),
            Self::Formula => formula::span(index, values),
            _ => None,
        };
        Some(special.unwrap_or(plain))
    }

    /// Whether a setting is read only when a step starts, and then kept.
    pub(crate) const fn is_latched(self, index: usize) -> bool {
        match self {
            Self::Hold => hold::is_latched(index),
            Self::Steps
            | Self::Euclid
            | Self::Arp
            | Self::Melody
            | Self::Turing
            | Self::Cells
            | Self::Chords
            | Self::Echo => true,
            _ => false,
        }
    }

    /// Whether it reads swing, scale or seed.
    pub(crate) const fn needs_all(self) -> bool {
        !matches!(self, Self::Lfo | Self::Env | Self::Curve | Self::Follow | Self::Math | Self::Divide)
    }

    /// What the four outputs are, for the page.
    #[must_use]
    pub const fn outputs(self) -> [&'static str; OUTPUTS] {
        match self {
            Self::Lfo | Self::Hold | Self::Drift | Self::Formula => ["A", "B", "C", "D"],
            Self::Env => ["ENV", "INVERTED", "PEAK", "END"],
            Self::Curve => ["CURVE", "MIRRORED", "START", "END"],
            Self::Follow => ["LEVEL", "GATE", "ONSET", "BRIGHT"],
            Self::Steps => ["PITCH", "VELOCITY", "GATE", "ACCENT"],
            Self::Euclid => ["RING 1", "RING 2", "RING 3", "RING 4"],
            Self::Arp => ["PITCH", "VELOCITY", "GATE", "CYCLE"],
            Self::Melody => ["PITCH", "VELOCITY", "GATE", "PHRASE"],
            Self::Keys => ["PITCH", "VELOCITY", "GATE", "CONTROL"],
            Self::Math => ["SUM", "PRODUCT", "CHOICE", "COMPARE"],
            Self::Chaos => ["BODY 1", "BODY 2", "BODY 3", "CLOSE"],
            Self::Turing => ["PITCH", "VELOCITY", "GATE", "BITS"],
            Self::Cells => ["ALIVE", "BORN", "GATE", "MIDDLE"],
            Self::Chords => ["ROOT", "TOP", "GATE", "CHANGE"],
            Self::Echo => ["ONCE", "TWICE", "THREE TIMES", "ALL"],
            Self::Divide => ["GATE 1", "GATE 2", "GATE 3", "GATE 4"],
        }
    }

    /// Whether an output goes from −1 to 1, rather than from 0.
    #[must_use]
    pub fn is_bipolar(self, output: usize, values: &[f32]) -> bool {
        match self {
            Self::Lfo => lfo::is_bipolar(values),
            Self::Drift => drift::is_bipolar(values),
            Self::Formula => formula::is_bipolar(values),
            Self::Env | Self::Curve | Self::Follow | Self::Euclid | Self::Cells | Self::Divide => false,
            Self::Hold | Self::Echo => true,
            Self::Math | Self::Chaos => output < 3,
            Self::Chords => output < 2,
            Self::Steps | Self::Arp | Self::Melody | Self::Turing => output == 0,
            Self::Keys => output == 0 || output == 3 && keys::is_bipolar(values),
        }
    }

    /// Whether it makes notes.
    #[must_use]
    pub const fn plays(self) -> bool {
        matches!(
            self,
            Self::Steps
                | Self::Euclid
                | Self::Arp
                | Self::Melody
                | Self::Keys
                | Self::Turing
                | Self::Cells
                | Self::Chords
                | Self::Echo
        )
    }

    /// Whether it does nothing without notes.
    #[must_use]
    pub const fn needs_notes(self) -> bool {
        matches!(self, Self::Arp | Self::Keys)
    }

    /// The inputs that take a signal: a clock or gate, a reset, and the values that some modules work with.
    #[must_use]
    pub const fn inputs(self) -> &'static [Input] {
        match self {
            Self::Follow => &[],
            Self::Keys => &[Input::Reset],
            Self::Hold => &[Input::Clock, Input::Reset, Input::Sample],
            Self::Math => &[Input::Clock, Input::Sample, Input::Second, Input::Third, Input::Fourth],
            Self::Echo | Self::Formula => &[Input::Sample, Input::Reset],
            _ => &[Input::Clock, Input::Reset],
        }
    }
}

/// An input that is read frame by frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input {
    /// A clock, or the gate of an envelope. High above a half.
    Clock,
    /// Starts again when it rises above a half.
    Reset,
    /// A value to sample, or the first that a module works with.
    Sample,
    /// The second value of MATH.
    Second,
    /// The third.
    Third,
    /// The fourth.
    Fourth,
}

impl Input {
    /// All of them.
    pub const ALL: [Self; 6] = [Self::Clock, Self::Reset, Self::Sample, Self::Second, Self::Third, Self::Fourth];
    /// How many there are.
    pub const COUNT: usize = Self::ALL.len();

    /// Permanent name: patches store it.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::Reset => "reset",
            Self::Sample => "sample",
            Self::Second => "sample2",
            Self::Third => "sample3",
            Self::Fourth => "sample4",
        }
    }
}

/// How often a module starts again.
pub(crate) const PHRASES: [&str; 6] = ["OFF", "1 BAR", "2 BARS", "4 BARS", "8 BARS", "16 BARS"];
pub(crate) const EVERY_4_BARS: f32 = 3.0;

pub(crate) const fn phrase(start: f32) -> Param {
    Param::new("phrase", "RESET", Span::Choice(&PHRASES), start)
}

pub(crate) const fn depth() -> Param {
    Param::new("k7", "DEPTH", Span::Percent(100.0), 1.0)
}

pub(crate) const fn offset() -> Param {
    Param::new("k8", "OFFSET", Span::Bipolar, 0.0)
}

pub(crate) const fn step(start: f32) -> Param {
    Param::new("step", "STEP", Span::Division, start)
}

pub(crate) const fn seed() -> Param {
    Param::new("seed", "SEED", Span::Whole(0, 9999), 0.0)
}

/// How many levels there are, for what calls it STEPS.
pub(crate) const LEVELS: [&str; 32] = [
    "OFF", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20",
    "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
];

/// The words of a DIRECTION.
pub(crate) const DIRECTIONS: [&str; 4] = ["FORWARD", "BACKWARD", "THERE AND BACK", "RANDOM"];

/// Which of `length` places a pattern is at in step `n`. `roll` is a number from 0 to 1 for RANDOM.
pub(crate) fn place(direction: usize, n: i64, length: i64, roll: impl FnOnce() -> f32) -> i64 {
    match direction {
        0 => n.rem_euclid(length),
        1 => length - 1 - n.rem_euclid(length),
        2 => {
            let i = n.rem_euclid((2 * length - 2).max(1));
            if i < length { i } else { 2 * length - 2 - i }
        }
        _ => ((roll() * length as f32) as i64).min(length - 1),
    }
}

/// Values that change with a step and stay until the next.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stays<const N: usize>([f32; N]);

impl<const N: usize> Default for Stays<N> {
    fn default() -> Self {
        Self([0.0; N])
    }
}

impl<const N: usize> Stays<N> {
    /// Lanes with the values of now.
    pub fn lanes(&self) -> [Lane; N] {
        self.0.map(|y| [y; TICK])
    }

    /// Changes them from a frame on.
    pub fn set(&mut self, lanes: &mut [Lane; N], at: usize, values: [f32; N]) {
        self.0 = values;
        lanes.iter_mut().zip(values).for_each(|(lane, y)| lane[at..].fill(y));
    }
}

/// A trigger that is high for a moment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Trigger(i64);

impl Default for Trigger {
    fn default() -> Self {
        Self(i64::MIN / 2)
    }
}

impl Trigger {
    pub fn start(&mut self, frame: i64) {
        self.0 = self.0.max(frame);
    }

    /// The lane of this tick. With several starts in a tick, only the last counts.
    pub fn lane(self, ctx: &Ctx<'_>) -> Lane {
        let high = self.0..self.0 + pulse(&ctx.song);
        std::array::from_fn(|i| f32::from(u8::from(high.contains(&(ctx.frame + i as i64)))))
    }
}

/// A value on its way from the old one to the new one.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Slide {
    from: f32,
    to: f32,
    pub start: i64,
    frames: f64,
}

impl Slide {
    pub fn at(&self, frame: i64) -> f32 {
        let part = (frame - self.start) as f64 / self.frames;
        if part < 1.0 { self.from + (self.to - self.from) * part.max(0.0) as f32 } else { self.to }
    }

    /// Takes `frames` from `start` on.
    pub fn go(&mut self, to: f32, start: i64, frames: f64) {
        *self = Self { from: self.at(start), to, start, frames };
    }
}

/// Puts a value between `low` and 1 on the nearest level. `levels` is an index into [`LEVELS`].
pub(crate) fn quantize(x: f32, low: f32, levels: f32) -> f32 {
    if levels < 1.0 { x } else { low + (1.0 - low) * ((x - low) / (1.0 - low) * levels).round() / levels }
}

/// For how many frames a trigger is high: others look at it only every 32 frames.
pub(crate) fn pulse(song: &Song) -> i64 {
    (0.005 * song.rate) as i64
}

/// A note that starts or ends within a tick.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub(crate) struct Event {
    pub at: u8,
    pub on: bool,
    pub key: u8,
    pub velocity: f32,
    /// From 0. Only keys of the host's have one.
    pub channel: u8,
}

/// The notes of a tick. More than fit in are left out; an end is never one of them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Events {
    list: [Event; Self::SIZE],
    len: usize,
}

impl Events {
    const SIZE: usize = 64;
    pub const NONE: Self =
        Self { list: [Event { at: 0, on: false, key: 0, velocity: 0.0, channel: 0 }; Self::SIZE], len: 0 };

    pub fn push(&mut self, event: Event) {
        let ends = self.iter().filter(|e| !e.on).count();
        let starts = self.len - ends;
        // Each start keeps room for its end.
        if self.len < Self::SIZE && (!event.on || starts < Self::SIZE / 2) {
            self.list[self.len] = event;
            self.len += 1;
        }
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Event> {
        self.list[..self.len].iter()
    }

    /// In the order in which they are heard. Ends come first, as the same key may start again.
    pub fn sort(&mut self) {
        self.list[..self.len].sort_unstable_by_key(|e| (e.at, e.on, e.key));
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }
}

/// The keys that a slot holds.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    pub keys: u128,
    pub velocity: [f32; 128],
}

impl Held {
    pub const NONE: Self = Self { keys: 0, velocity: [0.0; 128] };

    pub fn take(&mut self, event: Event) {
        let key = usize::from(event.key) % 128;
        if event.on {
            self.keys |= 1 << key;
            self.velocity[key] = event.velocity;
        } else {
            self.keys &= !(1 << key);
        }
    }
}

/// Settings that concern all modules.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shared {
    /// Where the second step of each pair starts, 0.5 for the middle.
    pub swing: f64,
    pub scale: Scale,
    pub seed: u64,
    /// In bars. Chance is new in each such section.
    pub section: Option<f64>,
}

/// What a module sees in one tick.
#[allow(clippy::struct_excessive_bools)] // They have nothing to do with each other.
pub(crate) struct Ctx<'a> {
    /// Its settings with everything that moves them, from 0 to 1.
    pub heard: &'a [f32],
    pub table: &'static Table,
    pub song: Song,
    /// The first frame of the tick.
    pub frame: i64,
    /// Whether time goes on. If not, only what follows keys and clocks does.
    pub playing: bool,
    /// What came before is unknown: the song jumped, or the module is new.
    pub fresh: bool,
    /// The signals at the inputs that something is connected to.
    pub inputs: [Option<&'a Lane>; Input::COUNT],
    pub notes: &'a Events,
    /// The notes come from another slot, not from keys.
    pub played: bool,
    /// The keys that were held before this tick, if they come from another slot.
    pub held: &'a Held,
    /// Routes lead to settings that are [read only when a step starts](Kind::is_latched).
    pub moved: bool,
    pub slot: usize,
    pub shared: Shared,
    /// The host's wheels and controllers.
    pub midi: &'a Midi,
    /// What FOLLOW listens to: the sidechain, and what comes through XMOD. `None` while a jump plays the song again.
    pub audio: Option<[&'a Lane; 2]>,
    /// The four formulas of the slot.
    pub formulas: &'a Formulas,
}

impl Ctx<'_> {
    /// A single parameter, in the numbers of its span.
    pub fn at(&self, index: usize) -> f32 {
        self.table.single[index].span.at(self.heard[index])
    }

    /// The parameter `j` of a step.
    pub fn each(&self, step: usize, j: usize) -> f32 {
        self.table.each[j].span.at(self.heard[self.table.single.len() + step * self.table.each.len() + j])
    }

    /// The length of a phrase in beats, set by the parameter at `index`.
    pub fn phrase(&self, index: usize) -> Option<f64> {
        let i = self.at(index) as i32;
        (i > 0).then(|| f64::from(1 << (i - 1)) * self.song.bar())
    }

    pub fn input(&self, input: Input) -> Option<&Lane> {
        self.inputs[input as usize]
    }

    /// Chance at a frame. `seed` is the index of the module's own seed.
    pub fn dice(&self, seed: usize, frame: i64) -> Dice {
        Dice { of: [self.shared.seed, self.slot as u64, self.at(seed) as u64, self.section(frame)] }
    }

    /// Whether patterns go on: with the song, or with a clock.
    pub fn moves(&self) -> bool {
        self.playing || self.input(Input::Clock).is_some()
    }

    /// The steps of a pattern, without a swing of its own.
    pub fn grid(&self, step: usize, phrase: usize) -> Grid {
        let (step, phrase) = (self.song.length(self.at(step) as usize), self.phrase(phrase));
        Grid { song: self.song, step, phrase, swing: self.shared.swing }
    }

    /// The number of the section that this frame is in.
    pub fn section(&self, frame: i64) -> u64 {
        self.shared.section.map_or(0, |bars| (self.song.beat(frame) / (bars * self.song.bar()) + 1e-6).floor() as u64)
    }

    /// No step that is less than this one has been played.
    pub fn first_step(&self) -> Step {
        if self.frame >= 0 { Step::default() } else { Step { phrase: i64::MIN, n: i64::MIN } }
    }

    /// The song starts at frame 0. There is nothing before it, unless the host plays what comes before.
    pub fn beginning(&self) -> i64 {
        if self.frame >= 0 { 0 } else { i64::MIN }
    }
}

/// What a module gives back.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Out {
    pub lanes: [Lane; OUTPUTS],
    /// The values at the end of the tick, where the next one goes on. Other modules are moved by these.
    pub ends: [f32; OUTPUTS],
    pub notes: Events,
    /// What is heard with MONITOR, if it is not output A.
    pub heard: Option<Lane>,
}

impl Out {
    pub const SILENT: Self =
        Self { lanes: [[0.0; TICK]; OUTPUTS], ends: [0.0; OUTPUTS], notes: Events::NONE, heard: None };

    /// Draws a line from where the output is to `to`.
    pub fn line(&mut self, output: usize, to: f32) {
        let from = self.ends[output];
        for (i, y) in self.lanes[output].iter_mut().enumerate() {
            *y = from + (to - from) * (i as f32 / TICK as f32);
        }
        self.ends[output] = to;
    }

    /// The end of each output is its last frame.
    pub fn end_with_last(&mut self) {
        self.ends = self.lanes.map(|lane| lane[TICK - 1]);
    }
}

/// How many frames back what a module does was decided.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reach {
    /// What it does now.
    pub now: i64,
    /// What it does at any time.
    pub always: i64,
    /// What a tick of it costs, compared with the others.
    pub cost: i64,
}

impl Reach {
    pub const NONE: Self = Self { now: 0, always: 0, cost: 1 };

    pub const fn both(frames: i64) -> Self {
        Self { now: frames, always: frames, cost: 1 }
    }
}

/// Room for what is too long for a [`State`]: a line that ECHO and FORMULA write to.
#[derive(Clone, Copy)]
pub(crate) struct Memory {
    pub line: [f32; Self::SIZE],
    /// The place that is written next.
    pub at: usize,
}

impl Memory {
    pub const SIZE: usize = 4096;
    pub const NEW: Self = Self { line: [0.0; Self::SIZE], at: 0 };
}

macro_rules! states {
    ($($kind:ident: $module:ident::$state:ident),* $(,)?) => {
        /// What a module remembers. Nothing in it is on the heap.
        #[derive(Clone, Copy, Default, Debug)]
        #[allow(clippy::large_enum_variant)] // It lives in an array, and never moves.
        pub(crate) enum State {
            #[default]
            Empty,
            $($kind($module::$state)),*
        }

        impl State {
            pub fn new(kind: Kind) -> Self {
                match kind { $(Kind::$kind => Self::$kind($module::$state::default())),* }
            }

            pub fn kind(&self) -> Option<Kind> {
                match self { Self::Empty => None, $(Self::$kind(_) => Some(Kind::$kind)),* }
            }
        }
    };
}
states!(
    Lfo: lfo::Lfo,
    Env: env::Env,
    Curve: curve::Curve,
    Follow: follow::Follow,
    Hold: hold::Hold,
    Drift: drift::Drift,
    Steps: steps::Steps,
    Euclid: euclid::Euclid,
    Arp: arp::Arp,
    Melody: melody::Melody,
    Keys: keys::Keys,
    Math: math::Math,
    Chaos: chaos::Chaos,
    Turing: turing::Turing,
    Cells: cells::Cells,
    Chords: chords::Chords,
    Echo: echo::Echo,
    Divide: divide::Divide,
    Formula: formula::Formulae,
);

impl State {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out, memory: &mut Memory) {
        out.notes.clear();
        match self {
            Self::Empty => *out = Out::SILENT,
            Self::Lfo(m) => m.run(ctx, out),
            Self::Env(m) => m.run(ctx, out),
            Self::Curve(m) => m.run(ctx, out),
            Self::Follow(m) => m.run(ctx, out),
            Self::Hold(m) => m.run(ctx, out),
            Self::Drift(m) => m.run(ctx, out),
            Self::Steps(m) => m.run(ctx, out),
            Self::Euclid(m) => m.run(ctx, out),
            Self::Arp(m) => m.run(ctx, out),
            Self::Melody(m) => m.run(ctx, out),
            Self::Keys(m) => m.run(ctx, out),
            Self::Math(m) => m.run(ctx, out),
            Self::Chaos(m) => m.run(ctx, out),
            Self::Turing(m) => m.run(ctx, out),
            Self::Cells(m) => m.run(ctx, out),
            Self::Chords(m) => m.run(ctx, out),
            Self::Echo(m) => m.run(ctx, out, memory),
            Self::Divide(m) => m.run(ctx, out),
            Self::Formula(m) => m.run(ctx, out, memory),
        }
    }

    /// Where a pattern is, for the page.
    pub fn step(&self) -> Option<usize> {
        match self {
            Self::Steps(m) => m.at(),
            Self::Chords(m) => m.at(),
            _ => None,
        }
    }

    /// What FOLLOW hears, for the page.
    pub fn sound(&self, values: &[f32]) -> Option<(f32, [f32; BANDS])> {
        if let Self::Follow(m) = self { Some(m.sound(values)) } else { None }
    }

    /// Whether it goes on by what was played, not by where the song is.
    pub const fn is_live(&self) -> bool {
        matches!(self, Self::Keys(_) | Self::Arp(_) | Self::Chords(_) | Self::Echo(_) | Self::Formula(_))
    }

    /// After a jump, the rack starts that much earlier.
    pub fn reach(&self, ctx: &Ctx<'_>) -> Reach {
        match self {
            Self::Lfo(_) => lfo::reach(ctx),
            Self::Env(_) => env::reach(ctx),
            Self::Curve(_) | Self::Drift(_) | Self::Chaos(_) => travel::reach(ctx, 3),
            Self::Divide(_) => travel::reach(ctx, 4),
            Self::Hold(m) => m.reach(ctx),
            Self::Steps(m) => m.reach(ctx),
            Self::Euclid(m) => m.reach(ctx),
            Self::Arp(m) => m.reach(ctx),
            Self::Melody(m) => m.reach(ctx),
            Self::Math(_) => math::reach(ctx),
            Self::Turing(m) => m.reach(ctx),
            Self::Cells(m) => m.reach(ctx),
            Self::Chords(m) => m.reach(ctx),
            Self::Formula(_) => formula::reach(ctx),
            Self::Empty | Self::Follow(_) | Self::Keys(_) | Self::Echo(_) => Reach::NONE,
        }
    }
}

/// A step that starts within a tick.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Start {
    /// The frame within the tick.
    pub at: usize,
    /// The frame of the song.
    pub frame: i64,
    /// The step of the song.
    pub step: Step,
    /// The step of the pattern. Differs from `step` after a reset.
    pub n: i64,
    /// Until the next one, in frames.
    pub frames: f64,
}

/// Says when steps start: with the song, or with each pulse at the clock input.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Stepper {
    now: Option<Step>,
    /// Steps of the song before the pattern began.
    base: i64,
    reset: bool,
    pulses: Pulses,
}

impl Start {
    /// A step that has already started. `None` if the song was not playing yet.
    pub fn past(ctx: &Ctx<'_>, grid: &Grid, step: Step) -> Option<Self> {
        let frame = grid.start(step);
        let frames = (grid.start(grid.next(step)) - frame) as f64;
        (frame >= ctx.beginning()).then_some(Self { at: 0, frame, step, n: step.n, frames })
    }
}

impl Stepper {
    const MOST: usize = TICK;

    /// The step that was playing before this tick, as far as one can tell from the song.
    pub fn before(ctx: &Ctx<'_>, grid: &Grid) -> Option<Step> {
        let step = grid.at(ctx.frame - 1);
        let clocked = ctx.input(Input::Clock).is_some();
        (!clocked && ctx.frame > ctx.beginning() && grid.start(step) >= ctx.beginning()).then_some(step)
    }

    /// Calls `start` for each step that starts in this tick.
    pub fn run(&mut self, ctx: &Ctx<'_>, grid: &Grid, mut start: impl FnMut(Start)) {
        if ctx.fresh {
            *self = Self { now: Self::before(ctx, grid), ..Self::default() };
        }
        let mut resets = [false; TICK];
        if let Some(lane) = ctx.input(Input::Reset) {
            for (i, x) in lane.iter().enumerate() {
                resets[i] = self.pulses.reset.rises(*x);
            }
        }
        if let Some(clock) = ctx.input(Input::Clock) {
            for (i, x) in clock.iter().enumerate() {
                if resets[i] {
                    self.base = self.pulses.count;
                }
                if self.pulses.next(*x, grid.song.frames(grid.step)) {
                    let n = self.pulses.count - 1;
                    let step = Step { phrase: 0, n };
                    let frame = ctx.frame + i as i64;
                    start(Start { at: i, frame, step, n: n - self.base, frames: self.pulses.interval });
                }
            }
            return;
        }
        if !ctx.playing {
            return;
        }
        let last = grid.at(ctx.frame + TICK as i64 - 1);
        let mut from = 0;
        for _ in 0..Self::MOST {
            let next = match self.now {
                Some(now) if now == last => break,
                Some(now) if now < last => grid.next(now),
                // The tempo or the settings changed, and the song is somewhere else now.
                _ => last,
            };
            // After a large change, most steps are in the past.
            let next = if grid.start(next) < ctx.frame - TICK as i64 { last } else { next };
            let begin = grid.start(next);
            let at = (begin - ctx.frame).clamp(from, TICK as i64 - 1);
            from = at;
            self.reset |= resets[..=at as usize].contains(&true);
            resets[..=at as usize].fill(false);
            if next.n == 0 {
                self.base = 0;
            }
            if std::mem::take(&mut self.reset) {
                self.base = next.n;
            }
            self.now = Some(next);
            let frames = (grid.start(grid.next(next)) - begin) as f64;
            let frame = ctx.frame + at;
            start(Start { at: at as usize, frame, step: next, n: next.n - self.base, frames });
        }
        self.reset |= resets.contains(&true);
    }
}

/// Sees a signal rise above a half.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Edge(pub bool);

impl Edge {
    pub fn rises(&mut self, x: f32) -> bool {
        let high = x > 0.5;
        !std::mem::replace(&mut self.0, high) && high
    }
}

/// Counts the pulses of a clock and measures the time between them.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Pulses {
    edge: Edge,
    reset: Edge,
    pub count: i64,
    /// In frames.
    pub interval: f64,
    since: f64,
}

impl Pulses {
    /// Takes one frame. `likely` is the time between pulses until it is known.
    pub fn next(&mut self, x: f32, likely: f64) -> bool {
        self.since += 1.0;
        let pulse = self.edge.rises(x);
        if pulse {
            self.interval = if self.count == 0 { likely } else { self.since };
            (self.count, self.since) = (self.count + 1, 0.0);
        }
        pulse
    }

    /// Pulses until now, with the part of the next one that has passed.
    pub fn position(&self) -> f64 {
        if self.count == 0 { 0.0 } else { (self.count - 1) as f64 + (self.since / self.interval).min(1.0) }
    }
}

/// A setting that goes to its next value in a straight line, one for each tick.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Ramp(f32);

impl Ramp {
    /// The values at the start and at the end of the tick.
    pub fn next(&mut self, fresh: bool, to: f32) -> [f32; 2] {
        let from = if fresh { to } else { self.0 };
        self.0 = to;
        [from, to]
    }
}
