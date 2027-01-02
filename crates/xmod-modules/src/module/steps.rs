//! STEPS: a step sequencer with up to 64 steps.

use super::{Ctx, EVERY_4_BARS, Event, Input, Out, Reach, Start, Stepper, TICK, phrase, voices::pitch};
use crate::{
    chance::{hash, random},
    param::{Param, Span, Table},
    time::{Grid, division},
};

const LENGTH: usize = 0;
const ROTATE: usize = 1;
const GATE: usize = 2;
const SWING: usize = 3;
const CHANCE: usize = 4;
const RATCHET: usize = 5;
const TRANSPOSE: usize = 6;
const RANGE: usize = 7;
const STEP: usize = 8;
const DIRECTION: usize = 9;
const RESET: usize = 10;
const SEED: usize = 11;

/// What each step has.
mod each {
    pub const STATE: usize = 0;
    pub const NOTE: usize = 1;
    pub const VELOCITY: usize = 2;
    pub const CHANCE: usize = 3;
    pub const RATCHET: usize = 4;
}

const MOST: usize = 64;
/// Notes at least this loud have an accent.
const ACCENT: f32 = 0.9;

pub(super) const TABLE: Table = Table {
    single: &[
        Param::new("k1", "LENGTH", Span::Whole(1, MOST as i32), 16.0),
        Param::new("k2", "ROTATE", Span::Whole(0, MOST as i32 - 1), 0.0),
        Param::new("k3", "GATE", Span::Percent(100.0), 0.55),
        Param::new("k4", "SWING", Span::Whole(50, 75), 50.0),
        Param::new("k5", "CHANCE", Span::Percent(100.0), 1.0),
        Param::new("k6", "RATCHET", Span::Whole(1, 8), 1.0),
        Param::new("k7", "TRANSPOSE", Span::Whole(-24, 24), 0.0),
        Param::new("k8", "RANGE", Span::Percent(200.0), 1.0),
        Param::new("step", "STEP", Span::Division, division("1/16")),
        Param::new("direction", "DIRECTION", Span::Choice(&["FORWARD", "BACKWARD", "THERE AND BACK", "RANDOM"]), 0.0),
        phrase(EVERY_4_BARS),
        Param::new("seed", "SEED", Span::Whole(0, 9999), 0.0),
    ],
    each: &[
        Param::new("s", "STEP", Span::Choice(&["OFF", "ON", "TIE"]), 1.0),
        Param::new("n", "NOTE", Span::Whole(-21, 21), 0.0),
        Param::new("v", "VELOCITY", Span::Percent(100.0), 0.8),
        Param::new("c", "CHANCE", Span::Percent(100.0), 1.0),
        Param::new("r", "RATCHET", Span::Whole(1, 8), 1.0),
    ],
    times: MOST,
    preset: &[],
};

/// How far back to look for the last note.
const FAR: usize = 1024;

/// A note as it was when it started. Settings that change later do not reach it.
#[derive(Clone, Copy, Debug)]
struct Played {
    key: u8,
    velocity: f32,
    start: i64,
    /// Frames from one hit to the next, and how many there are.
    hit: f64,
    hits: u8,
    /// Frames that each of them sounds.
    gate: f64,
    /// Where the last one ends.
    end: i64,
}

impl Played {
    /// Which hit sounds at this frame.
    fn sounds(&self, frame: i64) -> Option<u8> {
        let since = (frame - self.start) as f64;
        if since < 0.0 || frame >= self.end {
            return None;
        }
        let hit = ((since / self.hit) as u8).min(self.hits - 1);
        let is_last = hit == self.hits - 1;
        (is_last || since - f64::from(hit) * self.hit < self.gate).then_some(hit)
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Steps {
    stepper: Stepper,
    note: Option<Played>,
    /// The key and the hit that sound, to see when they change.
    sounding: Option<(u8, u8)>,
    /// Semitones that the last key at the input adds.
    lift: i32,
    /// Which of the 64 steps the pattern is at, for the page.
    at: Option<u8>,
}

impl Steps {
    pub fn at(&self) -> Option<usize> {
        self.at.map(usize::from)
    }

    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let pattern = Pattern { ctx, grid: grid(ctx), lift: self.lift };
        if ctx.fresh {
            (self.note, self.sounding) = (pattern.look_back(), None);
            self.at = Stepper::before(ctx, &pattern.grid).map(|step| pattern.index(step.n) as u8);
        }
        if let Some(event) = ctx.notes.iter().rfind(|e| e.on) {
            self.lift = i32::from(event.key) - 60;
        }
        let pattern = Pattern { lift: self.lift, ..pattern };
        let mut from = 0;
        let Self { stepper, note, sounding, at, .. } = self;
        stepper.run(ctx, &pattern.grid, |start| {
            write(ctx, out, note.as_ref(), sounding, from..start.at);
            from = start.at;
            *at = Some(pattern.index(start.n) as u8);
            if let Some(played) = pattern.play(&start) {
                *note = Some(played);
            }
        });
        write(ctx, out, note.as_ref(), sounding, from..TICK);
        out.end_with_last();
    }

    /// A note goes on as it started, so it has to be heard from there if something moves the settings. They also decide
    /// which step was the last to play, hence some more.
    pub fn reach(&self, ctx: &Ctx<'_>) -> Reach {
        let more = ctx.song.frames((4.0 * grid(ctx).step).min(ctx.song.bar())) as i64;
        let Some(note) = self.note.filter(|_| ctx.moved) else { return Reach::NONE };
        Reach::both(ctx.frame - note.start + more)
    }
}

fn grid(ctx: &Ctx<'_>) -> Grid {
    let swing = f64::from(ctx.at(SWING)) / 100.0 + ctx.shared.swing - 0.5;
    Grid {
        song: ctx.song,
        step: ctx.song.length(ctx.at(STEP) as usize),
        phrase: ctx.phrase(RESET),
        swing: swing.clamp(0.5, 0.75),
    }
}

/// Fills some frames with the note that is playing.
fn write(
    ctx: &Ctx<'_>,
    out: &mut Out,
    note: Option<&Played>,
    sounding: &mut Option<(u8, u8)>,
    frames: std::ops::Range<usize>,
) {
    let (pitch, velocity) = note.map_or((0.0, 0.0), |n| (pitch(f32::from(n.key)), n.velocity));
    for i in frames {
        let now = note.filter(|_| ctx.playing || ctx.input(Input::Clock).is_some());
        let now = now.and_then(|n| n.sounds(ctx.frame + i as i64).map(|hit| (n.key, hit)));
        if now != *sounding {
            if let Some((key, _)) = *sounding {
                out.notes.push(Event { at: i as u8, on: false, key, velocity: 0.0, channel: 0 });
            }
            if let Some((key, _)) = now {
                out.notes.push(Event { at: i as u8, on: true, key, velocity, channel: 0 });
            }
            *sounding = now;
        }
        let gate = f32::from(u8::from(now.is_some()));
        let accent = if velocity >= ACCENT { gate } else { 0.0 };
        [out.lanes[0][i], out.lanes[1][i], out.lanes[2][i], out.lanes[3][i]] = [pitch, velocity, gate, accent];
    }
}

/// The steps, with the settings of this tick.
#[derive(Clone, Copy)]
struct Pattern<'a> {
    ctx: &'a Ctx<'a>,
    grid: Grid,
    lift: i32,
}

