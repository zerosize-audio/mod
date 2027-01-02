//! CHORDS: a progression, or a chord for each key. Every voice goes to the nearest note of the next chord.

use super::{
    Ctx, EVERY_4_BARS, Out, Reach, Start, Stays, Stepper, Trigger, melody, phrase, seed, step,
    voices::{Voice, Voices, gate, look_back, pitch},
};
use crate::{
    chance::Dice,
    param::{Param, Span, Table},
    scale::Scale,
    time::division,
};

const SIZE: usize = 0;
const SPREAD: usize = 1;
const INVERSION: usize = 2;
const COLOUR: usize = 3;
const BASS: usize = 4;
const STRUM: usize = 5;
const GATE: usize = 6;
const LOOSE: usize = 7;
const PLAY: usize = 8;
const STEP: usize = 9;
const VOICING: usize = 10;
const RESET: usize = 11;
const SEED: usize = 12;

const MOST: usize = 16;
const VOICES: usize = 7;

/// What a chord is made of. SCALE takes every second note of the scale.
pub const QUALITIES: [&str; 11] =
    ["SCALE", "MAJ", "MIN", "DIM", "AUG", "SUS 2", "SUS 4", "MAJ 7", "MIN 7", "DOM 7", "MIN 7 B5"];
/// In semitones above the root, without SCALE. What a chord lacks comes an octave higher.
const NOTES: [&[i32]; QUALITIES.len() - 1] = [
    &[0, 4, 7],
    &[0, 3, 7],
    &[0, 3, 6],
    &[0, 4, 8],
    &[0, 2, 7],
    &[0, 5, 7],
    &[0, 4, 7, 11],
    &[0, 3, 7, 10],
    &[0, 4, 7, 10],
    &[0, 3, 6, 10],
];

pub(super) const TABLE: Table = Table {
    single: &[
        Param::new("k1", "SIZE", Span::Whole(1, VOICES as i32), 4.0),
        Param::new("k2", "SPREAD", Span::Percent(100.0), 0.0),
        Param::new("k3", "INVERSION", Span::Whole(-4, 4), 0.0),
        Param::new("k4", "COLOUR", Span::Percent(100.0), 0.0),
        Param::new("k5", "BASS", Span::Percent(100.0), 0.5),
        Param::new("k6", "STRUM", Span::Percent(100.0), 0.0),
        Param::new("k7", "GATE", Span::Percent(100.0), 0.95),
        Param::new("k8", "LOOSE", Span::Percent(100.0), 0.0),
        Param::new("play", "PLAY", Span::Choice(&["SONG", "NOTES"]), 0.0),
        step(division("1/2")),
        Param::new("voicing", "VOICING", Span::Choice(&["NEAREST", "FIXED"]), 0.0),
        phrase(EVERY_4_BARS),
        seed(),
    ],
    each: &[
        Param::new("l", "LENGTH", Span::Whole(0, 16), 0.0),
        Param::new("d", "CHORD", Span::Choice(&["I", "II", "III", "IV", "V", "VI", "VII"]), 0.0),
        Param::new("q", "KIND", Span::Choice(&QUALITIES), 0.0),
        Param::new("t", "SHIFT", Span::Whole(-6, 6), 0.0),
    ],
    times: MOST,
    preset: &[("l1", 2.0), ("l2", 2.0), ("d2", 5.0), ("l3", 2.0), ("d3", 3.0), ("l4", 2.0), ("d4", 4.0)],
};

/// A chord as CHORDS saves it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Chord {
    /// The note of the scale on which it stands, from 0.
    pub degree: i32,
    /// An index into [`QUALITIES`].
    pub quality: usize,
    /// Semitones that the root is away from the scale.
    pub shift: i32,
}

/// Finds out which chord some keys are. The lowest one is the root if there is a choice.
#[must_use]
pub fn chord_of(scale: Scale, keys: &[u8]) -> Option<Chord> {
    let lowest = i32::from(*keys.iter().min()?);
    let classes = |root: i32| {
        let mut all: Vec<_> = keys.iter().map(|k| (i32::from(*k) - root).rem_euclid(12)).collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    let found = classes(0).into_iter().map(|c| lowest + (c - lowest).rem_euclid(12)).collect::<Vec<_>>();
    let mut roots = found;
    roots.sort_unstable();
    let known = roots.iter().find_map(|root| {
        let notes = classes(*root);
        NOTES.iter().position(|n| *n == notes).map(|quality| (*root, quality + 1))
    });
    let (root, quality) = known.unwrap_or((lowest, 0));
    let nearest = scale.nearest(root);
    let degree = scale.degree(nearest).rem_euclid(scale.len() as i32).min(6);
    Some(Chord { degree, quality, shift: root - nearest })
}

/// A chord in its voices, from low to high.
#[derive(Clone, Copy, Default, Debug)]
struct Voiced {
    keys: [i32; VOICES],
    len: usize,
    root: i32,
}

/// How chords are built, with the settings of a step.
struct Builder<'a> {
    values: &'a [f32],
    dice: Dice,
    scale: Scale,
}

