//! Where a module is in its curve: with the song, since a note or a reset, or as far as a clock has counted.

use super::{Ctx, Input, Pulses, Reach, TICK};
use crate::time::Grid;

/// A clock's pulse stands for a sixteenth.
const PULSE: f64 = 0.25;

/// Beats since the phrase, the note or the reset began.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Travel {
    /// A note or a reset has taken it away from the song, at this frame.
    torn: Option<i64>,
    phrase: i64,
    last: f64,
    pulses: Pulses,
}

/// The way of one tick.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Way {
    /// Beats at each frame.
    pub at: [f64; TICK],
    /// Beats at the first frame of the next tick, if nothing begins again there.
    pub to: f64,
    /// The number of the phrase at the end of the tick.
    pub phrase: i64,
    /// A note or a reset started it, and when.
    pub torn: Option<i64>,
    /// Something began again in this tick.
    pub new: bool,
}

/// A reset or a note may have started it: about a bar is enough to find the last one.
pub(super) fn reach(ctx: &Ctx<'_>, cost: i64) -> Reach {
    let started = ctx.played || ctx.input(Input::Reset).is_some();
    let reach = if started { Reach::both(ctx.song.frames(ctx.song.bar()) as i64) } else { Reach::NONE };
    Reach { cost, ..reach }
}

impl Travel {
    /// Goes on for a tick. If `by_note`, notes begin it again and phrases do not.
    pub fn run(&mut self, ctx: &Ctx<'_>, phrase: Option<f64>, by_note: bool) -> Way {
        let grid = Grid { song: ctx.song, step: 1.0, phrase: phrase.filter(|_| !by_note), swing: 0.5 };
        let end = ctx.frame + TICK as i64;
        let goes_on = by_note && !ctx.played && self.torn.is_some();
        if ctx.fresh && !goes_on {
            *self = Self { last: self.last, ..Self::default() };
        }
        if ctx.fresh || self.torn.is_none() {
            self.phrase = grid.phrase(ctx.frame);
        }

        let mut new = None;
        if let Some(lane) = ctx.input(Input::Reset) {
            new = lane.iter().enumerate().filter(|(_, x)| self.pulses.reset.rises(**x)).map(|(i, _)| i).last();
        }
        if by_note {
            new = new.max(ctx.notes.iter().filter(|e| e.on).map(|e| usize::from(e.at)).max());
        }

        let mut way =
            Way { at: [self.last; TICK], to: self.last, phrase: self.phrase, torn: self.torn, new: new.is_some() };
        if let Some(clock) = ctx.input(Input::Clock) {
            let pulse = ctx.song.frames(PULSE);
            for (i, x) in clock.iter().enumerate() {
                if new == Some(i) {
                    self.pulses = Pulses { count: 0, ..self.pulses };
                }
                self.pulses.next(*x, pulse);
                way.at[i] = self.pulses.position() * PULSE;
            }
            self.last = way.at[TICK - 1];
            return Way { to: self.last, phrase: 0, ..way };
        }
        if !ctx.playing && !by_note {
            return Way { new: false, ..way };
        }

        let beats = ctx.song.frames(1.0);
        let at = |torn: Option<i64>, phrase: i64, frame: i64| match torn {
            Some(start) => (frame - start) as f64 / beats,
            None => ctx.song.beat(frame) - grid.phrase_start(phrase),
        };
        let mut i = 0;
        let mut go = |this: &Self, until: usize| {
            for (frame, beats) in (ctx.frame..).zip(&mut way.at).take(until).skip(i) {
                *beats = at(this.torn, this.phrase, frame);
            }
            i = until;
        };
        // With a new phrase, everything starts again.
        let phrase = grid.phrase(end - 1);
        let begins = (phrase != self.phrase)
            .then(|| (ctx.song.frame(grid.phrase_start(phrase)) - ctx.frame).clamp(0, TICK as i64 - 1) as usize);
        let mut changes = [(new, true), (begins, false)];
        changes.sort_unstable();
        for (at, torn) in changes {
            let Some(at) = at else { continue };
            go(self, at);
            if torn {
                self.torn = Some(ctx.frame + at as i64);
            } else {
                (self.torn, self.phrase) = (None, phrase);
            }
        }
        go(self, TICK);
        self.last = at(self.torn, self.phrase, end);
        Way { to: self.last, phrase: self.phrase, torn: self.torn, new: new.is_some() || begins.is_some(), ..way }
    }
}
