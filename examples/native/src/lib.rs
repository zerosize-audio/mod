//! A small synth written in Rust: two oscillators, a filter, an envelope and an LFO for each of six voices.
//!
//! It can read and change all of its own state, so every parameter is a destination and most follow it sample by sample.

use std::f32::consts::{PI, TAU};

use zerosize_xmod::{
    DestInfo, DestRole, Fold, ModBlock, Modulate, PortId, Rate, Scope, Share, SourceInfo, SourceRole, Unit, Voice,
    ports,
};

/// The synth's parameters, all from 0 to 1.
#[derive(Clone, Copy, Debug)]
#[allow(missing_docs)]
pub struct Params {
    pub detune: f32,
    pub mix: f32,
    pub fm: f32,
    pub cutoff: f32,
    pub resonance: f32,
    pub lfo_rate: f32,
    pub vibrato: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub level: f32,
    pub pan: f32,
}

impl Params {
    /// Every parameter with its id. A plugin has such a list for its host.
    #[must_use]
    pub fn list(&self) -> [(&'static str, f32); 13] {
        let Self { detune, mix, fm, cutoff, resonance, lfo_rate, vibrato, attack, decay, sustain, release, level, pan } =
            *self;
        [
            ("detune", detune),
            ("mix", mix),
            ("fm", fm),
            ("cutoff", cutoff),
            ("resonance", resonance),
            ("lfo_rate", lfo_rate),
            ("vibrato", vibrato),
            ("attack", attack),
            ("decay", decay),
            ("sustain", sustain),
            ("release", release),
            ("level", level),
            ("pan", pan),
        ]
    }
}

impl Default for Params {
    fn default() -> Self {
        Self {
            detune: 0.55,
            mix: 0.4,
            fm: 0.1,
            cutoff: 0.5,
            resonance: 0.3,
            lfo_rate: 0.6,
            vibrato: 0.2,
            attack: 0.2,
            decay: 0.4,
            sustain: 0.6,
            release: 0.4,
            level: 0.7,
            pan: 0.5,
        }
    }
}

ports! {
    /// What the synth sends.
    pub enum Source { Osc1, Osc2, Filter, Env, Lfo }
}

ports! {
    /// What the synth accepts: a pitch for all, an audio input, and every parameter.
    pub enum Dest {
        Pitch, AudioIn, Detune, Mix, Fm, Cutoff, Resonance, LfoRate, Vibrato, Attack, Decay, Sustain, Release, Level, Pan,
    }
}

struct Sounding {
    slot: u8,
    key: u8,
    held: bool,
    osc1: f32,
    osc2: f32,
    filter: [f32; 2],
    env: f32,
    decaying: bool,
    lfo: f32,
}

/// The synth.
pub struct Native {
    rate: f32,
    /// Change them at any time.
    pub params: Params,
    voices: [Option<Sounding>; 6],
    next: usize,
}

impl Native {
    /// A synth at this sample rate.
    #[must_use]
    pub fn new(rate: f32) -> Self {
        Self { rate, params: Params::default(), voices: [const { None }; 6], next: 0 }
    }

    /// Starts a voice.
    pub fn note_on(&mut self, key: u8) {
        let slot = self.voices.iter().position(Option::is_none).unwrap_or(self.next);
        self.next = (slot + 1) % self.voices.len();
        self.voices[slot] = Some(Sounding {
            slot: slot as u8,
            key,
            held: true,
            osc1: 0.0,
            osc2: 0.0,
            filter: [0.0; 2],
            env: 0.0,
            decaying: false,
            lfo: 0.0,
        });
    }

    /// Releases a key.
    pub fn note_off(&mut self, key: u8) {
        self.voices.iter_mut().flatten().filter(|v| v.key == key).for_each(|v| v.held = false);
    }
}

/// Samples to work on at a time.
const PIECE: usize = 64;

/// The offsets of one piece. An empty slice stands for zeros.
struct Offsets<'a>([&'a [f32]; 15]);

