//! Sources that belong to voices, and those that every synth has.

use std::f32::consts::TAU;

use zerosize_xmod::*;

ports! { enum Source { Env, Osc } }
ports! { enum Dest { In } }

/// Up to four voices. The envelope of a voice is its slot number / 10 + 0.1.
#[derive(Default)]
struct Synth {
    keys: [Option<u8>; 4],
    heard: f32,
    loud: f32,
    frame: u32,
}

impl Modulate for Synth {
    type Source = Source;
    type Dest = Dest;

    fn source(source: Source) -> Share<SourceInfo> {
        let (id, fold) = match source {
            Source::Env => ("env", Fold::Newest),
            Source::Osc => ("osc", Fold::Sum),
        };
        let (rate, scope, bipolar) = (Rate::Control, Scope::Voice, true);
        let (group, name) = ("S", id);
        Share::Shared(SourceInfo { id: PortId(id), group, name, rate, scope, fold, glide_ms: 0.0, bipolar })
    }

    fn dest(dest: Dest) -> Share<DestInfo> {
        let Dest::In = dest;
        let (group, name, rate, scope) = ("S", "IN", Rate::Audio, Scope::Global);
        let (unit, max_depth) = (Unit::Normalized, 10.0);
        Share::Shared(DestInfo { id: PortId("in"), group, name, rate, scope, unit, max_depth })
    }

    fn inventory(&self) -> Vec<String> {
        Vec::new()
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, [left, right]: [&mut [f32]; 2]) {
        if block.frames() > 0 {
            self.heard = block.control(Dest::In, None, block.frames() - 1);
        }
        for (slot, key) in self.keys.iter().enumerate() {
            let Some(key) = *key else { continue };
            let voice = Voice { slot: slot as u8, key, channel: 0 };
            block.hold(Source::Env, Some(voice), 0.1 + slot as f32 / 10.0);
            block.hold(Source::Osc, Some(voice), 0.25);
        }
        for (l, r) in left.iter_mut().zip(right) {
            self.frame += 1;
            *l = self.loud * (self.frame as f32 * 0.05 * TAU).sin();
            *r = *l;
        }
    }
}

const FORMAT: Format =
    Format { host_rate: 48_000.0, engine_rate: 48_000.0, host_buffer: 64, engine_buffer: 64, waits: false };

/// Two synths; the second hears one source of the first.
struct Test {
    synths: [Synth; 2],
    engines: [Engine<Synth>; 2],
    _panels: [Panel; 2],
    song: f64,
}

impl Test {
    fn new(source: &str) -> Self {
        let studio = Studio::loopback();
        let info = SynthInfo { name: "S", version: "1" };
        let [(mut a, one), (mut b, two)] = [studio.join(&info, None), studio.join(&info, None)];
        a.prepare(FORMAT);
        b.prepare(FORMAT);
        let from = Address { instance: one.id(), port: source.into() };
        two.connect(from, Address { instance: two.id(), port: "in".into() }, 1.0).unwrap();
        for _ in 0..4 {
            one.tick();
            two.tick();
        }
        Self { synths: Default::default(), engines: [a, b], _panels: [one, two], song: 0.0 }
    }

    fn hear(&mut self, mut notes: &[Note], macros: [f32; 4]) -> f32 {
        for _ in 0..40 {
            for (engine, synth) in self.engines.iter_mut().zip(&mut self.synths) {
                let (mut l, mut r) = ([0.0; 64], [0.0; 64]);
                engine.render(
                    synth,
                    Clock { song: self.song, playing: true, tempo: 120.0 },
                    notes,
                    macros,
                    [&mut l, &mut r],
                );
                notes = &[];
            }
            self.song += 64.0;
        }
        self.synths[1].heard
    }
}

fn on(key: u8) -> Note {
    Note::On { frame: 0, key, channel: 0, velocity: 0.8 }
}

fn off(key: u8) -> Note {
    Note::Off { frame: 0, key, channel: 0 }
}

