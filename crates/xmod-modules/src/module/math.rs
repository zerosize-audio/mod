//! MATH: joins up to four values.

use super::{Ctx, Input, LEVELS, Lane, Out, Reach, TICK, quantize};
use crate::param::{Param, Span, Table};

const LEVEL: usize = 0;
const THRESHOLD: usize = 4;
const SLEW: usize = 5;
const STEPS: usize = 6;
const OFFSET: usize = 7;
const CHOICE: usize = 8;
const COMPARE: usize = 9;

const SOURCES: [Input; 4] = [Input::Sample, Input::Second, Input::Third, Input::Fourth];

pub(super) const TABLE: Table = Table::new(&[
    Param::new("k1", "LEVEL 1", Span::Percent(100.0), 1.0),
    Param::new("k2", "LEVEL 2", Span::Percent(100.0), 1.0),
    Param::new("k3", "LEVEL 3", Span::Percent(100.0), 1.0),
    Param::new("k4", "LEVEL 4", Span::Percent(100.0), 1.0),
    Param::new("k5", "THRESHOLD", Span::Bipolar, 0.0),
    Param::new("k6", "SLEW", Span::Seconds(2.0), 0.0),
    Param::new("k7", "STEPS", Span::Choice(&LEVELS), 0.0),
    super::offset(),
    Param::new("choice", "C IS", Span::Choice(&["HIGHEST", "LOWEST", "AVERAGE", "DISTANCE 1 2"]), 0.0),
    Param::new("compare", "D IS", Span::Choice(&["1 > 2", "1 > THRESHOLD", "SUM > THRESHOLD", "ALL > THRESHOLD"]), 0.0),
]);

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Math {
    /// The results, before and after SLEW.
    results: [f32; 4],
    slewed: [f32; 3],
}

/// What SLEW has not forgotten, and what HOLD may hold.
pub(super) fn reach(ctx: &Ctx<'_>) -> Reach {
    let holds = if ctx.input(Input::Clock).is_some() { ctx.song.frames(ctx.song.bar()) } else { 0.0 };
    Reach::both((holds + 8.0 * f64::from(ctx.at(SLEW)) * ctx.song.rate) as i64)
}

impl Math {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let sources: [Option<(&Lane, f32)>; 4] =
            std::array::from_fn(|i| ctx.input(SOURCES[i]).map(|lane| (lane, ctx.at(LEVEL + i))));
        let (threshold, offset, steps) = (ctx.at(THRESHOLD), ctx.at(OFFSET), ctx.at(STEPS));
        let (choice, compare) = (ctx.at(CHOICE) as usize, ctx.at(COMPARE) as usize);
        let slew = ctx.at(SLEW) * ctx.song.rate as f32;
        let part = if slew < 1.0 { 1.0 } else { 1.0 - (-slew.recip()).exp() };
        let hold = ctx.input(Input::Clock);
        for i in 0..TICK {
            let first = ctx.fresh && i == 0;
            if first || hold.is_none_or(|lane| lane[i] <= 0.5) {
                let x = sources.map(|source| source.map(|(lane, level)| level * lane[i]));
                let [one, two, ..] = x.map(|x| x.unwrap_or(0.0));
                let mut used = x.into_iter().flatten().peekable();
                let none = used.peek().is_none();
                let sum: f32 = used.clone().sum();
                let product = if none { 0.0 } else { used.clone().product() };
                let chosen = match choice {
                    _ if none => 0.0,
                    0 => used.clone().fold(f32::MIN, f32::max),
                    1 => used.clone().fold(f32::MAX, f32::min),
                    2 => sum / used.clone().count() as f32,
                    _ => (one - two).abs(),
                };
                let high = match compare {
                    0 => one > two,
                    1 => one > threshold,
                    2 => sum > threshold,
                    _ => !none && used.all(|x| x > threshold),
                };
                let value = |x: f32| quantize((x + offset).clamp(-1.0, 1.0), -1.0, steps);
                self.results = [value(sum), value(product), value(chosen), f32::from(u8::from(high))];
            }
            for (output, y) in self.slewed.iter_mut().enumerate() {
                *y = if first { self.results[output] } else { *y + part * (self.results[output] - *y) };
                out.lanes[output][i] = *y;
            }
            out.lanes[3][i] = self.results[3];
        }
        out.end_with_last();
    }
}
