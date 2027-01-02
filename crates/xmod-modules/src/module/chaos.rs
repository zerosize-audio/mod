//! CHAOS: systems that follow simple laws and still never repeat.
//!
//! Only additions, multiplications, divisions and roots are used, in steps of a fixed length. The smallest difference in
//! rounding would grow until two computers play something else.

use super::{Ctx, EVERY_4_BARS, OUTPUTS, Out, TICK, phrase, seed, travel::Travel};
use crate::{
    chance::Dice,
    param::{Param, Span, Table},
    patch::Patch,
    time::division,
};

const RATE: usize = 0;
const CHAOS: usize = 1;
const BALANCE: usize = 2;
const SPIN: usize = 3;
const PULL: usize = 4;
const SMOOTH: usize = 5;
const DEPTH: usize = 6;
const OFFSET: usize = 7;
const SYSTEM: usize = 8;
const RESET: usize = 9;
const SEED: usize = 10;

/// Points that move.
pub const BODIES: usize = 3;
/// Steps of the computation in each length of RATE.
const FINE: f64 = 64.0;
/// Without a phrase, everything begins anew after that many. This also limits what a jump costs.
const LONGEST: i64 = 4096;

pub(super) const TABLE: Table = Table {
    single: &[
        Param::new("k1", "RATE", Span::Division, division("1 BAR")),
        Param::new("k2", "CHAOS", Span::Percent(100.0), 0.45),
        Param::new("k3", "BALANCE", Span::Bipolar, 0.0),
        Param::new("k4", "SPIN", Span::Percent(100.0), 0.5),
        Param::new("k5", "PULL", Span::Percent(100.0), 0.3),
        Param::new("k6", "SMOOTH", Span::Percent(100.0), 0.0),
        super::depth(),
        super::offset(),
        Param::new("system", "SYSTEM", Span::Choice(&["THREE BODY", "PENDULUM", "LORENZ", "RÖSSLER"]), 0.0),
        phrase(EVERY_4_BARS),
        seed(),
    ],
    each: &[Param::new("x", "START X", Span::Bipolar, 0.0), Param::new("y", "START Y", Span::Bipolar, 0.0)],
    times: BODIES,
    preset: &[],
};

type Point = [f64; 2];

/// The settings that decide where the bodies go.
#[derive(Clone, Copy, Debug)]
struct Laws {
    system: u8,
    chaos: f64,
    balance: f64,
    spin: f64,
    pull: f64,
    smooth: f64,
    moved: [Point; BODIES],
}

impl Laws {
    fn new(values: &[f32]) -> Self {
        let at = |i: usize| f64::from(TABLE.at(values, i));
        Self {
            system: at(SYSTEM) as u8,
            chaos: at(CHAOS),
            balance: at(BALANCE),
            spin: at(SPIN),
            pull: at(PULL),
            smooth: at(SMOOTH),
            moved: std::array::from_fn(|i| [0, 1].map(|j| f64::from(TABLE.each_at(values, i, j)))),
        }
    }
}

/// A system at one moment.
#[derive(Clone, Copy, Default, Debug)]
struct System {
    /// Places and speeds. The pendulum uses them for angles, and the others for their three numbers.
    place: [Point; BODIES],
    speed: [Point; BODIES],
    /// What is shown, with SMOOTH.
    shown: [Point; BODIES],
    /// Steps for which D stays high.
    close: u8,
}

/// The sine, with the same rounding everywhere.
fn sine(x: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    let x = x - TAU * (x / TAU).round();
    let x = if x > PI / 2.0 {
        PI - x
    } else if x < -PI / 2.0 {
        -PI - x
    } else {
        x
    };
    let y = x * x;
    x * (1.0 - y / 6.0 * (1.0 - y / 20.0 * (1.0 - y / 42.0 * (1.0 - y / 72.0 * (1.0 - y / 110.0)))))
}

fn cosine(x: f64) -> f64 {
    sine(x + std::f64::consts::FRAC_PI_2)
}

/// Keeps a number within ±1 without corners.
fn bounded(x: f64) -> f64 {
    x / (1.0 + x * x).sqrt()
}

