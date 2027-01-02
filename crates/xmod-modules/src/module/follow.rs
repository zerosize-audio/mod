//! FOLLOW: turns a sound into values.

use std::f32::consts::{PI, TAU};

use super::{Ctx, Lane, Out, TICK, pulse};
use crate::param::{Param, Span, Table};

const GAIN: usize = 0;
const ATTACK: usize = 1;
const RELEASE: usize = 2;
const LOW: usize = 3;
const HIGH: usize = 4;
const THRESHOLD: usize = 5;
const DEPTH: usize = 6;
const OFFSET: usize = 7;
const DETECT: usize = 8;
const RANGE: usize = 9;
const FROM: usize = 10;

const HEARD: Span = Span::Hertz(20.0, 20_000.0);

pub(super) const TABLE: Table = Table::new(&[
    Param::new("k1", "GAIN", Span::Decibels(-24.0, 24.0), 0.0),
    Param::new("k2", "ATTACK", Span::Seconds(1.0), 0.002),
    Param::new("k3", "RELEASE", Span::Seconds(5.0), 0.18),
    Param::new("k4", "LOW CUT", HEARD, 20.0),
    Param::new("k5", "HIGH CUT", HEARD, 20_000.0),
    Param::new("k6", "THRESHOLD", Span::Decibels(-60.0, 0.0), -24.0),
    super::depth(),
    super::offset(),
    Param::new("detect", "DETECT", Span::Choice(&["PEAK", "RMS"]), 0.0),
    Param::new("range", "RANGE", Span::Choice(&["24 DB", "36 DB", "48 DB", "60 DB"]), 3.0),
    Param::new("from", "AUDIO", Span::Choice(&["SIDECHAIN", "XMOD"]), 0.0),
]);

/// Bands of the picture that the page draws.
pub const BANDS: usize = 32;

/// The middle of a band in Hertz.
#[must_use]
pub fn band_hertz(band: usize) -> f32 {
    HEARD.at((band as f32 + 0.5) / BANDS as f32)
}

/// What a FOLLOW hears, for the page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sound {
    /// The level in decibels.
    pub level: f32,
    /// How strong each band is, from 0 to 1.
    pub bands: [f32; BANDS],
    /// How often the level has risen above THRESHOLD. Starts at 0 again after the last number.
    pub onsets: u32,
}

/// A filter of two poles that lets through what is below, at and above its frequency.
#[derive(Clone, Copy, Default, Debug)]
struct Filter([f32; 2]);

impl Filter {
    /// `g` is from [`tuned`]. `damp` is 2 for none to ring.
    fn run(&mut self, x: f32, g: f32, damp: f32) -> [f32; 3] {
        let [s1, s2] = self.0;
        let high = (x - (damp + g) * s1 - s2) / (1.0 + g * (g + damp));
        let band = g * high + s1;
        let low = g * band + s2;
        self.0 = [g * high + band, g * band + low];
        [low, band, high]
    }
}

fn tuned(hertz: f32, rate: f32) -> f32 {
    (PI * (hertz / rate).min(0.49)).tan()
}

