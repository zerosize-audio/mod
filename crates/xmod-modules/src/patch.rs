//! A patch: what is in the slots, and what moves what. This is what the pages edit and what is saved.

use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use zerosize_xmod::Curve;

use crate::{
    chance::Dice,
    midi::{Controller, MIDI_INS, MIDI_OUTS, NoteOut},
    module::{Formula, Kind, OUTPUTS, PHRASES},
    param::{Param, Span, Table},
    scale::{KEYS, SCALES, Scale},
};

/// How many modules there can be.
pub const SLOTS: usize = 16;
/// Knobs of a module. They are the first of its settings.
pub const KNOBS: usize = 8;
/// How many routes a patch can have.
pub const ROUTES: usize = 128;
/// Values that the user turns by hand, or the host.
pub const MACROS: usize = 4;
/// Inputs through which other plugins reach every setting.
pub const INS: usize = 4;

/// Settings that concern all modules.
pub static ALL: Table = Table::new(&[
    Param::new("swing", "SWING", Span::Whole(50, 75), 50.0),
    Param::new("key", "KEY", Span::Choice(&KEYS), 0.0),
    Param::new("scale", "SCALE", Span::Choice(&SCALES), 1.0),
    Param::new("seed", "SEED", Span::Whole(0, 9999), 0.0),
    Param::new("new_seed", "NEW SEED EVERY", Span::Choice(&PHRASES), 0.0),
    Param::new("follow", "SCALE IS", Span::Choice(&["FIXED", "FOLLOWS KEYS", "FOLLOWS CHORD"]), 0.0),
]);

/// What plays the notes that a module takes.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotesFrom {
    /// Nothing.
    #[default]
    Off,
    /// Keys: what the host sends.
    Keys,
    /// The module in this slot, counted from 0.
    Slot(u8),
}

/// A module in a slot.
#[derive(Clone, PartialEq, Debug)]
pub struct Slot {
    /// Its type.
    pub kind: Kind,
    /// As the user calls it.
    pub name: String,
    /// All settings, from 0 to 1, in the order of [`Kind::table`].
    pub values: Vec<f32>,
    /// What plays it.
    pub notes: NotesFrom,
    /// Output A is heard. For FOLLOW, it is the sound that it listens to.
    pub monitor: bool,
    /// What the outputs of FORMULA are. Empty for the others.
    pub formulas: [Formula; OUTPUTS],
    /// As the user calls the knobs of FORMULA. Without one, a knob has the name of its table.
    pub knob_names: [String; KNOBS],
}

impl Slot {
    /// A new module.
    #[must_use]
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            name: kind.name().to_owned(),
            values: kind.table().start(),
            notes: if kind.needs_notes() { NotesFrom::Keys } else { NotesFrom::Off },
            monitor: false,
            formulas: if kind == Kind::Formula {
                ["sin(beat / 4)", "curve(vel, k1) * gate", "", ""].map(Formula::new)
            } else {
                Default::default()
            },
            knob_names: Default::default(),
        }
    }

    /// Sets what `id` names, in the numbers that the page shows. For choices, this is the index. Returns whether there is
    /// such a setting.
    pub fn set(&mut self, id: &str, value: f32) -> bool {
        set(self.kind, &mut self.values, id, value)
    }

    /// The same, for building a patch in code.
    ///
    /// # Panics
    ///
    /// If there is no such setting.
    #[must_use]
    pub fn with(mut self, id: &str, value: f32) -> Self {
        assert!(self.set(id, value), "{} has no {id}", self.kind.name());
        self
    }
}

fn set(kind: Kind, values: &mut [f32], id: &str, value: f32) -> bool {
    let Some(index) = kind.table().find(id) else { return false };
    let Some(span) = kind.span(index, values) else { return false };
    values[index] = span.snap(span.from(value));
    true
}

/// Where a route starts. Numbers count from 0 here, and from 1 in the text.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum RouteFrom {
    /// An output of a slot.
    Slot(u8, u8),
    /// A macro.
    Macro(u8),
    /// What another plugin sends to an input.
    In(u8),
    /// A controller, by its place in [`Patch::midi`].
    Midi(u8),
}