impl System {
    fn new(laws: &Laws, dice: Dice) -> Self {
        let chance = |body: usize, which: i64| f64::from(dice.both([body as i64, which, 0]));
        let mut new = Self::default();
        match laws.system {
            0 => {
                // Three in a triangle that turns is regular. CHAOS takes them away from there.
                let turn = chance(0, 9) * std::f64::consts::PI;
                let fast = 0.25 + 0.75 * laws.spin;
                for i in 0..BODIES {
                    let angle = turn + std::f64::consts::TAU * i as f64 / 3.0;
                    let (x, y) = (cosine(angle), sine(angle));
                    let off = [0, 1].map(|j| 0.5 * laws.chaos * chance(i, j) + laws.moved[i][j as usize]);
                    new.place[i] = [0.7 * x + off[0], 0.7 * y + off[1]];
                    new.speed[i] = [-fast * y, fast * x];
                }
            }
            1 => {
                for i in 0..2 {
                    let wide = 0.5 + 2.4 * laws.chaos;
                    new.place[i][0] = wide * (1.0 + 0.2 * chance(i, 0)) + 2.0 * laws.moved[i][0];
                    new.speed[i][0] = 3.0 * (laws.spin - 0.5) * chance(i, 1) + 2.0 * laws.moved[i][1];
                }
            }
            system => {
                let wide = if system == 2 { 8.0 } else { 4.0 };
                let middle = if system == 2 { 24.0 } else { 0.5 };
                new.place[0] = [0, 1].map(|j| wide * (chance(0, j) + laws.moved[0][j as usize]) + 0.1);
                new.place[1][0] = middle;
            }
        }
        new.shown = new.points(laws).0;
        new
    }

    /// What the page and the outputs show, and whether two of them are close.
    fn points(&self, laws: &Laws) -> ([Point; BODIES], bool) {
        let p = &self.place;
        match laws.system {
            0 => {
                let far = |a: Point, b: Point| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
                let close = far(p[0], p[1]).min(far(p[1], p[2])).min(far(p[0], p[2])) < 0.09;
                (p.map(|p| p.map(|x| bounded(1.1 * x))), close)
            }
            1 => {
                let share = 0.5 + 0.2 * laws.balance;
                let one = [share * sine(p[0][0]), -share * cosine(p[0][0])];
                let rest = 1.0 - share;
                let two = [one[0] + rest * sine(p[1][0]), one[1] - rest * cosine(p[1][0])];
                // The third is where the two arms would meet if they were folded.
                let close = two[0].abs() < 0.08;
                ([one, two, [two[1], sine(p[1][0] - p[0][0])]], close)
            }
            system => {
                let ([x, y], z) = (p[0], p[1][0]);
                let (wide, z) = if system == 2 { (18.0, (z - 25.0) / 18.0) } else { (9.0, z / 8.0 - 0.5) };
                let wide = wide * (0.7 + 0.6 * laws.pull);
                let [x, y] = [x / wide, y / wide];
                let all = [[x, z], [y, x], [z, y]].map(|p| p.map(bounded));
                (all, if system == 2 { x.abs() < 0.06 } else { z > 0.3 })
            }
        }
    }

    fn step(&mut self, laws: &Laws) {
        match laws.system {
            0 => self.fall(laws),
            1 => self.swing(laws),
            2 => self.flow(laws, 0.012, |[x, y, z], laws| {
                let (sigma, rho) = (10.0 + 4.0 * laws.balance, 24.5 + 30.0 * laws.chaos);
                [sigma * (y - x), x * (rho - z) - y, x * y - 8.0 / 3.0 * z]
            }),
            _ => self.flow(laws, 0.1, |[x, y, z], laws| {
                let (a, c) = (0.2 + 0.05 * laws.balance, 2.6 + 5.0 * laws.chaos);
                [-y - z, x + a * y, 0.2 + z * (x - c)]
            }),
        }
        let (points, close) = self.points(laws);
        let part = 1.0 / (1.0 + 30.0 * laws.smooth * laws.smooth);
        for (shown, point) in self.shown.iter_mut().zip(points) {
            (0..2).for_each(|j| shown[j] += part * (point[j] - shown[j]));
        }
        self.close = if close { 4 } else { self.close.saturating_sub(1) };
    }

