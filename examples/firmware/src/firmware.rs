//! Stands for the firmware of a real instrument, running in an emulator.
//!
//! XMOD must not change this file, and pretends that it cannot see inside [`Machine::run_tick`]. What the firmware knows
//! is in [`ram`](Machine::ram), at addresses that somebody had to find out.

/// Frames between two looks at the parameters.
pub const TICK: usize = 32;
/// Voices.
pub const VOICES: usize = 4;

/// Parameters start here, 7 bits each.
pub const PARAMS: usize = 0x10;
/// The parameter table in the ROM.
pub const PARAM_NAMES: [&str; 6] = ["tune", "wave", "cutoff", "lfo_speed", "decay", "volume"];
/// Voices start here, each this long.
pub const VOICE: usize = 0x40;
/// Length of a voice.
pub const VOICE_LEN: usize = 8;
/// In a voice: 0 is off, 1 held, 2 released.
pub const STATE: usize = 0;
/// In a voice: the MIDI key.
pub const KEY: usize = 1;
/// In a voice: the envelope, 0 to 32 767.
pub const ENV: usize = 2;
/// In a voice: the pitch the sound chip is set to, in 1/256 semitones. Written in every tick.
pub const PITCH: usize = 3;
/// The LFO, 0 to 65 535, with 32 768 as its middle.
pub const LFO: usize = 0x30;

/// The machine.
pub struct Machine {
    /// Its memory.
    pub ram: [u16; 0x80],
    phase: [f32; VOICES],
    low: [f32; VOICES],
    lfo_phase: u16,
}

impl Default for Machine {
    fn default() -> Self {
        let mut ram = [0; 0x80];
        ram[PARAMS..PARAMS + PARAM_NAMES.len()].copy_from_slice(&[64, 40, 70, 60, 90, 100]);
        Self { ram, phase: [0.0; VOICES], low: [0.0; VOICES], lfo_phase: 0 }
    }
}

impl Machine {
    /// Receives a note.
    pub fn midi(&mut self, key: u8, on: bool) {
        let voices = || (0..VOICES).map(|v| VOICE + v * VOICE_LEN);
        if on {
            let free = voices().find(|v| self.ram[v + STATE] == 0);
            let v = free.or_else(|| voices().min_by_key(|v| self.ram[v + ENV])).unwrap_or(VOICE);
            (self.ram[v + STATE], self.ram[v + KEY], self.ram[v + ENV]) = (1, u16::from(key), 32_767);
        } else if let Some(v) = voices().find(|v| self.ram[v + STATE] == 1 && self.ram[v + KEY] == u16::from(key)) {
            self.ram[v + STATE] = 2;
        }
    }

    /// The program: runs once in each tick, reads the parameters and sets the sound chip.
    pub fn run_tick(&mut self) {
        let [tune, _, _, speed, decay, _] = std::array::from_fn(|i| self.ram[PARAMS + i]);
        self.lfo_phase = self.lfo_phase.wrapping_add(8 + speed * 4);
        let triangle = self.lfo_phase.min(65_535 - self.lfo_phase) * 2;
        self.ram[LFO] = triangle;
        for v in (0..VOICES).map(|v| VOICE + v * VOICE_LEN) {
            if self.ram[v + STATE] == 0 {
                continue;
            }
            let fall = (128 - decay.min(127)) * if self.ram[v + STATE] == 2 { 12 } else { 1 };
            self.ram[v + ENV] = self.ram[v + ENV].saturating_sub(fall);
            if self.ram[v + ENV] == 0 {
                self.ram[v + STATE] = 0;
            }
            self.ram[v + PITCH] = self.ram[v + KEY] * 256 + (tune * 8) - 512 + triangle / 512;
        }
    }

    /// The sound chip: one sample of one voice.
    pub fn voice_sample(&mut self, voice: usize, rate: f32) -> f32 {
        let v = VOICE + voice * VOICE_LEN;
        let hz = 440.0 * ((f32::from(self.ram[v + PITCH]) / 256.0 - 69.0) / 12.0).exp2();
        self.phase[voice] = (self.phase[voice] + hz / rate).fract();
        let width = 0.1 + 0.8 * f32::from(self.ram[PARAMS + 1]) / 127.0;
        let square = if self.phase[voice] < width { 1.0 } else { -1.0 };
        let cut = (f32::from(self.ram[PARAMS + 2]) / 127.0).powi(2);
        self.low[voice] += (square - self.low[voice]) * cut;
        self.low[voice] * f32::from(self.ram[v + ENV]) / 32_767.0
    }
}
