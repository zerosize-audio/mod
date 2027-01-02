//! Everything that can be set, and what its numbers mean.
//!
//! All values are stored from 0 to 1, so that the matrix, RANDOM and the host can treat them alike. A [`Span`] turns
//! them into what the module works with and what the page shows.

use crate::{scale::KEYS, time::DIVISIONS};

/// The name of a key, such as `C#4`.
#[must_use]
pub fn key_name(key: u8) -> String {
    format!("{}{}", KEYS[usize::from(key % 12)], i32::from(key / 12) - 1)
}

/// The key of a name.
fn key_of(text: &str) -> Option<u8> {
    (0..128).find(|key| key_name(*key) == text)
}

/// What a value from 0 to 1 stands for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Span {
    /// 0 to this many percent.
    Percent(f32),
    /// −1 to 1.
    Bipolar,
    /// Turns, up to this many. Shown in degrees.
    Turns(f32),
    /// Hertz, from the first to the second, each octave as wide as the others.
    Hertz(f32, f32),
    /// Seconds, up to this many. 0 is 0.
    Seconds(f32),
    /// Decibels, from the first to the second.
    Decibels(f32, f32),
    /// A key of MIDI, from the first to the second. 60 is C4.
    Key(u8, u8),
    /// An index into [`DIVISIONS`], from slow to fast.
    Division,
    /// Whole numbers, with both ends.
    Whole(i32, i32),
    /// One of several words.
    Choice(&'static [&'static str]),
}

impl Span {
    /// The number of different values, if it moves in steps.
    #[must_use]
    pub const fn steps(self) -> Option<usize> {
        match self {
            Self::Division => Some(DIVISIONS.len()),
            Self::Whole(low, high) => Some((high - low) as usize + 1),
            Self::Key(low, high) => Some((high - low) as usize + 1),
            Self::Choice(words) => Some(words.len()),
            _ => None,
        }
    }

    /// What `x`, from 0 to 1, stands for. Anything that moves in steps gives the nearest of them; choices and divisions
    /// give their index.
    #[must_use]
    pub fn at(self, x: f32) -> f32 {
        match self {
            Self::Percent(most) => x * most / 100.0,
            Self::Bipolar => 2.0 * x - 1.0,
            Self::Turns(most) => x * most,
            Self::Hertz(low, high) => low * (high / low).powf(x),
            Self::Seconds(most) => most * x * x * x,
            Self::Decibels(low, high) => low + (high - low) * x,
            Self::Whole(low, _) => low as f32 + self.nearest(x),
            Self::Key(low, _) => f32::from(low) + self.nearest(x),
            Self::Division | Self::Choice(_) => self.nearest(x),
        }
    }

    fn nearest(self, x: f32) -> f32 {
        self.steps().map_or(x, |n| (x * (n - 1) as f32).round())
    }