    /// Bodies that attract each other.
    fn fall(&mut self, laws: &Laws) {
        const PARTS: usize = 2;
        const TIME: f64 = 0.075 / PARTS as f64;
        let mass = [1.0 + 0.8 * laws.balance, 1.0, 1.0 - 0.8 * laws.balance].map(|m| 0.45 * m);
        // Nothing may fly away, so there is always some pull.
        let pull = 0.15 + 1.5 * laws.pull;
        for _ in 0..PARTS {
            let place = self.place;
            for (i, speed) in self.speed.iter_mut().enumerate() {
                let mut force = place[i].map(|x| -pull * x);
                for j in (0..BODIES).filter(|j| *j != i) {
                    let d = [place[j][0] - place[i][0], place[j][1] - place[i][1]];
                    let square = d[0] * d[0] + d[1] * d[1] + 0.03;
                    let near = mass[j] / (square * square.sqrt());
                    (0..2).for_each(|k| force[k] += near * d[k]);
                }
                (0..2).for_each(|k| speed[k] = (speed[k] + TIME * force[k]).clamp(-8.0, 8.0));
            }
            for (place, speed) in self.place.iter_mut().zip(&self.speed) {
                (0..2).for_each(|k| place[k] = (place[k] + TIME * speed[k]).clamp(-8.0, 8.0));
            }
        }
    }

    /// A pendulum that hangs from another.
    fn swing(&mut self, laws: &Laws) {
        const PARTS: usize = 4;
        const TIME: f64 = 0.1 / PARTS as f64;
        let gravity = 0.6 + 2.0 * laws.pull;
        // Masses and lengths, which BALANCE moves from one to the other.
        let (m1, m2) = (1.0 + 0.6 * laws.balance, 1.0 - 0.6 * laws.balance);
        let (l1, l2) = (1.0 + 0.4 * laws.balance, 1.0 - 0.4 * laws.balance);
        for _ in 0..PARTS {
            let ([a, b], [v, w]) = ([0, 1].map(|i| self.place[i][0]), [0, 1].map(|i| self.speed[i][0]));
            let (sin, cos) = (sine(a - b), cosine(a - b));
            let all = 2.0 * m1 + m2 - m2 * cosine(2.0 * (a - b));
            let turn = -gravity * (2.0 * m1 + m2) * sine(a)
                - m2 * gravity * sine(a - 2.0 * b)
                - 2.0 * sin * m2 * (w * w * l2 + v * v * l1 * cos);
            let other = 2.0 * sin * (v * v * l1 * (m1 + m2) + gravity * (m1 + m2) * cosine(a) + w * w * l2 * m2 * cos);
            let turns = [turn / (l1 * all), other / (l2 * all)];
            for i in 0..2 {
                self.speed[i][0] = (self.speed[i][0] + TIME * turns[i]).clamp(-8.0, 8.0);
                self.place[i][0] += TIME * self.speed[i][0];
            }
        }
    }

    /// Three numbers that change each other, in four steps of Runge and Kutta.
    fn flow(&mut self, laws: &Laws, time: f64, change: fn([f64; 3], &Laws) -> [f64; 3]) {
        let time = time * (0.5 + laws.spin);
        let now = [self.place[0][0], self.place[0][1], self.place[1][0]];
        let after = |d: [f64; 3], t: f64| std::array::from_fn(|i| now[i] + t * d[i]);
        let a = change(now, laws);
        let b = change(after(a, time / 2.0), laws);
        let c = change(after(b, time / 2.0), laws);
        let d = change(after(c, time), laws);
        let next: [f64; 3] =
            std::array::from_fn(|i| (now[i] + time / 6.0 * (a[i] + 2.0 * (b[i] + c[i]) + d[i])).clamp(-200.0, 200.0));
        self.place[0] = [next[0], next[1]];
        self.place[1][0] = next[2];
    }
}

