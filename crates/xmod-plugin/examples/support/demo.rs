//! A patch that shows something on every page.

use serde_json::{Value, json};
use zerosize_xmod::{Curve, Shape};
use zerosize_xmod_modules::{ALL, Controller, KNOBS, Kind, NoteOut, NotesFrom, Patch, Slot, division};

fn named(kind: Kind, name: &str) -> Slot {
    Slot { name: name.to_owned(), ..Slot::new(kind) }
}

pub fn patch() -> Patch {
    let mut patch = Patch::default();
    let mut bass = named(Kind::Steps, "Bass line").with("k3", 0.55).with("k5", 0.92);
    let notes = [0, 0, 7, 0, 3, 99, 0, 10, 0, 0, 5, 7, 99, 3, 2, 0];
    let loud = [0.9, 0.5, 0.7, 0.4, 0.8, 0.5, 0.5, 0.9, 0.9, 0.4, 0.6, 0.8, 0.5, 0.7, 0.5, 0.4];
    for (i, (note, loud)) in notes.into_iter().zip(loud).enumerate() {
        let step = i + 1;
        bass = bass.with(&format!("v{step}"), loud);
        bass =
            if note == 99 { bass.with(&format!("s{step}"), 2.0) } else { bass.with(&format!("n{step}"), note as f32) };
    }
    bass = bass.with("c3", 0.6).with("c7", 0.5).with("c10", 0.3).with("r8", 4.0).with("r16", 4.0);
    let pluck = named(Kind::Env, "Pluck").with("k2", 0.012).with("k3", 0.04).with("k5", 0.35).with("k6", 0.48);
    let lead = named(Kind::Steps, "Lead").with("k1", 6.0).with("k7", 12.0).with("step", division("1/8"));
    let lead = lead.with("n2", 2.0).with("n3", 4.0).with("n4", 7.0).with("n5", 4.0).with("n6", 2.0);
    patch.slots[0] = Some(named(Kind::Lfo, "Tide").with("k2", 0.15).with("k3", -0.14).with("k7", 0.6));
    patch.slots[1] = Some(named(Kind::Hold, "Fog").with("k1", division("1/4")).with("k5", 0.8));
    patch.slots[2] = Some(bass);
    patch.slots[4] = Some(pluck);
    patch.slots[5] = Some(Slot { notes: NotesFrom::Slot(2), ..lead });
    patch.slots[6] = Some(named(Kind::Hold, "Glitch").with("k2", 0.75).with("k3", 0.8).with("k6", 8.0));
    patch.slots[7] = Some(named(Kind::Lfo, "Swell").with("k1", division("4 BARS")).with("k2", 0.5));
    for (from, to, depth) in [
        ("slot3.a", "slot5.k4", 0.2),
        ("slot3.c", "slot5.clock", 1.0),
        ("slot3.b", "slot1.k7", 0.35),
        ("slot7.a", "slot1.k1", 0.2),
        ("macro2", "slot1.k5", 0.25),
        ("slot2.a", "slot3.k7", 0.146),
        ("macro1", "slot3.k8", 0.25),
        ("slot1.b", "slot7.k4", 0.25),
        ("slot1.c", "slot8.k1", 0.3),
        ("slot8.a", "slot7.k1", 0.1),
        ("slot5.a", "slot6.k3", 0.5),
        ("macro2", "slot5.k5", 0.3),
        ("macro4", "slot7.k2", -0.5),
        ("slot8.b", "macro3", 0.3),
        ("in1", "slot3.k5", -0.3),
        ("slot8.c", "swing", 0.2),
    ] {
        patch.route(from, to, depth).expect("both ends are there");
    }
    patch.routes[0].by = Some("macro2".parse().expect("a macro"));
    patch.routes[2].curve = Curve { shape: Shape::S, inverted: false };
    for (id, value) in [("key", 2.0), ("scale", 2.0), ("seed", 4711.0), ("swing", 54.0)] {
        let index = ALL.find(id).expect("there is one");
        patch.all[index] = ALL.get(index).expect("there is one").0.span.from(value);
    }
    patch.macros = [0.5, 0.3, 0.7, 0.1];
    patch.macro_names = ["TENSION", "MOTION", "SPACE", "CHAOS"].map(str::to_owned);
    patch
}

