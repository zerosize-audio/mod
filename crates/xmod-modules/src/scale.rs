//! Scales: notes as steps of a scale, and back to keys.

/// On the page.
pub const KEYS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// On the page. Patches store the names, so one can be added anywhere.
pub const SCALES: [&str; 14] = [
    "MAJOR",
    "MINOR",
    "DORIAN",
    "PHRYGIAN",
    "LYDIAN",
    "MIXOLYDIAN",
    "LOCRIAN",
    "HARMONIC MINOR",
    "MELODIC MINOR",
    "MAJOR PENTATONIC",
    "MINOR PENTATONIC",
    "BLUES",
    "WHOLE TONE",
    "CHROMATIC",
];

/// Semitones above the root, in the order of [`SCALES`].
const NOTES: [&[i32]; SCALES.len()] = [
    &[0, 2, 4, 5, 7, 9, 11],
    &[0, 2, 3, 5, 7, 8, 10],
    &[0, 2, 3, 5, 7, 9, 10],
    &[0, 1, 3, 5, 7, 8, 10],
    &[0, 2, 4, 6, 7, 9, 11],
    &[0, 2, 4, 5, 7, 9, 10],
    &[0, 1, 3, 5, 6, 8, 10],
    &[0, 2, 3, 5, 7, 8, 11],
    &[0, 2, 3, 5, 7, 9, 11],
    &[0, 2, 4, 7, 9],
    &[0, 3, 5, 7, 10],
    &[0, 3, 5, 6, 7, 10],
    &[0, 2, 4, 6, 8, 10],
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
];

/// A scale on a root.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Scale {
    root: i32,
    /// Semitones above the root, from 0 up.
    notes: [i32; 12],
    len: usize,
}

impl Scale {
    /// `root` is an index into [`KEYS`], `scale` one into [`SCALES`].
    #[must_use]
    pub fn new(root: usize, scale: usize) -> Self {
        let from = NOTES[scale.min(NOTES.len() - 1)];
        let mut notes = [0; 12];
        notes[..from.len()].copy_from_slice(from);
        Self { root: root.min(11) as i32, notes, len: from.len() }
    }

    /// One that has only some notes: a bit for each of [`KEYS`]. `root` is one of them. `None` if there are none.
    #[must_use]
    pub fn of(root: usize, keys: u16) -> Option<Self> {
        let (mut notes, mut len) = ([0; 12], 0);
        for up in (0..12).filter(|up| keys >> ((root + up) % 12) & 1 == 1) {
            notes[len] = up as i32;
            len += 1;
        }
        (len > 0).then_some(Self { root: (root % 12) as i32, notes, len })
    }

    fn notes(&self) -> &[i32] {
        &self.notes[..self.len]
    }

    /// Notes in an octave.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// No scale is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The key that is `degree` steps of the scale above the root in octave 2. It may be outside of what MIDI can play.
    #[must_use]
    pub fn key(&self, degree: i32) -> i32 {
        let n = self.len as i32;
        36 + self.root + 12 * degree.div_euclid(n) + self.notes[degree.rem_euclid(n) as usize]
    }

    /// The degree of the note that is nearest to `key`.
    #[must_use]
    pub fn degree(&self, key: i32) -> i32 {
        let up = self.nearest(key) - 36 - self.root;
        let note = self.notes().iter().position(|n| *n == up.rem_euclid(12)).unwrap_or(0);
        up.div_euclid(12) * self.len as i32 + note as i32
    }

    /// The note of the scale that is nearest to `key`; the lower one of two.
    #[must_use]
    pub fn nearest(&self, key: i32) -> i32 {
        let is_in = |key: &i32| self.notes().contains(&(key - self.root).rem_euclid(12));
        (0..12).flat_map(|d| [key - d, key + d]).find(is_in).unwrap_or(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d_dorian() {
        let scale = Scale::new(2, 2);
        assert_eq!([0, 1, 4, 7, -1].map(|d| scale.key(d)), [38, 40, 45, 50, 36]);
        assert_eq!([38, 39, 46, 49].map(|k| scale.nearest(k)), [38, 38, 45, 48]);
        for (i, notes) in NOTES.iter().enumerate() {
            assert!(
                notes[0] == 0 && notes.is_sorted_by(|a, b| a < b) && notes.iter().all(|n| *n < 12),
                "{}",
                SCALES[i]
            );
            let scale = Scale::new(7, i);
            let bits = notes.iter().fold(0, |bits, n| bits | 1 << ((n + 7) % 12));
            assert_eq!(Scale::of(7, bits), Some(scale));
            assert!((-21..21).all(|d| scale.nearest(scale.key(d)) == scale.key(d) && scale.degree(scale.key(d)) == d));
        }
    }
}
