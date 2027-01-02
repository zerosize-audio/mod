//! MELODY: makes up phrases that return and change little by little.

use super::{
    Ctx, EVERY_4_BARS, Out, PHRASES, Reach, Start, Stepper, Trigger, phrase, seed, step,
    voices::{Voice, Voices, gate, look_back},
};
use crate::{
    chance::Dice,
    param::{Param, Span, Table},
    patch::Patch,
    scale::Scale,
    time::{Grid, division},
};

const DENSITY: usize = 0;
const RANGE: usize = 1;
const CENTRE: usize = 2;
const LEAPS: usize = 3;
const REPEATS: usize = 4;
const RESTS: usize = 5;
const EVOLVE: usize = 6;
const ACCENT: usize = 7;
const STEP: usize = 8;
const LENGTH: usize = 9;
const RESET: usize = 10;
const SEED: usize = 11;
const KEEP: usize = 12;
const PREFERS: usize = 13;

/// The lengths of notes that it can prefer, in steps.
pub const LENGTHS: [u16; 6] = [1, 2, 3, 4, 8, 16];
/// Notes in a phrase.
const MOST: usize = 128;
/// Which phrase each of four is a version of: A A' B A".
const FORM: [i64; 4] = [0, 0, 2, 0];
/// Phrases that are looked at for the last change of a note.
const FAR: i64 = 64;

pub(super) const TABLE: Table = Table {
    single: &[
        Param::new("k1", "DENSITY", Span::Percent(100.0), 0.55),
        Param::new("k2", "RANGE", Span::Whole(1, 24), 10.0),
        Param::new("k3", "CENTRE", Span::Key(24, 96), 69.0),
        Param::new("k4", "LEAPS", Span::Percent(100.0), 0.2),
        Param::new("k5", "REPEATS", Span::Percent(100.0), 0.2),
        Param::new("k6", "RESTS", Span::Percent(100.0), 0.15),
        Param::new("k7", "EVOLVE", Span::Percent(100.0), 0.25),
        Param::new("k8", "ACCENT", Span::Percent(100.0), 0.3),
        step(division("1/16")),
        Param::new("length", "PHRASE", Span::Choice(&["1 BAR", "2 BARS", "4 BARS"]), 0.0),
        phrase(EVERY_4_BARS + 1.0),
        seed(),
        Param::new("keep", "KEPT PHRASE", Span::Whole(0, 9999), 0.0),
        Param::new("l1", "1 STEP", Span::Percent(100.0), 0.4),
        Param::new("l2", "2 STEPS", Span::Percent(100.0), 0.9),
        Param::new("l3", "3 STEPS", Span::Percent(100.0), 0.5),
        Param::new("l4", "4 STEPS", Span::Percent(100.0), 0.25),
        Param::new("l5", "8 STEPS", Span::Percent(100.0), 0.0),
        Param::new("l6", "16 STEPS", Span::Percent(100.0), 0.0),
    ],
    each: &[Param::new("p", "PREFERS", Span::Percent(100.0), 0.5)],
    times: 12,
    preset: &[("p1", 1.0), ("p2", 0.3), ("p3", 0.7), ("p4", 0.4), ("p5", 0.9), ("p6", 0.3), ("p7", 0.6)],
};
const _: () = assert!(PHRASES.len() == 6);

/// A note in a phrase.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub(crate) struct Tone {
    /// The step on which it starts, and how many it lasts.
    at: u16,
    steps: u16,
    degree: i32,
    velocity: f32,
    /// EVOLVE has changed it in this very phrase.
    new: bool,
}

/// One phrase, for the page.
#[derive(Clone, PartialEq, Debug)]
pub struct Phrase {
    /// Which one of the form it is a version of: 0 for A, 2 for B.
    pub form: i64,
    /// Steps in it.
    pub steps: u16,
    /// For each note: the step on which it starts, how many steps it lasts, its key, and whether it is new this time.
    pub notes: Vec<(u16, u16, u8, bool)>,
}

