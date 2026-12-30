//! Curves, glides, limits and resampling.

use serde::{Deserialize, Serialize};

/// The shape a route gives its source.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub enum Shape {
    /// As it is.
    #[default]
    Linear,
    /// Slow start. Keeps the sign.
    Squared,
    /// Slow start and end. Keeps the sign.
    S,
}

/// A shape, and whether it is turned upside down.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Curve {
    /// The shape.
    pub shape: Shape,
    /// Upside down: `-x` for a bipolar source, `1 - x` for a unipolar one.
    pub inverted: bool,
}

impl Curve {
    /// Applies the curve to one value.
    #[must_use]
    pub fn apply(self, x: f32, bipolar: bool) -> f32 {
        let y = match self.shape {
            Shape::Linear => x,
            Shape::Squared => x * x.abs(),
            Shape::S => {
                let x = x.clamp(-1.0, 1.0);
                x * (3.0 * x.abs() - 2.0 * x * x)
            }
        };
        match (self.inverted, bipolar) {
            (false, _) => y,
            (true, true) => -y,
            (true, false) => 1.0 - y,
        }
    }
}

/// Keeps audio within ±`limit`. Up to half of the limit it changes nothing.
#[must_use]
pub fn soft_limit(x: f32, limit: f32) -> f32 {
    let u = (x / limit).abs();
    if u <= 0.5 {
        return x;
    }
    let over = u - 0.5;
    (limit * (0.5 + 0.5 * over / (over + 0.5))).copysign(x)
}

/// What is not a number becomes 0.
pub(crate) fn sane(x: f32) -> f32 {
    if x.is_finite() { x } else { 0.0 }
}

/// Samples from another plugin may be anything. Sources stay within ±1, audio may be louder; anything far beyond that
/// would overflow in a curve or a sum.
pub(crate) fn sane_sample(x: f32) -> f32 {
    const LOUDEST: f32 = 64.0;
    sane(x).clamp(-LOUDEST, LOUDEST)
}

/// Moves to a new value in a straight line.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Glide {
    value: f32,
    target: f32,
    step: f32,
    left: u32,
}

impl Glide {
    pub(crate) fn go(&mut self, target: f32, frames: u32) {
        if target != self.target {
            self.target = target;
            self.left = frames.max(1);
            self.step = (target - self.value) / self.left as f32;
        }
    }

    pub(crate) fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.value = if self.left == 0 { self.target } else { self.value + self.step };
        }
        self.value
    }

    pub(crate) fn is_silent(&self) -> bool {
        self.left == 0 && self.value == 0.0
    }
}

/// Converts between two sample rates with a windowed sinc.
pub(crate) struct Sinc {
    half: usize,
    /// One filter for each of [`PHASES`](Self::PHASES) + 1 fractions, each a multiple of 8 long.
    filters: Vec<f32>,
}

impl Sinc {
    const PHASES: usize = 256;

    /// `None` if the rates are the same: then samples are copied unchanged.
    pub(crate) fn new(from: f64, to: f64) -> Option<Self> {
        (from != to).then(|| {
            use std::f64::consts::PI;
            let cutoff = (to / from).min(1.0) * 0.94;
            let half = ((20.0 / cutoff).ceil() as usize).next_multiple_of(4);
            let weight = |t: f64| {
                let x = (t / half as f64).clamp(-1.0, 1.0);
                let window = 0.42 + 0.5 * (PI * x).cos() + 0.08 * (2.0 * PI * x).cos();
                let phase = PI * cutoff * t;
                window * if phase == 0.0 { 1.0 } else { phase.sin() / phase }
            };
            let filters = (0..=Self::PHASES).flat_map(|phase| {
                let centre = (half - 1) as f64 + phase as f64 / Self::PHASES as f64;
                let filter: Vec<f64> = (0..2 * half).map(|i| weight(i as f64 - centre)).collect();
                let sum: f64 = filter.iter().sum();
                filter.into_iter().map(move |w| (w / sum) as f32)
            });
            Self { half, filters: filters.collect() }
        })
    }

    /// Frames needed before and after a position.
    pub(crate) fn half(&self) -> usize {
        self.half
    }

