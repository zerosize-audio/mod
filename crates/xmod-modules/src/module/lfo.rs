//! LFO: four copies of a wave, from minutes long to audible.

use std::f64::consts::TAU;

use super::{Ctx, EVERY_4_BARS, Edge, Input, OUTPUTS, Out, Pulses, Reach, TICK, depth, offset, phrase};
use crate::{
    param::{Param, Span, Table},
    time::{Grid, division},
};

const RATE: usize = 0;
const SHAPE: usize = 1;
const SKEW: usize = 2;
const PHASE: usize = 3;
const SPREAD: usize = 4;
const SMOOTH: usize = 5;
const DEPTH: usize = 6;
const OFFSET: usize = 7;
const MODE: usize = 8;
const RANGE: usize = 9;
const START: usize = 10;
const RESET: usize = 11;

const FREE: Span = Span::Hertz(0.01, 5000.0);

pub(super) const TABLE: Table = Table::new(&[
    Param::new("k1", "RATE", Span::Division, division("1/2")),
    Param::new("k2", "SHAPE", Span::Percent(100.0), 0.0),
    Param::new("k3", "SKEW", Span::Bipolar, 0.0),
    Param::new("k4", "PHASE", Span::Turns(1.0), 0.0),
    Param::new("k5", "SPREAD", Span::Turns(0.5), 0.25),
    Param::new("k6", "SMOOTH", Span::Percent(100.0), 0.0),
    depth(),
    offset(),
    Param::new("mode", "MODE", Span::Choice(&["SYNC", "FREE"]), 0.0),
    Param::new("range", "RANGE", Span::Choice(&["± 1", "0 – 1"]), 0.0),
    Param::new("start", "START", Span::Choice(&["SONG", "NOTE"]), 0.0),
    phrase(EVERY_4_BARS),
]);

fn is_free(values: &[f32]) -> bool {
    values[MODE] >= 0.5
}

pub(super) fn span(index: usize, values: &[f32]) -> Option<Span> {
    (index == RATE && is_free(values)).then_some(FREE)
}

