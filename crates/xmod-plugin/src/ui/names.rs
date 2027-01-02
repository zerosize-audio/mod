//! What things are called, and what is connected with what.

use zerosize_xmod_modules::{
    ALL, Controller, INS, Input, KNOBS, Kind, MACROS, MIDI_INS, OUTPUTS, Patch, RouteFrom, RouteTo, SLOTS,
};

use crate::seat::{Seat, input_name, knob_name};

pub const LETTERS: [&str; OUTPUTS] = ["A", "B", "C", "D"];

/// A route between this plugin and another, or from this one to itself.
pub struct Link {
    /// Whether it starts here.
    pub out: bool,
    /// The port here.
    pub port: String,
    /// The other end.
    pub other: String,
    /// From −1 to 1.
    pub depth: f32,
    /// What starts it goes below zero.
    pub bipolar: bool,
}

/// All routes that begin or end here.
pub fn links(seat: &Seat) -> Vec<Link> {
    let Some(panel) = seat.panel() else { return Vec::new() };
    let (me, cards) = (panel.id(), panel.instances());
    let card = |id| cards.iter().find(|card| card.id == id);
    let mut links = Vec::new();
    for route in panel.routes().iter().filter(|r| !r.muted) {
        let source = card(route.from.instance).and_then(|c| c.sources.iter().find(|s| s.id == route.from.port));
        let dest = card(route.to.instance).and_then(|c| c.dests.iter().find(|d| d.id == route.to.port));
        let most = dest.map_or(1.0, |d| d.max_depth.max(1e-6));
        let name = |id, port: Option<&String>| {
            let synth = card(id).map_or("?", |c| c.name.as_str());
            format!("{synth} · {}", port.map_or("?", String::as_str))
        };
        let (depth, bipolar) = ((route.depth / most).clamp(-1.0, 1.0), source.is_some_and(|s| s.bipolar));
        if route.from.instance == me {
            let other = name(route.to.instance, dest.map(|d| &d.name));
            links.push(Link { out: true, port: route.from.port.clone(), other, depth, bipolar });
        }
        if route.to.instance == me {
            let other = name(route.from.instance, source.map(|s| &s.name));
            links.push(Link { out: false, port: route.to.port.clone(), other, depth, bipolar });
        }
    }
    links
}

/// Everything that a route can start at.
pub fn sources(patch: &Patch) -> Vec<RouteFrom> {
    let slots = (0..SLOTS).filter(|slot| patch.slots[*slot].is_some());
    slots
        .flat_map(|slot| (0..OUTPUTS).map(move |output| RouteFrom::Slot(slot as u8, output as u8)))
        .chain((0..MACROS).map(|i| RouteFrom::Macro(i as u8)))
        .chain((0..INS).map(|i| RouteFrom::In(i as u8)))
        .chain((0..MIDI_INS).filter(|i| patch.midi[*i].is_some()).map(|i| RouteFrom::Midi(i as u8)))
        .collect()
}

/// What an output is called within its module: `A`, or `C GATE`.
pub fn output(kind: Kind, output: usize) -> String {
    match kind.outputs()[output] {
        name if name.len() == 1 => name.to_owned(),
        name => format!("{} {name}", LETTERS[output]),
    }
}

pub fn source(patch: &Patch, from: RouteFrom) -> String {
    match from {
        RouteFrom::Slot(slot, output) => {
            let name = patch.slots[usize::from(slot)].as_ref().map_or("EMPTY", |s| s.name.as_str());
            format!("{} {} {}", slot + 1, name.to_uppercase(), LETTERS[usize::from(output)])
        }
        RouteFrom::Macro(i) => patch.macro_names[usize::from(i)].clone(),
        RouteFrom::In(i) => format!("XMOD IN {}", i + 1),
        RouteFrom::Midi(i) => patch.midi[usize::from(i)].map_or_else(|| format!("MIDI {}", i + 1), Controller::name),
    }
}

/// Whether a source goes below zero.
pub fn is_bipolar(patch: &Patch, from: RouteFrom) -> bool {
    match from {
        RouteFrom::Slot(slot, output) => {
            let slot = patch.slots[usize::from(slot)].as_ref();
            slot.is_some_and(|s| s.kind.is_bipolar(output.into(), &s.values))
        }
        RouteFrom::Macro(_) => false,
        RouteFrom::In(_) => true,
        RouteFrom::Midi(i) => patch.midi[usize::from(i)] == Some(Controller::Bend),
    }
}

/// Whether a route ends at an input that listens for pulses or takes the whole value.
pub fn is_input(to: &RouteTo) -> bool {
    matches!(to, RouteTo::Slot(_, id) if Input::ALL.iter().any(|input| input.id() == id))
}

/// What a route ends at, within its module.
pub fn setting(patch: &Patch, to: &RouteTo) -> String {
    match to {
        RouteTo::Slot(slot, id) => {
            let Some(module) = &patch.slots[usize::from(*slot)] else { return "EMPTY".to_owned() };
            if let Some(input) = module.kind.inputs().iter().find(|input| input.id() == id) {
                return input_name(module.kind, *input).to_owned();
            }
            let table = module.kind.table();
            let index = table.find(id);
            if let Some(knob) = index.filter(|index| *index < KNOBS) {
                return knob_name(module, knob);
            }
            match index.and_then(|i| table.get(i)) {
                Some((param, Some(step))) => format!("{} {}", param.name, step + 1),
                Some((param, None)) => param.name.to_owned(),
                None => "?".to_owned(),
            }
        }
        RouteTo::Macro(i) => patch.macro_names[usize::from(*i)].clone(),
        RouteTo::All(id) => ALL.find(id).and_then(|i| ALL.get(i)).map_or("?", |(param, _)| param.name).to_owned(),
    }
}

/// The same with the number of the slot in front.
pub fn dest(patch: &Patch, to: &RouteTo) -> String {
    let name = setting(patch, to);
    if let RouteTo::Slot(slot, _) = to { format!("{} · {name}", slot + 1) } else { name }
}

/// How far a route reaches.
pub fn depth(depth: f32) -> String {
    format!("{:+.0} %", (depth * 100.0).round() + 0.0)
}

/// Where an output goes, and how far: first within the patch, then to other plugins.
pub fn targets(patch: &Patch, links: &[Link], slot: usize, output: usize) -> Vec<(String, String)> {
    let from = RouteFrom::Slot(slot as u8, output as u8);
    let port = from.to_string();
    let here = patch.routes.iter().filter(|r| r.from == from && !r.muted);
    let here = here.map(|r| (dest(patch, &r.to), if is_input(&r.to) { String::new() } else { depth(r.depth) }));
    let there = links.iter().filter(|l| l.out && l.port == port);
    there.map(|l| (l.other.clone(), depth(l.depth))).chain(here).collect()
}

/// What moves a knob, or what an input hears: the source, how far, and whether it goes below zero.
pub fn movers(patch: &Patch, links: &[Link], to: &RouteTo) -> Vec<(String, f32, bool)> {
    let here = patch.routes.iter().filter(|r| r.to == *to && !r.muted);
    let here = here.map(|r| (source(patch, r.from), r.depth, is_bipolar(patch, r.from)));
    let port = to.to_string();
    let there = links.iter().filter(|l| !l.out && l.port == port);
    here.chain(there.map(|l| (l.other.clone(), l.depth, l.bipolar))).collect()
}
