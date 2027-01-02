//! Notes that modules have decided to play, until they have ended.

use super::{Ctx, Event, Out, Reach, Start, Stepper, TICK};
use crate::time::Grid;

/// A note, from its first frame until the one after its last.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Voice {
    pub key: u8,
    pub velocity: f32,
    pub start: i64,
    pub end: i64,
    /// The others know of it.
    on: bool,
    /// The key that has caused it, and when.
    of: (u8, i64),
}

impl Voice {
    pub const fn new(key: u8, velocity: f32, start: i64, end: i64) -> Self {
        Self { key, velocity, start, end, on: false, of: (0, 0) }
    }

    /// Says which key has caused it. It ends with that one.
    pub const fn of(self, key: u8, frame: i64) -> Self {
        Self { of: (key, frame), ..self }
    }
}

/// Up to `N` notes. A key sounds only once: the next note on it ends the one before.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Voices<const N: usize> {
    list: [Voice; N],
    len: usize,
    /// The note that started last, whether it still sounds or not.
    last: Option<Voice>,
}

impl<const N: usize> Default for Voices<N> {
    fn default() -> Self {
        Self { list: [Voice::new(0, 0.0, 0, 0); N], len: 0, last: None }
    }
}

/// How many frames of `length` a note with this GATE sounds. There is always a gap before the next one, so that an envelope
/// starts again.
pub(crate) fn gate(gate: f32, length: f64) -> i64 {
    (f64::from(gate) * length).min(length - (length / 4.0).min(TICK as f64)).max(1.0).ceil() as i64
}

/// Pitch as the outputs have it: an octave is 0.2, and middle C is 0. The few keys above C9 are all the same.
pub(crate) fn pitch(key: f32) -> f32 {
    ((key - 60.0) / 60.0).clamp(-1.0, 1.0)
}

impl<const N: usize> Voices<N> {
    /// Takes a note, which may also have started in the past. If there are too many, it is left out.
    pub fn add(&mut self, mut new: Voice) {
        for voice in self.list[..self.len].iter_mut().filter(|v| v.key == new.key) {
            if voice.start <= new.start {
                voice.end = voice.end.min(new.start);
            } else {
                new.end = new.end.min(voice.start);
            }
        }
        if self.len < N {
            self.list[self.len] = new;
            self.len += 1;
        }
    }

    /// The key that has caused some notes is let go. Each of them lasts as long as it did.
    pub fn release(&mut self, key: u8, frame: i64) {
        for voice in self.list[..self.len].iter_mut().filter(|v| v.of.0 == key && v.end == i64::MAX) {
            voice.end = voice.start + (frame - voice.of.1).max(1);
        }
    }

    /// Lets the others hear again of all that sounds.
    pub fn again(&mut self) {
        self.list[..self.len].iter_mut().for_each(|v| v.on = false);
    }

    /// Plays one tick: the notes, and the lanes PITCH, VELOCITY and GATE.
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out, active: bool) {
        let (from, to) = (ctx.frame, ctx.frame + TICK as i64);
        let held = self.list[..self.len].iter().filter(|v| v.on).count() as i32;
        let (mut changes, mut starts, mut started) = ([0_i32; TICK], [Voice::default(); N], 0);
        let mut kept = 0;
        for i in 0..self.len {
            let mut voice = self.list[i];
            if !active {
                voice.end = voice.end.min(from);
            }
            if voice.start < to && active && !voice.on {
                starts[started] = voice;
                started += 1;
                if voice.end > voice.start.max(from) {
                    let at = (voice.start - from).max(0) as usize;
                    voice.on = true;
                    changes[at] += 1;
                    out.notes.push(Event {
                        at: at as u8,
                        on: true,
                        key: voice.key,
                        velocity: voice.velocity,
                        channel: 0,
                    });
                }
            }
            if voice.on && voice.end < to {
                let at = (voice.end - from).max(0) as usize;
                changes[at] -= 1;
                out.notes.push(Event { at: at as u8, key: voice.key, ..Event::default() });
            } else if voice.on || (active && voice.start >= to) {
                self.list[kept] = voice;
                kept += 1;
            }
        }
        self.len = kept;
        out.notes.sort();

        let starts = &mut starts[..started];
        starts.sort_unstable_by_key(|v| (v.start, v.key));
        let mut starts = starts.iter().peekable();
        let mut sounding = held;
        for (i, change) in changes.into_iter().enumerate() {
            while let Some(voice) = starts.next_if(|v| v.start <= from + i as i64) {
                if self.last.is_none_or(|last| (last.start, last.key) <= (voice.start, voice.key)) {
                    self.last = Some(*voice);
                }
            }
            sounding += change;
            let (pitch, velocity) = self.last.map_or((0.0, 0.0), |v| (pitch(f32::from(v.key)), v.velocity));
            out.lanes[0][i] = pitch;
            out.lanes[1][i] = velocity;
            out.lanes[2][i] = f32::from(u8::from(sounding > 0));
        }
    }

    /// If something moves the settings, a jump has to hear again how the notes of now and the last one came to be.
    pub fn reach(&self, ctx: &Ctx<'_>, step: f64) -> Reach {
        if !ctx.moved {
            return Reach::NONE;
        }
        let notes = self.list[..self.len].iter().chain(&self.last);
        let first = notes.map(|v| v.start).filter(|s| *s <= ctx.frame).min().unwrap_or(ctx.frame);
        Reach::both(ctx.frame - first + ctx.song.frames((4.0 * step).min(ctx.song.bar())) as i64)
    }
}

/// Goes back from the step before this tick, one by one, until `enough` says so or `most` steps are done.
pub(crate) fn look_back(ctx: &Ctx<'_>, grid: &Grid, most: usize, mut enough: impl FnMut(&Start) -> bool) {
    let Some(mut step) = Stepper::before(ctx, grid) else { return };
    for _ in 0..most {
        if step < ctx.first_step() {
            return;
        }
        let Some(start) = Start::past(ctx, grid, step) else { return };
        if enough(&start) {
            return;
        }
        step = grid.previous(step);
    }
}