/// What is needed to make up phrases.
struct Maker<'a> {
    values: &'a [f32],
    dice: Dice,
    scale: Scale,
    /// Steps in a phrase.
    steps: u16,
}

/// Picks one of some weights.
fn pick(weights: impl Iterator<Item = f32> + Clone, roll: f32) -> Option<usize> {
    let all: f32 = weights.clone().sum();
    let mut left = roll * all;
    let mut last = None;
    for (i, weight) in weights.enumerate().filter(|(_, w)| *w > 0.0) {
        last = Some(i);
        left -= weight;
        if left < 0.0 {
            break;
        }
    }
    last
}

impl Maker<'_> {
    fn at(&self, index: usize) -> f32 {
        TABLE.at(self.values, index)
    }

    /// A degree that suits the one before it.
    fn degree(&self, before: i32, roll: f32) -> i32 {
        let (centre, range) = (self.scale.degree(self.at(CENTRE) as i32), self.at(RANGE) as i32);
        let low = centre - range / 2;
        let leaps = self.at(LEAPS);
        let weight = |i: i32| {
            let degree = low + i;
            let prefers = TABLE.each_at(self.values, degree.rem_euclid(self.scale.len() as i32) as usize, 0);
            let far = (degree - before).abs();
            // A note is seldom the same as the last; that is what REPEATS is for.
            let near = match far {
                0 => 0.03,
                1 => 1.0,
                2 => 0.5 + 0.3 * leaps,
                _ => leaps * 1.5 / (far as f32).sqrt(),
            };
            (prefers * prefers + 1e-3) * (near + 1e-4)
        };
        pick((0..=range).map(weight), roll).map_or(centre, |i| low + i as i32)
    }

    /// Calls `take` with the notes of a phrase, in their order, until it returns `false`.
    fn phrase(&self, number: i64, mut take: impl FnMut(Tone) -> bool) {
        let number = match self.at(KEEP) as i64 {
            0 => number,
            kept => kept - 1,
        };
        let form = FORM[number.rem_euclid(4) as usize];
        let roll = |note: i64, which: i64| self.dice.roll([form, note, which]);
        let longer = 2.0 * (1.0 - self.at(DENSITY));
        let evolve = self.at(EVOLVE);
        let mut before = self.scale.degree(self.at(CENTRE) as i32);
        let mut at = 0;
        for note in 0..MOST as i64 {
            let weights = (0..LENGTHS.len()).map(|i| self.at(PREFERS + i) * longer.powi(i as i32));
            let steps = pick(weights, roll(note, 0)).map_or(1, |i| LENGTHS[i]).min(self.steps - at);
            let repeats = note > 0 && roll(note, 1) < self.at(REPEATS);
            if !repeats {
                before = self.degree(before, roll(note, 2));
            }
            let mut tone = Tone { at, steps, degree: before, velocity: 0.0, new: false };
            // The last version of this phrase in which the note was changed.
            let versions = (number - FAR).max(0)..=number;
            let changed = versions.rev().filter(|n| *n > form && FORM[n.rem_euclid(4) as usize] == form);
            let changed =
                (evolve > 0.0).then(|| changed.into_iter().find(|n| self.dice.roll([*n, note, 10]) < evolve)).flatten();
            if let Some(version) = changed {
                tone.degree = self.degree(before, self.dice.roll([version, note, 11]));
                tone.new = version == number;
            }
            tone.velocity = if roll(note, 3) < self.at(ACCENT) { 1.0 } else { 0.6 + 0.2 * roll(note, 4) };
            let rests = roll(note, 5) < self.at(RESTS);
            if !rests && !take(tone) {
                return;
            }
            at += steps;
            if at >= self.steps {
                return;
            }
        }
    }
}

