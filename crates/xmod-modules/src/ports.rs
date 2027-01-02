//! What other plugins can listen to and move.

use zerosize_xmod::{DestInfo, Fold, ModBlock, Modulate, Note, PortId, Ports, Rate, Scope, Share, SourceInfo, Unit};

use crate::{
    Rack,
    module::OUTPUTS,
    patch::{INS, KNOBS, SLOTS},
    rack::{Host, Outside},
};

/// Writes what every slot has for each of them. Ids have to be known when the plugin is built.
macro_rules! for_slots {
    ($name:ident: $($id:literal),*) => {
        const $name: [[&str; [$($id),*].len()]; SLOTS] = for_slots!(
            @ [$($id),*] "1" "2" "3" "4" "5" "6" "7" "8" "9" "10" "11" "12" "13" "14" "15" "16"
        );
    };
    (@ $ids:tt $($slot:literal)*) => { [$(for_slots!(# $slot $ids)),*] };
    (# $slot:literal [$($id:literal),*]) => { [$(concat!("slot", $slot, ".", $id)),*] };
}

for_slots!(SOURCE_IDS: "a", "b", "c", "d", "audio", "notes");
for_slots!(DEST_IDS: "k1", "k2", "k3", "k4", "k5", "k6", "k7", "k8", "clock", "reset", "audio_in");
const IN_IDS: [&str; INS] = ["in1", "in2", "in3", "in4"];

const GROUPS: [&str; SLOTS] = [
    "SLOT 1", "SLOT 2", "SLOT 3", "SLOT 4", "SLOT 5", "SLOT 6", "SLOT 7", "SLOT 8", "SLOT 9", "SLOT 10", "SLOT 11",
    "SLOT 12", "SLOT 13", "SLOT 14", "SLOT 15", "SLOT 16",
];
const SOURCE_NAMES: [&str; SOURCES] = ["A", "B", "C", "D", "AUDIO", "NOTES"];
const DEST_NAMES: [&str; DESTS] =
    ["KNOB 1", "KNOB 2", "KNOB 3", "KNOB 4", "KNOB 5", "KNOB 6", "KNOB 7", "KNOB 8", "CLOCK", "RESET", "AUDIO IN"];
const IN_NAMES: [&str; INS] = ["IN 1", "IN 2", "IN 3", "IN 4"];

/// Of each slot.
const SOURCES: usize = OUTPUTS + 2;
const AUDIO: usize = OUTPUTS;
const NOTES: usize = OUTPUTS + 1;
const DESTS: usize = KNOBS + 3;
const CLOCK: usize = KNOBS;
const RESET: usize = KNOBS + 1;
const AUDIO_IN: usize = KNOBS + 2;

/// What the rack sends: for every slot its outputs A to D, the first of them as audio, and its notes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Source(u8);

/// What others can move: for every slot its knobs, clock, reset and a sound to follow, and the four inputs of the matrix.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Dest(u8);

// The `ports!` macro is for ports that have names. These are numbers, and the arrays hold all of them by construction.
impl Ports for Source {
    const ALL: &'static [Self] = &{
        let mut all = [Self(0); SLOTS * SOURCES];
        let mut i = 0;
        while i < all.len() {
            all[i] = Self(i as u8);
            i += 1;
        }
        all
    };

    fn index(self) -> usize {
        usize::from(self.0)
    }
}

impl Ports for Dest {
    const ALL: &'static [Self] = &{
        let mut all = [Self(0); SLOTS * DESTS + INS];
        let mut i = 0;
        while i < all.len() {
            all[i] = Self(i as u8);
            i += 1;
        }
        all
    };

    fn index(self) -> usize {
        usize::from(self.0)
    }
}

impl Source {
    /// An output of a slot; 4 is the first one as audio, and 5 the notes.
    const fn of(slot: usize, output: usize) -> Self {
        Self((slot * SOURCES + output) as u8)
    }

    /// The slot that it belongs to, and which of its outputs it is: 0 to 3, then 4 for audio and 5 for notes.
    #[must_use]
    pub const fn slot(self) -> (usize, usize) {
        (self.0 as usize / SOURCES, self.0 as usize % SOURCES)
    }
}

impl Dest {
    const fn of(slot: usize, input: usize) -> Self {
        Self((slot * DESTS + input) as u8)
    }

    const fn input(number: usize) -> Self {
        Self((SLOTS * DESTS + number) as u8)
    }

    /// The slot that it belongs to, and what it moves: knob 0 to 7, then 8 for the clock, 9 for the reset and 10 for the
    /// sound. `None` for the inputs of the matrix.
    #[must_use]
    pub const fn slot(self) -> Option<(usize, usize)> {
        let (slot, input) = (self.0 as usize / DESTS, self.0 as usize % DESTS);
        if slot < SLOTS { Some((slot, input)) } else { None }
    }
}

impl Modulate for Rack {
    type Source = Source;
    type Dest = Dest;

    fn source(source: Source) -> Share<SourceInfo> {
        let (slot, output) = source.slot();
        Share::Shared(SourceInfo {
            id: PortId(SOURCE_IDS[slot][output]),
            group: GROUPS[slot],
            name: SOURCE_NAMES[output],
            rate: match output {
                AUDIO => Rate::Audio,
                NOTES => Rate::Notes,
                _ => Rate::Control,
            },
            scope: Scope::Global,
            fold: Fold::Sum,
            glide_ms: 0.0,
            bipolar: output != NOTES,
        })
    }

    fn dest(dest: Dest) -> Share<DestInfo> {
        let (id, group, name) = if let Some((slot, input)) = dest.slot() {
            (DEST_IDS[slot][input], GROUPS[slot], DEST_NAMES[input])
        } else {
            let i = dest.index() - SLOTS * DESTS;
            (IN_IDS[i], "MATRIX", IN_NAMES[i])
        };
        Share::Shared(DestInfo {
            id: PortId(id),
            group,
            name,
            rate: if dest.slot().is_some_and(|(_, input)| input == AUDIO_IN) { Rate::Audio } else { Rate::Control },
            scope: Scope::Global,
            unit: Unit::Normalized,
            max_depth: 1.0,
        })
    }

    fn inventory(&self) -> Vec<String> {
        Dest::ALL.iter().filter_map(|d| Self::dest(*d).shared()).map(|info| info.id.0.to_owned()).collect()
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, [left, right]: [&mut [f32]; 2]) {
        left.fill(0.0);
        right.fill(0.0);
        Self::render(self, left.len(), &mut Block { block, out: [left, right] });
    }
}

struct Block<'a, 'b> {
    block: &'a mut ModBlock<'b, Rack>,
    out: [&'a mut [f32]; 2],
}

impl Host for Block<'_, '_> {
    fn outside(&mut self, frame: usize) -> Outside {
        let at = |dest: Dest| self.block.audio(dest, None).map(|offsets| offsets[frame]);
        Outside {
            knobs: std::array::from_fn(|slot| std::array::from_fn(|k| at(Dest::of(slot, k)).unwrap_or(0.0))),
            clock: std::array::from_fn(|slot| at(Dest::of(slot, CLOCK))),
            reset: std::array::from_fn(|slot| at(Dest::of(slot, RESET))),
            ins: std::array::from_fn(|i| at(Dest::input(i)).unwrap_or(0.0)),
        }
    }

    fn sound(&mut self, slot: usize, first: usize, into: &mut [f32]) {
        if let Some(sound) = self.block.audio(Dest::of(slot, AUDIO_IN), None) {
            into.copy_from_slice(&sound[first..first + into.len()]);
        }
    }

    fn slot(&mut self, slot: usize, monitor: Option<&[f32]>, first: usize, lanes: [&[f32]; OUTPUTS]) {
        for (output, lane) in lanes.iter().enumerate() {
            self.block.tap(Source::of(slot, output), None, first, lane);
        }
        self.block.tap(Source::of(slot, AUDIO), None, first, lanes[0]);
        if let Some(heard) = monitor {
            /// Low enough for a few of them together.
            const LEVEL: f32 = 0.25;
            for out in &mut self.out {
                out[first..].iter_mut().zip(heard).for_each(|(y, x)| *y += LEVEL * x);
            }
        }
    }

    fn note(&mut self, slot: usize, note: Note) {
        self.block.note(Source::of(slot, NOTES), note);
    }
}