pub(super) fn is_bipolar(values: &[f32]) -> bool {
    values[RANGE] < 0.5
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Lfo {
    /// The frame at which the phase was last known, and the phase, in turns.
    anchor: (i64, f64),
    /// Turns in a frame.
    speed: f64,
    phrase: i64,
    /// A note or a reset has taken the phase away from the song.
    torn: bool,
    /// The phase at the end of the last tick. It stays there while the song stands.
    last: f64,
    pulses: Pulses,
    reset: Edge,
}

/// A wave that notes start: about a bar is enough to find the last one.
pub(super) fn reach(ctx: &Ctx<'_>) -> Reach {
    let started = (ctx.played && ctx.at(START) > 0.5) || ctx.input(Input::Reset).is_some();
    let reach = if started { Reach::both(ctx.song.frames(ctx.song.bar()) as i64) } else { Reach::NONE };
    Reach { cost: if is_free(ctx.heard) { 8 } else { 2 }, ..reach }
}

impl Lfo {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let free = is_free(ctx.heard);
        let length = (!free).then(|| ctx.song.length(ctx.at(RATE) as usize));
        let speed = length.map_or_else(
            || f64::from(FREE.at(ctx.heard[RATE])) / ctx.song.rate,
            |beats| ctx.song.frames(beats).recip(),
        );
        let by_note = ctx.at(START) > 0.5;
        let grid = Grid { song: ctx.song, step: 1.0, phrase: ctx.phrase(RESET).filter(|_| !by_note), swing: 0.5 };
        let end = ctx.frame + TICK as i64;
        let wave = Wave::new(ctx, speed);

        let before = self.turns(ctx.frame, &grid, length);
        if ctx.fresh && self.torn && by_note && !ctx.played {
            // A key has started it, and it goes on wherever the song is.
            self.anchor = (ctx.frame, self.last);
        } else if ctx.fresh {
            let phrase = grid.phrase(ctx.frame);
            let start = ctx.song.frame(grid.phrase_start(phrase));
            *self = Self { anchor: (start, 0.0), phrase, speed, last: self.last, ..Self::default() };
        } else if speed != self.speed {
            self.anchor = (ctx.frame, before);
            self.speed = speed;
        }
        let old = *self;
        self.listen(ctx);

        let clocked = ctx.input(Input::Clock);
        let moves = ctx.playing || free || by_note || clocked.is_some();
        if ctx.fresh {
            let turns = if moves { self.turns(ctx.frame, &grid, length) } else { self.last };
            out.ends = wave.outputs(turns);
        }
        if !moves {
            // Only the settings can move it.
            let ends = wave.outputs(self.last);
            (0..OUTPUTS).for_each(|i| out.line(i, ends[i]));
            return;
        }
        if let (Some(clock), Some(beats)) = (clocked, length) {
            // A pulse is a sixteenth. Between two of them, the wave goes on as fast as the last ones came.
            let pulse = ctx.song.frames(0.25);
            for x in clock {
                self.pulses.next(*x, pulse);
            }
            let ends = wave.outputs(self.pulses.position() * 0.25 / beats);
            (0..OUTPUTS).for_each(|i| out.line(i, ends[i]));
            return;
        }
        // With a new phrase, the phase starts again.
        let phrase = grid.phrase(end);
        if phrase != self.phrase && !by_note {
            self.phrase = phrase;
            self.torn = false;
            self.anchor = (ctx.song.frame(grid.phrase_start(phrase)), 0.0);
        }
        self.last = self.turns(end, &grid, length);
        if speed * TICK as f64 > 0.125 {
            for (i, frame) in (ctx.frame..end).enumerate() {
                let now = if frame < self.anchor.0 { &old } else { &*self };
                let values = wave.outputs(now.turns(frame, &grid, length));
                out.lanes.iter_mut().zip(values).for_each(|(lane, y)| lane[i] = y);
            }
            out.ends = wave.outputs(self.last);
        } else {
            let ends = wave.outputs(self.last);
            (0..OUTPUTS).for_each(|i| out.line(i, ends[i]));
        }
    }

    /// Notes and resets that start the wave again.
    fn listen(&mut self, ctx: &Ctx<'_>) {
        let mut restart = None;
        if let Some(lane) = ctx.input(Input::Reset) {
            for (i, x) in lane.iter().enumerate() {
                if self.reset.rises(*x) {
                    restart = Some(i);
                }
            }
        }
        if ctx.at(START) > 0.5 {
            restart = restart.max(ctx.notes.iter().filter(|e| e.on).map(|e| usize::from(e.at)).max());
        }
        if let Some(i) = restart {
            self.anchor = (ctx.frame + i as i64, 0.0);
            self.torn = true;
            self.pulses = Pulses::default();
        }
    }

    /// Synced waves lie on the beats, whatever happened to their rate. Free ones go on from where they were.
    fn turns(&self, frame: i64, grid: &Grid, length: Option<f64>) -> f64 {
        match length {
            Some(beats) if !self.torn => (grid.song.beat(frame) - grid.phrase_start(grid.phrase(frame))) / beats,
            _ => self.anchor.1 + (frame - self.anchor.0) as f64 * self.speed,
        }
    }
}

/// The shape of the wave, as it is in this tick.
struct Wave {
    /// Which two shapes, and how much of the second.
    shapes: (usize, f64),
    /// Where the first half ends.
    middle: f64,
    phase: f64,
    spread: f64,
    /// Half the width over which the wave is averaged.
    half: f64,
    depth: f64,
    offset: f64,
    bipolar: bool,
}

impl Wave {
    fn new(ctx: &Ctx<'_>, speed: f64) -> Self {
        let [shape, skew, phase, spread, smooth, depth, offset] =
            [SHAPE, SKEW, PHASE, SPREAD, SMOOTH, DEPTH, OFFSET].map(|i| f64::from(ctx.at(i)));
        let shape = shape * 4.0;
        let first = shape.floor().min(3.0);
        Self {
            shapes: (first as usize, shape - first),
            middle: (0.5 + 0.49 * skew).clamp(0.01, 0.99),
            phase,
            spread,
            // At least a sample wide, or the corners of fast waves would alias.
            half: (0.5 * smooth * smooth).max(0.5 * speed).clamp(1e-6, 0.5),
            depth,
            offset,
            bipolar: is_bipolar(ctx.heard),
        }
    }