    /// The value at `samples[half - 1] + fraction`. Reads `2 * half` samples.
    pub(crate) fn at(&self, samples: &[f32], fraction: f32) -> f32 {
        let taps = 2 * self.half;
        let position = fraction * Self::PHASES as f32;
        let phase = (position as usize).min(Self::PHASES - 1);
        let between = position - phase as f32;
        let (low, high) = self.filters[phase * taps..(phase + 2) * taps].split_at(taps);
        // Eight sums side by side, so that the compiler can use vectors.
        let mut sums = [0.0f32; 8];
        let filters = low.as_chunks::<8>().0.iter().zip(high.as_chunks::<8>().0);
        for (x, (low, high)) in samples[..taps].as_chunks::<8>().0.iter().zip(filters) {
            for i in 0..8 {
                sums[i] += x[i] * (low[i] + (high[i] - low[i]) * between);
            }
        }
        sums.iter().sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_keep_their_ends() {
        for shape in [Shape::Linear, Shape::Squared, Shape::S] {
            let curve = Curve { shape, inverted: false };
            for x in [-1.0, 0.0, 1.0] {
                assert_eq!(curve.apply(x, true), x, "{shape:?}");
            }
            let inverted = Curve { shape, inverted: true };
            assert_eq!([0.0, 1.0].map(|x| inverted.apply(x, false)), [1.0, 0.0]);
            assert_eq!([-1.0, 1.0].map(|x| inverted.apply(x, true)), [1.0, -1.0]);
        }
        assert_eq!(Curve { shape: Shape::Squared, inverted: false }.apply(-0.5, true), -0.25);
    }

    #[test]
    fn limiter_is_transparent_then_bounded() {
        assert_eq!(soft_limit(0.5, 1.0), 0.5);
        assert_eq!(soft_limit(-0.9, 2.0), -0.9);
        let mut last = 0.0;
        for i in 1..10_000 {
            let y = soft_limit(i as f32 * 0.01, 1.0);
            assert!(y >= last && y < 1.0 && soft_limit(-i as f32 * 0.01, 1.0) == -y);
            last = y;
        }
    }

    #[test]
    fn glide_arrives_exactly() {
        let mut glide = Glide::default();
        glide.go(0.7, 10);
        let path: Vec<f32> = (0..12).map(|_| glide.next()).collect();
        assert!(path.windows(2).all(|w| w[1] >= w[0]) && path[8] < 0.7);
        assert_eq!(path[9..], [0.7; 3]);
        glide.go(0.0, 5);
        for _ in 0..5 {
            glide.next();
        }
        assert!(glide.is_silent());
    }

    /// RMS after converting a sine, and the RMS of the error against the true sine.
    fn convert(from: f64, to: f64, hz: f64) -> (f64, f64) {
        let sinc = Sinc::new(from, to).unwrap();
        let half = sinc.half();
        let wave = |t: f64| (std::f64::consts::TAU * hz * t).sin();
        let input: Vec<f32> = (0..20_000).map(|i| wave(i as f64 / from) as f32).collect();
        let (mut power, mut error, n) = (0.0, 0.0, 4000);
        for k in 0..n {
            let x = 2000.0 + k as f64 * from / to;
            let i = x.floor() as usize;
            let y = f64::from(sinc.at(&input[i + 1 - half..], x.fract() as f32));
            power += y * y;
            error += (y - wave(x / from)).powi(2);
        }
        ((power / n as f64).sqrt(), (error / n as f64).sqrt())
    }

    #[test]
    fn resampling_is_clean() {
        for (from, to) in [(48_000.0, 44_100.0), (44_100.0, 96_000.0), (121_000.0, 48_000.0), (44_100.0, 48_000.0)] {
            let (_, error) = convert(from, to, 1000.0);
            assert!(error < 1e-3, "{from} to {to}: error {error}");
        }
        // 40 kHz would fold back to 8 kHz at 48 kHz.
        let (alias, _) = convert(121_000.0, 48_000.0, 40_000.0);
        assert!(alias < 1e-3, "alias {alias}");
    }
}
