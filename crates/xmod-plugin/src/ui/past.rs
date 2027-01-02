//! What has just happened, as the window saw it. For what nobody can know ahead: keys, and sound from outside.

use std::collections::VecDeque;

use zerosize_xmod_modules::{OUTPUTS, SLOTS};

use crate::shared::Telemetry;

/// How many frames of the window are kept.
const KEPT: usize = 2048;
/// A song that goes on does not get further than this from one frame to the next.
const JUMP: f64 = 2.0;

/// A frame.
pub struct Moment {
    pub beat: f64,
    pub outputs: [[f32; OUTPUTS]; SLOTS],
    pub held: [u128; SLOTS],
    pub keys: u128,
    /// How loud what FOLLOW hears is, from 0 for −60 dB to 1.
    pub loud: [f32; SLOTS],
    /// How often it has got louder than the threshold.
    pub onsets: [u32; SLOTS],
}

/// A note that was held: its key, from when to when, and whether it still is.
pub struct Held {
    pub key: u8,
    pub at: [f64; 2],
    pub still: bool,
}

#[derive(Default)]
pub struct Past(VecDeque<Moment>);

impl Past {
    pub fn follow(&mut self, now: &Telemetry) {
        let by = self.0.back().map_or(0.0, |last| now.beat - last.beat);
        if !(0.0..JUMP).contains(&by) {
            self.0.clear();
        } else if by == 0.0 && !self.0.is_empty() {
            // The song stands, or there is no news.
            self.0.pop_back();
        }
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        let loud = now.sounds.map(|sound| sound.map_or(0.0, |sound| (sound.level / 60.0 + 1.0).clamp(0.0, 1.0)));
        let onsets = now.sounds.map(|sound| sound.map_or(0, |sound| sound.onsets));
        self.0.push_back(Moment { beat: now.beat, outputs: now.outputs, held: now.held, keys: now.keys, loud, onsets });
    }

    /// The last `beats`, each moment with its place from 0 to 1.
    pub fn last(&self, beats: f64) -> impl Iterator<Item = (f32, &Moment)> {
        let end = self.0.back().map_or(0.0, |m| m.beat);
        let places = self.0.iter().map(move |m| (((m.beat - end) / beats + 1.0) as f32, m));
        places.filter(|(x, _)| *x >= 0.0)
    }

    /// The notes of the last `beats` among the keys that `of` picks.
    pub fn notes(&self, beats: f64, of: impl Fn(&Moment) -> u128) -> Vec<Held> {
        let mut notes: Vec<Held> = Vec::new();
        for (_, moment) in self.last(beats) {
            let keys = of(moment);
            for note in notes.iter_mut().filter(|n| n.still) {
                note.at[1] = moment.beat;
                note.still = keys >> note.key & 1 == 1;
            }
            let known = notes.iter().filter(|n| n.still).fold(0_u128, |all, n| all | 1 << n.key);
            let new = keys_of(keys & !known).map(|key| Held { key, at: [moment.beat; 2], still: true });
            notes.extend(new);
        }
        notes
    }
}

/// The keys of a set, from low to high.
pub fn keys_of(set: u128) -> impl Iterator<Item = u8> {
    (0..128).filter(move |key| set >> key & 1 == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_have_a_start_and_an_end() {
        let mut past = Past::default();
        for i in 0..40 {
            let keys = if (10..20).contains(&i) { 1 << 60 } else { 0 } | if i >= 30 { 1 << 64 } else { 0 };
            past.follow(&Telemetry { beat: f64::from(i) * 0.1, keys, ..Telemetry::default() });
        }
        let notes = past.notes(8.0, |m| m.keys);
        let seen: Vec<_> = notes.iter().map(|n| (n.key, n.at.map(|x| (x * 10.0).round() as i32), n.still)).collect();
        assert_eq!(seen, [(60, [10, 20], false), (64, [30, 39], true)]);
        assert!(past.notes(0.5, |m| m.keys).iter().all(|n| n.key == 64));
        // The song goes back to its start.
        past.follow(&Telemetry::default());
        assert!(past.notes(8.0, |m| m.keys).is_empty());
    }
}
