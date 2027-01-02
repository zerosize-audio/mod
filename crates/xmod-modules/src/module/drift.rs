//! DRIFT: four values that wander, alone or together.

use super::{Ctx, EVERY_4_BARS, OUTPUTS, Out, phrase, seed, travel::Travel};
use crate::{
    chance::Dice,
    param::{Param, Span, Table},
    time::division,
};

const RATE: usize = 0;
const ROUGH: usize = 1;
const PULL: usize = 2;
const JUMPS: usize = 3;
const LIKENESS: usize = 4;
const SMOOTH: usize = 5;
const DEPTH: usize = 6;
const OFFSET: usize = 7;
const RANGE: usize = 8;
const RESET: usize = 9;
const SEED: usize = 10;

pub(super) const TABLE: Table = Table::new(&[
    Param::new("k1", "RATE", Span::Division, division("1/2")),
    Param::new("k2", "ROUGH", Span::Percent(100.0), 0.3),
    Param::new("k3", "PULL", Span::Percent(100.0), 0.5),
    Param::new("k4", "JUMPS", Span::Percent(100.0), 0.0),
    Param::new("k5", "LIKENESS", Span::Percent(100.0), 0.0),
    Param::new("k6", "SMOOTH", Span::Percent(100.0), 0.5),
    super::depth(),
    super::offset(),
    Param::new("range", "RANGE", Span::Choice(&["± 1", "0 – 1"]), 0.0),
    phrase(EVERY_4_BARS + 1.0),
    seed(),
]);

pub(super) fn is_bipolar(values: &[f32]) -> bool {
    values[RANGE] < 0.5
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Drift {
    travel: Travel,
}

impl Drift {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let way = self.travel.run(ctx, ctx.phrase(RESET), false);
        let length = ctx.song.length(ctx.at(RATE) as usize);
        let wander = Wander::new(ctx);
        if ctx.fresh {
            out.ends = wander.at(way.at[0] / length);
        }
        let ends = wander.at(way.to / length);
        (0..OUTPUTS).for_each(|i| out.line(i, ends[i]));
    }
}

/// Random points with lines between them, and smaller ones on top. The place alone decides, so that nothing has to be
/// computed again after a jump.
struct Wander {
    dice: Dice,
    rough: f32,
    gain: f32,
    jumps: f32,
    likeness: f32,
    smooth: f32,
    depth: f32,
    offset: f32,
    bipolar: bool,
}

impl Wander {
    fn new(ctx: &Ctx<'_>) -> Self {
        let pull = ctx.at(PULL);
        Self {
            dice: ctx.dice(SEED, ctx.frame),
            rough: ctx.at(ROUGH),
            gain: 1.8 - 1.6 * pull,
            jumps: ctx.at(JUMPS),
            likeness: ctx.at(LIKENESS),
            smooth: ctx.at(SMOOTH),
            depth: ctx.at(DEPTH),
            offset: ctx.at(OFFSET),
            bipolar: is_bipolar(ctx.heard),
        }
    }

    fn path(&self, path: i64, x: f64) -> f32 {
        let (mut sum, mut weight, mut all) = (0.0, 1.0, 0.0);
        for octave in 0..3 {
            let x = x * [1.0, 3.0, 8.0][octave];
            let (i, part) = (x.floor() as i64, (x - x.floor()) as f32);
            let knot = |i: i64| self.dice.both([path * 4 + octave as i64, i, 0]);
            let jumps = octave == 0 && self.jumps > 0.0 && self.dice.roll([path, i, 1]) < self.jumps;
            let round = part * part * (3.0 - 2.0 * part);
            let part = if jumps { 0.0 } else { part + (round - part) * self.smooth };
            let from = knot(i);
            sum += weight * if part > 0.0 { from + (knot(i + 1) - from) * part } else { from };
            all += weight;
            weight *= self.rough * 0.6;
            if weight <= 0.0 {
                break;
            }
        }
        sum / all
    }

    fn at(&self, x: f64) -> [f32; OUTPUTS] {
        let common = if self.likeness > 0.0 { self.path(OUTPUTS as i64, x) } else { 0.0 };
        std::array::from_fn(|i| {
            let own = if self.likeness < 1.0 { self.path(i as i64, x) } else { 0.0 };
            let y = (self.gain * (own + (common - own) * self.likeness)).clamp(-1.0, 1.0);
            if self.bipolar {
                (self.offset + self.depth * y).clamp(-1.0, 1.0)
            } else {
                (self.offset + self.depth * f32::midpoint(y, 1.0)).clamp(0.0, 1.0)
            }
        })
    }
}
