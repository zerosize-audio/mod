//! What all modules have in common.

mod env;
mod hold;
mod lfo;
mod steps;

pub use env::bend;
use serde::{Deserialize, Serialize};

use crate::{
    param::{Param, Span, Table},
    scale::Scale,
    time::{Grid, Song, Step},
};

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
    /// Random values that are held: S+H.
    Hold,
    /// A step sequencer.
    Steps,
}

impl Kind {
    /// All types, in the order of the menu.
    pub const ALL: [Self; 4] = [Self::Lfo, Self::Env, Self::Hold, Self::Steps];

    /// On the page.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Lfo => "LFO",
            Self::Env => "ENV",
            Self::Hold => "S+H",
            Self::Steps => "STEPS",
        }
    }

    /// What can be set.
    #[must_use]
    pub const fn table(self) -> &'static Table {
        match self {
            Self::Lfo => &lfo::TABLE,
            Self::Env => &env::TABLE,
            Self::Hold => &hold::TABLE,
            Self::Steps => &steps::TABLE,
        }
    }

    /// What the parameter at `index` means now. A few depend on a choice: RATE is in Hertz or in notes.
    #[must_use]
    pub fn span(self, index: usize, values: &[f32]) -> Option<Span> {
        let plain = self.table().get(index)?.0.span;
        Some(match self {
            Self::Lfo => lfo::span(index, values).unwrap_or(plain),
            Self::Env => env::span(index, values).unwrap_or(plain),
            Self::Hold | Self::Steps => plain,
        })
    }

    /// Whether a setting is read only when a step starts, and then kept.
    pub(crate) const fn is_latched(self, index: usize) -> bool {
        match self {
            Self::Lfo | Self::Env => false,
            Self::Hold => hold::is_latched(index),
            Self::Steps => true,
        }
    }

    /// What the four outputs are, for the page.
    #[must_use]
    pub const fn outputs(self) -> [&'static str; OUTPUTS] {
        match self {
            Self::Lfo | Self::Hold => ["A", "B", "C", "D"],
            Self::Env => ["ENV", "INVERTED", "PEAK", "END"],
            Self::Steps => ["PITCH", "VELOCITY", "GATE", "ACCENT"],
        }
    }

    /// Whether an output goes from −1 to 1, rather than from 0.
    #[must_use]
    pub fn is_bipolar(self, output: usize, values: &[f32]) -> bool {
        match self {
            Self::Lfo => lfo::is_bipolar(values),
            Self::Env => false,
            Self::Hold => true,
            Self::Steps => output == 0,
        }
    }

    /// Whether it makes notes.
    #[must_use]
    pub const fn plays(self) -> bool {
        matches!(self, Self::Steps)
    }

    /// The inputs that take a signal: a clock or gate, a reset, and what S+H samples.
    #[must_use]
    pub const fn inputs(self) -> &'static [Input] {
        match self {
            Self::Lfo | Self::Env | Self::Steps => &[Input::Clock, Input::Reset],
            Self::Hold => &[Input::Clock, Input::Reset, Input::Sample],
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
    /// A value to sample.
    Sample,
}

impl Input {
    /// How many there are.
    pub const COUNT: usize = 3;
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

/// A note that starts or ends within a tick.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub(crate) struct Event {
    pub at: u8,
    pub on: bool,
    pub key: u8,
    pub velocity: f32,
}

/// The notes of a tick. More than fit in are left out; an end is never one of them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Events {
    list: [Event; Self::SIZE],
    len: usize,
}

impl Events {
    const SIZE: usize = 64;
    pub const NONE: Self = Self { list: [Event { at: 0, on: false, key: 0, velocity: 0.0 }; Self::SIZE], len: 0 };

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
}

impl Out {
    pub const SILENT: Self = Self { lanes: [[0.0; TICK]; OUTPUTS], ends: [0.0; OUTPUTS], notes: Events::NONE };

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

/// What a module remembers. Nothing in it is on the heap.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) enum State {
    #[default]
    Empty,
    Lfo(lfo::Lfo),
    Env(env::Env),
    Hold(hold::Hold),
    Steps(steps::Steps),
}

impl State {
    pub fn new(kind: Kind) -> Self {
        match kind {
            Kind::Lfo => Self::Lfo(lfo::Lfo::default()),
            Kind::Env => Self::Env(env::Env::default()),
            Kind::Hold => Self::Hold(hold::Hold::default()),
            Kind::Steps => Self::Steps(steps::Steps::default()),
        }
    }

    pub fn kind(&self) -> Option<Kind> {
        match self {
            Self::Empty => None,
            Self::Lfo(_) => Some(Kind::Lfo),
            Self::Env(_) => Some(Kind::Env),
            Self::Hold(_) => Some(Kind::Hold),
            Self::Steps(_) => Some(Kind::Steps),
        }
    }

    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        out.notes.clear();
        match self {
            Self::Empty => *out = Out::SILENT,
            Self::Lfo(m) => m.run(ctx, out),
            Self::Env(m) => m.run(ctx, out),
            Self::Hold(m) => m.run(ctx, out),
            Self::Steps(m) => m.run(ctx, out),
        }
    }

    /// Where a pattern is, for the page.
    pub fn step(&self) -> Option<usize> {
        match self {
            Self::Steps(m) => m.at(),
            _ => None,
        }
    }

    /// After a jump, the rack starts that much earlier.
    pub fn reach(&self, ctx: &Ctx<'_>) -> Reach {
        match self {
            Self::Empty => Reach::NONE,
            Self::Lfo(_) => lfo::reach(ctx),
            Self::Env(_) => env::reach(ctx),
            Self::Hold(m) => m.reach(ctx),
            Self::Steps(m) => m.reach(ctx),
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
