//! What a patch will play, for drawing.

use zerosize_xmod::Note;

use crate::{
    Patch, Place, Rack,
    module::OUTPUTS,
    patch::SLOTS,
    rack::{Host, Outside},
};

/// A part of the song.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stretch {
    /// Where it starts, in quarter notes from the start of the song.
    pub from: f64,
    /// How long it is, in quarter notes.
    pub beats: f64,
    /// Beats per minute.
    pub tempo: f64,
    /// The length of a bar in quarter notes.
    pub bar: f64,
}

/// A note in a [`Trace`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TraceNote {
    /// The slot that plays it.
    pub slot: usize,
    /// Its key.
    pub key: u8,
    /// Where it starts and ends, from 0 to 1 over the stretch.
    pub at: [f32; 2],
}

/// Frames for each point, so that what moves from tick to tick looks smooth.
const FINE: usize = 8;

/// What all slots do during a stretch of the song, without the keys and the other plugins.
///
/// Since the position decides everything, this is what will be heard there. The song is played at a low rate, so a
/// trace of a few bars takes about a millisecond. Not for the audio thread.
#[derive(Clone, Default, Debug)]
pub struct Trace {
    points: usize,
    lanes: Vec<Vec<f32>>,
    notes: Vec<TraceNote>,
}

impl Trace {
    /// Looks at `points` moments, evenly spread.
    #[must_use]
    pub fn new(patch: &Patch, stretch: Stretch, points: usize) -> Self {
        let seconds = stretch.beats * 60.0 / stretch.tempo;
        let usable = [seconds, stretch.from].iter().all(|x| x.is_finite()) && seconds > 0.0 && points > 0;
        if !usable {
            return Self::default();
        }
        let frames = points * FINE;
        let rate = frames as f64 / seconds;
        let mut rack = Rack::new(rate, patch);
        let frame = (stretch.from * frames as f64 / stretch.beats).round() as i64;
        rack.locate(Some(Place { frame, beats: stretch.from }), stretch.tempo, stretch.bar);
        let lanes = vec![vec![0.0; points]; SLOTS * OUTPUTS];
        let mut trace = Self { points, lanes, notes: Vec::new() };
        rack.render(frames, &mut trace);
        trace
    }

    /// An output of a slot at all moments. Empty if there is no module.
    #[must_use]
    pub fn output(&self, slot: usize, output: usize) -> &[f32] {
        self.lanes.get(slot * OUTPUTS + output).map_or(&[], Vec::as_slice)
    }

    /// The notes of a slot in the order in which they start.
    pub fn notes(&self, slot: usize) -> impl Iterator<Item = &TraceNote> {
        self.notes.iter().filter(move |note| note.slot == slot)
    }
}

impl Host for Trace {
    fn outside(&mut self, _: usize) -> Outside {
        Outside::default()
    }

    fn sound(&mut self, _: usize, _: usize, _: &mut [f32]) {}

    fn slot(&mut self, slot: usize, _: Option<&[f32]>, first: usize, lanes: [&[f32]; OUTPUTS]) {
        for (output, lane) in lanes.iter().enumerate() {
            let points = (first..).zip(*lane).filter(|(frame, _)| frame % FINE == 0);
            points.for_each(|(frame, y)| self.lanes[slot * OUTPUTS + output][frame / FINE] = *y);
        }
    }

    fn note(&mut self, slot: usize, note: Note) {
        let at = note.frame() as f32 / (self.points * FINE) as f32;
        match note {
            Note::On { key, .. } => self.notes.push(TraceNote { slot, key, at: [at, 1.0] }),
            Note::Off { key, .. } => {
                if let Some(note) = self.notes.iter_mut().rfind(|n| n.slot == slot && n.key == key) {
                    note.at[1] = at;
                }
            }
        }
    }
}
