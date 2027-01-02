//! Musical time, and the exact frame at which it happens.

/// The length of a note or of some bars.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Division {
    /// On the page.
    pub name: &'static str,
    amount: f64,
    bars: bool,
}

const fn bars(name: &'static str, amount: f64) -> Division {
    Division { name, amount, bars: true }
}

const fn beats(name: &'static str, amount: f64) -> Division {
    Division { name, amount, bars: false }
}

impl Division {
    /// Its length in quarter notes, for bars of this length.
    #[must_use]
    pub fn beats(&self, bar: f64) -> f64 {
        if self.bars { self.amount * bar } else { self.amount }
    }
}

/// From slow to fast. Patches store the names, so one can be added anywhere.
pub const DIVISIONS: [Division; 21] = [
    bars("16 BARS", 16.0),
    bars("8 BARS", 8.0),
    bars("4 BARS", 4.0),
    bars("2 BARS", 2.0),
    bars("1 BAR", 1.0),
    beats("1/2D", 3.0),
    beats("1/2", 2.0),
    beats("1/4D", 1.5),
    beats("1/2T", 4.0 / 3.0),
    beats("1/4", 1.0),
    beats("1/8D", 0.75),
    beats("1/4T", 2.0 / 3.0),
    beats("1/8", 0.5),
    beats("1/16D", 0.375),
    beats("1/8T", 1.0 / 3.0),
    beats("1/16", 0.25),
    beats("1/32D", 0.1875),
    beats("1/16T", 1.0 / 6.0),
    beats("1/32", 0.125),
    beats("1/32T", 1.0 / 12.0),
    beats("1/64", 0.0625),
];

/// The index of a division by its name.
///
/// # Panics
///
/// If there is no such division.
#[must_use]
pub const fn division(name: &str) -> f32 {
    let mut i = 0;
    while i < DIVISIONS.len() {
        let (a, b) = (DIVISIONS[i].name.as_bytes(), name.as_bytes());
        let mut j = 0;
        while j < a.len() && j < b.len() && a[j] == b[j] {
            j += 1;
        }
        if j == a.len() && j == b.len() {
            return i as f32;
        }
        i += 1;
    }
    panic!("there is such a division")
}

/// How beats lie on frames. A straight line, as long as the tempo stays the same.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Song {
    pub rate: f64,
    beats_per_frame: f64,
    offset: f64,
    /// Beats in a bar.
    bar: f64,
}

impl Song {
    pub fn new(rate: f64, tempo: f64, bar: f64) -> Self {
        Self { rate, beats_per_frame: tempo / (60.0 * rate), offset: 0.0, bar }
    }

    /// Follows what the host says about `frame`.
    ///
    /// Every block brings a slightly different rounding error. So the offset between beats and frames moves only in
    /// steps, and only if it is clearly wrong. Each frame then has the same beat however the host cuts its blocks.
    pub fn follow(&mut self, frame: i64, beats: f64, tempo: f64, bar: f64) {
        const STEP: f64 = 1.0 / 65_536.0;
        self.beats_per_frame = tempo / (60.0 * self.rate);
        self.bar = bar;
        let offset = beats - frame as f64 * self.beats_per_frame;
        if offset.abs() < STEP {
            self.offset = 0.0;
        } else if (offset - self.offset).abs() > STEP {
            self.offset = (offset / STEP).round() * STEP;
        }
    }

    pub fn beat(&self, frame: i64) -> f64 {
        frame as f64 * self.beats_per_frame + self.offset
    }

    /// The first frame that is not before `beat`.
    pub fn frame(&self, beat: f64) -> i64 {
        ((beat - self.offset) / self.beats_per_frame - 1e-3).ceil() as i64
    }

    pub fn bar(&self) -> f64 {
        self.bar
    }

    /// In beats.
    pub fn length(&self, division: usize) -> f64 {
        let Division { amount, bars, .. } = DIVISIONS[division.min(DIVISIONS.len() - 1)];
        if bars { amount * self.bar } else { amount }
    }

    pub fn frames(&self, beats: f64) -> f64 {
        beats / self.beats_per_frame
    }
}

/// A step, counted from the start of its phrase. Without phrases, all belong to phrase 0.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
pub(crate) struct Step {
    pub phrase: i64,
    pub n: i64,
}

/// Steps of one length that start again with each phrase.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    pub song: Song,
    /// In beats.
    pub step: f64,
    /// In beats.
    pub phrase: Option<f64>,
    /// Where the second step of each pair starts, 0.5 for the middle.
    pub swing: f64,
}

