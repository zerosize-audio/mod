//! What the host sends besides notes, and the notes that go back to it.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use zerosize_xmod::Note;

use crate::patch::{SLOTS, Unknown};

/// Controllers that the matrix can use at the same time.
pub const MIDI_INS: usize = 8;
/// How many outputs to the host there can be.
pub const MIDI_OUTS: usize = 16;

/// Something that can be moved on a keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Controller {
    /// The pitch wheel, which rests in the middle.
    Bend,
    /// How hard the keys are pressed.
    Pressure,
    /// A controller by its number, below 128.
    Cc(u8),
}

impl Controller {
    /// On the page.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Bend => "PITCH BEND".to_owned(),
            Self::Pressure => "PRESSURE".to_owned(),
            Self::Cc(1) => "MOD WHEEL".to_owned(),
            Self::Cc(n) => format!("CC {n}"),
        }
    }
}

impl fmt::Display for Controller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bend => f.write_str("bend"),
            Self::Pressure => f.write_str("pressure"),
            Self::Cc(n) => write!(f, "cc{n}"),
        }
    }
}

impl FromStr for Controller {
    type Err = Unknown;

    fn from_str(text: &str) -> Result<Self, Unknown> {
        match text {
            "bend" => Ok(Self::Bend),
            "pressure" => Ok(Self::Pressure),
            _ => {
                let number = text.strip_prefix("cc").and_then(|n| n.parse().ok()).filter(|n| *n < 128);
                number.map(Self::Cc).ok_or_else(|| Unknown::new(text))
            }
        }
    }
}

impl TryFrom<String> for Controller {
    type Error = Unknown;

    fn try_from(text: String) -> Result<Self, Unknown> {
        text.parse()
    }
}

impl From<Controller> for String {
    fn from(controller: Controller) -> Self {
        controller.to_string()
    }
}

/// Where everything stands.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Midi {
    /// From −1 to 1.
    pub bend: f32,
    pub pressure: f32,
    pub cc: [f32; 128],
}

impl Default for Midi {
    fn default() -> Self {
        Self { bend: 0.0, pressure: 0.0, cc: [0.0; 128] }
    }
}

impl Midi {
    pub fn get(&self, controller: Controller) -> f32 {
        match controller {
            Controller::Bend => self.bend,
            Controller::Pressure => self.pressure,
            Controller::Cc(n) => self.cc[usize::from(n) % 128],
        }
    }

    pub fn set(&mut self, controller: Controller, value: f32) {
        match controller {
            Controller::Bend => self.bend = value.clamp(-1.0, 1.0),
            Controller::Pressure => self.pressure = value.clamp(0.0, 1.0),
            Controller::Cc(n) => self.cc[usize::from(n) % 128] = value.clamp(0.0, 1.0),
        }
    }
}

/// Sends the notes of a slot to the host.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct NoteOut {
    /// The slot, counted from 0.
    pub slot: u8,
    /// The channel, counted from 0.
    pub channel: u8,
    /// How many octaves higher.
    pub octave: i8,
    /// What each velocity is multiplied by.
    pub velocity: f32,
    /// Does nothing for now.
    pub muted: bool,
}

impl Default for NoteOut {
    fn default() -> Self {
        Self { slot: 0, channel: 0, octave: 0, velocity: 1.0, muted: false }
    }
}

impl NoteOut {
    /// The key that it sends, if MIDI has it.
    fn key(&self, key: u8) -> Option<u8> {
        u8::try_from(i32::from(key) + 12 * i32::from(self.octave)).ok().filter(|k| *k < 128)
    }

    fn is_on(&self) -> bool {
        !self.muted && usize::from(self.slot) < SLOTS
    }
}

/// The notes of a block for the host. Whatever changes, each that starts also ends.
pub(crate) struct Sender {
    notes: Vec<Note>,
    /// For each output, the keys of the slot that it has sent, and how.
    held: [u128; MIDI_OUTS],
    outs: [(u8, i8); MIDI_OUTS],
    /// Outputs that are no longer what they were.
    stale: [bool; MIDI_OUTS],
}

impl Sender {
    const ROOM: usize = 2048;

    pub fn new() -> Self {
        Self {
            notes: Vec::with_capacity(Self::ROOM),
            held: [0; MIDI_OUTS],
            outs: [(0, 0); MIDI_OUTS],
            stale: [false; MIDI_OUTS],
        }
    }

    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// A new block starts.
    pub fn begin(&mut self) {
        self.notes.clear();
        for (i, _) in std::mem::take(&mut self.stale).into_iter().enumerate().filter(|(_, stale)| *stale) {
            (0..128).for_each(|key| self.end(i, key, 0));
        }
    }

    /// Ends what the new outputs would not end, when the next block starts.
    pub fn change(&mut self, old: &[NoteOut], new: &[NoteOut]) {
        for (i, stale) in self.stale.iter_mut().enumerate() {
            let same = |a: &NoteOut, b: &NoteOut| {
                (a.slot, a.channel, a.octave, a.muted) == (b.slot, b.channel, b.octave, b.muted)
            };
            if !old.get(i).zip(new.get(i)).is_some_and(|(a, b)| same(a, b)) {
                *stale = true;
            }
        }
    }

    fn end(&mut self, output: usize, key: u8, frame: u32) {
        if self.held[output] & 1 << key == 0 {
            return;
        }
        self.held[output] &= !(1 << key);
        let (channel, octave) = self.outs[output];
        if let Some(key) = (NoteOut { octave, ..NoteOut::default() }).key(key) {
            self.notes.push(Note::Off { frame, key, channel });
        }
    }

    /// Takes a note of a slot.
    pub fn send(&mut self, outs: &[NoteOut], slot: usize, note: Note) {
        for (i, out) in outs.iter().enumerate().filter(|(_, o)| o.is_on() && usize::from(o.slot) == slot) {
            match note {
                Note::On { frame, key, velocity, .. } => {
                    // Each start leaves room for the ends of all.
                    if let Some(sent) = out.key(key)
                        && self.notes.len() < Self::ROOM / 2
                    {
                        self.end(i, key, frame);
                        self.held[i] |= 1 << key;
                        self.outs[i] = (out.channel, out.octave);
                        let velocity = (velocity * out.velocity).clamp(1.0 / 127.0, 1.0);
                        self.notes.push(Note::On { frame, key: sent, channel: out.channel, velocity });
                    }
                }
                Note::Off { frame, key, .. } => self.end(i, key, frame),
            }
        }
    }
}
