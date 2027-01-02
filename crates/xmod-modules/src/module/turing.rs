//! TURING: a loop of bits in which a few change each time round.

use super::{
    Ctx, EVERY_4_BARS, Out, Reach, Slide, Start, Stays, Stepper, phrase, seed, step,
    voices::{Voice, Voices, gate, look_back, pitch},
};
use crate::{
    chance::Dice,
    param::{Param, Span, Table},
    patch::Patch,
    time::division,
};

const LENGTH: usize = 0;
const CHANGE: usize = 1;
const RANGE: usize = 2;
const CENTRE: usize = 3;
const DENSITY: usize = 4;
const GATE: usize = 5;
const SLEW: usize = 6;
const ACCENT: usize = 7;
const STEP: usize = 8;
const VALUE: usize = 9;
const RESET: usize = 10;
const SEED: usize = 11;
const KEEP: usize = 12;

/// The longest tape.
const MOST: usize = 32;
/// Laps that are looked at for the last change of a bit.
const FAR: i64 = 256;

pub(super) const TABLE: Table = Table {
    single: &[
        Param::new("k1", "LENGTH", Span::Whole(2, MOST as i32), 16.0),
        Param::new("k2", "CHANGE", Span::Percent(100.0), 0.1),
        Param::new("k3", "RANGE", Span::Whole(0, 28), 9.0),
        Param::new("k4", "CENTRE", Span::Key(24, 96), 62.0),
        Param::new("k5", "DENSITY", Span::Percent(100.0), 0.7),
        Param::new("k6", "GATE", Span::Percent(100.0), 0.5),
        Param::new("k7", "SLEW", Span::Percent(100.0), 0.0),
        Param::new("k8", "ACCENT", Span::Percent(100.0), 0.3),
        step(division("1/16")),
        Param::new(
            "value",
            "VALUE",
            Span::Choice(&["2 BITS", "3 BITS", "4 BITS", "5 BITS", "6 BITS", "7 BITS", "8 BITS"]),
            6.0,
        ),
        phrase(EVERY_4_BARS + 1.0),
        seed(),
        Param::new("keep", "HOLD LAP", Span::Whole(0, 9999), 0.0),
    ],
    each: &[Param::new("b", "BIT", Span::Choice(&["AS IT IS", "TURNED"]), 0.0)],
    times: MOST,
    preset: &[],
};

/// The tape with the settings of a step.
struct Tape<'a> {
    values: &'a [f32],
    dice: Dice,
}

impl Tape<'_> {
    /// The lap that is played in this one, as HOLD may have stopped it.
    fn lap(&self, lap: i64) -> i64 {
        match TABLE.at(self.values, KEEP) as i64 {
            0 => lap,
            kept => kept - 1,
        }
    }

    /// The bit at a place, and the lap in which it changed last.
    fn bit(&self, lap: i64, place: i64) -> (bool, i64) {
        let (change, lap) = (TABLE.at(self.values, CHANGE), self.lap(lap));
        let first = (lap - FAR).max(0);
        let changed = (first + 1..=lap).rev().find(|lap| self.dice.roll([*lap, place, 0]) < change).unwrap_or(0);
        let turned = TABLE.each_at(self.values, place as usize, 0) > 0.5;
        ((self.dice.bits([changed, place, 1]) >> 20 & 1 == 1) != turned, changed)
    }

    /// The last `bits` bits until step `n`, as a number from 0 to 1, and the same read backwards.
    fn value(&self, n: i64) -> [f32; 2] {
        let length = TABLE.at(self.values, LENGTH) as i64;
        let count = TABLE.at(self.values, VALUE) as u32 + 2;
        let (mut there, mut back) = (0_u32, 0_u32);
        for k in 0..count {
            let n = n - i64::from(k);
            if self.bit(n.div_euclid(length), n.rem_euclid(length)).0 {
                there |= 1 << k;
                back |= 1 << (count - 1 - k);
            }
        }
        let most = ((1 << count) - 1) as f32;
        [there as f32 / most, back as f32 / most]
    }
}

