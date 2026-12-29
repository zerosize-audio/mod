//! What every synth with XMOD has: this test, and the list of ids next to it.

use example_firmware::{Instrument, firmware};
use zerosize_xmod::conformance::{Conformance, id_list};

#[test]
fn conforms() {
    // The same firmware without XMOD around it.
    let mut machine = firmware::Machine::default();
    let blocks: usize = 750;
    let mut plain = Vec::new();
    for block in 0..blocks {
        for (i, key) in [48, 55, 64].into_iter().enumerate() {
            if block == i * blocks / 12 {
                machine.midi(key, true);
            }
            if block == blocks * 2 / 3 {
                machine.midi(key, false);
            }
        }
        for frame in 0..64 {
            if frame % firmware::TICK == 0 {
                machine.run_tick();
            }
            let sounding = |v: &usize| machine.ram[firmware::VOICE + v * firmware::VOICE_LEN] != 0;
            let voices: Vec<usize> = (0..firmware::VOICES).filter(sounding).collect();
            let sum: f32 = voices.into_iter().map(|v| machine.voice_sample(v, 48_000.0)).sum();
            plain.push([0.25 * sum * (f32::from(machine.ram[firmware::PARAMS + 5]) / 127.0); 2]);
        }
    }

    Conformance::new(|| Instrument::new(48_000.0), |synth, key, on| synth.machine.midi(key, on))
        .ids(include_str!("xmod-ids.txt"))
        .baseline(plain)
        .check()
        .unwrap_or_else(|problems| panic!("\n{problems}\nThe ids now:\n{}", id_list::<Instrument>()));
}