fn decibels(x: f32) -> f32 {
    20.0 * x.max(1e-5).log10()
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Follow {
    cuts: [Filter; 2],
    /// The level, squared if DETECT is RMS.
    level: f32,
    gate: bool,
    /// Frames since the gate has opened, and how often it has.
    since: i64,
    onsets: u32,
    /// How strong the sound is, and how strong its changes.
    energy: [f32; 2],
    before: f32,
    bright: f32,
    /// The bands, each number for all of them, so that they are computed together.
    tuned: Option<[f32; BANDS]>,
    bands: [[f32; BANDS]; 2],
    strong: [f32; BANDS],
}

impl Default for Follow {
    fn default() -> Self {
        Self {
            cuts: Default::default(),
            level: 0.0,
            gate: false,
            since: i64::MAX / 2,
            onsets: 0,
            energy: [0.0; 2],
            before: 0.0,
            bright: 0.0,
            tuned: None,
            bands: [[0.0; BANDS]; 2],
            strong: [0.0; BANDS],
        }
    }
}

/// How much of the way a value goes in one frame, if it takes this many to arrive.
fn part(frames: f32) -> f32 {
    if frames < 1.0 { 1.0 } else { 1.0 - (-frames.recip()).exp() }
}

impl Follow {
    pub fn sound(&self, values: &[f32]) -> Sound {
        let squared = TABLE.at(values, DETECT) > 0.5;
        let level = if squared { self.level.sqrt() } else { self.level };
        let bands = self.strong.map(|e| (decibels(2.0 * e.sqrt()) / 60.0 + 1.0).clamp(0.0, 1.0));
        Sound { level: decibels(level), bands, onsets: self.onsets }
    }

    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let rate = ctx.song.rate as f32;
        let (squared, range) = (ctx.at(DETECT) > 0.5, 24.0 + 12.0 * ctx.at(RANGE));
        if let Some(audio) = ctx.audio {
            let gain = (ctx.at(GAIN) / 20.0 * std::f32::consts::LN_10).exp();
            let sound: Lane = audio[ctx.at(FROM) as usize].map(|x| if x.is_finite() { gain * x } else { 0.0 });
            let cuts = [LOW, HIGH].map(|i| tuned(ctx.at(i), rate));
            let [attack, release] = [ATTACK, RELEASE].map(|i| part(ctx.at(i) * rate));
            let slow = part(0.02 * rate);
            let mut heard = [0.0; TICK];
            for (x, heard) in sound.iter().zip(&mut heard) {
                let [.., high] = self.cuts[0].run(*x, cuts[0], std::f32::consts::SQRT_2);
                let [low, ..] = self.cuts[1].run(high, cuts[1], std::f32::consts::SQRT_2);
                *heard = low;
                let now = if squared { low * low } else { low.abs() };
                self.level += if now > self.level { attack } else { release } * (now - self.level);
                let change = low - self.before;
                self.before = low;
                for (energy, x) in self.energy.iter_mut().zip([low, change]) {
                    *energy += slow * (x * x - *energy);
                }
            }
            self.look(&sound, rate);
            out.heard = Some(heard);
        } else {
            out.heard = None;
        }

        let level = decibels(if squared { self.level.sqrt() } else { self.level });
        let [threshold, now] = [ctx.at(THRESHOLD), level];
        // It closes a little lower, or it would flutter.
        let gate = now > threshold - if self.gate { 3.0 } else { 0.0 };
        let opens = gate && !self.gate;
        self.since = if opens { 0 } else { self.since + TICK as i64 };
        self.onsets = self.onsets.wrapping_add(opens.into());
        self.gate = gate;
        if self.energy[0] > 1e-9 {
            // The frequency of a sine with changes as strong as these.
            let hertz = (self.energy[1] / self.energy[0]).sqrt() * rate / TAU;
            self.bright = HEARD.from(hertz);
        }
        let (depth, offset) = (ctx.at(DEPTH), ctx.at(OFFSET));
        let level = (offset + depth * (now / range + 1.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        if ctx.fresh {
            (out.ends[0], out.ends[3]) = (level, self.bright);
        }
        out.line(0, level);
        out.line(3, self.bright);
        for (output, high) in [(1, gate), (2, gate && self.since < pulse(&ctx.song))] {
            let y = f32::from(u8::from(high));
            (out.lanes[output], out.ends[output]) = ([y; TICK], y);
        }
    }

    /// Measures the bands for the page.
    fn look(&mut self, sound: &Lane, rate: f32) {
        const DAMP: f32 = 0.3;
        let slow = part(0.05 * rate);
        let tuned = *self.tuned.get_or_insert_with(|| std::array::from_fn(|i| tuned(band_hertz(i), rate)));
        // Like `Filter`, for its middle.
        let share = tuned.map(|g| 1.0 / (1.0 + g * (g + DAMP)));
        let [first, second] = &mut self.bands;
        for x in sound {
            for i in 0..BANDS {
                let g = tuned[i];
                let high = (x - (DAMP + g) * first[i] - second[i]) * share[i];
                let band = g * high + first[i];
                let low = g * band + second[i];
                (first[i], second[i]) = (g * high + band, g * band + low);
                self.strong[i] += slow * (DAMP * DAMP * band * band - self.strong[i]);
            }
        }
    }
}