impl Pattern<'_> {
    /// Which of the 64 steps is played.
    fn index(&self, n: i64) -> usize {
        let ctx = self.ctx;
        let length = ctx.at(LENGTH) as i64;
        let i = match ctx.at(DIRECTION) as u8 {
            0 => n.rem_euclid(length),
            1 => length - 1 - n.rem_euclid(length),
            2 => {
                let i = n.rem_euclid((2 * length - 2).max(1));
                if i < length { i } else { 2 * length - 2 - i }
            }
            _ => (hash(&[ctx.shared.seed, ctx.slot as u64, ctx.at(SEED) as u64, n as u64]) % length as u64) as i64,
        };
        (i + ctx.at(ROTATE) as i64).rem_euclid(length) as usize
    }

    fn state(&self, n: i64) -> u8 {
        self.ctx.each(self.index(n), each::STATE) as u8
    }

    fn is_on(&self, n: i64) -> bool {
        self.state(n) == 1
    }

    /// The note that starts here, if there is one and chance agrees.
    fn play(&self, start: &Start) -> Option<Played> {
        let (ctx, frame) = (self.ctx, start.frame);
        let i = self.index(start.n);
        if !self.is_on(start.n) {
            return None;
        }
        let dice = [ctx.shared.seed, ctx.slot as u64, ctx.at(SEED) as u64, ctx.section(frame), start.n as u64, 1];
        if random(&dice) >= ctx.at(CHANCE) * ctx.each(i, each::CHANCE) {
            return None;
        }
        let degree = (ctx.each(i, each::NOTE) * ctx.at(RANGE)).round() as i32;
        let key = ctx.shared.scale.key(degree) + ctx.at(TRANSPOSE) as i32 + self.lift;
        let key = ctx.shared.scale.nearest(key).clamp(0, 127) as u8;
        let hits = ctx.each(i, each::RATCHET).max(ctx.at(RATCHET));
        let hit = start.frames / f64::from(hits);
        // There is always a gap before the next hit, so that an envelope starts again. Ties have none.
        let gate = |length: f64| (f64::from(ctx.at(GATE)) * length).min(length - (length / 4.0).min(16.0)).max(1.0);

        // Ties make the last hit longer.
        let (mut step, mut last, mut length) = (start.step, frame, start.frames);
        let clocked = ctx.input(Input::Clock).is_some();
        for n in start.n + 1..start.n + MOST as i64 {
            let next = self.grid.next(step);
            if self.state(n) != 2 || (!clocked && next.phrase != step.phrase) {
                break;
            }
            step = next;
            if clocked {
                last += length as i64;
            } else {
                last = self.grid.start(step);
                length = (self.grid.start(self.grid.next(step)) - last) as f64;
            }
        }
        let end = if last > frame {
            last + gate(length) as i64
        } else {
            frame + (f64::from(hits - 1.0) * hit + gate(hit)).ceil() as i64
        };
        let velocity = ctx.each(i, each::VELOCITY);
        Some(Played { key, velocity, start: frame, hit, hits: hits as u8, gate: gate(hit), end })
    }

    /// The last note that started before this tick.
    fn look_back(&self) -> Option<Played> {
        let (ctx, grid) = (self.ctx, &self.grid);
        let mut step = Stepper::before(ctx, grid)?;
        for _ in 0..FAR {
            if step < ctx.first_step() {
                return None;
            }
            if self.is_on(step.n)
                && let Some(played) = self.play(&Start::past(ctx, grid, step)?)
            {
                return Some(played);
            }
            step = grid.previous(step);
        }
        None
    }
}