/// Where a route ends.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum RouteTo {
    /// A setting of a slot by its id, or an [`Input`](crate::Input) by its.
    Slot(u8, String),
    /// A macro.
    Macro(u8),
    /// One of [`ALL`].
    All(String),
}

/// A name of something that there is not.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Unknown(String);

impl Unknown {
    pub(crate) fn new(text: &str) -> Self {
        Self(text.to_owned())
    }
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "there is no {:?}", self.0)
    }
}

impl std::error::Error for Unknown {}

/// A number after `prefix`, from 1 to `most`. Returns it counted from 0.
fn number(text: &str, prefix: &str, most: usize) -> Option<u8> {
    let n: usize = text.strip_prefix(prefix)?.parse().ok()?;
    (1..=most).contains(&n).then(|| (n - 1) as u8)
}

impl FromStr for RouteFrom {
    type Err = Unknown;

    fn from_str(text: &str) -> Result<Self, Unknown> {
        let slot = || {
            let (slot, output) = text.split_once('.')?;
            let output = ["a", "b", "c", "d"].iter().position(|o| *o == output)?;
            Some(Self::Slot(number(slot, "slot", SLOTS)?, output as u8))
        };
        slot()
            .or_else(|| number(text, "macro", MACROS).map(Self::Macro))
            .or_else(|| number(text, "in", INS).map(Self::In))
            .or_else(|| number(text, "midi", MIDI_INS).map(Self::Midi))
            .ok_or_else(|| Unknown::new(text))
    }
}

impl fmt::Display for RouteFrom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Slot(slot, output) => {
                write!(f, "slot{}.{}", slot + 1, ["a", "b", "c", "d"][output as usize % OUTPUTS])
            }
            Self::Macro(i) => write!(f, "macro{}", i + 1),
            Self::In(i) => write!(f, "in{}", i + 1),
            Self::Midi(i) => write!(f, "midi{}", i + 1),
        }
    }
}

impl FromStr for RouteTo {
    type Err = Unknown;

    fn from_str(text: &str) -> Result<Self, Unknown> {
        let slot = || {
            let (slot, id) = text.split_once('.')?;
            Some(Self::Slot(number(slot, "slot", SLOTS)?, id.to_owned()))
        };
        slot()
            .or_else(|| number(text, "macro", MACROS).map(Self::Macro))
            .or_else(|| ALL.find(text).map(|_| Self::All(text.to_owned())))
            .ok_or_else(|| Unknown::new(text))
    }
}

impl fmt::Display for RouteTo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Slot(slot, id) => write!(f, "slot{}.{id}", slot + 1),
            Self::Macro(i) => write!(f, "macro{}", i + 1),
            Self::All(id) => f.write_str(id),
        }
    }
}

macro_rules! as_text {
    ($($name:ident),*) => { $(
        impl TryFrom<String> for $name {
            type Error = Unknown;
            fn try_from(text: String) -> Result<Self, Unknown> { text.parse() }
        }
        impl From<$name> for String {
            fn from(end: $name) -> Self { end.to_string() }
        }
    )* };
}
as_text!(RouteFrom, RouteTo);

/// Lets one thing move another.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Route {
    /// What moves.
    pub from: RouteFrom,
    /// What is moved.
    pub to: RouteTo,
    /// How far, from −1 to 1: the whole range of the setting.
    pub depth: f32,
    /// The shape.
    #[serde(default)]
    pub curve: Curve,
    /// What the depth is multiplied by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<RouteFrom>,
    /// Does nothing for now.
    #[serde(default)]
    pub muted: bool,
}

impl Route {
    /// A straight one.
    #[must_use]
    pub fn new(from: RouteFrom, to: RouteTo, depth: f32) -> Self {
        Self { from, to, depth, curve: Curve::default(), by: None, muted: false }
    }
}

