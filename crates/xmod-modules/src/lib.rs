//! The modules of the XMOD plugin, the matrix between them, and their clock.
//!
//! A [`Patch`] says what is in the 16 slots and what moves what. A [`Program`] is the same, made ready for the audio
//! thread, where the [`Rack`] plays it. The rack is a [`Modulate`](zerosize_xmod::Modulate), so that it reaches other
//! plugins like any synth.
//!
//! **Position decides, not history.** What a rack plays depends on the patch and on where the song is, not on where it has
//! been or how the host cuts its blocks. [docs/plugin.md](../../../docs/plugin.md) says what the exceptions are.
#![forbid(unsafe_code)]

mod chance;
mod midi;
mod module;
mod param;
mod patch;
mod ports;
mod program;
mod rack;
mod scale;
mod time;
mod trace;

#[cfg(test)]
mod tests;

pub use midi::{Controller, MIDI_INS, MIDI_OUTS, NoteOut};
pub use module::{
    BANDS, BODIES, Chord, FORMULA_WORDS, Formula, Input, Kind, LENGTHS, Mistake, OUTPUTS, POINTS, Phrase, QUALITIES,
    Sound, TICK, band_hertz, bend, chord_of, curve, orbits, phrases, rows, tape,
};
pub use param::{Param, Span, Table, key_name};
pub use patch::{ALL, INS, KNOBS, MACROS, NotesFrom, Patch, ROUTES, Route, RouteFrom, RouteTo, SLOTS, Slot, Unknown};
pub use ports::{Dest, Source};
pub use program::{Idle, Program};
pub use rack::{Place, Rack};
pub use scale::{KEYS, SCALES, Scale};
pub use time::{DIVISIONS, Division, division};
pub use trace::{Stretch, Trace, TraceNote};