/// A patch with one of each of the other modules.
#[allow(dead_code, reason = "each user takes a part of this module")]
pub fn more() -> Patch {
    let mut patch = patch();
    (patch.slots, patch.routes) = (Patch::default().slots, Vec::new());
    let of = |slot, module| Slot { notes: NotesFrom::Slot(slot), ..module };
    let curve = [(0.0, 0.1, 0.3), (0.2, 0.9, -0.4), (0.45, 0.35, 0.0), (0.7, 0.7, 0.5), (1.0, 0.1, 0.0)];
    let drawn = curve.into_iter().enumerate().fold(named(Kind::Curve, "Ridge"), |module, (i, (x, y, bend))| {
        let id = |name: &str| format!("{name}{}", i + 1);
        module.with(&id("s"), 1.0).with(&id("x"), x).with(&id("y"), y).with(&id("b"), bend)
    });
    patch.slots = [
        Some(drawn),
        Some(named(Kind::Follow, "Drum bus").with("k3", 0.12).with("k6", -20.0)),
        Some(named(Kind::Drift, "Weather")),
        Some(named(Kind::Euclid, "Wheels")),
        Some(of(11, named(Kind::Arp, "Runner"))),
        Some(named(Kind::Melody, "Theme")),
        Some(named(Kind::Keys, "Hands")),
        Some(named(Kind::Math, "Sum").with("k2", 0.6)),
        Some(named(Kind::Chaos, "Orbit")),
        Some(named(Kind::Turing, "Loop").with("k2", 0.1)),
        Some(named(Kind::Cells, "Growth").with("k2", 20.0)),
        Some(named(Kind::Chords, "Harmony")),
        Some(of(5, named(Kind::Echo, "Canyon")).with("k4", 2.0)),
        Some(named(Kind::Divide, "Gears")),
        Some(named(Kind::Formula, "Recipe")),
        Some(named(Kind::Lfo, "Tide")),
    ];
    if let Some(recipe) = &mut patch.slots[14] {
        for (i, text) in ["sin(bar * k1 * 8) * k2 + tri(bar) * 0.5", "steps(a, 6)", "a > 0.5"].into_iter().enumerate() {
            recipe.formulas[i].write(text);
        }
        recipe.formulas[3].write("x");
        recipe.formulas[3].write("slew(x, k9)");
        recipe.knob_names[0].push_str("SPEED");
        recipe.knob_names[1].push_str("DEPTH");
    }
    let recipe = patch.slots[14].take().map(|m| m.with("k1", 0.3).with("k2", 0.5));
    patch.slots[14] = recipe;
    for (from, to, depth) in [
        ("slot16.a", "slot8.sample", 1.0),
        ("slot9.a", "slot8.sample2", 1.0),
        ("slot3.a", "slot13.sample", 1.0),
        ("slot16.a", "slot15.sample", 1.0),
        ("slot1.a", "slot9.k2", 0.3),
        ("slot2.a", "slot4.k1", 0.2),
        ("midi1", "slot10.k2", 0.3),
        ("midi3", "slot1.k2", 0.3),
        ("macro2", "slot11.k4", 0.2),
        ("slot3.b", "slot6.k2", 0.25),
        ("slot14.a", "slot12.k4", 0.1),
    ] {
        patch.route(from, to, depth).expect("both ends are there");
    }
    patch.midi[..4].copy_from_slice(&[
        Some(Controller::Bend),
        Some(Controller::Pressure),
        Some(Controller::Cc(1)),
        Some(Controller::Cc(74)),
    ]);
    patch.outs = vec![
        NoteOut { slot: 11, ..NoteOut::default() },
        NoteOut { slot: 5, channel: 1, octave: 1, velocity: 0.8, ..NoteOut::default() },
        NoteOut { slot: 3, channel: 9, muted: true, ..NoteOut::default() },
    ];
    patch
}

/// The project `state`, as the host saved it, with another patch.
#[allow(dead_code, reason = "each user takes a part of this module")]
pub fn project(mut state: Value, patch: &Patch) -> Value {
    state["fields"]["patch"] = serde_json::to_string(patch).expect("JSON").into();
    let values = patch.slots.iter().map(|slot| slot.as_ref().map_or(&[0.0; KNOBS][..], |slot| &slot.values[..KNOBS]));
    let knobs =
        values.enumerate().flat_map(|(i, v)| (1..).zip(v).map(move |(k, v)| (format!("knob_{k}_{}", i + 1), *v)));
    let macros = (1..).zip(patch.macros).map(|(i, value)| (format!("macro_{i}"), value));
    for (id, value) in knobs.chain(macros) {
        assert!(state["params"].get(&id).is_some(), "{id}: {}", state["params"]);
        state["params"][id] = json!({ "f32": value });
    }
    state
}