/// Everything that is saved.
#[derive(Clone, PartialEq, Debug)]
pub struct Patch {
    /// Any module can be in any slot.
    pub slots: [Option<Slot>; SLOTS],
    /// At most [`ROUTES`]. Those after that are ignored.
    pub routes: Vec<Route>,
    /// The values of [`ALL`], from 0 to 1.
    pub all: Vec<f32>,
    /// From 0 to 1.
    pub macros: [f32; MACROS],
    /// As the user calls them.
    pub macro_names: [String; MACROS],
    /// The controllers that routes can start from.
    pub midi: [Option<Controller>; MIDI_INS],
    /// Notes for the host. At most [`MIDI_OUTS`]. Those after that are ignored.
    pub outs: Vec<NoteOut>,
}

fn controllers() -> [Option<Controller>; MIDI_INS] {
    let mut all = [None; MIDI_INS];
    all[..3].copy_from_slice(&[Controller::Bend, Controller::Pressure, Controller::Cc(1)].map(Some));
    all
}

impl Default for Patch {
    fn default() -> Self {
        Self {
            slots: [const { None }; SLOTS],
            routes: Vec::new(),
            all: ALL.start(),
            macros: [0.0; MACROS],
            macro_names: std::array::from_fn(|i| format!("MACRO {}", i + 1)),
            midi: controllers(),
            outs: Vec::new(),
        }
    }
}

impl Patch {
    /// Adds a route between two places that are given as text.
    ///
    /// # Errors
    ///
    /// If one of them does not exist.
    pub fn route(&mut self, from: &str, to: &str, depth: f32) -> Result<&mut Route, Unknown> {
        Ok(self.routes.push_mut(Route::new(from.parse()?, to.parse()?, depth)))
    }

    /// The scale that is set, whatever the keys do.
    #[must_use]
    pub fn scale(&self) -> Scale {
        Scale::new(ALL.at(&self.all, 1) as usize, ALL.at(&self.all, 2) as usize)
    }

    /// Chance for a slot, with the index of its seed.
    pub(crate) fn dice(&self, slot: usize, seed: usize, section: u64) -> Dice {
        let own = self.slots[slot].as_ref().map_or(0.0, |s| s.kind.table().at(&s.values, seed));
        Dice { of: [ALL.at(&self.all, 3) as u64, slot as u64, own as u64, section] }
    }
}

/// A value in a file. Words and whole numbers keep their meaning when a list gets longer.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum Saved {
    Number(f32),
    Word(String),
}

type Values = BTreeMap<String, Saved>;

/// What differs from a new one.
fn save(table: &Table, span: impl Fn(usize) -> Option<Span>, values: &[f32]) -> Values {
    let start = table.start();
    let mut saved = Values::new();
    for (i, (x, start)) in values.iter().zip(start).enumerate() {
        let (Some(id), Some(span)) = (table.id(i), span(i)) else { continue };
        if *x == start {
            continue;
        }
        let value = match span {
            Span::Choice(_) | Span::Division => Saved::Word(span.text(*x)),
            Span::Whole(..) | Span::Key(..) => Saved::Number(span.at(*x)),
            _ => Saved::Number(*x),
        };
        saved.insert(id, value);
    }
    saved
}

/// Settings that this version does not know are left out. Anything that cannot be stays as in a new one.
fn load(table: &Table, span: impl Fn(usize, &[f32]) -> Option<Span>, saved: &Values) -> Vec<f32> {
    let mut values = table.start();
    // Choices first: they decide what the others mean.
    for words in [true, false] {
        for (id, value) in saved {
            let Some(i) = table.find(id) else { continue };
            let plain = table.get(i).is_some_and(|(p, _)| matches!(p.span, Span::Choice(_)));
            let Some(span) = span(i, &values).filter(|_| plain == words) else { continue };
            let x = match value {
                Saved::Word(word) => {
                    let n = span.steps().unwrap_or(0);
                    (0..n).map(|i| span.from(i as f32)).find(|x| span.text(*x) == *word)
                }
                Saved::Number(x) if matches!(span, Span::Whole(..) | Span::Key(..)) => Some(span.from(*x)),
                Saved::Number(x) => Some(*x),
            };
            if let Some(x) = x.filter(|x| x.is_finite()) {
                values[i] = x.clamp(0.0, 1.0);
            }
        }
    }
    values
}

