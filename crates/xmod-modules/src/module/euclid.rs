//! EUCLID: four rings, each with its hits as evenly spread as they can be.

use super::{
    Ctx, DIRECTIONS, EVERY_4_BARS, OUTPUTS, Out, Reach, Start, Stepper, phrase, place, seed, step,
    voices::{Voice, Voices, gate, look_back},
};
use crate::{
    param::{Param, Span, Table},
    time::division,
};

const HITS: usize = 0;
const ROTATE: usize = 4;
const STEP: usize = 8;
const DIRECTION: usize = 9;
const RESET: usize = 10;
const SEED: usize = 11;

pub(super) const TABLE: Table = Table {
    single: &[
        Param::new("k1", "HITS 1", Span::Whole(0, 32), 4.0),
        Param::new("k2", "HITS 2", Span::Whole(0, 32), 7.0),
        Param::new("k3", "HITS 3", Span::Whole(0, 32), 3.0),
        Param::new("k4", "HITS 4", Span::Whole(0, 32), 0.0),
        Param::new("k5", "ROTATE 1", Span::Whole(0, 31), 0.0),
        Param::new("k6", "ROTATE 2", Span::Whole(0, 31), 0.0),
        Param::new("k7", "ROTATE 3", Span::Whole(0, 31), 0.0),
        Param::new("k8", "ROTATE 4", Span::Whole(0, 31), 0.0),
        step(division("1/16")),
        Param::new("direction", "DIRECTION", Span::Choice(&DIRECTIONS), 0.0),
        phrase(EVERY_4_BARS),
        seed(),
    ],
    each: &[
        Param::new("l", "STEPS", Span::Whole(1, 32), 16.0),
        Param::new("n", "NOTE", Span::Key(0, 127), 36.0),
        Param::new("v", "VELOCITY", Span::Percent(100.0), 0.8),
    ],
    times: OUTPUTS,
    preset: &[("n2", 42.0), ("n3", 38.0), ("n4", 46.0)],
};

/// Whether step `i` of a ring is a hit.
pub(super) fn is_hit(i: i64, hits: i64, length: i64) -> bool {
    hits > 0 && (i * hits).rem_euclid(length) < hits
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Euclid {
    stepper: Stepper,
    voices: Voices<16>,
    /// From where to where each gate is high.
    gates: [(i64, i64); OUTPUTS],
}

impl Euclid {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        if ctx.fresh {
            *self = Self::default();
        }
        let grid = ctx.grid(STEP, RESET);
        let Self { stepper, voices, gates } = self;
        let mut play = |start: &Start| {
            for (ring, place) in gates.iter_mut().enumerate() {
                if let Some(voice) = hit(ctx, ring, start) {
                    *place = (voice.start, voice.end);
                    voices.add(voice);
                }
            }
        };
        if ctx.fresh {
            // No gate is longer than half a step.
            look_back(ctx, &grid, 1, |start| {
                play(start);
                true
            });
        }
        stepper.run(ctx, &grid, |start| play(&start));
        voices.run(ctx, out, ctx.moves());
        for (lane, (from, to)) in out.lanes.iter_mut().zip(gates) {
            for (frame, y) in (ctx.frame..).zip(lane) {
                *y = f32::from(u8::from(ctx.moves() && (*from..*to).contains(&frame)));
            }
        }
        out.end_with_last();
    }

    pub fn reach(&self, ctx: &Ctx<'_>) -> Reach {
        self.voices.reach(ctx, ctx.grid(STEP, RESET).step)
    }
}

fn hit(ctx: &Ctx<'_>, ring: usize, start: &Start) -> Option<Voice> {
    let length = ctx.each(ring, 0) as i64;
    let hits = (ctx.at(HITS + ring) as i64).min(length);
    let roll = || ctx.dice(SEED, start.frame).roll([start.n, ring as i64, 0]);
    let i = place(ctx.at(DIRECTION) as usize, start.n, length, roll);
    is_hit(i - ctx.at(ROTATE + ring) as i64, hits, length).then(|| {
        let end = start.frame + gate(0.5, start.frames);
        Voice::new(ctx.each(ring, 1) as u8, ctx.each(ring, 2), start.frame, end)
    })
}
