//! A synth that makes its inputs visible, and a host that runs several of them.
#![allow(dead_code, missing_docs)]

use zerosize_xmod::*;

ports! { pub enum Source { Audio, Control } }
ports! { pub enum Dest { AudioIn, Control, Pitch } }

/// Sends two functions of its own time. Its left output is what arrives as audio, its right one what arrives as control.
pub struct Probe {
    pub audio: fn(u64) -> f32,
    pub control: fn(u64) -> f32,
    pub frame: u64,
    pub pitch: Option<f32>,
    /// Added to what the audio source sends: closes loops.
    pub feedback: f32,
}

impl Default for Probe {
    fn default() -> Self {
        Self { audio: noise, control: slow, frame: 0, pitch: None, feedback: 0.0 }
    }
}

/// Different in every frame, below 1.
pub fn noise(frame: u64) -> f32 {
    (frame.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as f32 / 16_777_216.0 - 0.5
}

/// A straight line for a minute, so that interpolation is exact.
pub fn slow(frame: u64) -> f32 {
    frame as f32 / 4_194_304.0
}

impl Modulate for Probe {
    type Source = Source;
    type Dest = Dest;

    fn source(source: Source) -> Share<SourceInfo> {
        let (id, rate, role) = match source {
            Source::Audio => ("audio", Rate::Audio, None),
            Source::Control => ("control", Rate::Control, Some(SourceRole::Lfo)),
        };
        Share::Shared(SourceInfo {
            id: PortId(id),
            group: "PROBE",
            name: id,
            rate,
            scope: Scope::Global,
            fold: Fold::Sum,
            glide_ms: 0.0,
            bipolar: true,
            role,
        })
    }

    fn dest(dest: Dest) -> Share<DestInfo> {
        let (id, unit, max_depth, role) = match dest {
            Dest::AudioIn => ("audio_in", Unit::Sample, 4.0, Some(DestRole::AudioIn)),
            Dest::Control => ("control_in", Unit::Normalized, 1.0, Some(DestRole::Shape)),
            Dest::Pitch => ("pitch", Unit::Semitones, 60.0, Some(DestRole::Pitch)),
        };
        let (group, name, rate, scope) = ("PROBE", id, Rate::Audio, Scope::Global);
        Share::Shared(DestInfo { id: PortId(id), group, name, rate, scope, unit, max_depth, role })
    }

    fn inventory(&self) -> Vec<String> {
        Vec::new()
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, [left, right]: [&mut [f32]; 2]) {
        self.pitch = block.audio(Dest::Pitch, None).map(|p| p[0]);
        for i in 0..block.frames() {
            left[i] = block.control(Dest::AudioIn, None, i);
            right[i] = block.control(Dest::Control, None, i);
            let audio = (self.audio)(self.frame) + self.feedback * left[i];
            block.tap(Source::Audio, None, i, &[audio]);
            block.tap(Source::Control, None, i, &[(self.control)(self.frame)]);
            self.frame += 1;
        }
    }
}

/// One instance in a host.
pub struct Slot {
    pub synth: Probe,
    pub engine: Engine<Probe>,
    pub panel: Panel,
    pub out: Vec<[f32; 2]>,
}

pub const INFO: SynthInfo = SynthInfo { name: "PROBE", version: "1" };
pub const FORMAT: Format = Format { host_rate: 48_000.0, engine_rate: 48_000.0, host_buffer: 512, engine_buffer: 512 };

impl Slot {
    pub fn new(studio: &Studio, format: Format) -> Self {
        Self::restore(studio, format, None)
    }

    pub fn restore(studio: &Studio, format: Format, saved: Option<&str>) -> Self {
        let (mut engine, panel) = studio.join(&INFO, saved);
        engine.prepare(format);
        Self { synth: Probe::default(), engine, panel, out: Vec::new() }
    }

    pub fn from(&self, port: &str) -> From {
        From::Port { instance: self.panel.id(), port: port.into() }
    }

    pub fn to(&self, port: &str) -> To {
        To::Port { instance: self.panel.id(), port: port.into() }
    }

    pub fn render(&mut self, frames: usize, clock: Clock) {
        let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
        self.engine.render(&mut self.synth, clock, &[], [0.0; 4], [&mut left, &mut right]);
        self.out.extend(left.iter().zip(&right).map(|(l, r)| [*l, *r]));
    }
}

/// Lets news travel: cards, then lanes, then readers.
pub fn settle(slots: &[Slot]) {
    for _ in 0..4 {
        for slot in slots {
            slot.panel.tick();
        }
    }
}

/// Renders blocks of 512 frames in order, with background work in between.
pub fn play(slots: &mut [Slot], song: &mut f64, blocks: usize) {
    for _ in 0..blocks {
        settle(slots);
        for slot in slots.iter_mut() {
            slot.render(512, Clock { song: *song, playing: true, tempo: 120.0 });
        }
        *song += 512.0;
    }
}

/// Repeatable random numbers.
pub struct Random(pub u64);

impl Random {
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n
    }
}