#[derive(Serialize, Deserialize)]
struct SavedSlot {
    module: Kind,
    name: String,
    #[serde(default, skip_serializing_if = "Values::is_empty")]
    values: Values,
    #[serde(default)]
    notes: NotesFrom,
    #[serde(default)]
    monitor: bool,
    /// The four of a FORMULA.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    formulas: Vec<Formula>,
    /// By the number of the knob, from 1.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    knob_names: BTreeMap<u8, String>,
}

#[derive(Serialize, Deserialize)]
struct SavedPatch {
    /// By number, from 1.
    slots: BTreeMap<u8, SavedSlot>,
    #[serde(default)]
    routes: Vec<Route>,
    #[serde(default)]
    all: Values,
    #[serde(default)]
    macros: Vec<(String, f32)>,
    /// Patches from before there were any have the usual ones.
    #[serde(default = "usual")]
    midi: Vec<Option<Controller>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    outs: Vec<NoteOut>,
}

fn usual() -> Vec<Option<Controller>> {
    controllers().into()
}

impl Serialize for Patch {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let slot = |slot: &Slot| SavedSlot {
            module: slot.kind,
            name: slot.name.clone(),
            values: save(slot.kind.table(), |i| slot.kind.span(i, &slot.values), &slot.values),
            notes: slot.notes,
            monitor: slot.monitor,
            formulas: if slot.kind == Kind::Formula { slot.formulas.to_vec() } else { Vec::new() },
            knob_names: (1..)
                .zip(&slot.knob_names)
                .filter(|(_, n)| !n.is_empty())
                .map(|(i, n)| (i, n.clone()))
                .collect(),
        };
        let slots = (1..).zip(&self.slots).filter_map(|(n, s)| Some((n, slot(s.as_ref()?)))).collect();
        let all = save(&ALL, |i| ALL.get(i).map(|(p, _)| p.span), &self.all);
        let macros = self.macro_names.iter().cloned().zip(self.macros).collect();
        SavedPatch { slots, routes: self.routes.clone(), all, macros, midi: self.midi.into(), outs: self.outs.clone() }
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Patch {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let saved = SavedPatch::deserialize(deserializer)?;
        let mut patch = Self { routes: saved.routes, ..Self::default() };
        patch.all = load(&ALL, |i, _| ALL.get(i).map(|(p, _)| p.span), &saved.all);
        for (i, slot) in saved.slots {
            let Some(place) = usize::from(i).checked_sub(1).and_then(|i| patch.slots.get_mut(i)) else { continue };
            let SavedSlot { module, name, values, notes, monitor, formulas, knob_names } = slot;
            let values = load(module.table(), |i, v| module.span(i, v), &values);
            let mut new = Slot { name, values, notes, monitor, ..Slot::new(module) };
            new.formulas.iter_mut().zip(formulas).for_each(|(place, formula)| *place = formula);
            for (i, name) in knob_names {
                if let Some(place) = usize::from(i).checked_sub(1).and_then(|i| new.knob_names.get_mut(i)) {
                    *place = name;
                }
            }
            *place = Some(new);
        }
        for (i, (name, value)) in saved.macros.into_iter().enumerate().take(MACROS) {
            patch.macro_names[i] = name;
            patch.macros[i] = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        }
        patch.midi = std::array::from_fn(|i| saved.midi.get(i).copied().flatten());
        patch.outs = saved.outs;
        patch.outs.truncate(MIDI_OUTS);
        for out in &mut patch.outs {
            (out.slot, out.channel, out.octave) = (out.slot % SLOTS as u8, out.channel % 16, out.octave.clamp(-4, 4));
            out.velocity = if out.velocity.is_finite() { out.velocity.clamp(0.0, 2.0) } else { 1.0 };
        }
        Ok(patch)
    }
}