/// The tape of a TURING in one of its laps, counted from the start of its phrase: each bit, and whether it is new in this
/// lap. `section` counts what NEW SEED EVERY does. Empty if the slot has another module.
#[must_use]
pub fn tape(patch: &Patch, slot: usize, section: u64, lap: i64) -> Vec<(bool, bool)> {
    let Some(module) = patch.slots.get(slot).and_then(Option::as_ref).filter(|m| m.kind == super::Kind::Turing) else {
        return Vec::new();
    };
    let tape = Tape { values: &module.values, dice: patch.dice(slot, SEED, section) };
    let length = TABLE.at(&module.values, LENGTH) as i64;
    let bit = |place| {
        let (bit, changed) = tape.bit(lap, place);
        (bit, changed > 0 && changed == tape.lap(lap))
    };
    (0..length).map(bit).collect()
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Turing {
    stepper: Stepper,
    voices: Voices<8>,
    pitch: Slide,
    bits: Stays<1>,
}

impl Turing {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        if ctx.fresh {
            *self = Self::default();
        }
        let grid = ctx.grid(STEP, RESET);
        let Self { stepper, voices, pitch: slide, bits } = self;
        let mut lanes = bits.lanes();
        let slew = |start: &Start| f64::from(ctx.at(SLEW)) * start.frames;
        let value = |start: &Start| Tape { values: ctx.heard, dice: ctx.dice(SEED, start.frame) }.value(start.n)[0];
        if ctx.fresh {
            let mut found = [None; 2];
            let (mut count, mut newest) = (0, true);
            look_back(ctx, &grid, FAR as usize, |start| {
                if std::mem::take(&mut newest) {
                    bits.set(&mut lanes, 0, [value(start)]);
                }
                if let Some(voice) = play(ctx, start) {
                    found[count] = Some((voice, slew(start)));
                    count += 1;
                }
                count == 2
            });
            *slide = Slide::default();
            for (voice, slew) in found.into_iter().rev().flatten() {
                slide.go(pitch(f32::from(voice.key)), voice.start, slew);
                voices.add(voice);
            }
        }
        stepper.run(ctx, &grid, |start| {
            bits.set(&mut lanes, start.at, [value(&start)]);
            if let Some(voice) = play(ctx, &start) {
                slide.go(pitch(f32::from(voice.key)), voice.start, slew(&start));
                voices.add(voice);
            }
        });
        voices.run(ctx, out, ctx.moves());
        out.lanes[0] = std::array::from_fn(|i| slide.at(ctx.frame + i as i64));
        [out.lanes[3]] = lanes;
        out.end_with_last();
    }

    pub fn reach(&self, ctx: &Ctx<'_>) -> Reach {
        self.voices.reach(ctx, ctx.grid(STEP, RESET).step)
    }
}

fn play(ctx: &Ctx<'_>, start: &Start) -> Option<Voice> {
    let dice = ctx.dice(SEED, start.frame);
    let place = start.n.rem_euclid(ctx.at(LENGTH) as i64);
    if dice.roll([place, 0, 2]) >= ctx.at(DENSITY) {
        return None;
    }
    let [value, backwards] = Tape { values: ctx.heard, dice }.value(start.n);
    let scale = ctx.shared.scale;
    let degree = scale.degree(ctx.at(CENTRE) as i32) + ((value - 0.5) * ctx.at(RANGE)).round() as i32;
    let velocity = if dice.roll([place, 1, 2]) < ctx.at(ACCENT) { 1.0 } else { 0.5 + 0.35 * backwards };
    let end = start.frame + gate(ctx.at(GATE), start.frames);
    Some(Voice::new(scale.key(degree).clamp(0, 127) as u8, velocity, start.frame, end))
}
