//! Sources that every synth has, made from its output, its notes and its macros.

use crate::{Fold, Note, PortId, Rate, Scope, SourceInfo, SourceRole};

/// Ids that start like this belong to the SDK.
pub(crate) const PREFIX: &str = "xmod.";
pub(crate) const COUNT: usize = 9;

const AUDIO: usize = 0;
const LEVEL: usize = 1;
const GATE: usize = 2;
const VELOCITY: usize = 3;
const NOTE: usize = 4;
const MACROS: usize = 5;

const fn info(id: &'static str, name: &'static str, rate: Rate, bipolar: bool, role: Option<SourceRole>) -> SourceInfo {
    let glide_ms = if role.is_none() { 10.0 } else { 0.0 };
    SourceInfo {
        id: PortId(id),
        group: "SYNTH",
        name,
        rate,
        scope: Scope::Global,
        fold: Fold::Sum,
        glide_ms,
        bipolar,
        role,
    }
}

pub(crate) const INFOS: [SourceInfo; COUNT] = [
    info("xmod.audio", "AUDIO", Rate::Audio, true, Some(SourceRole::Audio)),
    info("xmod.level", "LEVEL", Rate::Control, false, Some(SourceRole::Level)),
    info("xmod.gate", "GATE", Rate::Control, false, Some(SourceRole::Gate)),
    info("xmod.velocity", "VELOCITY", Rate::Control, false, Some(SourceRole::Velocity)),
    info("xmod.note", "NOTE", Rate::Control, true, Some(SourceRole::Note)),
    info("xmod.macro1", "MACRO 1", Rate::Control, false, None),
    info("xmod.macro2", "MACRO 2", Rate::Control, false, None),
    info("xmod.macro3", "MACRO 3", Rate::Control, false, None),
    info("xmod.macro4", "MACRO 4", Rate::Control, false, None),
];

/// Follows the synth's output and notes.
#[derive(Default)]
pub(crate) struct Builtins {
    level: f32,
    attack: f32,
    release: f32,
    held: [u128; 16],
    velocity: f32,
    note: f32,
}

impl Builtins {
    pub(crate) fn prepare(&mut self, rate: f64) {
        let per_frame = |ms: f64| (-1000.0 / (ms * rate)).exp() as f32;
        (self.attack, self.release) = (per_frame(2.0), per_frame(150.0));
    }

    /// Fills the taps that are wanted. Notes must be processed even if nobody listens.
    pub(crate) fn render(
        &mut self,
        taps: &mut [Vec<f32>],
        wanted: &[bool],
        out: [&[f32]; 2],
        notes: &[Note],
        first: usize,
        macros: [f32; 4],
    ) {
        let frames = out[0].len();
        if wanted[AUDIO] {
            for ((y, l), r) in taps[AUDIO].iter_mut().zip(out[0]).zip(out[1]) {
                *y = 0.5 * (l + r);
            }
        }
        if wanted[LEVEL] {
            for ((y, l), r) in taps[LEVEL].iter_mut().zip(out[0]).zip(out[1]) {
                let peak = l.abs().max(r.abs());
                let keep = if peak > self.level { self.attack } else { self.release };
                self.level = crate::math::sane(peak + (self.level - peak) * keep);
                *y = self.level;
            }
        }
        let mut done = 0;
        for note in notes {
            let frame = (note.frame() as usize).saturating_sub(first).clamp(done, frames);
            self.hold(taps, wanted, done..frame);
            done = frame;
            match *note {
                Note::On { key, channel, velocity, .. } => {
                    self.held[usize::from(channel & 15)] |= 1 << (key & 127);
                    self.velocity = velocity;
                    // One octave is a fifth of the range, so a depth of 60 semitones follows the keyboard.
                    self.note = (f32::from(key) - 60.0) / 60.0;
                }
                Note::Off { key, channel, .. } => self.held[usize::from(channel & 15)] &= !(1 << (key & 127)),
            }
        }
        self.hold(taps, wanted, done..frames);
        for (i, value) in macros.into_iter().enumerate() {
            if wanted[MACROS + i] {
                taps[MACROS + i][..frames].fill(value);
            }
        }
    }

    fn hold(&self, taps: &mut [Vec<f32>], wanted: &[bool], frames: std::ops::Range<usize>) {
        let gate = f32::from(u8::from(self.held.iter().any(|keys| *keys != 0)));
        for (i, value) in [(GATE, gate), (VELOCITY, self.velocity), (NOTE, self.note)] {
            if wanted[i] {
                taps[i][frames.clone()].fill(value);
            }
        }
    }
}
