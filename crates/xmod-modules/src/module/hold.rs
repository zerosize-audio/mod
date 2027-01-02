//! S+H: four random values that are held until the next step.

use super::{Ctx, EVERY_4_BARS, Input, OUTPUTS, Out, Ramp, Reach, Start, Stepper, TICK, depth, offset, phrase};
use crate::{
    chance::random,
    param::{Param, Span, Table},
    time::{Grid, Step, division},
};

const RATE: usize = 0;
const CHANCE: usize = 1;
const SPREAD: usize = 2;
const BIAS: usize = 3;
const SLEW: usize = 4;
const STEPS: usize = 5;
const DEPTH: usize = 6;
const OFFSET: usize = 7;
const RESET: usize = 8;
const SEED: usize = 9;

pub(super) const TABLE: Table = Table::new(&[
    Param::new("k1", "RATE", Span::Division, division("1/8")),
    Param::new("k2", "CHANCE", Span::Percent(100.0), 1.0),
    Param::new("k3", "SPREAD", Span::Percent(100.0), 1.0),
    Param::new("k4", "BIAS", Span::Bipolar, 0.0),
    Param::new("k5", "SLEW", Span::Percent(100.0), 0.0),
    Param::new("k6", "STEPS", Span::Whole(1, 32), 1.0),
    depth(),
    offset(),
    phrase(EVERY_4_BARS),
    Param::new("seed", "SEED", Span::Whole(0, 9999), 0.0),
]);

pub(super) const fn is_latched(index: usize) -> bool {
    !matches!(index, DEPTH | OFFSET)
}

/// How far back to look for the last value that chance let through.
const FAR: usize = 4096;

/// One output: on its way from the old value to the new one.
#[derive(Clone, Copy, Default, Debug)]
struct Held {
    from: f32,
    to: f32,
    start: i64,
    slew: f64,
}

impl Held {
    fn at(&self, frame: i64) -> f32 {
        let part = (frame - self.start) as f64 / self.slew;
        if part < 1.0 { self.from + (self.to - self.from) * part.max(0.0) as f32 } else { self.to }
    }

    fn go(&mut self, to: f32, start: i64, slew: f64) {
        *self = Self { from: self.at(start), to, start, slew };
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Hold {
    stepper: Stepper,
    held: [Held; OUTPUTS],
    depth: Ramp,
    offset: Ramp,
}

impl Hold {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let grid = Grid {
            song: ctx.song,
            step: ctx.song.length(ctx.at(RATE) as usize),
            phrase: ctx.phrase(RESET),
            swing: 0.5,
        };
        if ctx.fresh {
            self.look_back(ctx, &grid);
        }
        let Self { stepper, held, .. } = self;
        stepper.run(ctx, &grid, |start| {
            let sampled = ctx.input(Input::Sample).map(|lane| lane[start.at]);
            for (output, held) in held.iter_mut().enumerate() {
                if accepts(ctx, output, &start) {
                    held.go(value(ctx, output, &start, sampled), start.frame, f64::from(ctx.at(SLEW)) * start.frames);
                }
            }
        });
        let [d0, d1] = self.depth.next(ctx.fresh, ctx.at(DEPTH));
        let [o0, o1] = self.offset.next(ctx.fresh, ctx.at(OFFSET));
        for (lane, held) in out.lanes.iter_mut().zip(&self.held) {
            for (i, y) in lane.iter_mut().enumerate() {
                let part = (i + 1) as f32 / TICK as f32;
                let (depth, offset) = (d0 + (d1 - d0) * part, o0 + (o1 - o0) * part);
                *y = (offset + depth * held.at(ctx.frame + i as i64)).clamp(-1.0, 1.0);
            }
        }
        out.end_with_last();
    }

    /// Finds out what is held now, as if the song had played until here.
    fn look_back(&mut self, ctx: &Ctx<'_>, grid: &Grid) {
        self.held = Default::default();
        let sampled = ctx.input(Input::Sample).map(|lane| lane[0]);
        let Some(now) = Stepper::before(ctx, grid) else { return };
        for (output, held) in self.held.iter_mut().enumerate() {
            let mut go = |start: &Start| {
                held.go(value(ctx, output, start, sampled), start.frame, f64::from(ctx.at(SLEW)) * start.frames);
            };
            let Some(last) = last_accepted(ctx, grid, output, now) else { continue };
            // The value before it matters only on the way from there. That one had arrived by then, as no way is longer than
            // a step.
            if ctx.frame < last.frame + (f64::from(ctx.at(SLEW)) * last.frames).ceil() as i64
                && let Some(before) = last_accepted(ctx, grid, output, grid.previous(last.step))
            {
                go(&before);
            }
            go(&last);
        }
    }

    pub fn reach(&self, ctx: &Ctx<'_>) -> Reach {
        if !ctx.moved && ctx.input(Input::Sample).is_none() {
            return Reach::NONE;
        }
        let step = ctx.song.frames(ctx.song.length(ctx.at(RATE) as usize)) as i64;
        let since = self.held.iter().map(|h| ctx.frame - h.start).max().unwrap_or(0);
        Reach { now: since + TICK as i64, always: since.max(step) + TICK as i64, cost: 1 }
    }
}

/// The last step until `step` at which there was a new value.
fn last_accepted(ctx: &Ctx<'_>, grid: &Grid, output: usize, mut step: Step) -> Option<Start> {
    for _ in 0..FAR {
        if step < ctx.first_step() {
            return None;
        }
        // Where the step starts matters only for the section. Finding out takes longer than asking.
        let frame = if ctx.shared.section.is_some() { grid.start(step) } else { 0 };
        if accepts(ctx, output, &Start { frame, step, n: step.n, ..Start::default() }) {
            return Start::past(ctx, grid, step);
        }
        step = grid.previous(step);
    }
    None
}

fn dice(ctx: &Ctx<'_>, output: usize, start: &Start, which: u64) -> f32 {
    let section = ctx.section(start.frame);
    let seed = ctx.at(SEED) as u64;
    random(&[ctx.shared.seed, ctx.slot as u64, seed, section, start.n as u64, output as u64, which])
}

/// The first value of a phrase is always new, or a chance of 0 would have nothing to hold.
fn accepts(ctx: &Ctx<'_>, output: usize, start: &Start) -> bool {
    start.n == 0 || dice(ctx, output, start, 0) < ctx.at(CHANCE)
}

fn value(ctx: &Ctx<'_>, output: usize, start: &Start, sampled: Option<f32>) -> f32 {
    let x = sampled.unwrap_or_else(|| 2.0 * dice(ctx, output, start, 1) - 1.0);
    let x = (ctx.at(BIAS) + ctx.at(SPREAD) * x).clamp(-1.0, 1.0);
    let steps = ctx.at(STEPS);
    if steps < 2.0 {
        return x;
    }
    2.0 * (f32::midpoint(x, 1.0) * (steps - 1.0)).round() / (steps - 1.0) - 1.0
}