impl<'a> Offsets<'a> {
    fn new(block: &'a ModBlock<'_, Native>, voice: Voice, first: usize, frames: usize) -> Self {
        use Dest::{
            Attack, AudioIn, Cutoff, Decay, Detune, Fm, Level, LfoRate, Mix, Pan, Pitch, Release, Resonance, Sustain,
            Vibrato,
        };
        let all = [
            Pitch, AudioIn, Detune, Mix, Fm, Cutoff, Resonance, LfoRate, Vibrato, Attack, Decay, Sustain, Release,
            Level, Pan,
        ];
        Self(all.map(|d| block.audio(d, Some(voice)).map_or(&[][..], |o| &o[first..first + frames])))
    }

    fn at(&self, dest: Dest, frame: usize) -> f32 {
        self.0[dest as usize].get(frame).copied().unwrap_or(0.0)
    }
}

/// What a voice sends, and its share of the output.
struct Piece {
    osc1: [f32; PIECE],
    osc2: [f32; PIECE],
    filter: [f32; PIECE],
    env: [f32; PIECE],
    lfo: [f32; PIECE],
}

impl Sounding {
    /// Renders some frames. Returns whether the voice goes on.
    fn render(&mut self, p: &Params, rate: f32, o: &Offsets<'_>, piece: &mut Piece, out: [&mut [f32]; 2]) -> bool {
        // No `..` here: whoever adds an oscillator or an envelope has to decide about it.
        let Self { slot: _, key, held, osc1, osc2, filter, env, decaying, lfo } = self;
        let [left, right] = out;
        let seconds = |x: f32| 0.002 * 1000.0f32.powf(x.clamp(0.0, 1.0));
        let param = |value: f32, dest: Dest, i: usize| (value + o.at(dest, i)).clamp(0.0, 1.0);
        for i in 0..left.len() {
            *lfo = (*lfo + 0.1 * 200.0f32.powf(param(p.lfo_rate, Dest::LfoRate, i)) / rate).fract();
            let wobble = (*lfo * TAU).sin();

            let sustain = param(p.sustain, Dest::Sustain, i);
            let (target, time) = match (*held, *decaying) {
                (false, _) => (0.0, param(p.release, Dest::Release, i)),
                (true, false) => (1.2, param(p.attack, Dest::Attack, i)),
                (true, true) => (sustain, param(p.decay, Dest::Decay, i)),
            };
            *env += (target - *env) * (1.0 - (-1.0 / (seconds(time) * rate)).exp());
            if *env >= 1.0 {
                (*env, *decaying) = (1.0, true);
            }

            let vibrato = 2.0 * param(p.vibrato, Dest::Vibrato, i) * wobble;
            let pitch = f32::from(*key) + vibrato + o.at(Dest::Pitch, i);
            let hz = |pitch: f32| 440.0 * ((pitch - 69.0) / 12.0).exp2();
            let detune = 24.0 * (param(p.detune, Dest::Detune, i) - 0.5);
            *osc2 = (*osc2 + hz(pitch + detune) / rate).fract();
            let second = (*osc2 * TAU).sin();
            let fm = 1.0 + 4.0 * param(p.fm, Dest::Fm, i) * second;
            *osc1 = (*osc1 + hz(pitch) * fm / rate).rem_euclid(1.0);
            let first = 2.0 * *osc1 - 1.0;

            let mix = param(p.mix, Dest::Mix, i);
            let input = first * (1.0 - mix) + second * mix + o.at(Dest::AudioIn, i);
            let octaves = 10.0 * p.cutoff + o.at(Dest::Cutoff, i);
            let hz = (20.0 * octaves.clamp(0.0, 10.0).exp2()).min(0.45 * rate);
            let g = (PI * hz / rate).tan();
            let damping = 2.0 - 1.9 * param(p.resonance, Dest::Resonance, i);
            let high = (input - (damping + g) * filter[0] - filter[1]) / (1.0 + g * (g + damping));
            let band = g * high + filter[0];
            let low = g * band + filter[1];
            *filter = [g * high + band, g * band + low];

            let level = (p.level + o.at(Dest::Level, i)).clamp(0.0, 2.0);
            let y = 0.3 * low * *env * level;
            let pan = param(p.pan, Dest::Pan, i);
            left[i] += y * (1.0 - pan);
            right[i] += y * pan;
            (piece.osc1[i], piece.osc2[i], piece.filter[i], piece.env[i], piece.lfo[i]) =
                (first, second, low, *env, wobble);
        }
        *held || *env > 1e-4
    }
}

impl Modulate for Native {
    type Source = Source;
    type Dest = Dest;