    fn outputs(&self, turns: f64) -> [f32; OUTPUTS] {
        std::array::from_fn(|i| {
            let x = (turns + self.phase + i as f64 * self.spread).rem_euclid(1.0);
            let y = (self.area(x + self.half) - self.area(x - self.half)) / (2.0 * self.half);
            let y = if self.bipolar { y } else { f64::midpoint(y, 1.0) };
            let low = if self.bipolar { -1.0 } else { 0.0 };
            (self.offset + self.depth * y).clamp(low, 1.0) as f32
        })
    }

    /// The area under the wave from 0 to `x`, which lies between −0.5 and 1.5. An average between two places is the
    /// difference of two areas: smooth without remembering anything.
    fn area(&self, x: f64) -> f64 {
        let whole = x.floor();
        let (u, s) = (x - whole, self.middle);
        let half = self.shape(0.5);
        let all = 2.0 * half * (2.0 * s - 1.0);
        let part = if u < s {
            2.0 * s * self.shape(0.5 * u / s)
        } else {
            2.0 * s * half + 2.0 * (1.0 - s) * (self.shape(0.5 + 0.5 * (u - s) / (1.0 - s)) - half)
        };
        whole * all + part
    }

    /// The area under the shape from 0 to `u` of its cycle, without skew.
    fn shape(&self, u: f64) -> f64 {
        let area = |shape: usize| match shape {
            0 => (1.0 - (TAU * u).cos()) / TAU,
            1 if u < 0.25 => 2.0 * u * u,
            1 if u < 0.75 => 2.0 * u - 2.0 * u * u - 0.25,
            1 => 2.0 * (1.0 - u) * (1.0 - u),
            2 => u * u - u,
            3 => u.min(1.0 - u),
            _ => {
                let corners = [0.0, -0.25, -1.0 / 3.0, -0.25, 0.0];
                let i = ((u * 4.0) as usize).min(3);
                corners[i] + (corners[i + 1] - corners[i]) * (u * 4.0 - i as f64)
            }
        };
        let (first, more) = self.shapes;
        let a = area(first);
        if more == 0.0 { a } else { a + more * (area(first + 1) - a) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(shape: f64, skew: f64) -> Wave {
        let first = (shape * 4.0).floor().min(3.0);
        Wave {
            shapes: (first as usize, shape * 4.0 - first),
            middle: 0.5 + 0.49 * skew,
            phase: 0.0,
            spread: 0.0,
            half: 1e-6,
            depth: 1.0,
            offset: 0.0,
            bipolar: true,
        }
    }

    #[test]
    fn shapes_are_what_they_are_called() {
        let at = |shape: f64, turns: f64| f64::from(wave(shape, 0.0).outputs(turns)[0]);
        for i in 0..100 {
            let t = f64::from(i) / 100.0 + 0.003;
            let expected = [
                (TAU * t).sin(),
                1.0 - 4.0 * ((t + 0.25).rem_euclid(1.0) - 0.5).abs(),
                2.0 * t - 1.0,
                if t < 0.5 { 1.0 } else { -1.0 },
                -1.0 + (t * 4.0).floor() * 2.0 / 3.0,
            ];
            for (k, y) in expected.into_iter().enumerate() {
                assert!(
                    (at(k as f64 / 4.0, t) - y).abs() < 1e-4,
                    "shape {k} at {t}: {} not {y}",
                    at(k as f64 / 4.0, t)
                );
            }
        }
    }

    #[test]
    fn skew_moves_the_middle_and_smooth_rounds_the_corners() {
        let skewed = wave(0.0, -0.5);
        assert!(f64::from(skewed.outputs(0.255)[0]).abs() < 1e-4);
        assert!(skewed.outputs(0.1275)[0] > 0.999);
        let square = Wave { half: 0.1, ..wave(0.75, 0.0) };
        let values = [0.45, 0.5, 0.55].map(|t| square.outputs(t)[0]);
        assert!((values[0] - 0.5).abs() < 1e-5 && values[1].abs() < 1e-5 && (values[2] + 0.5).abs() < 1e-5);
    }
}
