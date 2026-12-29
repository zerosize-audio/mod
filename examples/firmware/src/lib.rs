//! An instrument that runs somebody else's firmware. The firmware stays as it is; XMOD works from outside:
//!
//! - **Sources** are read from the machine's memory, and from the samples of the sound chip.
//! - **Destinations** are parameters in memory. They are changed just before the firmware looks at them, and put back
//!   right after, so that the user's patch never changes.
//! - The pitch has more precision in the sound chip's register than as a parameter, so it is changed there.

pub mod firmware;

use firmware::{ENV, KEY, LFO, Machine, PARAM_NAMES, PARAMS, PITCH, STATE, TICK, VOICE, VOICE_LEN, VOICES};
use zerosize_xmod::{
    DestInfo, DestRole, Fold, ModBlock, Modulate, PortId, Rate, Scope, Share, SourceInfo, SourceRole, Unit, Voice,
    ports,
};

ports! {
    /// What the synth sends.
    pub enum Source { Voices, Env, Lfo, TickCounter }
}

ports! {
    /// What the synth accepts. The parameters come first, in the order of the ROM's table.
    pub enum Dest { Tune, Wave, Cutoff, LfoSpeed, Decay, Volume, Pitch }
}

/// The instrument around the machine.
pub struct Instrument {
    /// The machine.
    pub machine: Machine,
    rate: f32,
    /// Frames since the last tick.
    frame: usize,
}

impl Instrument {
    /// An instrument at this sample rate.
    #[must_use]
    pub fn new(rate: f32) -> Self {
        Self { machine: Machine::default(), rate, frame: 0 }
    }

    fn voice(&self, voice: usize) -> Option<Voice> {
        let v = VOICE + voice * VOICE_LEN;
        let key = self.machine.ram[v + KEY] as u8;
        (self.machine.ram[v + STATE] != 0).then_some(Voice { slot: voice as u8, key, channel: 0 })
    }
}

/// The parameters that the firmware reads in its tick. The others belong to the sound chip.
const PER_TICK: [Dest; 3] = [Dest::Tune, Dest::LfoSpeed, Dest::Decay];
/// Those read for every sample.
const PER_SAMPLE: [Dest; 2] = [Dest::Wave, Dest::Cutoff];

impl Instrument {
    /// Changes parameters in memory, and returns what was there.
    fn patch(&mut self, block: &ModBlock<'_, Self>, dests: &[Dest], frame: usize) -> [u16; 6] {
        let before = std::array::from_fn(|i| self.machine.ram[PARAMS + i]);
        for dest in dests {
            if let Some(offsets) = block.audio(*dest, None) {
                let value = &mut self.machine.ram[PARAMS + *dest as usize];
                *value = (f32::from(*value) + 127.0 * offsets[frame]).round().clamp(0.0, 127.0) as u16;
            }
        }
        before
    }

    fn restore(&mut self, before: [u16; 6]) {
        self.machine.ram[PARAMS..PARAMS + before.len()].copy_from_slice(&before);
    }
}

impl Modulate for Instrument {
    type Source = Source;
    type Dest = Dest;

    fn source(source: Source) -> Share<SourceInfo> {
        let audio = SourceInfo {
            id: PortId("voices"),
            group: "CHIP",
            name: "VOICES",
            rate: Rate::Audio,
            scope: Scope::Voice,
            fold: Fold::Sum,
            glide_ms: 0.0,
            bipolar: true,
            role: None,
        };
        // The firmware moves its values once per tick. Smooth them over one tick.
        let glide_ms = 1000.0 * TICK as f32 / 48_000.0;
        let slow = SourceInfo { group: "CPU", rate: Rate::Control, fold: Fold::Newest, glide_ms, ..audio };
        match source {
            Source::Voices => Share::Shared(audio),
            Source::Env => {
                let role = Some(SourceRole::Env);
                Share::Shared(SourceInfo { id: PortId("env"), name: "ENV", bipolar: false, role, ..slow })
            }
            Source::Lfo => {
                let (scope, role) = (Scope::Global, Some(SourceRole::Lfo));
                Share::Shared(SourceInfo { id: PortId("lfo"), name: "LFO", scope, role, ..slow })
            }
            Source::TickCounter => {
                Share::NotShared { id: PortId("tick_counter"), why: "It only counts. The LFO is made from it." }
            }
        }
    }

    fn dest(dest: Dest) -> Share<DestInfo> {
        let param = |name, rate, role| DestInfo {
            id: PortId(PARAM_NAMES[dest as usize]),
            group: "PATCH",
            name,
            rate,
            scope: Scope::Global,
            unit: Unit::Normalized,
            max_depth: 1.0,
            role,
        };
        Share::Shared(match dest {
            Dest::Tune => param("TUNE", Rate::Control, None),
            Dest::Wave => param("WAVE", Rate::Audio, Some(DestRole::Shape)),
            Dest::Cutoff => param("CUTOFF", Rate::Audio, None),
            Dest::LfoSpeed => param("LFO SPEED", Rate::Control, None),
            Dest::Decay => param("DECAY", Rate::Control, None),
            Dest::Volume => param("VOLUME", Rate::Audio, None),
            Dest::Pitch => DestInfo {
                id: PortId("pitch"),
                group: "CHIP",
                name: "PITCH",
                rate: Rate::Audio,
                scope: Scope::Global,
                unit: Unit::Semitones,
                max_depth: 60.0,
                role: Some(DestRole::Pitch),
            },
        })
    }

    fn inventory(&self) -> Vec<String> {
        PARAM_NAMES.map(str::to_owned).to_vec()
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, [left, right]: [&mut [f32]; 2]) {
        for i in 0..block.frames() {
            if self.frame == 0 {
                let before = self.patch(block, &PER_TICK, i);
                self.machine.run_tick();
                self.restore(before);
            }
            self.frame = (self.frame + 1) % TICK;

            let before = self.patch(block, &PER_SAMPLE, i);
            let mut sum = 0.0;
            for v in 0..VOICES {
                let Some(voice) = self.voice(v) else { continue };
                let register = VOICE + v * VOICE_LEN + PITCH;
                let pitch = self.machine.ram[register];
                if let Some(offsets) = block.audio(Dest::Pitch, Some(voice)) {
                    self.machine.ram[register] = (f32::from(pitch) + 256.0 * offsets[i]).clamp(0.0, 32_767.0) as u16;
                }
                let sample = self.machine.voice_sample(v, self.rate);
                self.machine.ram[register] = pitch;
                sum += sample;
                block.tap(Source::Voices, Some(voice), i, &[sample]);
                let env = f32::from(self.machine.ram[VOICE + v * VOICE_LEN + ENV]) / 32_767.0;
                block.tap(Source::Env, Some(voice), i, &[env]);
            }
            self.restore(before);
            block.tap(Source::Lfo, None, i, &[f32::from(self.machine.ram[LFO]) / 32_768.0 - 1.0]);

            let volume = f32::from(self.machine.ram[PARAMS + Dest::Volume as usize]) / 127.0;
            let volume = (volume + block.control(Dest::Volume, None, i)).clamp(0.0, 1.0);
            left[i] = 0.25 * sum * volume;
            right[i] = left[i];
        }
    }
}
