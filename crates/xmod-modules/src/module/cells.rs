//! CELLS: a row of cells that grows into the next one by a simple rule. A row is a step, and a cell a note.

use super::{
    Ctx, EVERY_4_BARS, Out, Reach, Start, Stays, Stepper, phrase, seed, step,
    voices::{Voice, Voices, gate, look_back},
};
use crate::{
    chance::Dice,
    param::{Param, Span, Table},
    patch::Patch,
    time::division,
};

const RULE: usize = 0;
const WIDTH: usize = 1;
const FILL: usize = 2;
const MUTATE: usize = 3;
const VOICES: usize = 4;
const RANGE: usize = 5;
const GATE: usize = 6;
const ACCENT: usize = 7;
const STEP: usize = 8;
const RESET: usize = 9;
const SEED: usize = 10;

const MOST: usize = 32;
/// Without a phrase, the first row comes again after that many.
const ROWS: i64 = 1024;

pub(super) const TABLE: Table = Table {
    single: &[
        Param::new("k1", "RULE", Span::Whole(0, 255), 30.0),
        Param::new("k2", "WIDTH", Span::Whole(4, MOST as i32), 16.0),
        Param::new("k3", "FILL", Span::Percent(100.0), 0.3),
        Param::new("k4", "MUTATE", Span::Percent(100.0), 0.0),
        Param::new("k5", "VOICES", Span::Whole(1, 8), 3.0),
        Param::new("k6", "RANGE", Span::Whole(1, 28), 16.0),
        Param::new("k7", "GATE", Span::Percent(100.0), 0.8),
        Param::new("k8", "ACCENT", Span::Percent(100.0), 0.3),
        step(division("1/8")),
        phrase(EVERY_4_BARS - 1.0),
        seed(),
    ],
    each: &[Param::new("c", "CELL", Span::Choice(&["BY SEED", "OFF", "ON"]), 0.0)],
    times: MOST,
    preset: &[],
};

/// The rules of a tick.
struct Field<'a> {
    values: &'a [f32],
    dice: Dice,
    width: u32,
}

impl<'a> Field<'a> {
    fn new(values: &'a [f32], dice: Dice) -> Self {
        Self { values, dice, width: TABLE.at(values, WIDTH) as u32 }
    }

    const fn mask(&self) -> u32 {
        u32::MAX >> (32 - self.width)
    }

    /// Bits that are each set with this chance.
    fn some(&self, chance: f32, row: i64, which: i64) -> u32 {
        let most = (chance * 256.0) as u64;
        let bit = |i: u32| self.dice.bits([row, i64::from(i / 8), which]) >> (8 * (i % 8)) & 255;
        (0..self.width).filter(|i| bit(*i) < most).fold(0, |bits, i| bits | 1 << i)
    }

    fn first(&self) -> u32 {
        let by_seed = self.some(TABLE.at(self.values, FILL), 0, 0);
        (0..self.width).fold(0, |row, i| {
            let alive = match TABLE.each_at(self.values, i as usize, 0) as u8 {
                0 => by_seed >> i & 1,
                1 => 0,
                _ => 1,
            };
            row | alive << i
        })
    }

    fn next(&self, row: u32, n: i64) -> u32 {
        let (width, mask) = (self.width, self.mask());
        let left = (row << 1 | row >> (width - 1)) & mask;
        let right = (row >> 1 | row << (width - 1)) & mask;
        let rule = TABLE.at(self.values, RULE) as u32;
        let grown = (0..8_u32).filter(|p| rule >> p & 1 == 1).fold(0, |new, p| {
            let like = |bits: u32, wanted: u32| if p & wanted != 0 { bits } else { !bits };
            new | like(left, 4) & like(row, 2) & like(right, 1)
        });
        let mutate = TABLE.at(self.values, MUTATE);
        let turned = if mutate > 0.0 { self.some(mutate * mutate, n, 1) } else { 0 };
        (grown ^ turned) & mask
    }

    /// The row of a step and the one before it. All are computed from the first, so that nothing has to be remembered.
    fn rows(&self, n: i64) -> [u32; 2] {
        let mut rows = [0, self.first()];
        for i in 1..=n.rem_euclid(ROWS) {
            rows = [rows[1], self.next(rows[1], i)];
        }
        rows
    }
}

/// The first `count` rows of a CELLS after the start of its phrase, each as bits with the lowest note first. `section`
/// counts what NEW SEED EVERY does. Empty if the slot has another module.
#[must_use]
pub fn rows(patch: &Patch, slot: usize, section: u64, count: usize) -> Vec<u32> {
    let Some(module) = patch.slots.get(slot).and_then(Option::as_ref).filter(|m| m.kind == super::Kind::Cells) else {
        return Vec::new();
    };
    let field = Field::new(&module.values, patch.dice(slot, SEED, section));
    let first = field.first();
    std::iter::successors(Some((1, first)), |(n, row)| Some((n + 1, field.next(*row, *n))))
        .map(|(_, row)| row)
        .take(count)
        .collect()
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Cells {
    stepper: Stepper,
    voices: Voices<24>,
    /// The share that is alive, the share that is new, and the cell in the middle.
    shares: Stays<3>,
}

impl Cells {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        if ctx.fresh {
            *self = Self::default();
        }
        let grid = ctx.grid(STEP, RESET);
        let Self { stepper, voices, shares } = self;
        let mut lanes = shares.lanes();
        let mut play = |start: &Start| {
            let field = Field::new(ctx.heard, ctx.dice(SEED, start.frame));
            let [old, row] = field.rows(start.n);
            let share = |row: u32| row.count_ones() as f32 / field.width as f32;
            let middle = row >> (field.width / 2) & 1;
            shares.set(&mut lanes, start.at, [share(row), share(row & !old), middle as f32]);

            let end = start.frame + gate(ctx.at(GATE), start.frames);
            let alive = (0..field.width).filter(|i| row >> i & 1 == 1).take(ctx.at(VOICES) as usize);
            for i in alive {
                let scale = ctx.shared.scale;
                let degree = scale.len() as i32 + (i as f32 * ctx.at(RANGE) / field.width as f32) as i32;
                let accent = field.dice.roll([start.n, i64::from(i), 2]) < ctx.at(ACCENT);
                let velocity = if accent { 1.0 } else { 0.7 };
                voices.add(Voice::new(scale.key(degree).clamp(0, 127) as u8, velocity, start.frame, end));
            }
        };
        if ctx.fresh {
            look_back(ctx, &grid, 1, |start| {
                play(start);
                true
            });
        }
        stepper.run(ctx, &grid, |start| play(&start));
        voices.run(ctx, out, ctx.moves());
        [out.lanes[0], out.lanes[1], out.lanes[3]] = lanes;
        out.end_with_last();
    }

    pub fn reach(&self, ctx: &Ctx<'_>) -> Reach {
        self.voices.reach(ctx, ctx.grid(STEP, RESET).step)
    }
}
