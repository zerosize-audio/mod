//! The two example synths in one studio.

use example_firmware::Instrument;
use example_native::Native;
use zerosize_xmod::{Clock, Engine, Format, From, Modulate, Panel, SourceRole, Studio, SynthInfo, To};

const FORMAT: Format = Format { host_rate: 48_000.0, engine_rate: 48_000.0, host_buffer: 256, engine_buffer: 256 };

fn render<M: Modulate>(engine: &mut Engine<M>, synth: &mut M, song: f64, out: &mut Vec<f32>) {
    let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
    engine.render(synth, Clock { song, playing: true, tempo: 120.0 }, &[], [0.0; 4], [&mut l, &mut r]);
    out.extend(l);
}

/// Returns both outputs.
fn session(connect: impl Fn(&Panel, &Panel)) -> [Vec<f32>; 2] {
    let studio = Studio::loopback();
    let (mut native, one) = studio.join::<Native>(&SynthInfo { name: "NATIVE", version: "1" }, None);
    let (mut firmware, two) = studio.join::<Instrument>(&SynthInfo { name: "FIRMWARE", version: "1" }, None);
    native.prepare(FORMAT);
    firmware.prepare(FORMAT);
    connect(&one, &two);
    let (mut a, mut b) = (Native::new(48_000.0), Instrument::new(48_000.0));
    a.note_on(45);
    b.machine.midi(57, true);
    let mut out = [Vec::new(), Vec::new()];
    for block in 0..200 {
        one.tick();
        two.tick();
        let song = f64::from(block * 256);
        render(&mut native, &mut a, song, &mut out[0]);
        render(&mut firmware, &mut b, song, &mut out[1]);
    }
    out
}

#[test]
fn they_modulate_each_other() {
    let port = |p: &Panel, port: &str| From::Port { instance: p.id(), port: port.into() };
    let to = |p: &Panel, port: &str| To::Port { instance: p.id(), port: port.into() };
    let alone = session(|_, _| {});
    let one_way = session(|n, f| {
        n.connect(port(f, "voices"), to(n, "pitch"), 5.0).unwrap();
    });
    assert!(alone[0] != one_way[0] && alone[1] == one_way[1]);
    let both = session(|n, f| {
        n.connect(port(f, "voices"), to(n, "pitch"), 5.0).unwrap();
        n.connect(port(n, "osc1"), to(f, "pitch"), 5.0).unwrap();
        f.connect(From::All(SourceRole::Lfo), to(f, "volume"), 0.5).unwrap();
    });
    assert!(both.iter().zip(&alone).all(|(x, y)| x != y));
    assert!(both.iter().flatten().all(|x| x.is_finite() && x.abs() < 4.0));
}
