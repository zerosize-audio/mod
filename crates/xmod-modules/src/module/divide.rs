//! DIVIDE: four clocks that are slower or faster than the one that comes in.

use super::{Ctx, EVERY_4_BARS, Input, OUTPUTS, Out, TICK, phrase, step, travel::Travel};
use crate::{
    param::{Param, Span, Table},
    time::division,
};

const DIVIDE: usize = 0;
const SHIFT: usize = 4;
const STEP: usize = 8;
const RESET: usize = 9;

/// Steps of the clock in one step of the output.
const RATIOS: [(&str, f64); 23] = [
    ("x8", 1.0 / 8.0),
    ("x6", 1.0 / 6.0),
    ("x4", 1.0 / 4.0),
    ("x3", 1.0 / 3.0),
    ("x2", 1.0 / 2.0),
    ("/1", 1.0),
    ("/2", 2.0),
    ("/3", 3.0),
    ("/4", 4.0),
    ("/5", 5.0),
    ("/6", 6.0),
    ("/7", 7.0),
    ("/8", 8.0),
    ("/9", 9.0),
    ("/10", 10.0),
    ("/11", 11.0),
    ("/12", 12.0),
    ("/13", 13.0),
    ("/14", 14.0),
    ("/15", 15.0),
    ("/16", 16.0),
    ("/24", 24.0),
    ("/32", 32.0),
];
const NAMES: [&str; RATIOS.len()] = {
    let mut names = [""; RATIOS.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = RATIOS[i].0;
        i += 1;
    }
    names
};
const ONE: f32 = 5.0;

const JOINED: [&str; 13] =
    ["-", "AND 1", "AND 2", "AND 3", "AND 4", "OR 1", "OR 2", "OR 3", "OR 4", "XOR 1", "XOR 2", "XOR 3", "XOR 4"];

pub(super) const TABLE: Table = Table {
    single: &[
        Param::new("k1", "DIVIDE 1", Span::Choice(&NAMES), ONE + 1.0),
        Param::new("k2", "DIVIDE 2", Span::Choice(&NAMES), ONE + 2.0),
        Param::new("k3", "DIVIDE 3", Span::Choice(&NAMES), ONE + 4.0),
        Param::new("k4", "DIVIDE 4", Span::Choice(&NAMES), ONE - 1.0),
        Param::new("k5", "SHIFT 1", Span::Whole(0, 31), 0.0),
        Param::new("k6", "SHIFT 2", Span::Whole(0, 31), 0.0),
        Param::new("k7", "SHIFT 3", Span::Whole(0, 31), 0.0),
        Param::new("k8", "SHIFT 4", Span::Whole(0, 31), 0.0),
        step(division("1/16")),
        phrase(EVERY_4_BARS),
    ],
    each: &[
        Param::new("w", "WIDTH", Span::Percent(100.0), 0.5),
        Param::new("j", "JOINED WITH", Span::Choice(&JOINED), 0.0),
    ],
    times: OUTPUTS,
    preset: &[],
};

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Divide {
    travel: Travel,
}

impl Divide {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let way = self.travel.run(ctx, ctx.phrase(RESET), false);
        // Whatever it is, a clock that comes in counts as sixteenths.
        let clocked = ctx.input(Input::Clock).is_some();
        let step = if clocked { 0.25 } else { ctx.song.length(ctx.at(STEP) as usize) };
        let counts = ctx.moves() && !(clocked && way.to <= 0.0 && way.at[0] <= 0.0 && ctx.fresh);
        let lanes: [_; OUTPUTS] = std::array::from_fn(|i| {
            let ratio = RATIOS[ctx.at(DIVIDE + i) as usize].1;
            (ratio, f64::from(ctx.at(SHIFT + i)), f64::from(ctx.each(i, 0)), ctx.each(i, 1) as usize)
        });
        // Beats are rounded, and a gate must not come a frame late for it.
        let bit = ctx.song.frames(step).recip() * 1e-3;
        for i in 0..TICK {
            let clock = way.at[i] / step + bit;
            let high = lanes.map(|(ratio, shift, width, _)| {
                let part = (clock - shift) / ratio;
                // With all of its width it would never fall.
                part >= 0.0 && part.rem_euclid(1.0) < width.min(0.95)
            });
            for (output, (.., joined)) in lanes.iter().enumerate() {
                let own = high[output];
                let high = match joined.checked_sub(1) {
                    None => own,
                    Some(k) if k < 4 => own && high[k],
                    Some(k) if k < 8 => own || high[k - 4],
                    Some(k) => own != high[k - 8],
                };
                out.lanes[output][i] = f32::from(u8::from(high && counts));
            }
        }
        out.end_with_last();
    }
}
