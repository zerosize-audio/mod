//! ARP: plays the keys that are held, one after the other.

use super::{
    Ctx, EVERY_4_BARS, Out, Reach, Start, Stepper, Trigger, phrase, place, seed, step,
    voices::{Voice, Voices, gate, look_back},
};
use crate::{
    param::{Param, Span, Table},
    time::{Grid, division},
};

const OCTAVES: usize = 0;
const GATE: usize = 1;
const SWING: usize = 2;
const CHANCE: usize = 3;
const RATCHET: usize = 4;
const ROTATE: usize = 5;
const SKIP: usize = 6;
const STRUM: usize = 7;
const STEP: usize = 8;
const LATCH: usize = 9;
const ORDER: usize = 10;
const STARTS: usize = 11;
const RESET: usize = 12;
const SEED: usize = 13;

/// Keys of a chord.
const MOST: usize = 16;
/// Keys of the chord that is saved.
const SAVED: usize = 8;

pub(super) const TABLE: Table = Table {
    single: &[
        Param::new("k1", "OCTAVES", Span::Whole(1, 4), 1.0),
        Param::new("k2", "GATE", Span::Percent(100.0), 0.6),
        Param::new("k3", "SWING", Span::Whole(50, 75), 50.0),
        Param::new("k4", "CHANCE", Span::Percent(100.0), 1.0),
        Param::new("k5", "RATCHET", Span::Whole(1, 8), 1.0),
        Param::new("k6", "ROTATE", Span::Whole(0, 15), 0.0),
        Param::new("k7", "SKIP", Span::Whole(0, 16), 0.0),
        Param::new("k8", "STRUM", Span::Percent(100.0), 0.0),
        step(division("1/16")),
        Param::new("latch", "LATCH", Span::Choice(&["OFF", "ON"]), 0.0),
        Param::new("order", "ORDER", Span::Choice(&["UP", "DOWN", "UP DOWN", "AS PLAYED", "RANDOM", "CHORD"]), 0.0),
        Param::new("starts", "STARTS WITH", Span::Choice(&["NEW CHORD", "PHRASE"]), 0.0),
        phrase(EVERY_4_BARS),
        seed(),
    ],
    each: &[
        Param::new("s", "KEY", Span::Choice(&["OFF", "ON"]), 0.0),
        Param::new("n", "NOTE", Span::Key(0, 127), 60.0),
    ],
    times: SAVED,
    preset: &[],
};

/// The chord that is played, from low to high or in the order in which the keys came.
#[derive(Clone, Copy, Default, Debug)]
struct Hand {
    keys: [u8; MOST],
    len: usize,
}

impl Hand {
    fn add(&mut self, key: u8) {
        if self.len < MOST && !self.keys[..self.len].contains(&key) {
            self.keys[self.len] = key;
            self.len += 1;
        }
    }

    fn remove(&mut self, key: u8) {
        if let Some(i) = self.keys[..self.len].iter().position(|k| *k == key) {
            self.keys.copy_within(i + 1..self.len, i);
            self.len -= 1;
        }
    }

