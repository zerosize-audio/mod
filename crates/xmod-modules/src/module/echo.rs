//! ECHO: repeats notes and a value, each time quieter.

use super::{
    Ctx, Input, Memory, Out, TICK, seed,
    voices::{Voice, Voices},
};
use crate::{
    param::{Param, Span, Table},
    time::division,
};

const TIME: usize = 0;
const REPEATS: usize = 1;
const FADE: usize = 2;
const TRANSPOSE: usize = 3;
const CHANCE: usize = 4;
const SWING: usize = 5;
const SMOOTH: usize = 6;
const SPEED_UP: usize = 7;
const UNIT: usize = 8;
const PITCH: usize = 9;
const INPUT: usize = 10;
const SEED: usize = 11;

pub(super) const TABLE: Table = Table::new(&[
    Param::new("k1", "TIME", Span::Whole(1, 16), 3.0),
    Param::new("k2", "REPEATS", Span::Whole(0, 8), 4.0),
    Param::new("k3", "FADE", Span::Percent(100.0), 0.7),
    Param::new("k4", "TRANSPOSE", Span::Whole(-12, 12), 0.0),
    Param::new("k5", "CHANCE", Span::Percent(100.0), 1.0),
    Param::new("k6", "SWING", Span::Whole(50, 75), 50.0),
    Param::new("k7", "SMOOTH", Span::Seconds(1.0), 0.0),
    Param::new("k8", "SPEED UP", Span::Bipolar, 0.0),
    Param::new("unit", "UNIT", Span::Division, division("1/16")),
    Param::new("pitch", "PITCH", Span::Choice(&["IN SCALE", "SEMITONES"]), 0.0),
    Param::new("input", "INPUT", Span::Choice(&["STAYS", "LEFT OUT"]), 0.0),
    seed(),
]);

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Echo {
    voices: Voices<128>,
    /// How many ticks a point of the line stands for.
    hop: usize,
    ticks: usize,
    smoothed: [f32; 3],
}

/// When each repeat comes, in frames after the note.
fn delay(ctx: &Ctx<'_>, repeat: usize) -> f64 {
    let time = ctx.song.frames(ctx.song.length(ctx.at(UNIT) as usize)) * f64::from(ctx.at(TIME));
    let faster = (-f64::from(ctx.at(SPEED_UP))).exp2();
    let all: f64 = (0..repeat as i32).map(|k| time * faster.powi(k)).sum();
    // Every second one is late.
    let swing = f64::from(ctx.at(SWING)) / 100.0 - 0.5;
    if repeat % 2 == 1 { all + 2.0 * swing * time } else { all }
}

impl Echo {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out, memory: &mut Memory) {
        self.notes(ctx, out);
        self.value(ctx, out, memory);
    }

    fn notes(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        if ctx.fresh {
            self.voices = Voices::default();
        }
        let repeats = ctx.at(REPEATS) as usize;
        for event in ctx.notes.iter() {
            let frame = ctx.frame + i64::from(event.at);
            if !event.on {
                self.voices.release(event.key, frame);
                continue;
            }
            let dice = ctx.dice(SEED, frame);
            let first = usize::from(ctx.at(INPUT) > 0.5);
            for k in first..=repeats {
                if k > 0 && dice.roll([frame, event.key.into(), k as i64]) >= ctx.at(CHANCE) {
                    continue;
                }
                let up = ctx.at(TRANSPOSE) as i32 * k as i32;
                let (key, scale) = (i32::from(event.key), ctx.shared.scale);
                let key = if up == 0 {
                    key
                } else if ctx.at(PITCH) > 0.5 {
                    key + up
                } else {
                    scale.key(scale.degree(key) + up)
                };
                let velocity = event.velocity * ctx.at(FADE).powi(k as i32);
                if let Some(key) = u8::try_from(key).ok().filter(|k| *k < 128)
                    && velocity > 0.01
                {
                    let start = frame + delay(ctx, k) as i64;
                    self.voices.add(Voice::new(key, velocity, start, i64::MAX).of(event.key, frame));
                }
            }
        }
        self.voices.run(ctx, out, true);
    }

    fn value(&mut self, ctx: &Ctx<'_>, out: &mut Out, memory: &mut Memory) {
        // So coarse that three times the longest time fits in.
        let longest = 3.0 * 16.0 * 2.0 * ctx.song.frames(ctx.song.length(ctx.at(UNIT) as usize));
        let hop = (longest / (TICK * (Memory::SIZE - 2)) as f64).ceil().max(1.0) as usize;
        if ctx.fresh || hop != self.hop {
            (self.hop, self.ticks) = (hop, 0);
            memory.line.fill(0.0);
            memory.at = 0;
        }
        let now = ctx.input(Input::Sample).map_or(0.0, |lane| lane[TICK - 1]);
        if self.ticks.is_multiple_of(hop) {
            memory.line[memory.at] = now;
            memory.at = (memory.at + 1) % Memory::SIZE;
        }
        let written = self.ticks as f64 / hop as f64;
        self.ticks += 1;
        let heard = |repeat: usize| {
            let back = delay(ctx, repeat) / (TICK * hop) as f64;
            if back > written || repeat > ctx.at(REPEATS) as usize {
                return 0.0;
            }
            // The newest point is as old as the ticks since it was written.
            let back = (back - written.fract()).max(0.0);
            let (whole, part) = (back as usize, back.fract() as f32);
            let point = |back: usize| memory.line[(memory.at + 2 * Memory::SIZE - 1 - back) % Memory::SIZE];
            let (a, b) = (point(whole.min(Memory::SIZE - 2)), point((whole + 1).min(Memory::SIZE - 1)));
            (a + (b - a) * part) * ctx.at(FADE).powi(repeat as i32)
        };
        let smooth = ctx.at(SMOOTH) * ctx.song.rate as f32;
        let part = if smooth < 1.0 || ctx.fresh { 1.0 } else { 1.0 - (-(TICK as f32) / smooth).exp() };
        for (i, y) in self.smoothed.iter_mut().enumerate() {
            *y += part * (heard(i + 1) - *y);
        }
        let dry = if ctx.at(INPUT) > 0.5 { 0.0 } else { now };
        let all = dry + self.smoothed.iter().sum::<f32>();
        for (i, y) in self.smoothed.into_iter().chain([all]).enumerate() {
            out.line(i, y.clamp(-1.0, 1.0));
        }
    }
}
