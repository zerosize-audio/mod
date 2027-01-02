//! ENV: an envelope that a gate or keys start.

use super::{Ctx, Input, Out, Reach, TICK};
use crate::{
    param::{Param, Span, Table},
    time::DIVISIONS,
};

const DELAY: usize = 0;
const ATTACK: usize = 1;
const HOLD: usize = 2;
const DECAY: usize = 3;
const SUSTAIN: usize = 4;
const RELEASE: usize = 5;
const CURVE: usize = 6;
const VELOCITY: usize = 7;
const MODE: usize = 8;
const TIME: usize = 9;
const RETRIGGER: usize = 10;

const LONGEST: Span = Span::Seconds(20.0);

pub(super) const TABLE: Table = Table::new(&[
    Param::new("k1", "DELAY", LONGEST, 0.0),
    Param::new("k2", "ATTACK", LONGEST, 0.01),
    Param::new("k3", "HOLD", LONGEST, 0.0),
    Param::new("k4", "DECAY", LONGEST, 0.3),
    Param::new("k5", "SUSTAIN", Span::Percent(100.0), 0.5),
    Param::new("k6", "RELEASE", LONGEST, 0.4),
    Param::new("k7", "CURVE", Span::Bipolar, -0.4),
    Param::new("k8", "VELOCITY", Span::Percent(100.0), 0.5),
    Param::new("mode", "MODE", Span::Choice(&["GATE", "TRIGGER", "LOOP"]), 0.0),
    Param::new("time", "TIME", Span::Choice(&["MS", "SYNC"]), 0.0),
    Param::new("retrigger", "RETRIGGER", Span::Choice(&["FROM HERE", "FROM ZERO"]), 0.0),
]);

/// Lengths in notes, from none to long.
const SYNCED: [&str; DIVISIONS.len() + 1] = {
    let mut names = ["0"; DIVISIONS.len() + 1];
    let mut i = 0;
    while i < DIVISIONS.len() {
        names[i + 1] = DIVISIONS[DIVISIONS.len() - 1 - i].name;
        i += 1;
    }
    names
};

pub(super) fn span(index: usize, values: &[f32]) -> Option<Span> {
    let is_time = matches!(index, DELAY | ATTACK | HOLD | DECAY | RELEASE);
    (is_time && values[TIME] >= 0.5).then_some(Span::Choice(&SYNCED))
}

/// The length of a stage in frames.
fn frames(ctx: &Ctx<'_>, index: usize) -> f64 {
    match span(index, ctx.heard) {
        Some(synced) => match synced.at(ctx.heard[index]) as usize {
            0 => 0.0,
            i => ctx.song.frames(ctx.song.length(DIVISIONS.len() - i)),
        },
        None => f64::from(LONGEST.at(ctx.heard[index])) * ctx.song.rate,
    }
}

/// How long all stages take together, in frames.
fn all_frames(ctx: &Ctx<'_>) -> i64 {
    [DELAY, ATTACK, HOLD, DECAY, RELEASE].map(|i| frames(ctx, i)).iter().sum::<f64>() as i64
}

/// For how many frames PEAK and END are high: others look at them only every 32 frames.
fn pulse(ctx: &Ctx<'_>) -> usize {
    (0.005 * ctx.song.rate) as usize
}