/// Where the bodies of a CHAOS are at each of `beats`, which are counted from the start of its phrase and go up. Each is
/// within ±1. `bar` is the length of a bar in quarter notes, and `section` counts what NEW SEED EVERY does. Empty if the
/// slot has another module.
#[must_use]
pub fn orbits(
    patch: &Patch,
    slot: usize,
    bar: f64,
    section: u64,
    beats: impl IntoIterator<Item = f64>,
) -> Vec<[[f32; 2]; BODIES]> {
    let Some(module) = patch.slots.get(slot).and_then(Option::as_ref).filter(|m| m.kind == super::Kind::Chaos) else {
        return Vec::new();
    };
    let length = crate::time::Song::new(1000.0, 120.0, bar).length(TABLE.at(&module.values, RATE) as usize);
    let (laws, dice) = (Laws::new(&module.values), patch.dice(slot, SEED, section));
    let mut orbit = Orbit::default();
    let point = |beat: f64| {
        orbit.go(&laws, dice, 0, beat / length * FINE);
        orbit.shown
    };
    beats.into_iter().map(point).collect()
}

/// A system on its way.
#[derive(Clone, Copy, Default, Debug)]
struct Orbit {
    /// What it was started with: the chance, the phrase, and how often it began anew in there.
    key: Option<([u64; 4], i64, i64)>,
    step: i64,
    before: System,
    now: System,
    /// Where the bodies are between the two.
    shown: [[f32; 2]; BODIES],
}

impl Orbit {
    /// Goes to a step, which may lie between two.
    fn go(&mut self, laws: &Laws, dice: Dice, phrase: i64, to: f64) {
        let whole = to.floor() as i64;
        let (lap, step) = (whole.div_euclid(LONGEST), whole.rem_euclid(LONGEST) + 1);
        let key = Some((dice.of, phrase, lap));
        if self.key != key || step < self.step {
            let now = System::new(laws, dice);
            *self = Self { key, step: 0, before: now, now, shown: self.shown };
        }
        while self.step < step {
            self.before = self.now;
            self.now.step(laws);
            self.step += 1;
        }
        let part = to - to.floor();
        self.shown = std::array::from_fn(|i| {
            [0, 1].map(|j| {
                let [a, b] = [&self.before, &self.now].map(|system| system.shown[i][j]);
                (a + (b - a) * part) as f32
            })
        });
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Chaos {
    travel: Travel,
    orbit: Orbit,
}

impl Chaos {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        let way = self.travel.run(ctx, ctx.phrase(RESET), false);
        let length = ctx.song.length(ctx.at(RATE) as usize);
        let (laws, dice) = (Laws::new(ctx.heard), ctx.dice(SEED, ctx.frame));
        let (depth, offset) = (ctx.at(DEPTH), ctx.at(OFFSET));
        let level = |x: f32| (offset + depth * x).clamp(-1.0, 1.0);
        if ctx.fresh {
            self.orbit = Orbit::default();
            self.orbit.go(&laws, dice, way.phrase, way.at[0] / length * FINE);
            self.orbit.shown.iter().zip(&mut out.ends).for_each(|(body, end)| *end = level(body[0]));
        }
        if way.new && way.torn.is_some() {
            // A reset begins the orbits anew, like a phrase.
            self.orbit.key = None;
        }
        self.orbit.go(&laws, dice, way.phrase, way.to / length * FINE);
        for (i, body) in self.orbit.shown.iter().enumerate() {
            out.line(i, level(body[0]));
        }
        let close = self.orbit.before.close > 0;
        out.lanes[OUTPUTS - 1] = [f32::from(u8::from(close && ctx.moves())); TICK];
        out.ends[OUTPUTS - 1] = out.lanes[OUTPUTS - 1][0];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sine_is_one() {
        for i in -1000..1000 {
            let x = f64::from(i) * 0.037;
            assert!((sine(x) - x.sin()).abs() < 1e-6 && (cosine(x) - x.cos()).abs() < 1e-6, "{x}");
        }
    }
}
