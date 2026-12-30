//! XMOD: the test that every synth runs. Replace `MySynth` and the three functions around it.

use zerosize_xmod::conformance::{Conformance, id_list};

/// The same synth every time, with a patch in which every port matters: all oscillators at half level, filter half open,
/// envelopes with some of every stage, both LFOs routed, and every modulation slot connected to something that moves.
fn synth() -> MySynth {
    MySynth::new(48_000.0)
}

fn play(synth: &mut MySynth, key: u8, on: bool) {
    if on { synth.note_on(key) } else { synth.note_off(key) }
}

#[test]
fn conforms() {
    Conformance::new(synth, play)
        // An empty file at first: the failed test prints the list. Projects store these ids, so it only ever grows.
        .ids(include_str!("xmod-ids.txt"))
        .check()
        .unwrap_or_else(|problems| panic!("\n{problems}\nThe ids now:\n{}", id_list::<MySynth>()));
}
