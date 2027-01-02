//! A patch made ready for the audio thread: everything looked up, sorted and allocated.

use std::ops::Range;

use zerosize_xmod::Curve;

use crate::{
    midi::{Controller, MIDI_INS, MIDI_OUTS, NoteOut},
    module::{Formula, Formulas, Input, Kind},
    patch::{ALL, INS, MACROS, NotesFrom, Patch, ROUTES, Route, RouteFrom, RouteTo, SLOTS},
};

/// What computes something: the slots, then the settings for all, the macros, the inputs and the controllers.
pub(crate) const NODES: usize = SLOTS + 1 + MACROS + INS + MIDI_INS;
pub(crate) const ALL_NODE: usize = SLOTS;
pub(crate) const MACRO_NODES: Range<usize> = ALL_NODE + 1..ALL_NODE + 1 + MACROS;
pub(crate) const IN_NODES: Range<usize> = MACRO_NODES.end..MACRO_NODES.end + INS;
pub(crate) const MIDI_NODES: Range<usize> = IN_NODES.end..NODES;

/// An output, by its node.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tap {
    pub node: usize,
    pub output: usize,
}

impl From<RouteFrom> for Tap {
    fn from(from: RouteFrom) -> Self {
        let (node, output) = match from {
            RouteFrom::Slot(slot, output) => (usize::from(slot), usize::from(output)),
            RouteFrom::Macro(i) => (MACRO_NODES.start + usize::from(i), 0),
            RouteFrom::In(i) => (IN_NODES.start + usize::from(i), 0),
            RouteFrom::Midi(i) => (MIDI_NODES.start + usize::from(i), 0),
        };
        Self { node, output }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Wire {
    pub from: Tap,
    pub by: Option<Tap>,
    pub depth: f32,
    pub curve: Curve,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Setting {
    Value(usize),
    Input(Input),
}

/// A destination and all that moves it.
#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub place: Setting,
    pub wires: Range<usize>,
}

/// Settings of a node, as they are set and with what moves them.
#[derive(Clone, Default, Debug)]
pub(crate) struct Values {
    pub base: Vec<f32>,
    pub heard: Vec<f32>,
    pub targets: Range<usize>,
}

/// A patch that can be played. Make it on any thread but the one that renders, and let that one
/// [take](crate::Rack::load) it.
#[derive(Clone, Debug)]
pub struct Program {
    pub(crate) kinds: [Option<Kind>; SLOTS],
    pub(crate) notes: [NotesFrom; SLOTS],
    pub(crate) monitor: [bool; SLOTS],
    pub(crate) values: [Values; NODES],
    pub(crate) targets: Vec<Target>,
    pub(crate) wires: Vec<Wire>,
    /// Nodes, each after those that move it.
    pub(crate) order: Vec<usize>,
    /// For each node, a bit for every one that it needs, directly or not, and for itself.
    pub(crate) needs: [u64; NODES],
    /// For each slot, whether a route leads to a setting that is read only when a step starts.
    pub(crate) latched: [bool; SLOTS],
    /// Empty for what is no FORMULA.
    pub(crate) formulas: Vec<Formulas>,
    pub(crate) midi: [Option<Controller>; MIDI_INS],
    pub(crate) outs: Vec<NoteOut>,
    loops: Vec<Vec<usize>>,
}

/// Why a route does nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Idle {
    /// It is muted.
    Muted,
    /// The slot where it starts or ends is empty.
    Empty,
    /// The module there has nothing of this name.
    NoSuch,
    /// The patch has too many.
    TooMany,
}

/// Looks up where a route leads.
fn resolve(patch: &Patch, number: usize, route: &Route) -> Result<(usize, Setting), Idle> {
    if number >= ROUTES {
        return Err(Idle::TooMany);
    }
    if route.muted {
        return Err(Idle::Muted);
    }
    let is_empty =
        |from: RouteFrom| matches!(from, RouteFrom::Slot(slot, _) if patch.slots[usize::from(slot)].is_none());
    if is_empty(route.from) || route.by.is_some_and(is_empty) {
        return Err(Idle::Empty);
    }
    match &route.to {
        RouteTo::Slot(slot, id) => {
            let node = usize::from(*slot);
            let kind = patch.slots[node].as_ref().ok_or(Idle::Empty)?.kind;
            let input = Input::ALL.into_iter().find(|input| input.id() == id);
            let place = match input {
                Some(input) => kind.inputs().contains(&input).then_some(Setting::Input(input)),
                None => kind.table().find(id).map(Setting::Value),
            };
            Ok((node, place.ok_or(Idle::NoSuch)?))
        }
        RouteTo::Macro(i) => Ok((MACRO_NODES.start + usize::from(*i), Setting::Value(0))),
        RouteTo::All(id) => Ok((ALL_NODE, Setting::Value(ALL.find(id).ok_or(Idle::NoSuch)?))),
    }
}

impl Program {
    /// Prepares a patch. This allocates.
    #[must_use]
    pub fn new(patch: &Patch) -> Self {
        let slot = |i: usize| patch.slots[i].as_ref();
        let mut values: [Values; NODES] = std::array::from_fn(|node| {
            let base = if let Some(i) = node.checked_sub(MACRO_NODES.start) {
                vec![patch.macros.get(i).copied().unwrap_or(0.0)]
            } else if node == ALL_NODE {
                patch.all.clone()
            } else {
                slot(node).map_or_else(Vec::new, |s| s.values.clone())
            };
            Values { heard: base.clone(), base, targets: 0..0 }
        });

        let found = patch.routes.iter().enumerate().filter_map(|(i, route)| {
            let (node, place) = resolve(patch, i, route).ok()?;
            let depth = if route.depth.is_finite() { route.depth.clamp(-1.0, 1.0) } else { 0.0 };
            let wire = Wire { from: route.from.into(), by: route.by.map(Tap::from), depth, curve: route.curve };
            Some((node, place, wire))
        });
        let mut found: Vec<_> = found.collect();
        found.sort_by_key(|(node, place, _)| match place {
            Setting::Value(i) => (*node, *i),
            Setting::Input(input) => (*node, usize::MAX - *input as usize),
        });

        // What each node needs directly.
        let mut needs = [0_u64; NODES];
        let (mut targets, mut wires) = (Vec::<Target>::new(), Vec::new());
        for (node, place, wire) in found {
            needs[node] |= 1 << wire.from.node | wire.by.map_or(0, |by| 1 << by.node);
            let values = &mut values[node];
            if values.targets.is_empty() {
                values.targets = targets.len()..targets.len();
            }
            let same = targets.last_mut().filter(|t| !values.targets.is_empty() && t.place == place);
            if let Some(target) = same {
                target.wires.end += 1;
            } else {
                targets.push(Target { place, wires: wires.len()..wires.len() + 1 });
                values.targets.end += 1;
            }
            wires.push(wire);
        }
        let latched = std::array::from_fn(|i| {
            let settings = targets[values[i].targets.clone()].iter().filter_map(|t| match t.place {
                Setting::Value(index) => Some(index),
                Setting::Input(_) => None,
            });
            slot(i).is_some_and(|s| settings.into_iter().any(|index| s.kind.is_latched(index)))
        });
        let mut notes = [NotesFrom::Off; SLOTS];
        for (i, slot) in patch.slots.iter().enumerate() {
            let Some(slot) = slot else { continue };
            notes[i] = match slot.notes {
                NotesFrom::Slot(from) if usize::from(from) >= SLOTS => NotesFrom::Off,
                notes => notes,
            };
            if let NotesFrom::Slot(from) = notes[i] {
                needs[i] |= 1 << from;
            }
            if slot.kind.needs_all() {
                needs[i] |= 1 << ALL_NODE;
            }
        }
        let used = |node: usize| node >= SLOTS || patch.slots[node].is_some();
        let (order, loops) = sort(&needs, used);
        // Now also what they need in turn.
        for (node, needs) in needs.iter_mut().enumerate() {
            *needs |= 1 << node;
        }
        for through in 0..NODES {
            for node in 0..NODES {
                if needs[node] & 1 << through != 0 {
                    needs[node] |= needs[through];
                }
            }
        }
        Self {
            kinds: std::array::from_fn(|i| slot(i).map(|s| s.kind)),
            notes,
            monitor: std::array::from_fn(|i| slot(i).is_some_and(|s| s.monitor)),
            values,
            targets,
            wires,
            order,
            needs,
            latched,
            formulas: (0..SLOTS)
                .map(|i| slot(i).map_or_else(Formulas::default, |s| s.formulas.each_ref().map(Formula::code)))
                .collect(),
            midi: patch.midi,
            outs: patch.outs.iter().take(MIDI_OUTS).cloned().collect(),
            loops,
        }
    }

