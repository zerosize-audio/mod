//! CURVE: points and what lies between them.

use super::{Ctx, EVERY_4_BARS, LEVELS, Out, TICK, bend, phrase, pulse, quantize, travel::Travel};
use crate::{
    param::{Param, Span, Table},
    time::division,
};

const RATE: usize = 0;
const PHASE: usize = 1;
const WARP: usize = 2;
const SMOOTH: usize = 3;
const TENSION: usize = 4;
const STEPS: usize = 5;
const DEPTH: usize = 6;
const OFFSET: usize = 7;
const PLAY: usize = 8;
const LENGTH: usize = 9;
const RESET: usize = 11;

/// How many points a curve can have.
pub const POINTS: usize = 32;

const SPEEDS: [(&str, f64); 11] = [
    ("/8", 0.125),
    ("/4", 0.25),
    ("/3", 1.0 / 3.0),
    ("/2", 0.5),
    ("x1", 1.0),
    ("x1.5", 1.5),
    ("x2", 2.0),
    ("x3", 3.0),
    ("x4", 4.0),
    ("x6", 6.0),
    ("x8", 8.0),
];
const SPEED_NAMES: [&str; SPEEDS.len()] = {
    let mut names = [""; SPEEDS.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = SPEEDS[i].0;
        i += 1;
    }
    names
};

pub(super) const TABLE: Table = Table {
    single: &[
        Param::new("k1", "RATE", Span::Choice(&SPEED_NAMES), 4.0),
        Param::new("k2", "PHASE", Span::Turns(1.0), 0.0),
        Param::new("k3", "WARP", Span::Bipolar, 0.0),
        Param::new("k4", "SMOOTH", Span::Percent(100.0), 0.0),
        Param::new("k5", "TENSION", Span::Bipolar, 0.0),
        Param::new("k6", "STEPS", Span::Choice(&LEVELS), 0.0),
        super::depth(),
        super::offset(),
        Param::new("play", "PLAY", Span::Choice(&["LOOP", "THERE AND BACK", "ONCE", "NOTE"]), 0.0),
        Param::new("length", "LENGTH", Span::Division, division("1 BAR")),
        Param::new("grid", "GRID", Span::Division, division("1/8")),
        phrase(EVERY_4_BARS),
    ],
    each: &[
        Param::new("s", "POINT", Span::Choice(&["OFF", "ON"]), 0.0),
        Param::new("x", "TIME", Span::Percent(100.0), 0.0),
        Param::new("y", "LEVEL", Span::Percent(100.0), 0.0),
        Param::new("b", "BEND", Span::Bipolar, 0.0),
    ],
    times: POINTS,
    preset: &[("s1", 1.0), ("s2", 1.0), ("x2", 0.5), ("y2", 1.0), ("s3", 1.0), ("x3", 1.0)],
};

/// The curve with the settings of a tick.
struct Shape {
    points: [[f32; 3]; POINTS],
    len: usize,
    warp: f64,
    smooth: f64,
    tension: f32,
    steps: f32,
    depth: f32,
    offset: f32,
    loops: bool,
}

impl Shape {
    fn new(values: &[f32]) -> Self {
        let at = |i: usize| TABLE.at(values, i);
        let (mut points, mut len) = ([[0.0; 3]; POINTS], 0);
        for i in (0..POINTS).filter(|i| TABLE.each_at(values, *i, 0) > 0.5) {
            points[len] = [1, 2, 3].map(|j| TABLE.each_at(values, i, j));
            len += 1;
        }
        // Points at the same time stay in the order of their numbers, which makes a step.
        for i in 1..len {
            let mut j = i;
            while j > 0 && points[j - 1][0] > points[j][0] {
                points.swap(j - 1, j);
                j -= 1;
            }
        }
        Self {
            points,
            len,
            warp: at(WARP).into(),
            smooth: at(SMOOTH).into(),
            tension: at(TENSION),
            steps: at(STEPS),
            depth: at(DEPTH),
            offset: at(OFFSET),
            loops: at(PLAY) < 0.5,
        }
    }

    /// The level at a part of the curve, from 0 to 1.
    fn drawn(&self, part: f64) -> f32 {
        let x = bend(part, self.warp) as f32;
        let points = &self.points[..self.len];
        let after = points.partition_point(|p| p[0] <= x);
        match (after.checked_sub(1).map(|i| points[i]), points.get(after)) {
            (None, None) => 0.0,
            (None, Some(next)) => next[1],
            (Some(last), None) => last[1],
            (Some([x0, y0, b]), Some([x1, y1, _])) => {
                let curve = (b + self.tension).clamp(-1.0, 1.0);
                y0 + (y1 - y0) * bend(f64::from((x - x0) / (x1 - x0)), curve.into()) as f32
            }
        }
    }

    fn at(&self, part: f64) -> f32 {
        let y = if self.smooth > 0.0 {
            let sum: f32 = (-4..=4)
                .map(|k| {
                    let x = part + self.smooth * 0.03 * f64::from(k);
                    self.drawn(if self.loops { x.rem_euclid(1.0) } else { x.clamp(0.0, 1.0) })
                })
                .sum();
            sum / 9.0
        } else {
            self.drawn(part)
        };
        (self.offset + self.depth * quantize(y, 0.0, self.steps)).clamp(0.0, 1.0)
    }
}

/// The level of a CURVE at each of `parts`, which go from 0 to 1 over its length. `values` are those of its slot.
#[must_use]
pub fn curve(values: &[f32], parts: impl IntoIterator<Item = f64>) -> Vec<f32> {
    let shape = Shape::new(values);
    parts.into_iter().map(|part| shape.at(part)).collect()
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Curve {
    travel: Travel,
}

impl Curve {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let shape = Shape::new(ctx.heard);
        let play = ctx.at(PLAY) as usize;
        let way = self.travel.run(ctx, ctx.phrase(RESET), play == 3);
        let length = ctx.song.length(ctx.at(LENGTH) as usize) / SPEEDS[ctx.at(RATE) as usize].1;
        let phase = f64::from(ctx.at(PHASE));
        // Without a note, it rests at its end.
        let rests = play == 3 && way.torn.is_none();
        let turns = |beats: f64| if rests { f64::MAX } else { beats / length + phase };
        let part = |turns: f64| match play {
            0 => turns.rem_euclid(1.0),
            1 => 1.0 - (2.0 * turns.rem_euclid(1.0) - 1.0).abs(),
            _ => turns.clamp(0.0, 1.0),
        };
        if ctx.fresh {
            let y = shape.at(part(turns(way.at[0])));
            out.ends = [y, 1.0 - y, 0.0, 0.0];
        }
        let y = shape.at(part(turns(way.to)));
        out.line(0, y);
        out.line(1, 1.0 - y);

        let (frames, pulse) = (ctx.song.frames(length), pulse(&ctx.song) as f64);
        let moves = ctx.moves() || play == 3;
        for i in 0..TICK {
            // The smallest part of a frame, as beats are rounded.
            let turns = turns(way.at[i]) + 1e-3 / frames;
            let since = if play < 2 { turns.rem_euclid(1.0) } else { turns } * frames;
            out.lanes[2][i] = f32::from(u8::from(moves && since < pulse));
            let over = if play < 2 { since } else { since - frames };
            out.lanes[3][i] = f32::from(u8::from(moves && turns >= 1.0 && over < pulse));
        }
        (out.ends[2], out.ends[3]) = (out.lanes[2][TICK - 1], out.lanes[3][TICK - 1]);
    }
}
