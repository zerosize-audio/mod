//! What every synth with XMOD has: this test, and the list of ids next to it.

use example_native::Native;
use zerosize_xmod::conformance::{Conformance, id_list};

#[test]
fn conforms() {
    let play = |synth: &mut Native, key, on| if on { synth.note_on(key) } else { synth.note_off(key) };
    let ids = include_str!("xmod-ids.txt");
    Conformance::new(|| Native::new(48_000.0), play)
        .ids(ids)
        .check()
        .unwrap_or_else(|problems| panic!("\n{problems}\nThe ids now:\n{}", id_list::<Native>()));
}