    /// The loops in the matrix, as they run. The first module of each takes what the last one did a tick before. Slots
    /// count from 0; what comes after them are swing and the like, and the macros.
    #[must_use]
    pub fn loops(&self) -> &[Vec<usize>] {
        &self.loops
    }

    /// Why a route of the patch does nothing, if so.
    #[must_use]
    pub fn idle(patch: &Patch, route: usize) -> Option<Idle> {
        resolve(patch, route, patch.routes.get(route)?).err()
    }
}

/// Puts each node after those that it needs. Where they need each other in a circle, one of them goes first.
fn sort(needs: &[u64; NODES], used: impl Fn(usize) -> bool) -> (Vec<usize>, Vec<Vec<usize>>) {
    let all = (0..NODES).filter(|n| used(*n)).fold(0_u64, |bits, n| bits | 1 << n);
    let (mut order, mut loops) = (Vec::with_capacity(NODES), Vec::new());
    let mut left = all;
    while left != 0 {
        let missing = |node: usize| needs[node] & left;
        let waiting = |node: &usize| left & 1 << node != 0;
        let ready = (0..NODES).filter(waiting).find(|n| missing(*n) == 0);
        let next = ready.unwrap_or_else(|| {
            // Going from each to one that it waits for must come back to where it has been.
            let mut path = vec![left.trailing_zeros() as usize];
            loop {
                let before = missing(path[path.len() - 1]).trailing_zeros() as usize;
                if let Some(start) = path.iter().position(|n| *n == before) {
                    path.drain(..start);
                    break;
                }
                path.push(before);
            }
            // The path went backwards.
            path.reverse();
            let first = (0..path.len()).min_by_key(|i| path[*i]).unwrap_or(0);
            path.rotate_left(first);
            let next = path[0];
            loops.push(path);
            next
        });
        order.push(next);
        left &= !(1 << next);
    }
    (order, loops)
}
