//! What every synth with XMOD has: this test, and the list of ids next to it.

use zerosize_xmod::{
    Note,
    conformance::{Conformance, id_list},
};
use zerosize_xmod_modules::{Kind, NotesFrom, Patch, Rack, SLOTS, Slot};

/// Every slot is heard, and each has a module in which all eight knobs do something.
fn patch(kind: Kind) -> Patch {
    let mut patch = Patch::default();
    for (i, place) in patch.slots.iter_mut().enumerate() {
        let mut slot = Slot::new(kind);
        slot.monitor = true;
        slot.notes = NotesFrom::Keys;
        let values: &[(&str, f32)] = match kind {
            Kind::Lfo => &[("k1", 15.0), ("k7", 0.5)],
            Kind::Env => &[("k1", 0.01), ("k3", 0.02), ("k7", 0.3), ("k8", 1.0)],
            Kind::Hold => &[("k1", 18.0), ("k2", 0.5), ("k5", 0.5), ("k6", 5.0), ("k7", 0.5)],
            Kind::Steps => &[("k5", 0.7), ("k2", 2.0)],
            Kind::Follow => &[("from", 1.0)],
            // The others have tests of their own.
            _ => &[],
        };
        for (id, value) in values {
            assert!(slot.set(id, *value));
        }
        for step in 1..=16 {
            slot.set(&format!("n{step}"), ((step * 5 + i) % 12) as f32);
        }
        *place = Some(slot);
    }
    for i in 0..SLOTS {
        patch.route(&format!("in{}", i % 4 + 1), &format!("slot{}.k8", i + 1), 0.5).unwrap();
    }
    patch
}

/// FOLLOW in every second slot.
fn half(which: usize) -> Patch {
    let (mut patch, mut follow) = (patch(Kind::Lfo), patch(Kind::Follow));
    patch.slots.iter_mut().zip(&mut follow.slots).skip(which).step_by(2).for_each(|(a, b)| std::mem::swap(a, b));
    patch
}

#[test]
fn conforms() {
    let play = |rack: &mut Rack, key, on| {
        let (frame, channel) = (0, 0);
        rack.note(if on { Note::On { frame, key, channel, velocity: 0.8 } } else { Note::Off { frame, key, channel } });
    };
    // Without a clock that stands still, each block goes on where the last one ended.
    let new = |kind: Kind| move || Rack::new(48_000.0, &patch(kind));
    // No type uses all knobs and inputs in a way that its first output shows.
    let conformance = Conformance::new(new(Kind::Steps), play)
        .also(new(Kind::Lfo))
        .also(new(Kind::Hold))
        .also(new(Kind::Env))
        // FOLLOW has nothing to say in silence, so half of the slots go on with something else.
        .also(|| Rack::new(48_000.0, &half(0)))
        .also(|| Rack::new(48_000.0, &half(1)))
        .ids(include_str!("xmod-ids.txt"))
        .length(24_000, 64);
    // That they work is tested in `other_plugins_reach_knobs_clocks_resets_and_the_matrix`.
    include_str!("xmod-ids.txt")
        .lines()
        .filter(|id| id.contains("reset"))
        .fold(conformance, |c, id| c.exempt(id, "it acts when it rises, and here it always stays the same"))
        .check()
        .unwrap_or_else(|problems| panic!("\n{problems}\nThe ids now:\n{}", id_list::<Rack>()));
}