impl Builder<'_> {
    fn at(&self, index: usize) -> f32 {
        TABLE.at(self.values, index)
    }

    /// The notes of a chord, stacked on its root.
    fn stacked(&self, number: i64, degree: i32, quality: usize, shift: i32) -> Voiced {
        let size = self.at(SIZE) as usize;
        let mut chord =
            Voiced { len: size, root: self.scale.key(degree + self.scale.len() as i32) + shift, ..Voiced::default() };
        // COLOUR puts the next note of the stack in place of the highest.
        let coloured = size > 2 && self.dice.roll([number, 0, 0]) < self.at(COLOUR);
        for i in 0..size {
            let k = if coloured && i == size - 1 { i + 1 } else { i } as i32;
            chord.keys[i] = match quality.checked_sub(1).map(|q| NOTES[q]) {
                None => self.scale.key(degree + self.scale.len() as i32 + 2 * k) + shift,
                Some(notes) => {
                    let n = notes.len() as i32;
                    chord.root + notes[k.rem_euclid(n) as usize] + 12 * k.div_euclid(n)
                }
            };
        }
        chord
    }

    /// Inverts and spreads it.
    fn laid_out(&self, mut chord: Voiced) -> Voiced {
        let (len, turns) = (chord.len, self.at(INVERSION) as i32);
        let keys = &mut chord.keys[..len];
        keys.sort_unstable();
        for _ in 0..turns.abs() {
            if turns > 0 {
                keys[0] += 12;
            } else {
                keys[len - 1] -= 12;
            }
            keys.sort_unstable();
        }
        let spread = (self.at(SPREAD) * (len / 2) as f32).round() as usize;
        for i in 0..spread {
            keys[2 * i + 1] += 12;
        }
        keys.sort_unstable();
        chord
    }

    /// Puts each note of `chord` where it is nearest to a voice of the one before.
    fn lead(before: &Voiced, mut chord: Voiced) -> Voiced {
        let len = chord.len;
        let mut voices = [None; VOICES];
        let mut taken = [false; VOICES];
        for _ in 0..len {
            let mut best = (i32::MAX, 0, 0, 0);
            for (voice, _) in voices[..len].iter().enumerate().filter(|(_, v)| v.is_none()) {
                let at = before.keys[voice];
                for (note, _) in taken[..len].iter().enumerate().filter(|(_, t)| !**t) {
                    let up = (chord.keys[note] - at).rem_euclid(12);
                    let key = if up > 6 { at + up - 12 } else { at + up };
                    best = best.min(((key - at).abs(), voice, note, key));
                }
            }
            let (_, voice, note, key) = best;
            (voices[voice], taken[note]) = (Some(key), true);
        }
        chord.keys = voices.map(|key| key.unwrap_or(0));
        chord.keys[..len].sort_unstable();
        // Two voices on one key would be one too few.
        for i in 1..len {
            if chord.keys[i] <= chord.keys[i - 1] {
                chord.keys[i] += 12;
            }
        }
        chord
    }

    fn length(&self, number: usize) -> i64 {
        TABLE.each_at(self.values, number, 0) as i64
    }

    /// The steps of the whole progression.
    fn steps(&self) -> i64 {
        (0..MOST).map(|i| self.length(i)).sum()
    }

    fn saved(&self, number: usize) -> Voiced {
        let [degree, quality, shift] = [1, 2, 3].map(|j| TABLE.each_at(self.values, number, j));
        self.stacked(number as i64, degree as i32, quality as usize, shift as i32)
    }

    /// The chord with this number. Those before it decide where its voices are.
    fn chord(&self, number: usize) -> Voiced {
        let plain = self.at(VOICING) > 0.5;
        let mut voiced = Voiced::default();
        for i in (0..=number).filter(|i| self.length(*i) > 0) {
            if plain && i < number {
                continue;
            }
            let chord = self.saved(i);
            voiced = if voiced.len == 0 || plain { self.laid_out(chord) } else { Self::lead(&voiced, chord) };
        }
        voiced
    }

    /// The chord that is played in a step, and how many of its steps are over.
    fn place(&self, n: i64) -> Option<(usize, i64)> {
        let all = self.steps();
        let mut left = n.rem_euclid(all.max(1));
        for i in 0..MOST {
            if left < self.length(i) {
                return Some((i, left));
            }
            left -= self.length(i);
        }
        None
    }

    /// Calls `add` with each note of a chord: key, loudness, and how many of `frames` it is late.
    fn sound(&self, chord: &Voiced, turn: i64, frames: f64, mut add: impl FnMut(u8, f32, i64)) {
        let (strum, loose, bass) = (self.at(STRUM), self.at(LOOSE), self.at(BASS));
        let low = (bass > 0.0).then(|| (36 + chord.root.rem_euclid(12), bass));
        let voices = chord.keys[..chord.len].iter().map(|key| (*key, 0.8));
        let count = chord.len.max(2) - 1;
        for (i, (key, velocity)) in voices.chain(low).enumerate() {
            let (key, place) = (key.clamp(0, 127) as u8, if i == chord.len { 0 } else { i });
            let late = strum * 0.25 * place as f32 / count as f32 + loose * 0.05 * self.dice.roll([turn, i as i64, 1]);
            let velocity = velocity * (1.0 - 0.5 * loose * self.dice.roll([turn, i as i64, 2]));
            add(key, velocity, (f64::from(late) * frames) as i64);
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Chords {
    stepper: Stepper,
    voices: Voices<64>,
    /// The pitch of the root, and of the highest voice.
    ends: Stays<2>,
    change: Trigger,
    at: Option<u8>,
}

impl Chords {
    pub fn at(&self) -> Option<usize> {
        self.at.map(usize::from)
    }

    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        if ctx.at(PLAY) > 0.5 { self.follow(ctx, out) } else { self.go_on(ctx, out) }
    }

    /// Plays the progression.
    fn go_on(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        if ctx.fresh {
            *self = Self::default();
        }
        let grid = ctx.grid(STEP, RESET);
        let Self { stepper, voices, ends, change, at } = self;
        let mut lanes = ends.lanes();
        let mut play = |start: &Start| {
            let builder = Builder { values: ctx.heard, dice: ctx.dice(SEED, start.frame), scale: ctx.shared.scale };
            let Some((number, into)) = builder.place(start.n) else {
                *at = None;
                return true;
            };
            *at = Some(number as u8);
            if into > 0 {
                return false;
            }
            let chord = builder.chord(number);
            change.start(start.frame);
            ends.set(&mut lanes, start.at, [chord.root, chord.keys[chord.len - 1]].map(|key| pitch(key as f32)));
            let length = melody::frames(ctx, &grid, start, builder.length(number) as u16);
            let end = start.frame + gate(ctx.at(GATE), length);
            builder.sound(&chord, start.n, length.min(start.frames * 2.0), |key, velocity, late| {
                voices.add(Voice::new(key, velocity, start.frame + late, end.max(start.frame + late + 1)));
            });
            true
        };
        if ctx.fresh {
            look_back(ctx, &grid, MOST, &mut play);
        }
        stepper.run(ctx, &grid, |start| {
            play(&start);
        });
        voices.run(ctx, out, ctx.moves());
        [out.lanes[0], out.lanes[1]] = lanes;
        out.lanes[3] = change.lane(ctx);
        out.end_with_last();
    }

    /// Turns each key into a chord.
    fn follow(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let Self { voices, ends, change, at, .. } = self;
        *at = None;
        let mut lanes = ends.lanes();
        let builder = Builder { values: ctx.heard, dice: ctx.dice(SEED, 0), scale: ctx.shared.scale };
        let mut play = |key: u8, velocity: f32, i: usize| {
            let scale = ctx.shared.scale;
            let degree = scale.degree(i32::from(key));
            let chord = builder.laid_out(builder.stacked(i64::from(key), degree - scale.len() as i32, 0, 0));
            let frame = ctx.frame + i as i64;
            change.start(frame);
            ends.set(&mut lanes, i, [chord.root, chord.keys[chord.len - 1]].map(|key| pitch(key as f32)));
            let beat = ctx.song.frames(1.0);
            builder.sound(&chord, i64::from(key), beat, |sounds, loud, late| {
                voices.add(Voice::new(sounds, loud * velocity / 0.8, frame + late, i64::MAX).of(key, frame));
            });
        };
        if ctx.fresh && ctx.played {
            (0..128)
                .filter(|k| ctx.held.keys & 1 << k != 0)
                .for_each(|k| play(k, ctx.held.velocity[usize::from(k)], 0));
        }
        for event in ctx.notes.iter().filter(|e| e.on) {
            play(event.key, event.velocity, event.at.into());
        }
        for event in ctx.notes.iter().filter(|e| !e.on) {
            voices.release(event.key, ctx.frame + i64::from(event.at));
        }
        if ctx.fresh {
            voices.again();
        }
        voices.run(ctx, out, true);
        [out.lanes[0], out.lanes[1]] = lanes;
        out.lanes[3] = change.lane(ctx);
        out.end_with_last();
    }

    pub fn reach(&self, ctx: &Ctx<'_>) -> Reach {
        let bar = ctx.song.frames(ctx.song.bar()) as i64;
        if ctx.at(PLAY) > 0.5 {
            return if ctx.played { Reach::both(bar) } else { Reach::NONE };
        }
        self.voices.reach(ctx, ctx.grid(STEP, RESET).step)
    }
}