    fn sorted(mut self) -> Self {
        self.keys[..self.len].sort_unstable();
        self
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Arp {
    stepper: Stepper,
    voices: Voices<64>,
    /// What is played now, with LATCH also after it is let go.
    hand: Hand,
    /// What is really held.
    held: Hand,
    velocity: f32,
    /// Steps since the chord began.
    count: i64,
    cycle: Trigger,
}

impl Arp {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let swing = f64::from(ctx.at(SWING)) / 100.0 + ctx.shared.swing - 0.5;
        let grid = Grid { swing: swing.clamp(0.5, 0.75), ..ctx.grid(STEP, RESET) };
        if ctx.fresh && ctx.played {
            (self.hand, self.held, self.velocity) = (Hand::default(), Hand::default(), 0.8);
            for key in (0..128).filter(|k| ctx.held.keys & 1 << k != 0) {
                self.held.add(key);
                self.velocity = ctx.held.velocity[usize::from(key)];
            }
            self.hand = self.held;
        }
        let Self { stepper, voices, count, cycle, .. } = self;
        if ctx.fresh {
            (*voices, *cycle) = Default::default();
            let chord = Chord::new(ctx, self.hand, self.velocity);
            if chord.follows_phrase {
                look_back(ctx, &grid, 64, |start| chord.play(start, start.n, voices, cycle));
            }
            *count = Stepper::before(ctx, &grid).map_or(0, |step| step.n + 1);
        }
        // Steps first hear the keys that came before them, in this tick too.
        let mut starts = [None; super::TICK];
        let mut len = 0;
        stepper.run(ctx, &grid, |start| {
            if let Some(place) = starts.get_mut(len) {
                *place = Some(start);
                len += 1;
            }
        });
        let mut events = ctx.notes.iter().peekable();
        for start in starts.into_iter().flatten() {
            while let Some(event) = events.next_if(|e| usize::from(e.at) <= start.at) {
                self.listen(ctx, *event);
            }
            let chord = Chord::new(ctx, self.hand, self.velocity);
            let n = if chord.follows_phrase { start.n } else { self.count };
            chord.play(&start, n, &mut self.voices, &mut self.cycle);
            self.count += 1;
        }
        for event in events {
            self.listen(ctx, *event);
        }
        self.voices.run(ctx, out, ctx.moves());
        out.lanes[3] = self.cycle.lane(ctx);
        out.end_with_last();
    }

    fn listen(&mut self, ctx: &Ctx<'_>, event: super::Event) {
        let latch = ctx.at(LATCH) > 0.5;
        if event.on {
            if self.held.len == 0 {
                // A new chord.
                (self.hand, self.count) = (Hand::default(), 0);
            }
            self.held.add(event.key);
            self.hand.add(event.key);
            self.velocity = event.velocity;
        } else {
            self.held.remove(event.key);
        }
        if !latch {
            self.hand = self.held;
        }
    }

    pub fn reach(&self, ctx: &Ctx<'_>) -> Reach {
        let reach = self.voices.reach(ctx, ctx.grid(STEP, RESET).step);
        let played = if ctx.played { ctx.song.frames(ctx.song.bar()) as i64 } else { 0 };
        Reach { now: reach.now.max(played), always: reach.always.max(played), cost: 1 }
    }
}

/// The chord with the settings of a tick.
struct Chord<'a> {
    ctx: &'a Ctx<'a>,
    hand: Hand,
    velocity: f32,
    /// The song decides the place in the pattern, not the chord.
    follows_phrase: bool,
}

impl<'a> Chord<'a> {
    fn new(ctx: &'a Ctx<'a>, hand: Hand, velocity: f32) -> Self {
        let mut saved = Hand::default();
        for i in (0..SAVED).filter(|i| ctx.each(*i, 0) > 0.5) {
            saved.add(ctx.each(i, 1) as u8);
        }
        // The chord that is saved plays while no key is held.
        let is_saved = hand.len == 0 && saved.len > 0;
        let (hand, velocity) = if is_saved { (saved, 0.8) } else { (hand, velocity) };
        let hand = if ctx.at(ORDER) as usize == 3 { hand } else { hand.sorted() };
        Self { ctx, hand, velocity, follows_phrase: is_saved || ctx.at(STARTS) > 0.5 }
    }

    /// Plays step `n` of the pattern. Returns whether there is a note.
    fn play(&self, start: &Start, n: i64, voices: &mut Voices<64>, cycle: &mut Trigger) -> bool {
        let (ctx, hand) = (self.ctx, &self.hand);
        if hand.len == 0 {
            return false;
        }
        let (octaves, order, keys) = (ctx.at(OCTAVES) as i64, ctx.at(ORDER) as usize, hand.len as i64);
        let whole = order == 5;
        let length = if whole { octaves } else { keys * octaves };
        let lap = if order == 2 { (2 * length - 2).max(1) } else { length };
        if n.rem_euclid(lap) == 0 {
            cycle.start(start.frame);
        }
        let skip = ctx.at(SKIP) as i64;
        let dice = ctx.dice(SEED, start.frame);
        if skip > 0 && n.rem_euclid(skip) == skip - 1 || dice.roll([n, 0, 0]) >= ctx.at(CHANCE) {
            return false;
        }
        let direction = [0, 1, 2, 0, 3, 0][order];
        let i = place(direction, n + ctx.at(ROTATE) as i64, length, || dice.roll([n, 1, 0]));
        let hits = ctx.at(RATCHET);
        let hit = start.frames / f64::from(hits);
        let mut sounds = false;
        let mut add = |key: u8, octave: i64, late: f64| {
            let key = i64::from(key) + 12 * octave;
            for k in (0..hits as i64).filter(|_| key < 128) {
                let from = start.frame + (k as f64 * hit + late) as i64;
                let end = from + gate(ctx.at(GATE), hit - late);
                voices.add(Voice::new(key as u8, self.velocity, from, end));
                sounds = true;
            }
        };
        if whole {
            let strum = f64::from(ctx.at(STRUM)) * 0.5 * hit / keys as f64;
            for (k, key) in hand.keys[..hand.len].iter().enumerate() {
                add(*key, i, k as f64 * strum);
            }
        } else {
            add(hand.keys[(i % keys) as usize], i / keys, 0.0);
        }
        sounds
    }
}