    /// The value from 0 to 1 that stands for `y`: the inverse of [`at`](Self::at).
    #[must_use]
    pub fn from(self, y: f32) -> f32 {
        let last = self.steps().map_or(1.0, |n| (n - 1).max(1) as f32);
        let x = match self {
            Self::Percent(most) => y * 100.0 / most,
            Self::Bipolar => f32::midpoint(y, 1.0),
            Self::Turns(most) => y / most,
            Self::Hertz(low, high) => (y / low).ln() / (high / low).ln(),
            Self::Seconds(most) => (y / most).cbrt(),
            Self::Decibels(low, high) => (y - low) / (high - low),
            Self::Whole(low, _) => (y - low as f32) / last,
            Self::Key(low, _) => (y - f32::from(low)) / last,
            Self::Division | Self::Choice(_) => y / last,
        };
        if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 }
    }

    /// The same value, on the nearest step if it moves in steps. Set nothing but these, as only the step is saved.
    #[must_use]
    pub fn snap(self, x: f32) -> f32 {
        if self.steps().is_some() { self.from(self.at(x)) } else { x.clamp(0.0, 1.0) }
    }

    /// As the page shows it.
    #[must_use]
    pub fn text(self, x: f32) -> String {
        let y = self.at(x);
        match self {
            Self::Percent(_) | Self::Bipolar => format!("{:.0}", (y * 100.0).round() + 0.0),
            Self::Turns(_) => format!("{:.0}°", y * 360.0),
            Self::Hertz(..) if y >= 1000.0 => format!("{:.2} KHZ", y / 1000.0),
            Self::Hertz(..) if y >= 10.0 => format!("{y:.1} HZ"),
            Self::Hertz(..) => format!("{y:.2} HZ"),
            Self::Seconds(_) if y >= 1.0 => format!("{y:.2} S"),
            Self::Seconds(_) if (5e-5..0.00995).contains(&y) => format!("{:.1} MS", y * 1000.0),
            Self::Seconds(_) => format!("{:.0} MS", y * 1000.0),
            Self::Decibels(..) => format!("{:.0} DB", y.round() + 0.0),
            Self::Whole(..) => format!("{y:.0}"),
            Self::Key(..) => key_name(y as u8),
            Self::Division => DIVISIONS[y as usize].name.to_owned(),
            Self::Choice(words) => words[y as usize].to_owned(),
        }
    }

    /// The value from 0 to 1 that a typed text stands for, as [`text`](Self::text) writes it or without its unit. `None`
    /// if it means nothing.
    #[must_use]
    pub fn read(self, text: &str) -> Option<f32> {
        let text = text.trim().to_uppercase();
        let named = |mut names: Box<dyn Iterator<Item = &'static str>>| names.position(|name| name == text);
        let index = match self {
            Self::Division => Some(named(Box::new(DIVISIONS.iter().map(|d| d.name)))?),
            Self::Choice(words) => Some(named(Box::new(words.iter().copied()))?),
            Self::Key(low, high) if let Some(key) = key_of(&text) => {
                return Some(self.from(f32::from(key.clamp(low, high))));
            }
            _ => None,
        };
        if let Some(index) = index {
            return Some(self.from(index as f32));
        }
        let digits = text.trim_end_matches(|c: char| !c.is_ascii_digit() && c != '.');
        let (number, unit) = (digits.parse::<f32>().ok().filter(|y| y.is_finite())?, text[digits.len()..].trim());
        let y = match (self, unit) {
            (Self::Percent(_) | Self::Bipolar, "" | "%") => number / 100.0,
            (Self::Turns(_), "" | "°") => number / 360.0,
            (Self::Hertz(..), "" | "HZ")
            | (Self::Seconds(_), "S")
            | (Self::Whole(..) | Self::Key(..), "")
            | (Self::Decibels(..), "" | "DB") => number,
            (Self::Hertz(..), "KHZ") => number * 1000.0,
            (Self::Seconds(_), "" | "MS") => number / 1000.0,
            _ => return None,
        };
        Some(self.snap(self.from(y)))
    }
}

/// One thing that can be set. Each is also a destination of the matrix.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Param {
    /// Permanent name: patches store it.
    pub id: &'static str,
    /// Name on the page.
    pub name: &'static str,
    /// What its values mean.
    pub span: Span,
    /// The value of a new module, from 0 to 1.
    pub start: f32,
}

impl Param {
    /// One whose start is given in the numbers of its span.
    #[must_use]
    pub const fn new(id: &'static str, name: &'static str, span: Span, start: f32) -> Self {
        Self { id, name, span, start }
    }
}

/// All that a module has: single parameters, and some that every step has.
#[derive(Clone, Copy, Debug)]
pub struct Table {
    /// The eight knobs come first.
    pub single: &'static [Param],
    /// What each step has.
    pub each: &'static [Param],
    /// How many steps there are.
    pub times: usize,
    /// What a new module has for some of the steps, by id.
    pub preset: &'static [(&'static str, f32)],
}

impl Table {
    /// One without steps.
    #[must_use]
    pub const fn new(single: &'static [Param]) -> Self {
        Self { single, each: &[], times: 0, preset: &[] }
    }

