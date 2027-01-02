//! A plugin that plays notes on others, and writes down what they play on it.
#![allow(dead_code, missing_docs)]

use std::collections::BTreeMap;

use zerosize_xmod::*;

use super::common::{FORMAT, INFO};

ports! { pub enum Out { Notes, More, Lfo } }
ports! { pub enum In { Level } }

/// Sends what `score` says for each frame of its own time, and writes down what it is told to play.
pub struct Player {
    pub score: fn(u64) -> Option<[Note; 2]>,
    pub frame: u64,
    pub heard: Vec<(u64, Note)>,
}

impl Modulate for Player {
    type Source = Out;
    type Dest = In;

    fn source(source: Out) -> Share<SourceInfo> {
        let (id, rate) = match source {
            Out::Notes => ("seq1", Rate::Notes),
            Out::More => ("seq2", Rate::Notes),
            Out::Lfo => ("lfo", Rate::Control),
        };
        let (group, name, scope, fold) = ("SLOTS", id, Scope::Global, Fold::Sum);
        Share::Shared(SourceInfo { id: PortId(id), group, name, rate, scope, fold, glide_ms: 0.0, bipolar: false })
    }

    fn dest(_: In) -> Share<DestInfo> {
        let (id, group, name, rate) = (PortId("level"), "SLOTS", "LEVEL", Rate::Control);
        Share::Shared(DestInfo { id, group, name, rate, scope: Scope::Global, unit: Unit::Normalized, max_depth: 1.0 })
    }

    fn inventory(&self) -> Vec<String> {
        Vec::new()
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, [left, _]: [&mut [f32]; 2]) {
        for (i, out) in left.iter_mut().enumerate() {
            *out = block.control(In::Level, None, i);
            for note in (self.score)(self.frame).into_iter().flatten() {
                block.note(Out::Notes, at(note, i as u32));
                block.note(Out::More, at(note, i as u32));
            }
            self.frame += 1;
        }
        block.hold(Out::Lfo, None, 1.0);
    }
}

pub fn at(note: Note, frame: u32) -> Note {
    match note {
        Note::On { key, channel, velocity, .. } => Note::On { frame, key, channel, velocity },
        Note::Off { key, channel, .. } => Note::Off { frame, key, channel },
    }
}

pub fn on(key: u8, velocity: f32) -> Note {
    Note::On { frame: 0, key, channel: 2, velocity }
}

pub fn off(key: u8) -> Note {
    Note::Off { frame: 0, key, channel: 2 }
}

/// A note every 1000 frames, each with its own key, that ends where the next one starts.
pub fn melody(frame: u64) -> Option<[Note; 2]> {
    let key = |n: u64| 30 + (n * 7 % 60) as u8;
    let n = frame / 1000;
    (n > 0 && frame % 1000 == 137).then(|| [off(key(n - 1)), on(key(n), 0.5)])
}

pub fn silence(_: u64) -> Option<[Note; 2]> {
    None
}

pub struct Slot {
    pub synth: Player,
    pub engine: Engine<Player>,
    pub panel: Panel,
    pub wait: Wait,
    pub frames: u64,
}

impl Slot {
    pub fn new(studio: &Studio, format: Format, score: fn(u64) -> Option<[Note; 2]>) -> Self {
        let (mut engine, panel) = studio.join(&INFO, None);
        engine.prepare(format);
        panel.accept_notes();
        Self { synth: Player { score, frame: 0, heard: Vec::new() }, engine, panel, wait: Wait::default(), frames: 0 }
    }

    pub fn waiting(self) -> Self {
        Self { wait: self.panel.wait(&FORMAT), ..self }
    }

    pub fn port(&self, port: &str) -> Address {
        Address { instance: self.panel.id(), port: port.into() }
    }

    pub fn render(&mut self, frames: usize, song: f64, playing: bool) {
        let clock = Clock { song: song - f64::from(self.wait.frames()), playing, tempo: 120.0 };
        let (heard, start) = (&mut self.synth.heard, self.frames);
        self.engine.notes(clock, frames, |note| {
            assert!((note.frame() as usize) < frames);
            heard.push((start + u64::from(note.frame()), at(note, 0)));
        });
        self.frames += frames as u64;
        let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
        self.engine.render(&mut self.synth, clock, &[], [0.0; 4], [&mut left, &mut right]);
    }

    /// The keys that sound now. Fails on a note-off for a key that does not.
    pub fn held(&self) -> Vec<(u8, u8)> {
        let mut held = BTreeMap::new();
        for (frame, note) in &self.synth.heard {
            match *note {
                Note::On { key, channel, .. } => *held.entry((key, channel)).or_insert(0) += 1,
                Note::Off { key, channel, .. } => {
                    assert!(held.remove(&(key, channel)).is_some(), "{key} ends at {frame} but never began");
                }
            }
        }
        held.into_keys().collect()
    }
}

pub fn settle(slots: &[Slot]) {
    for _ in 0..4 {
        for slot in slots {
            slot.panel.tick();
        }
    }
}