impl Grid {
    /// Steps in a phrase. The last one may be cut short, and is left out if swing moves it out of the phrase.
    fn count(&self) -> Option<i64> {
        let phrase = self.phrase?;
        let count = ((phrase / self.step - 1e-6).ceil() as i64).max(1);
        let frame = self.song.beats_per_frame;
        Some(if count > 1 && self.within(count - 1) > phrase - 2.0 * frame { count - 1 } else { count })
    }

    /// Where a step starts, in beats from the start of its phrase.
    fn within(&self, n: i64) -> f64 {
        let swing = if n.rem_euclid(2) == 0 { 0.0 } else { 2.0 * self.swing };
        (n.div_euclid(2) as f64 * 2.0 + swing) * self.step
    }

    /// The phrase that is playing at this frame.
    pub fn phrase(&self, frame: i64) -> i64 {
        let Some(length) = self.phrase else { return 0 };
        let near = (self.song.beat(frame) / length).floor() as i64;
        // Rounding may be off by one.
        (near - 1..=near + 1).rev().find(|p| self.song.frame(*p as f64 * length) <= frame).unwrap_or(near)
    }

    pub fn phrase_start(&self, phrase: i64) -> f64 {
        self.phrase.map_or(0.0, |length| phrase as f64 * length)
    }

    pub fn start(&self, step: Step) -> i64 {
        self.song.frame(self.phrase_start(step.phrase) + self.within(step.n))
    }

    /// The step that is playing at this frame.
    pub fn at(&self, frame: i64) -> Step {
        let phrase = self.phrase(frame);
        let beats = self.song.beat(frame) - self.phrase_start(phrase);
        let near = (beats / self.step).floor() as i64;
        let last = self.count().map_or(i64::MAX, |c| c - 1);
        let first = if self.phrase.is_some() { 0 } else { i64::MIN };
        // Swing makes a step start later than `near` says, never earlier.
        let n = (near - 1..=near + 1).rev().find(|n| self.start(Step { phrase, n: *n }) <= frame).unwrap_or(near - 1);
        Step { phrase, n: n.clamp(first, last) }
    }

    pub fn next(&self, step: Step) -> Step {
        match self.count() {
            Some(count) if step.n + 1 >= count => Step { phrase: step.phrase + 1, n: 0 },
            _ => Step { n: step.n + 1, ..step },
        }
    }

    pub fn previous(&self, step: Step) -> Step {
        match self.count() {
            Some(count) if step.n <= 0 => Step { phrase: step.phrase - 1, n: count - 1 },
            _ => Step { n: step.n - 1, ..step },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divisions_go_from_slow_to_fast() {
        let song = Song::new(48_000.0, 120.0, 4.0);
        assert!((1..DIVISIONS.len()).all(|i| song.length(i) < song.length(i - 1)));
        assert_eq!(song.length(division("1/16") as usize), 0.25);
    }

    #[test]
    fn steps_follow_each_other_without_gaps() {
        for (rate, tempo) in [(48_000.0, 120.0), (44_100.0, 97.3), (96_000.0, 173.01)] {
            let song = Song::new(rate, tempo, 4.0);
            for (step, phrase) in
                [(0.25, Some(4.0)), (1.0 / 3.0, Some(4.0)), (0.75, Some(8.0)), (0.75, Some(4.0)), (0.0625, None)]
            {
                for swing in [0.5, 0.6, 0.75] {
                    let grid = Grid { song, step, phrase, swing };
                    let mut at = Step { phrase: if phrase.is_some() { -2 } else { 0 }, n: 0 };
                    for _ in 0..500 {
                        let next = grid.next(at);
                        assert_eq!(grid.previous(next), at);
                        let (from, to) = (grid.start(at), grid.start(next));
                        assert!(from < to, "{at:?} starts at {from}, {next:?} at {to}");
                        assert_eq!([grid.at(from), grid.at(to - 1), grid.at(to)], [at, at, next]);
                        at = next;
                    }
                }
            }
        }
    }

    #[test]
    fn rounding_of_the_host_does_not_matter() {
        let mut song = Song::new(44_100.0, 133.7, 4.0);
        let exact = song;
        for i in 0..1000 {
            let frame = i * 977;
            song.follow(frame, exact.beat(frame) + 1e-9 * (i % 7 - 3) as f64, 133.7, 4.0);
            assert_eq!(song, exact);
        }
        song.follow(0, 100.5, 133.7, 4.0);
        assert!((song.beat(0) - 100.5).abs() < 1e-4, "a real jump is followed");
    }
}
