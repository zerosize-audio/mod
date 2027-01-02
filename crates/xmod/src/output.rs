//! Writing a lane.

use crate::{
    input::Now,
    link::{CHUNK, CONTROL_STEP, Chunk, Head, LaneWriter},
    math::{Glide, Sinc},
    notes::{Tap, Writing},
};

/// Samples of a source at the engine's rate: the end of the last block, then this block.
pub(crate) struct History {
    keep: usize,
    samples: Vec<f32>,
}

impl History {
    pub(crate) fn new(sinc: Option<&Sinc>, max_frames: usize) -> Self {
        let keep = sinc.map_or(0, |s| 2 * s.half() + 2);
        Self { keep, samples: vec![0.0; if keep == 0 { 0 } else { keep + max_frames }] }
    }
}

/// Smooths a source that moves in steps.
#[derive(Default)]
pub(crate) struct Steps(Glide);

impl Steps {
    pub(crate) fn smooth(&mut self, signal: &mut [f32], frames: u32) {
        for x in signal {
            self.0.go(*x, frames);
            *x = self.0.next();
        }
    }
}

/// A lane being written.
pub(crate) struct Publisher {
    writer: Box<dyn LaneWriter>,
    first: i64,
    /// The next position in the lane.
    next: Option<i64>,
    chunk: Chunk,
    /// Only for a lane of notes.
    notes: Option<Writing>,
}

impl Publisher {
    pub(crate) fn new(writer: Box<dyn LaneWriter>) -> Self {
        Self { writer, first: 0, next: None, chunk: Chunk::EMPTY, notes: None }
    }

    /// For a source that sends notes.
    pub(crate) fn of_notes(writer: Box<dyn LaneWriter>) -> Self {
        Self { notes: Some(Writing::new()), ..Self::new(writer) }
    }

    /// Goes on at the engine's position, because the format has changed.
    pub(crate) fn restart(&mut self) {
        self.next = None;
    }

    /// Publishes one block.
    pub(crate) fn publish(&mut self, now: &Now<'_>, control: bool, signal: &[f32], history: &mut History) {
        let end = now.stream + signal.len() as f64 * now.ratio;
        let mut trail = 0;
        if control {
            let mut k = self.start((now.stream / CONTROL_STEP as f64).ceil() as i64);
            while ((k * CONTROL_STEP) as f64) < end {
                let frame = ((k * CONTROL_STEP) as f64 - now.stream) / now.ratio;
                self.push(k, signal[(frame.max(0.0) as usize).min(signal.len() - 1)]);
                k += 1;
            }
        } else if let Some(sinc) = now.sinc {
            let (keep, frames) = (history.keep, signal.len());
            history.samples[keep..keep + frames].copy_from_slice(signal);
            let mut p = self.start(now.stream.ceil() as i64);
            loop {
                // Position in `history`, in engine frames.
                let x = (p as f64 - now.stream) / now.ratio + keep as f64;
                let first = x.floor() as usize + 1 - sinc.half();
                if first + 2 * sinc.half() > keep + frames {
                    break;
                }
                self.push(p, sinc.at(&history.samples[first..], (x - x.floor()) as f32));
                p += 1;
            }
            history.samples.copy_within(frames..frames + keep, 0);
            trail = (sinc.half() as f64 * now.ratio) as u32 + 2;
        } else {
            for (p, x) in (self.start(now.stream as i64)..).zip(signal) {
                self.push(p, *x);
            }
        }
        if self.chunk.len > 0 {
            self.writer.chunk(&self.chunk);
        }
        let step = if control { CONTROL_STEP } else { 1 };
        self.writer.head(&Head {
            start: self.first * step,
            end: self.next.unwrap_or(0) * step,
            stream: now.stream,
            song: now.song,
            playing: now.playing,
            rate: now.rate,
            trail,
        });
    }

    /// Publishes the notes of one block.
    pub(crate) fn publish_notes(&mut self, now: &Now<'_>, frames: usize, tap: &Tap) {
        let Some(mut notes) = self.notes.take() else { return };
        let start = self.start(now.stream.floor() as i64);
        let end = ((now.stream + frames as f64 * now.ratio).floor() as i64).max(start);
        notes.take(tap, now, &(start..end));
        let size = CHUNK as i64;
        for n in start.div_euclid(size)..=(end - 1).div_euclid(size) {
            if self.chunk.position != n * size {
                self.chunk = Chunk { position: n * size, ..Chunk::EMPTY };
            }
            notes.fill(&mut self.chunk, start);
            // Also one without notes: the reader has to know that there are none.
            self.writer.chunk(&self.chunk);
        }
        self.notes = Some(notes);
        self.next = Some(end);
        self.writer.head(&Head {
            start: self.first,
            end,
            stream: now.stream,
            song: now.song,
            playing: now.playing,
            rate: now.rate,
            trail: u32::from(now.ratio != 1.0),
        });
    }

    fn start(&mut self, position: i64) -> i64 {
        *self.next.get_or_insert_with(|| {
            self.first = position;
            position
        })
    }

    fn push(&mut self, position: i64, sample: f32) {
        let i = position.rem_euclid(CHUNK as i64) as usize;
        if self.chunk.len == 0 || self.chunk.position != position - i as i64 {
            self.chunk = Chunk { position: position - i as i64, ..Chunk::EMPTY };
        }
        self.chunk.samples[i] = sample;
        self.chunk.len = i as u32 + 1;
        self.next = Some(position + 1);
        if i + 1 == CHUNK {
            self.writer.chunk(&self.chunk);
            self.chunk.len = 0;
        }
    }
}