fn steps_in(grid: &Grid, values: &[f32]) -> u16 {
    let bars = f64::from(1 << TABLE.at(values, LENGTH) as u32);
    (bars * grid.song.bar() / grid.step).round().clamp(1.0, 4096.0) as u16
}

/// Phrases of a MELODY from the start of its RESET on. `bar` is the length of a bar in quarter notes, and `section` counts
/// what NEW SEED EVERY does. Empty if the slot has another module.
#[must_use]
pub fn phrases(patch: &Patch, slot: usize, bar: f64, section: u64, numbers: std::ops::Range<i64>) -> Vec<Phrase> {
    let Some(module) = patch.slots.get(slot).and_then(Option::as_ref).filter(|m| m.kind == super::Kind::Melody) else {
        return Vec::new();
    };
    let song = crate::time::Song::new(1000.0, 120.0, bar);
    let grid = Grid { song, step: song.length(TABLE.at(&module.values, STEP) as usize), phrase: None, swing: 0.5 };
    let steps = steps_in(&grid, &module.values);
    let maker = Maker { values: &module.values, dice: patch.dice(slot, SEED, section), scale: patch.scale(), steps };
    numbers
        .map(|number| {
            let mut notes = Vec::new();
            maker.phrase(number, |tone| {
                notes.push((tone.at, tone.steps, maker.scale.key(tone.degree).clamp(0, 127) as u8, tone.new));
                true
            });
            Phrase { form: FORM[number.rem_euclid(4) as usize], steps, notes }
        })
        .collect()
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Melody {
    stepper: Stepper,
    voices: Voices<32>,
    begins: Trigger,
}

impl Melody {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        if ctx.fresh {
            *self = Self::default();
        }
        let grid = ctx.grid(STEP, RESET);
        let steps = steps_in(&grid, ctx.heard);
        let Self { stepper, voices, begins } = self;
        let mut play = |start: &Start| {
            let (number, at) = (start.n.div_euclid(steps.into()), start.n.rem_euclid(steps.into()) as u16);
            if at == 0 {
                begins.start(start.frame);
            }
            let maker = Maker { values: ctx.heard, dice: ctx.dice(SEED, start.frame), scale: ctx.shared.scale, steps };
            let mut found = None;
            maker.phrase(number, |tone| {
                if tone.at == at {
                    found = Some(tone);
                }
                tone.at < at
            });
            let Some(tone) = found else { return false };
            let length = frames(ctx, &grid, start, tone.steps);
            let key = maker.scale.key(tone.degree).clamp(0, 127) as u8;
            voices.add(Voice::new(key, tone.velocity, start.frame, start.frame + gate(0.92, length)));
            true
        };
        if ctx.fresh {
            // A new seed can begin within a phrase, and then a long note from before still sounds.
            let (mut found, mut steps) = (false, 0);
            look_back(ctx, &grid, 128, |start| {
                found |= play(start);
                steps += 1;
                found && steps >= LENGTHS[LENGTHS.len() - 1]
            });
        }
        stepper.run(ctx, &grid, |start| {
            play(&start);
        });
        voices.run(ctx, out, ctx.moves());
        out.lanes[3] = begins.lane(ctx);
        out.end_with_last();
    }

    pub fn reach(&self, ctx: &Ctx<'_>) -> Reach {
        self.voices.reach(ctx, ctx.grid(STEP, RESET).step)
    }
}

/// How many frames some steps take, from the one that starts here. They end with the phrase of the song.
pub(super) fn frames(ctx: &Ctx<'_>, grid: &Grid, start: &Start, steps: u16) -> f64 {
    if ctx.input(super::Input::Clock).is_some() {
        return start.frames * f64::from(steps);
    }
    let mut step = start.step;
    for _ in 0..steps {
        let next = grid.next(step);
        let is_new = next.phrase != step.phrase;
        step = next;
        if is_new {
            break;
        }
    }
    (grid.start(step) - grid.start(start.step)) as f64
}