    fn source(source: Source) -> Share<SourceInfo> {
        let audio = |id, name| SourceInfo {
            id: PortId(id),
            group: "OSC",
            name,
            rate: Rate::Audio,
            scope: Scope::Voice,
            fold: Fold::Sum,
            glide_ms: 0.0,
            bipolar: true,
            role: None,
        };
        let slow = |id, name, bipolar, role| SourceInfo {
            group: "MOD",
            rate: Rate::Control,
            fold: Fold::Newest,
            bipolar,
            role: Some(role),
            ..audio(id, name)
        };
        Share::Shared(match source {
            Source::Osc1 => audio("osc1", "OSC 1"),
            Source::Osc2 => audio("osc2", "OSC 2"),
            Source::Filter => audio("filter", "FILTER"),
            Source::Env => slow("env", "ENV", false, SourceRole::Env),
            Source::Lfo => slow("lfo", "LFO", true, SourceRole::Lfo),
        })
    }

    fn dest(dest: Dest) -> Share<DestInfo> {
        let param = |id, group, name, role| DestInfo {
            id: PortId(id),
            group,
            name,
            rate: Rate::Audio,
            scope: Scope::Voice,
            unit: Unit::Normalized,
            max_depth: 1.0,
            role,
        };
        let unit = |unit, max_depth, info| DestInfo { unit, max_depth, ..info };
        Share::Shared(match dest {
            Dest::Pitch => unit(Unit::Semitones, 60.0, param("pitch", "OSC", "PITCH", Some(DestRole::Pitch))),
            Dest::AudioIn => unit(Unit::Sample, 2.0, param("audio_in", "FILTER", "AUDIO IN", Some(DestRole::AudioIn))),
            Dest::Detune => param("detune", "OSC", "DETUNE", None),
            Dest::Mix => param("mix", "OSC", "MIX", None),
            Dest::Fm => param("fm", "OSC", "FM", Some(DestRole::Shape)),
            Dest::Cutoff => unit(Unit::Octaves, 10.0, param("cutoff", "FILTER", "CUTOFF", Some(DestRole::Cutoff))),
            Dest::Resonance => param("resonance", "FILTER", "RESONANCE", Some(DestRole::Resonance)),
            Dest::LfoRate => param("lfo_rate", "LFO", "RATE", None),
            Dest::Vibrato => param("vibrato", "LFO", "VIBRATO", None),
            Dest::Attack => param("attack", "ENV", "ATTACK", None),
            Dest::Decay => param("decay", "ENV", "DECAY", None),
            Dest::Sustain => param("sustain", "ENV", "SUSTAIN", None),
            Dest::Release => param("release", "ENV", "RELEASE", None),
            Dest::Level => unit(Unit::Gain, 2.0, param("level", "OUT", "LEVEL", Some(DestRole::Level))),
            Dest::Pan => param("pan", "OUT", "PAN", Some(DestRole::Pan)),
        })
    }

    fn inventory(&self) -> Vec<String> {
        self.params.list().iter().map(|(id, _)| (*id).to_owned()).collect()
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, [left, right]: [&mut [f32]; 2]) {
        left.fill(0.0);
        right.fill(0.0);
        let zeros = [0.0; PIECE];
        let mut piece = Piece { osc1: zeros, osc2: zeros, filter: zeros, env: zeros, lfo: zeros };
        for first in (0..block.frames()).step_by(PIECE) {
            let frames = PIECE.min(block.frames() - first);
            for slot in &mut self.voices {
                let Some(sounding) = slot else { continue };
                let voice = Voice { slot: sounding.slot, key: sounding.key, channel: 0 };
                let offsets = Offsets::new(block, voice, first, frames);
                let out = [&mut left[first..first + frames], &mut right[first..first + frames]];
                let alive = sounding.render(&self.params, self.rate, &offsets, &mut piece, out);
                let Piece { osc1, osc2, filter, env, lfo } = &piece;
                let taps = [
                    (Source::Osc1, osc1),
                    (Source::Osc2, osc2),
                    (Source::Filter, filter),
                    (Source::Env, env),
                    (Source::Lfo, lfo),
                ];
                for (source, samples) in taps {
                    block.tap(source, Some(voice), first, &samples[..frames]);
                }
                if !alive {
                    *slot = None;
                }
            }
        }
    }
}