/// Once an attack is over, nothing is left of what was before. The last note may have started up to one length ago, from a
/// level that the notes up to one length before it have left.
pub(super) fn reach(ctx: &Ctx<'_>) -> Reach {
    // Nobody plays the keys again after a jump.
    if ctx.input(Input::Clock).is_none() && !ctx.played {
        return Reach::NONE;
    }
    Reach::both(2 * all_frames(ctx) + (pulse(ctx) + 2 * TICK) as i64)
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Stage {
    #[default]
    Idle,
    Delay,
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Env {
    stage: Stage,
    /// How much of the stage is over, from 0 to 1.
    part: f64,
    /// Where the stage began.
    from: f32,
    level: f32,
    /// How loud the note is.
    peak: f32,
    gate: bool,
    reset: super::Edge,
    held: u128,
    /// Where PEAK and END fall again, counted from the start of the tick.
    pulses: [usize; 2],
}

impl Env {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        // What keys have started goes on, wherever the song is.
        if ctx.fresh && (ctx.played || ctx.input(Input::Clock).is_some()) {
            *self = Self { held: ctx.held.keys, ..Self::default() };
            if self.held != 0 {
                self.start(ctx, ctx.held.velocity[127 - self.held.leading_zeros() as usize]);
                self.gate = true;
            }
        }
        let mode = ctx.at(MODE) as usize;
        let pulse = pulse(ctx);
        let free = mode == 2 && ctx.input(Input::Clock).is_none() && self.held == 0;
        let mut i = 0;
        while i < TICK {
            self.listen(ctx, i, mode, free);
            // Until something happens, or the tick is over.
            let next = (i + 1..TICK).find(|j| changes(ctx, *j)).unwrap_or(TICK);
            let (from, n) = self.advance(ctx, next - i, mode, i + pulse);
            for (k, y) in out.lanes[0][i..i + n].iter_mut().enumerate() {
                *y = from + (self.level - from) * (k as f32 / n as f32);
            }
            i += n;
        }
        for (lane, end) in out.lanes[2..].iter_mut().zip(&mut self.pulses) {
            let high = end.saturating_sub(pulse)..*end;
            for (j, y) in lane.iter_mut().enumerate() {
                *y = f32::from(u8::from(high.contains(&j)));
            }
            *end = end.saturating_sub(TICK);
        }
        out.lanes[1] = out.lanes[0].map(|y| 1.0 - y);
        out.end_with_last();
        (out.ends[0], out.ends[1]) = (self.level, 1.0 - self.level);
    }

    fn listen(&mut self, ctx: &Ctx<'_>, i: usize, mode: usize, free: bool) {
        if ctx.input(Input::Reset).is_some_and(|lane| self.reset.rises(lane[i])) {
            (self.stage, self.level) = (Stage::Idle, 0.0);
        }
        let mut start = None;
        for event in ctx.notes.iter().filter(|e| usize::from(e.at) == i) {
            let bit = 1 << event.key;
            if event.on {
                self.held |= bit;
                start = Some(event.velocity);
            } else {
                self.held &= !bit;
            }
        }
        let clock = ctx.input(Input::Clock).map(|lane| lane[i]);
        let high = clock.is_some_and(|x| x > 0.5);
        let gate = high || self.held != 0 || free;
        if gate && !self.gate && start.is_none() {
            start = Some(clock.filter(|_| high).unwrap_or(1.0));
        }
        if let Some(velocity) = start {
            self.start(ctx, velocity);
        } else if self.gate && !gate && mode != 1 && self.stage != Stage::Idle {
            self.enter(Stage::Release);
        }
        self.gate = gate;
    }

    fn start(&mut self, ctx: &Ctx<'_>, velocity: f32) {
        self.peak = 1.0 - ctx.at(VELOCITY) * (1.0 - velocity.clamp(0.0, 1.0));
        if ctx.at(RETRIGGER) > 0.5 {
            self.level = 0.0;
        }
        self.enter(Stage::Delay);
    }

    fn enter(&mut self, stage: Stage) {
        (self.stage, self.part, self.from) = (stage, 0.0, self.level);
    }

    /// Goes on for at most `most` frames, or to the end of the stage. Returns from which level, and for how many.
    fn advance(&mut self, ctx: &Ctx<'_>, most: usize, mode: usize, pulse_end: usize) -> (f32, usize) {
        loop {
            // Stages without any length have changed it at once.
            let from = self.level;
            let index = match self.stage {
                Stage::Idle => {
                    self.level = 0.0;
                    return (from, most);
                }
                Stage::Sustain => {
                    self.level = ctx.at(SUSTAIN) * self.peak;
                    return (from, most);
                }
                Stage::Delay => DELAY,
                Stage::Attack => ATTACK,
                Stage::Hold => HOLD,
                Stage::Decay => DECAY,
                Stage::Release => RELEASE,
            };
            let length = frames(ctx, index);
            // Times are stored with seven digits, which must not cost a frame.
            let left = ((1.0 - self.part) * length - 0.01).ceil().max(0.0) as usize;
            if left > 0 {
                let n = left.min(most);
                self.part = if n == left { 1.0 } else { self.part + n as f64 / length };
                self.level = self.shape(ctx);
                return (from, n);
            }
            self.part = 1.0;
            self.level = self.shape(ctx);
            let next = match self.stage {
                Stage::Delay => Stage::Attack,
                Stage::Attack => {
                    self.pulses[0] = pulse_end;
                    Stage::Hold
                }
                Stage::Hold => Stage::Decay,
                Stage::Decay if mode == 0 => Stage::Sustain,
                Stage::Decay => Stage::Release,
                _ => {
                    self.pulses[1] = pulse_end;
                    if mode == 2 && self.gate { Stage::Delay } else { Stage::Idle }
                }
            };
            self.enter(next);
            // A loop without any length would never end.
            if next == Stage::Delay && all_frames(ctx) == 0 {
                return (from, most);
            }
        }
    }

    fn shape(&self, ctx: &Ctx<'_>) -> f32 {
        let to = match self.stage {
            Stage::Delay => self.from,
            Stage::Attack | Stage::Hold => self.peak,
            Stage::Decay | Stage::Sustain => ctx.at(SUSTAIN) * self.peak,
            Stage::Idle | Stage::Release => 0.0,
        };
        let part = bend(self.part, f64::from(ctx.at(CURVE))) as f32;
        if part >= 1.0 { to } else { self.from + (to - self.from) * part }
    }
}

/// Whether the gate or a key changes at this frame.
fn changes(ctx: &Ctx<'_>, i: usize) -> bool {
    let changes = |input| ctx.input(input).is_some_and(|lane| (lane[i] > 0.5) != (lane[i - 1] > 0.5));
    changes(Input::Clock) || changes(Input::Reset) || ctx.notes.iter().any(|e| usize::from(e.at) == i)
}

/// Bends the line from 0 to 1, as CURVE does. Below 0 it starts fast, above it starts slowly.
#[must_use]
pub fn bend(x: f64, curve: f64) -> f64 {
    let c = -6.0 * curve;
    if x >= 1.0 {
        1.0
    } else if c.abs() < 0.01 {
        x
    } else {
        (1.0 - (-c * x).exp()) / (1.0 - (-c).exp())
    }
}