    /// How many values there are.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.single.len() + self.each.len() * self.times
    }

    /// Whether there is nothing to set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The parameter at this index, and its step, counted from 0.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<(&'static Param, Option<usize>)> {
        if let Some(param) = self.single.get(index) {
            return Some((param, None));
        }
        let rest = index - self.single.len();
        let step = rest.checked_div(self.each.len()).filter(|s| *s < self.times)?;
        Some((&self.each[rest % self.each.len()], Some(step)))
    }

    /// The id at this index. Steps count from 1: `n12` is the note of the twelfth.
    #[must_use]
    pub fn id(&self, index: usize) -> Option<String> {
        self.get(index).map(|(param, step)| match step {
            None => param.id.to_owned(),
            Some(step) => format!("{}{}", param.id, step + 1),
        })
    }

    /// The index of an id.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<usize> {
        if let Some(i) = self.single.iter().position(|p| p.id == id) {
            return Some(i);
        }
        self.each.iter().enumerate().find_map(|(j, param)| {
            let number = id.strip_prefix(param.id)?;
            let step: usize = number.parse().ok()?;
            let plain = !number.starts_with(['0', '+']) && (1..=self.times).contains(&step);
            plain.then(|| self.single.len() + (step - 1) * self.each.len() + j)
        })
    }

    /// The value of a single parameter, in the numbers of its span.
    pub(crate) fn at(&self, values: &[f32], index: usize) -> f32 {
        self.single[index].span.at(values[index])
    }

    /// The value of the parameter `j` of a step.
    pub(crate) fn each_at(&self, values: &[f32], step: usize, j: usize) -> f32 {
        self.each[j].span.at(values[self.single.len() + step * self.each.len() + j])
    }

    /// The values of a new module.
    #[must_use]
    pub fn start(&self) -> Vec<f32> {
        let mut values: Vec<_> =
            (0..self.len()).filter_map(|i| self.get(i)).map(|(p, _)| p.span.from(p.start)).collect();
        for (id, value) in self.preset {
            if let Some(i) = self.find(id)
                && let Some((param, _)) = self.get(i)
            {
                values[i] = param.span.from(*value);
            }
        }
        values
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_go_both_ways() {
        let spans = [
            Span::Percent(200.0),
            Span::Bipolar,
            Span::Turns(0.5),
            Span::Hertz(0.01, 5000.0),
            Span::Seconds(10.0),
            Span::Division,
            Span::Decibels(-60.0, 24.0),
            Span::Key(0, 127),
            Span::Key(24, 96),
            Span::Whole(-21, 21),
            Span::Choice(&["A", "B", "C"]),
            Span::Choice(&["ONLY"]),
        ];
        for span in spans {
            for i in 0..=100 {
                let y = span.at(i as f32 / 100.0);
                let again = span.at(span.from(y));
                assert!((again - y).abs() <= 1e-4 * y.abs().max(1.0), "{span:?}: {y} became {again}");
                assert_ne!(span.text(i as f32 / 100.0), "");
            }
        }
        assert_eq!(Span::Bipolar.text(0.499), "0", "not -0");
    }

    #[test]
    fn what_a_span_writes_it_can_read() {
        let spans = [
            Span::Percent(200.0),
            Span::Bipolar,
            Span::Turns(0.5),
            Span::Hertz(0.01, 5000.0),
            Span::Seconds(10.0),
            Span::Division,
            Span::Decibels(-60.0, 24.0),
            Span::Key(0, 127),
            Span::Key(24, 96),
            Span::Whole(-21, 21),
            Span::Choice(&["A", "THERE AND BACK", "C"]),
        ];
        for span in spans {
            for i in 0..=100 {
                let text = span.text(i as f32 / 100.0);
                let read = span.read(&text).unwrap_or_else(|| panic!("{span:?} reads {text}"));
                assert_eq!(span.text(read), text, "{span:?}");
            }
            for wrong in ["", "X", "-", "1 LB", "NAN", "INF"] {
                assert_eq!(span.read(wrong), None, "{span:?} reads {wrong}");
            }
        }
        assert_eq!(Span::Seconds(20.0).read("1.5 s").map(|x| Span::Seconds(20.0).text(x)), Some("1.50 S".into()));
        assert_eq!(Span::Percent(100.0).read("250"), Some(1.0), "the nearest that there is");
    }
}