#[test]
fn newest_follows_the_newest_note() {
    let mut test = Test::new("env");
    test.synths[0].keys[2] = Some(60);
    assert_eq!(test.hear(&[on(60)], [0.0; 4]), 0.3);
    // The next note is known before its voice starts: the old one goes on.
    assert_eq!(test.hear(&[on(64)], [0.0; 4]), 0.3);
    test.synths[0].keys[0] = Some(64);
    assert_eq!(test.hear(&[], [0.0; 4]), 0.1);
    test.synths[0].keys[1] = Some(67);
    assert_eq!(test.hear(&[on(67)], [0.0; 4]), 0.2);
    // Its voice ends, others are still there.
    test.synths[0].keys[1] = None;
    let heard = test.hear(&[off(67)], [0.0; 4]);
    assert!(heard == 0.1 || heard == 0.3, "{heard}");
    test.synths[0].keys = [None; 4];
    assert_eq!(test.hear(&[], [0.0; 4]), 0.0);
}

#[test]
fn newest_follows_a_key_that_is_played_again() {
    // In any order of the slots, while the first voice still fades out.
    for (old, new) in [(0, 2), (2, 0)] {
        let mut test = Test::new("env");
        let level = |slot: usize| 0.1 + slot as f32 / 10.0;
        test.synths[0].keys[old] = Some(60);
        assert_eq!(test.hear(&[on(60)], [0.0; 4]), level(old));
        // Known before the new voice starts.
        assert_eq!(test.hear(&[on(60)], [0.0; 4]), level(old));
        test.synths[0].keys[new] = Some(60);
        assert_eq!(test.hear(&[], [0.0; 4]), level(new));
        // At the same moment, with another key in between.
        test.synths[0].keys[3] = Some(64);
        assert_eq!(test.hear(&[on(64)], [0.0; 4]), 0.4);
        // The synth restarts the voice that has the key.
        test.synths[0].keys[old] = None;
        assert_eq!(test.hear(&[on(60)], [0.0; 4]), level(new));
    }
}

#[test]
fn newest_works_without_notes() {
    // Firmware that plays a sequence of its own.
    let mut test = Test::new("env");
    test.synths[0].keys[3] = Some(50);
    assert_eq!(test.hear(&[], [0.0; 4]), 0.4);
}

#[test]
fn sum_adds_voices() {
    let mut test = Test::new("osc");
    test.synths[0].keys = [Some(1), Some(2), Some(3), None];
    assert_eq!(test.hear(&[], [0.0; 4]), 0.75);
}

#[test]
fn every_synth_has_these_sources() {
    let mut gate = Test::new("xmod.gate");
    assert_eq!(gate.hear(&[on(60), on(64)], [0.0; 4]), 1.0);
    assert_eq!(gate.hear(&[off(60)], [0.0; 4]), 1.0);
    assert_eq!(gate.hear(&[off(64)], [0.0; 4]), 0.0);
    // Notes that come with no frames, from a plugin that cuts its buffer at each note.
    let clock = Clock { song: 0.0, playing: false, tempo: 120.0 };
    let alone = |test: &mut Test, note| {
        test.engines[0].render(&mut test.synths[0], clock, &[note], [0.0; 4], [&mut [], &mut []]);
    };
    alone(&mut gate, on(60));
    assert_eq!(gate.hear(&[], [0.0; 4]), 1.0);
    alone(&mut gate, off(60));
    assert_eq!(gate.hear(&[], [0.0; 4]), 0.0);
    // The host stops audio while a key is down, and never sends its end.
    assert_eq!(gate.hear(&[on(60)], [0.0; 4]), 1.0);
    gate.engines[0].prepare(FORMAT);
    assert_eq!(gate.hear(&[], [0.0; 4]), 0.0);
    assert_eq!(Test::new("xmod.velocity").hear(&[on(60)], [0.0; 4]), 0.8);
    assert_eq!(Test::new("xmod.note").hear(&[on(72)], [0.0; 4]), 0.2);
    let mut macros = Test::new("xmod.macro3");
    let heard = macros.hear(&[], [0.0, 0.0, 0.6, 0.0]);
    assert!((heard - 0.6).abs() < 1e-6);
    let mut level = Test::new("xmod.level");
    level.synths[0].loud = 0.5;
    let heard = level.hear(&[], [0.0; 4]);
    assert!((0.4..=0.5).contains(&heard), "{heard}");
    let mut audio = Test::new("xmod.audio");
    audio.synths[0].loud = 0.5;
    assert_ne!(audio.hear(&[], [0.0; 4]), 0.0);
}
