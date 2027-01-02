//! Each module by itself.

use super::*;
use crate::{Chord, Controller, Formula, NoteOut, Scale, chord_of, curve, orbits, phrases, rows, tape, time::division};

const BAR: i64 = 4 * BEAT;

fn of(kind: Kind, values: &[(&str, f32)]) -> Slot {
    values.iter().fold(Slot::new(kind), |slot, (id, value)| slot.with(id, *value))
}

fn still(level: f32) -> Slot {
    of(Kind::Lfo, &[("k7", 0.0), ("k8", level)])
}

/// A clock of this length.
fn clock(step: &str) -> Slot {
    of(Kind::Steps, &[("step", division(step)), ("phrase", 0.0)])
}

fn starts(tape: &Tape, slot: usize) -> Vec<(i64, u8)> {
    keyless(tape, slot).into_iter().filter(|n| n.2).map(|n| (n.0, n.1)).collect()
}

fn keys(tape: &Tape, slot: usize) -> Vec<u8> {
    starts(tape, slot).into_iter().map(|n| n.1).collect()
}

fn at(tape: &Tape, slot: usize, output: usize, beats: f64) -> f32 {
    tape.slots[slot][(beats * BEAT as f64) as usize - tape.start as usize][output]
}

/// Lets a rack play notes of the host's, each with its frame, its key and its velocity or 0.
fn with_keys(patch: &Patch, frames: i64, notes: &[(i64, u8, f32)]) -> Tape {
    let (mut rack, mut tape) = (Rack::new(RATE, patch), Tape::at(0));
    for (frame, key, velocity) in notes {
        let (frame, key, channel) = (*frame as u32, *key, 0);
        rack.note(if *velocity > 0.0 {
            Note::On { frame, key, channel, velocity: *velocity }
        } else {
            Note::Off { frame, key, channel }
        });
    }
    play(&mut rack, &mut tape, frames, || 480);
    tape
}

#[test]
fn curve_draws_its_points() {
    let slot = of(Kind::Curve, &[]);
    let whole = record(&patch([slot.clone()]), 2 * BAR);
    for (beat, level) in [(0.0, 0.0), (1.0, 0.5), (2.0, 1.0), (3.0, 0.5), (6.0, 1.0)] {
        assert!(near(at(&whole, 0, 0, beat), level) && near(at(&whole, 0, 1, beat), 1.0 - level), "at {beat}");
    }
    assert_eq!((whole.rises(0, 2), whole.rises(0, 3)), (vec![0, BAR], vec![BAR]), "start and end, to the frame");
    let drawn = curve(&slot.values, (0..100).map(|i| f64::from(i) / 100.0));
    for (i, y) in drawn.iter().enumerate() {
        assert!(near(*y, at(&whole, 0, 0, i as f64 / 25.0)), "the page shows what is heard");
    }

    let bent = of(Kind::Curve, &[("b1", 0.8), ("k6", 4.0), ("x3", 0.75), ("y3", 0.25), ("k7", 0.5)]);
    let levels = curve(&bent.values, [0.25, 0.5, 0.75, 1.0]);
    assert!(levels[0] < 0.25 && near(levels[1], 0.5) && near(levels[2], 0.125) && near(levels[3], 0.125), "{levels:?}");
    let levels = curve(&bent.values, (0..200).map(|i| f64::from(i) / 200.0));
    assert!(levels.iter().all(|y| (y * 8.0).fract() == 0.0), "STEPS");
    let empty = of(Kind::Curve, &[("s1", 0.0), ("s2", 0.0), ("s3", 0.0)]);
    assert_eq!(curve(&empty.values, [0.5]), [0.0]);
}

#[test]
fn curve_plays_in_four_ways() {
    let level = |play: f32, beat: f64| {
        let slot = of(Kind::Curve, &[("play", play), ("y1", 0.2), ("phrase", 0.0)]);
        at(&record(&patch([slot]), 2 * BAR), 0, 0, beat)
    };
    assert!(near(level(0.0, 4.0), 0.2) && near(level(0.0, 5.0), 0.6));
    assert!(near(level(1.0, 1.0), 1.0) && near(level(1.0, 2.0), 0.0) && near(level(1.0, 3.0), 1.0), "there and back");
    assert!(near(level(2.0, 1.0), 0.6) && near(level(2.0, 5.0), 0.0), "once");

    let mut slot = of(Kind::Curve, &[("play", 3.0), ("length", division("1/4")), ("y3", 0.3)]);
    slot.notes = NotesFrom::Slot(1);
    let notes = of(Kind::Steps, &[("step", division("1/2")), ("s1", 0.0)]);
    let tape = record(&patch([slot, notes]), BAR);
    assert!(near(at(&tape, 0, 0, 1.9), 0.3), "it waits at its end");
    assert!(near(at(&tape, 0, 0, 2.5), 1.0) && near(at(&tape, 0, 0, 3.5), 0.3));
    assert_eq!((tape.rises(0, 2), tape.rises(0, 3)), (vec![2 * BEAT], vec![3 * BEAT]));
}

#[test]
fn follow_hears_loudness_and_brightness() {
    fn tone(frame: i64) -> f32 {
        let on = (4_800..24_000).contains(&frame);
        if on { 0.25 * (std::f32::consts::TAU * (frame as f32) * 440.0 / 48_000.0).sin() } else { 0.0 }
    }
    let slot =
        |values: &[(&str, f32)]| values.iter().fold(of(Kind::Follow, &[("from", 1.0)]), |s, (i, x)| s.with(i, *x));
    let patch = patch([
        slot(&[("k3", 0.5)]),
        slot(&[("detect", 1.0), ("k2", 0.05), ("k3", 0.05)]),
        slot(&[("k5", 50.0)]),
        slot(&[("k1", 12.0), ("k3", 0.5)]),
    ]);
    let mut tape = Tape { sound: Some(tone), ..Tape::at(0) };
    play(&mut Rack::new(RATE, &patch), &mut tape, BAR, || 333);
    let level = |slot: usize, frame: usize| tape.slots[slot][frame][0];
    // A quarter is −12 dB, and RMS of a sine is 3 dB less.
    assert!((level(0, 20_000) - 0.8).abs() < 0.02, "{}", level(0, 20_000));
    assert!((level(1, 20_000) - 0.75).abs() < 0.02, "{}", level(1, 20_000));
    assert!(level(2, 20_000) < 0.3, "a cut keeps it out");
    assert!((level(3, 20_000) - 1.0).abs() < 0.02);
    assert!(level(0, 4_000) == 0.0 && (level(0, 90_000) - 0.4).abs() < 0.02);
    for (output, name) in [(1, "gate"), (2, "onset")] {
        let rises = tape.rises(0, output);
        assert!(rises.len() == 1 && (4_800..4_860).contains(&rises[0]), "{name}: {rises:?}");
    }
    let onset = tape.output(0, 2).iter().filter(|x| **x > 0.5).count();
    assert!((200..260).contains(&onset), "{onset}");
    // 440 Hz lies 4.46 octaves above 20 Hz, of 9.97.
    assert!((tape.slots[0][20_000][3] - 0.447).abs() < 0.02, "{}", tape.slots[0][20_000][3]);
}

#[test]
fn follow_shows_its_bands_and_lets_them_be_heard() {
    let mut rack = Rack::new(RATE, &patch([of(Kind::Follow, &[("k3", 0.5)])]));
    let side: Vec<f32> = (0..4800).map(|i| (std::f32::consts::TAU * i as f32 / 48.0).sin()).collect();
    for _ in 0..10 {
        rack.sidechain([&side, &side]);
        rack.render(4800, &mut Tape::at(0));
    }
    let crate::Sound { level, bands, onsets } = rack.sound(0).unwrap();
    assert_eq!(onsets, 1);
    assert!(level.abs() < 0.5, "{level} dB");
    let loudest = (0..crate::BANDS).max_by(|a, b| bands[*a].total_cmp(&bands[*b])).unwrap();
    assert!((800.0..1250.0).contains(&crate::band_hertz(loudest)), "{} Hz", crate::band_hertz(loudest));
    assert!(bands[loudest] > 0.95 && bands[0] < 0.5 && bands[31] < 0.5, "{bands:?}");
    assert!(rack.sound(1).is_none());
}

#[test]
fn drift_wanders() {
    let play = |values: &[(&str, f32)]| {
        record(&patch([of(Kind::Drift, &[("phrase", 1.0)]), of(Kind::Drift, values)]), 2 * BAR)
    };
    let tape = play(&[("k5", 1.0), ("k4", 1.0), ("k6", 0.0), ("k2", 0.0), ("k1", division("1/4")), ("range", 1.0)]);
    let bar = BAR as usize;
    for output in 0..OUTPUTS {
        let line = tape.output(0, output);
        assert_eq!(line[1000..bar], line[bar + 1000..], "the same in each phrase");
        let (low, high) = line.iter().fold((1.0_f32, -1.0_f32), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!(high - low > 0.3, "it moves: {low} to {high}");
        assert!(line[..bar].windows(2).all(|p| (p[1] - p[0]).abs() < 0.001), "without a jump");
        let jumps = tape.output(1, output);
        assert!(jumps == tape.output(1, 0), "LIKENESS makes them one");
        assert!(jumps.iter().all(|x| (0.0..=1.0).contains(x)));
        assert!((1000..20_000).all(|i| jumps[i] == jumps[1000]) && jumps[1000] != jumps[30_000], "only jumps");
    }
    assert_ne!(tape.output(0, 0), tape.output(0, 1));
    // PULL keeps it near the middle.
    let wide = |pull: f32| play(&[("k3", pull)]).output(1, 0).iter().map(|x| x.abs()).sum::<f32>();
    assert!(wide(1.0) < 0.3 * wide(0.0));
}

#[test]
fn euclid_spreads_its_hits() {
    let slot =
        of(Kind::Euclid, &[("k1", 3.0), ("l1", 8.0), ("k2", 5.0), ("l2", 8.0), ("k6", 1.0), ("k3", 40.0), ("l3", 3.0)]);
    let tape = record(&patch([slot.clone()]), 2 * BEAT);
    let ring = |output| tape.rises(0, output).into_iter().map(|f| f / SIXTEENTH).collect::<Vec<_>>();
    assert_eq!(ring(0), [0, 3, 6], "the tresillo");
    assert_eq!(ring(1), [0, 1, 3, 5, 6], "a cinquillo, one later");
    assert_eq!(ring(2), [0, 1, 2, 3, 4, 5, 6, 7], "never more hits than steps");
    assert_eq!(ring(3), [] as [i64; 0]);
    let first: Vec<_> = starts(&tape, 0).into_iter().filter(|n| n.0 == 0).map(|n| n.1).collect();
    assert_eq!(first, [36, 38, 42], "each ring has its note");
    assert_eq!(
        tape.output(0, 0).iter().filter(|x| **x > 0.5).count() as i64,
        3 * SIXTEENTH / 2,
        "gates of half a step"
    );
    let back = record(&patch([slot.with("direction", 1.0)]), 2 * BEAT);
    assert_eq!(back.rises(0, 0), [1, 4, 7].map(|i| i * SIXTEENTH));
}

/// A chord of three notes that is saved.
fn arp(values: &[(&str, f32)]) -> Slot {
    let chord = [("s1", 1.0), ("n1", 60.0), ("s2", 1.0), ("n2", 67.0), ("s3", 1.0), ("n3", 64.0)];
    values.iter().fold(of(Kind::Arp, &chord), |slot, (id, value)| slot.with(id, *value))
}

#[test]
fn arp_plays_in_every_order() {
    let order = |values: &[(&str, f32)]| keys(&record(&patch([arp(values)]), 2 * BEAT), 0);
    assert_eq!(order(&[])[..6], [60, 64, 67, 60, 64, 67]);
    assert_eq!(order(&[("order", 1.0)])[..4], [67, 64, 60, 67]);
    assert_eq!(order(&[("order", 2.0)]), [60, 64, 67, 64, 60, 64, 67, 64]);
    assert_eq!(order(&[("order", 3.0)])[..4], [60, 67, 64, 60], "as they are saved");
    assert_eq!(order(&[("k1", 2.0)]), [60, 64, 67, 72, 76, 79, 60, 64]);
    assert_eq!(order(&[("k6", 1.0)])[..3], [64, 67, 60], "ROTATE");
    assert_eq!(order(&[("k7", 4.0)]), [60, 64, 67, 64, 67, 60], "SKIP leaves out every fourth");
    let random = order(&[("order", 4.0), ("k1", 4.0)]);
    assert!(random.len() == 8 && random.iter().any(|k| *k != random[0]));
    let chord = record(&patch([arp(&[("order", 5.0)]), arp(&[("order", 5.0), ("k8", 1.0)])]), BEAT);
    assert_eq!(starts(&chord, 0)[..3], [(0, 60), (0, 64), (0, 67)]);
    let strummed = starts(&chord, 1);
    assert!(strummed[0] == (0, 60) && strummed[1].0 == SIXTEENTH / 6 && strummed[2].1 == 67, "{strummed:?}");
    let ratchet = record(&patch([arp(&[("k5", 2.0), ("k3", 75.0)])]), BEAT);
    let s = SIXTEENTH;
    assert_eq!(starts(&ratchet, 0)[..4], [(0, 60), (s * 3 / 4, 60), (s * 3 / 2, 64), (s * 7 / 4, 64)], "and swing");
    assert_eq!(ratchet.rises(0, 3), [0, 3 * s + s / 2], "a cycle has three steps");
    let some = order(&[("k4", 0.5), ("step", division("1/64"))]).len();
    assert!((6..26).contains(&some), "about half of 32: {some}");
}

#[test]
fn arp_follows_the_keys() {
    let s = SIXTEENTH;
    let notes = [
        (0, 48, 0.9),
        (0, 52, 0.9),
        (4 * s - 100, 48, 0.0),
        (4 * s - 100, 52, 0.0),
        (6 * s - 100, 50, 0.5),
        (7 * s, 50, 0.0),
    ];
    let sounds = |latch: f32| {
        let tape = with_keys(&patch([of(Kind::Arp, &[("latch", latch)])]), 9 * s, &notes);
        tape.assert_notes_end_or_held();
        starts(&tape, 0).into_iter().map(|(frame, key)| (frame / s, key)).collect::<Vec<_>>()
    };
    // Keys are heard one tick later, so the first step has gone by.
    assert_eq!(sounds(0.0), [(1, 48), (2, 52), (3, 48), (6, 50), (7, 50)]);
    assert_eq!(sounds(1.0), [(1, 48), (2, 52), (3, 48), (4, 52), (5, 48), (6, 50), (7, 50), (8, 50)], "LATCH");

    let mut slot = Slot::new(Kind::Arp);
    slot.notes = NotesFrom::Slot(1);
    let chords = of(Kind::Chords, &[("k1", 3.0), ("k5", 0.0)]);
    let tape = record(&patch([slot, chords]), BEAT);
    assert_eq!(keys(&tape, 0), [48, 51, 55, 48], "a chord from another slot");
}

#[test]
fn melody_has_a_form() {
    let slot =
        |values: &[(&str, f32)]| values.iter().fold(of(Kind::Melody, &[("phrase", 5.0)]), |s, (i, x)| s.with(i, *x));
    let one = |values: &[(&str, f32)]| phrases(&patch([slot(values)]), 0, 4.0, 0, 0..8);
    let same = one(&[("k7", 0.0)]);
    assert!(same[0].notes.len() > 2);
    assert!([1, 3, 4].iter().all(|i| same[*i] == same[0]) && same[2].notes != same[0].notes, "A A' B A\"");
    assert_eq!(same.iter().map(|p| p.form).collect::<Vec<_>>(), [0, 0, 2, 0, 0, 0, 2, 0]);
    let evolving = one(&[("k7", 0.3)]);
    let changes = |p: &crate::Phrase| p.notes.iter().filter(|n| n.3).count();
    assert!(changes(&evolving[0]) == 0 && (1..8).map(|i| changes(&evolving[i])).sum::<usize>() > 3);
    let rhythm = |p: &crate::Phrase| p.notes.iter().map(|n| (n.0, n.1)).collect::<Vec<_>>();
    assert_eq!(rhythm(&evolving[0]), rhythm(&evolving[1]), "what changes is the pitch");
    let kept = one(&[("k7", 0.3), ("keep", 2.0)]);
    assert!(kept.iter().all(|p| p.notes == evolving[1].notes), "KEEP plays one phrase for ever");

    // What the page shows is what is played.
    let tape = record(&patch([slot(&[("k7", 0.3)])]), 4 * BAR);
    let drawn = (0..)
        .zip(&evolving[..4])
        .flat_map(|(bar, phrase)| phrase.notes.iter().map(move |n| (bar * BAR + i64::from(n.0) * SIXTEENTH, n.2)));
    assert_eq!(starts(&tape, 0), drawn.collect::<Vec<_>>());
    assert_eq!(tape.rises(0, 3), [0, BAR, 2 * BAR, 3 * BAR]);
    let scale = Scale::new(0, 1);
    assert!(keys(&tape, 0).iter().all(|k| scale.nearest((*k).into()) == i32::from(*k)), "in the scale");
    let only = |values: &[(&str, f32)]| {
        let mut all: Vec<(&str, f32)> = vec![("p2", 0.0), ("p4", 0.0), ("p6", 0.0), ("p7", 0.0)];
        all.extend_from_slice(values);
        one(&all).iter().flat_map(|p| p.notes.clone()).filter(|n| ![0, 3, 7].contains(&(n.2 % 12))).count()
    };
    assert!(only(&[]) < 5, "it prefers what it is told to");
}

#[test]
fn keys_are_heard_one_at_a_time() {
    let slot = |values: &[(&str, f32)]| of(Kind::Keys, values);
    let slots = patch([
        slot(&[]),
        slot(&[("priority", 1.0)]),
        slot(&[("priority", 2.0), ("k5", 0.1)]),
        slot(&[("k1", 62.0), ("k4", 0.5)]),
    ]);
    let notes = [(0, 60, 1.0), (1000, 72, 0.5), (2000, 48, 0.25), (3000, 48, 0.0), (4000, 60, 0.0), (20_000, 72, 0.0)];
    let tape = with_keys(&slots, 24_000, &notes);
    let pitch = |slot: usize, frame: usize| tape.slots[slot][frame][0] * 5.0;
    let frames = [500, 1500, 2500, 3500, 4500, 21_000];
    assert_eq!(frames.map(|f| pitch(0, f).round()), [0.0, 1.0, -1.0, 1.0, 1.0, 1.0], "the last one");
    assert_eq!(frames.map(|f| pitch(1, f).round()), [0.0, 0.0, -1.0, 0.0, 1.0, 1.0], "the lowest");
    assert!(near(pitch(2, 1016 + 2400), 0.5) && near(pitch(2, 8000), 1.0), "a glide of 0.1 s");
    assert_eq!(tape.rises(0, 2), [16]);
    assert!(near(tape.slots[0][2500][1], 0.25));
    assert_eq!(keyless(&tape, 3), [(1016, 72, true), (20_016, 72, false)], "only keys from D4 on");
    let soft = tape.slots[3][1500][1];
    assert!(soft < 0.4, "VEL CURVE: {soft}");
    tape.assert_notes_end();
}

#[test]
fn wheels_pedals_and_buttons_reach_the_keys() {
    let slot = of(Kind::Keys, &[("k3", 12.0), ("k6", 0.0), ("channel", 2.0)]);
    let mut rack = Rack::new(RATE, &patch([slot]));
    let mut tape = Tape::at(0);
    let on = |frame, key, channel| Note::On { frame, key, channel, velocity: 0.8 };
    rack.note(on(0, 60, 1));
    rack.note(on(0, 64, 0));
    rack.control(100, Controller::Bend, 0.5);
    rack.control(100, Controller::Pressure, 0.7);
    rack.control(200, Controller::Cc(64), 1.0);
    rack.note(Note::Off { frame: 300, key: 60, channel: 1 });
    rack.control(600, Controller::Cc(64), 0.0);
    rack.render(1000, &mut tape);
    assert!(near(tape.slots[0][90][0], 0.0) && near(tape.slots[0][500][0], 0.1), "half of an octave up");
    assert!(near(tape.slots[0][500][3], 0.7));
    assert_eq!(keyless(&tape, 0), [(16, 60, true), (608, 60, false)], "only channel 2, until the pedal is up");
    assert_eq!((rack.moved(), rack.controller(Controller::Pressure)), (Some((4, Controller::Cc(64))), 0.7));

    tape.frame += 1000;
    rack.note(on(0, 65, 1));
    rack.render(1000, &mut tape);
    tape.frame += 1000;
    assert_eq!((rack.held(0), rack.host_keys() >> 65 & 1), (1 << 65, 1));
    rack.restart(0);
    rack.render(1000, &mut tape);
    assert_eq!(rack.held(0), 0, "RELEASE ALL");
    tape.assert_notes_end();
}

#[test]
fn math_joins_values() {
    let results = |values: &[(&str, f32)]| {
        let mut patch = patch([still(0.5), still(-0.25), still(0.1), of(Kind::Math, values)]);
        for (from, input) in [(1, "sample"), (2, "sample2"), (3, "sample3")] {
            patch.route(&format!("slot{from}.a"), &format!("slot4.{input}"), 1.0).unwrap();
        }
        record(&patch, BEAT).slots[3][20_000]
    };
    let is = |values: &[(&str, f32)], expected: [f32; 4]| {
        let found = results(values);
        assert!(found.iter().zip(expected).all(|(a, b)| near(*a, b)), "{values:?}: {found:?}, not {expected:?}");
    };
    is(&[], [0.35, -0.0125, 0.5, 1.0]);
    is(&[("choice", 1.0), ("compare", 3.0)], [0.35, -0.0125, -0.25, 0.0]);
    is(&[("choice", 2.0), ("k1", 0.0), ("compare", 0.0)], [-0.15, 0.0, -0.05, 1.0]);
    is(&[("choice", 3.0), ("compare", 1.0), ("k5", 0.6)], [0.35, -0.0125, 0.75, 0.0]);
    is(&[("k8", 1.0), ("compare", 2.0), ("k5", 0.3)], [1.0, 0.9875, 1.0, 1.0]);
    is(&[("k7", 4.0)], [0.5, 0.0, 0.5, 1.0]);

    // HOLD keeps what was there, and SLEW takes its time.
    let ramp = of(Kind::Lfo, &[("k1", division("1/2"))]);
    let mut patch = patch([ramp, clock("1/4"), of(Kind::Math, &[]), of(Kind::Math, &[("k6", 0.1)])]);
    patch.route("slot1.a", "slot3.sample", 1.0).unwrap();
    patch.route("slot2.c", "slot3.clock", 1.0).unwrap();
    patch.route("slot2.c", "slot4.sample", 1.0).unwrap();
    let tape = record(&patch, BAR);
    let sum = tape.output(2, 0);
    assert!((1000..11_000).all(|i| sum[i] == sum[1000]) && sum[15_000] != sum[16_000]);
    // The gate is open for 55 %.
    let falls = tape.slots[3][BEAT as usize * 55 / 100 + 4800][0];
    assert!((falls - 0.368).abs() < 0.01, "{falls}");
}

#[test]
fn chaos_moves_and_repeats() {
    for system in 0..4 {
        let slot = |seed: f32| {
            of(Kind::Chaos, &[("system", system as f32), ("seed", seed), ("phrase", 2.0), ("k1", division("1/2"))])
        };
        let patch = patch([slot(0.0), slot(1.0)]);
        let tape = record(&patch, 4 * BAR);
        let phrase = 2 * BAR as usize;
        for output in 0..3 {
            let line = tape.output(0, output);
            let (low, high) = line.iter().fold((1.0_f32, -1.0_f32), |(a, b), x| (a.min(*x), b.max(*x)));
            assert!(high - low > 0.5, "system {system}, {output}: from {low} to {high}");
            assert!(line[..phrase].windows(2).all(|p| (p[1] - p[0]).abs() < 0.02), "no jumps");
            assert_eq!(line[100..phrase], line[phrase + 100..], "each phrase is the same");
            assert_ne!(line[phrase - 100], tape.output(1, output)[phrase - 100], "a seed decides");
        }
        assert!(!tape.rises(0, 3).is_empty(), "system {system}: two of them meet");
        let drawn = orbits(&patch, 0, 4.0, 0, (0..80).map(|i| f64::from(i) * 0.1));
        for (i, bodies) in drawn.iter().enumerate() {
            let x = at(&tape, 0, 0, i as f64 * 0.1);
            assert!(
                (bodies[0][0] - x).abs() < 0.01,
                "system {system} at {i}: the page shows {}, not {x}",
                bodies[0][0]
            );
        }
    }
    let regular = of(Kind::Chaos, &[("k2", 0.0), ("k4", 1.0), ("k5", 1.0)]);
    let all = orbits(&patch([regular]), 0, 4.0, 0, (0..64).map(|i| f64::from(i) * 0.25));
    let size = |p: [f32; 2]| p[0].hypot(p[1]);
    assert!(all.iter().all(|b| (size(b[0]) - size(b[1])).abs() < 0.15), "without CHAOS, three bodies turn together");
}

#[test]
fn turing_loops_and_changes() {
    let play = |values: &[(&str, f32)]| {
        let fixed = of(Kind::Turing, &[("k1", 8.0), ("k5", 1.0), ("phrase", 0.0)]);
        let patch = patch([values.iter().fold(fixed, |s, (i, x)| s.with(i, *x))]);
        let laps: Vec<Vec<u8>> = keys(&record(&patch, 4 * BAR), 0).chunks(8).map(<[u8]>::to_vec).collect();
        (laps, patch)
    };
    let (laps, loops) = play(&[("k2", 0.0)]);
    // The first lap reads what was there before it.
    assert!(laps.len() == 8 && laps[1..].iter().all(|lap| *lap == laps[1]) && laps[1].iter().any(|k| *k != laps[1][0]));
    let (kept, _) = play(&[("k2", 0.5), ("keep", 4.0)]);
    assert!(kept[1..].iter().all(|lap| *lap == kept[1]));
    let (laps, changes) = play(&[("k2", 0.3)]);
    assert!(laps[1..].windows(2).filter(|p| p[0] != p[1]).count() >= 4, "{laps:?}");

    let bits = |patch: &Patch, lap| tape(patch, 0, 0, lap);
    assert_eq!(bits(&loops, 0), bits(&loops, 7));
    assert!(
        (1..8).all(|lap| {
            let (old, new) = (bits(&changes, lap - 1), bits(&changes, lap));
            old.iter().zip(&new).all(|(old, new)| old.0 == new.0 || new.1)
        }),
        "only what is new differs"
    );
    let mut turned = loops.clone();
    assert!(turned.slots[0].as_mut().unwrap().set("b3", 1.0));
    let differs: Vec<_> = bits(&loops, 0).iter().zip(bits(&turned, 0)).map(|(a, b)| a.0 != b.0).collect();
    assert_eq!(differs, [false, false, true, false, false, false, false, false]);

    // BITS is the number itself, from 0 to 1.
    let values = record(&loops, BAR).output(0, 3);
    assert!((0..8).all(|i| (values[(i * SIXTEENTH) as usize + 10] * 255.0).fract().min(0.001) < 0.001));
}

#[test]
fn cells_grow_by_their_rule() {
    let mut slot = of(Kind::Cells, &[("k1", 90.0), ("k2", 16.0), ("k3", 0.0), ("c9", 2.0), ("k6", 16.0), ("k5", 8.0)]);
    let all = rows(&patch([slot.clone()]), 0, 0, 5);
    assert_eq!(
        all,
        [1 << 8, 1 << 7 | 1 << 9, 1 << 6 | 1 << 10, 0b1010_1010 << 4, 1 << 4 | 1 << 12],
        "a triangle of Sierpinski"
    );
    let tape = record(&patch([slot.clone()]), 2 * BEAT);
    let step = BEAT / 2;
    let expected: Vec<_> = starts(&tape, 0).into_iter().filter(|n| n.0 < 2 * step).collect();
    let key = |cell: i32| Scale::new(0, 1).key(7 + cell) as u8;
    assert_eq!(expected, [(0, key(8)), (step, key(7)), (step, key(9))], "each cell has its note");
    let value = |output: usize, n: usize| tape.slots[0][n * step as usize + 50][output];
    assert!(near(value(0, 3), 0.25) && near(value(1, 3), 0.25) && near(value(3, 0), 1.0) && near(value(3, 1), 0.0));
    assert!(slot.set("k5", 2.0));
    assert_eq!(
        starts(&record(&patch([slot.clone()]), 2 * BEAT), 0).iter().filter(|n| n.0 == 3 * step).count(),
        2,
        "VOICES"
    );
    assert!(slot.set("k4", 1.0));
    assert_ne!(rows(&patch([slot]), 0, 0, 5), all, "MUTATE");
}

#[test]
fn chords_lead_their_voices() {
    let chords = |values: &[(&str, f32)]| {
        let triads = of(Kind::Chords, &[("k1", 3.0), ("k5", 0.0)]);
        values.iter().fold(triads, |slot, (id, value)| slot.with(id, *value))
    };
    let play = |slot: Slot| -> Vec<Vec<u8>> {
        let all = starts(&record(&patch([slot]), 4 * BAR), 0);
        (0..4).map(|bar| all.iter().filter(|n| n.0 / BAR == bar).map(|n| n.1).collect()).collect()
    };
    // I VI IV V in C minor.
    assert_eq!(play(chords(&[])), [[48, 51, 55], [48, 51, 56], [48, 53, 56], [46, 50, 55]]);
    assert_eq!(play(chords(&[("voicing", 1.0)])), [[48, 51, 55], [56, 60, 63], [53, 56, 60], [55, 58, 62]]);
    assert_eq!(play(chords(&[("voicing", 1.0), ("k3", 1.0)]))[0], [51, 55, 60], "INVERSION");
    assert_eq!(play(chords(&[("voicing", 1.0), ("k2", 1.0)]))[0], [48, 55, 63], "SPREAD");
    assert_eq!(play(chords(&[("q1", 1.0), ("t1", 1.0), ("k5", 0.5)]))[0], [37, 49, 53, 56], "D flat major with a bass");
    assert_eq!(play(chords(&[("q1", 7.0), ("k1", 5.0)]))[0], [48, 52, 55, 59, 60]);

    let tape = record(&patch([chords(&[("k6", 1.0)])]), 2 * BAR);
    assert_eq!(tape.rises(0, 3), [0, BAR]);
    let first: Vec<_> = starts(&tape, 0).iter().take(3).map(|n| n.0).collect();
    assert_eq!(first, [0, BAR / 8, BAR / 4], "STRUM");
    assert!(near(at(&tape, 0, 0, 1.0), -0.2) && near(at(&tape, 0, 1, 1.0), -5.0 / 60.0), "the root and the top");

    let mut notes = chords(&[("play", 1.0)]);
    notes.notes = NotesFrom::Keys;
    let tape = with_keys(&patch([notes]), BEAT, &[(0, 62, 0.8), (1000, 62, 0.0)]);
    let all: Vec<_> = [62, 65, 68].into_iter().flat_map(|k| [(16, k, true), (1016, k, false)]).collect();
    let mut sounds = keyless(&tape, 0);
    sounds.sort_by_key(|n| (n.1, n.0));
    assert_eq!(sounds, all, "a key plays the chord that stands on it");
}

#[test]
fn chords_are_recognised() {
    let major = Scale::new(0, 0);
    let chord = |keys: &[u8]| chord_of(major, keys).map(|Chord { degree, quality, shift }| (degree, quality, shift));
    assert_eq!(chord(&[60, 64, 67]), Some((0, 1, 0)));
    assert_eq!(chord(&[52, 55, 60, 72]), Some((0, 1, 0)), "in any order");
    assert_eq!(chord(&[62, 65, 69, 72]), Some((1, 8, 0)));
    assert_eq!(chord(&[63, 67, 70]), Some((1, 1, 1)), "E flat major stands beside the scale");
    assert_eq!(chord(&[55, 59, 62, 65]), Some((4, 9, 0)));
    assert_eq!(chord(&[60, 61, 62]), Some((0, 0, 0)), "no known one: that of the scale");
    assert_eq!(chord(&[]), None);
}

#[test]
fn echo_repeats_notes_and_values() {
    let mut slot = of(Kind::Echo, &[("k1", 1.0), ("k2", 3.0), ("k3", 0.5), ("k4", 7.0), ("pitch", 1.0)]);
    slot.notes = NotesFrom::Slot(1);
    let one = of(Kind::Steps, &[("k1", 64.0), ("step", division("1/64")), ("k3", 0.5)]);
    let one = (2..=64).fold(one, |slot, i| slot.with(&format!("s{i}"), 0.0));
    let mut all = patch([slot.clone(), one.clone()]);
    all.route("slot2.c", "slot1.sample", 1.0).unwrap();
    let tape = record(&all, BEAT);
    let s = SIXTEENTH;
    assert_eq!(starts(&tape, 0), [(0, 36), (s, 43), (2 * s, 50), (3 * s, 57)]);
    let loud: Vec<_> = tape.notes.iter().filter(|n| n.1 == 0).filter_map(|n| n.3).collect();
    assert!(loud.windows(2).all(|p| near(p[1], p[0] * 0.5)), "{loud:?}");
    let lengths = keyless(&tape, 0).chunks(2).map(|p| p[1].0 - p[0].0).collect::<Vec<_>>();
    assert!(lengths.iter().all(|l| *l == lengths[0]), "each is as long as the first: {lengths:?}");
    // The gate of the note comes back as a value, half as high each time.
    for (output, from, level) in [(0, s, 0.5), (1, 2 * s, 0.25), (2, 3 * s, 0.125)] {
        let y = tape.slots[0][from as usize + 300][output];
        assert!((y - level).abs() < 0.01, "{output}: {y}");
        assert!(tape.slots[0][from as usize - 300][output].abs() < 0.01);
    }
    assert!(near(tape.slots[0][300][3], 1.0), "ALL has the value itself too");

    let out = slot.with("input", 1.0).with("k8", 1.0).with("pitch", 0.0).with("k4", 1.0);
    let tape = record(&patch([out, one]), BEAT);
    assert_eq!(starts(&tape, 0), [(s, 38), (s * 3 / 2, 39), (s * 7 / 4, 41)], "faster and faster, in C minor");
}

#[test]
fn divide_counts() {
    let index = |name: &str| {
        (0..23).find(|i| Kind::Divide.table().get(0).unwrap().0.span.text(*i as f32 / 22.0) == name).unwrap() as f32
    };
    let slot = of(
        Kind::Divide,
        &[
            ("k1", index("/2")),
            ("k2", index("/3")),
            ("k3", index("x2")),
            ("k4", index("/2")),
            ("k8", 1.0),
            ("phrase", 0.0),
        ],
    );
    let tape = record(&patch([slot.clone(), slot.clone().with("j4", 8.0).with("w1", 0.25).with("j2", 1.0)]), 3 * BEAT);
    let s = SIXTEENTH;
    assert_eq!(tape.rises(0, 0), [0, 2, 4, 6, 8, 10].map(|i| i * s));
    assert_eq!(tape.rises(0, 1), [0, 3, 6, 9].map(|i| i * s));
    assert_eq!(tape.rises(0, 2), (0..24).map(|i| i * s / 2).collect::<Vec<_>>());
    assert_eq!(tape.rises(0, 3), [1, 3, 5, 7, 9, 11].map(|i| i * s), "one step later");
    assert_eq!(tape.output(0, 0)[..2 * s as usize].iter().filter(|x| **x > 0.5).count() as i64, s);
    assert_eq!(tape.output(1, 0)[..2 * s as usize].iter().filter(|x| **x > 0.5).count() as i64, s / 2, "WIDTH");
    assert_eq!(tape.rises(1, 1), [0, 4, 6, 10].map(|i| i * s), "AND 1");

    let mut clocked = patch([clock("1/4"), slot]);
    clocked.route("slot1.c", "slot2.clock", 1.0).unwrap();
    let tape = record(&clocked, 2 * BAR);
    assert_eq!(tape.rises(1, 0), [0, 2, 4, 6].map(|i| i * BEAT), "of whatever comes in");
}

#[test]
fn formulas_are_heard() {
    let mut slot = of(Kind::Formula, &[("r2", 2.0), ("k1", 0.5)]);
    assert!(slot.set("k2", 3.0), "as RANGE has it");
    slot.formulas = ["sin(beat) * k1", "steps(a * 2, k2)", "every(1)", "x * 2"].map(Formula::new);
    let mut all = patch([slot, still(0.3)]);
    all.route("slot2.a", "slot1.sample", 1.0).unwrap();
    let tape = record(&all, BAR);
    assert!(near(at(&tape, 0, 0, 1.25), 0.5) && near(at(&tape, 0, 0, 2.75), -0.5));
    assert!(near(at(&tape, 0, 1, 1.25), 1.0) && near(at(&tape, 0, 1, 1.01), 0.0));
    assert_eq!(tape.rises(0, 2), [0, 1, 2, 3].map(|i| i * BEAT));
    assert!(near(at(&tape, 0, 3, 1.0), 0.6));

    all.slots[0].as_mut().unwrap().formulas[0].write("sin(beat");
    assert!(near(at(&record(&all, BAR), 0, 0, 1.25), 0.5), "with a mistake, the last one goes on");
    let text = serde_json::to_string(&all).unwrap();
    assert_eq!(serde_json::from_str::<Patch>(&text).unwrap(), all, "also after saving");
}

#[test]
fn controllers_move_what_they_are_routed_to() {
    let mut patch = patch([still(0.0), still(0.0)]);
    patch.midi[4] = Some(Controller::Cc(74));
    patch.route("midi5", "slot1.k8", 0.5).unwrap();
    patch.route("midi1", "slot2.k8", 0.5).unwrap();
    let text = serde_json::to_string(&patch).unwrap();
    assert!(text.contains(r#""midi":["bend","pressure","cc1",null,"cc74",null,null,null]"#), "{text}");
    let mut rack = Rack::new(RATE, &serde_json::from_str(&text).unwrap());
    let mut tape = Tape::at(0);
    rack.control(0, Controller::Cc(74), 0.5);
    rack.control(0, Controller::Bend, -0.5);
    rack.control(0, Controller::Cc(75), 1.0);
    rack.render(200, &mut tape);
    assert!(near(tape.slots[0][100][0], 0.5) && near(tape.slots[1][100][0], -0.5), "{:?}", tape.slots[1][100]);
    let old = r#"{"slots":{}}"#;
    assert_eq!(serde_json::from_str::<Patch>(old).unwrap().midi, Patch::default().midi, "patches from before");
}

#[test]
fn notes_go_to_the_host() {
    let mut patch = patch([of(Kind::Steps, &[("k3", 0.5)]), of(Kind::Steps, &[])]);
    let out = |slot, channel, octave| NoteOut { slot, channel, octave, velocity: 0.5, muted: false };
    patch.outs = vec![out(0, 2, 1), out(0, 3, 0), NoteOut { muted: true, ..out(1, 0, 0) }];
    let mut rack = Rack::new(RATE, &patch);
    rack.locate(Some(Place { frame: 0, beats: 0.0 }), 120.0, 4.0);
    rack.render(SIXTEENTH as usize, &mut Tape::at(0));
    let on = |key, channel| Note::On { frame: 0, key, channel, velocity: 0.8 * 0.5 };
    let off = |key, channel| Note::Off { frame: SIXTEENTH as u32 / 2, key, channel };
    assert_eq!(rack.host_notes(), [on(48, 2), on(36, 3), off(48, 2), off(36, 3)]);
    rack.render(100, &mut Tape::at(0));
    assert_eq!(rack.host_notes().len(), 2);
    patch.outs.remove(0);
    rack.load(&mut Box::new(Program::new(&patch)));
    rack.render(100, &mut Tape::at(0));
    let ends = [Note::Off { frame: 0, key: 48, channel: 2 }, Note::Off { frame: 0, key: 36, channel: 3 }];
    assert_eq!(rack.host_notes(), ends, "a change leaves nothing behind");
}

#[test]
fn host_notes_never_hang() {
    for seed in 0..30 {
        let mut r = Random(seed);
        let any = |r: &mut Random| {
            let mut patch = wild_patch(r.below(100) as u64);
            patch.outs = (0..r.below(17))
                .map(|_| NoteOut {
                    slot: r.below(16) as u8,
                    channel: r.below(16) as u8,
                    octave: r.below(9) as i8 - 4,
                    velocity: 2.0 * r.next(),
                    muted: r.below(4) == 0,
                })
                .collect();
            patch
        };
        let mut rack = Rack::new(RATE, &any(&mut r));
        // Two outputs may send the same key to the same channel.
        let mut held = std::collections::HashMap::<(u8, u8), i32>::new();
        let mut take = |rack: &Rack| {
            for note in rack.host_notes() {
                let (key, channel, add) = match *note {
                    Note::On { key, channel, .. } => (key, channel, 1),
                    Note::Off { key, channel, .. } => (key, channel, -1),
                };
                let count = held.entry((channel, key)).or_default();
                *count += add;
                assert!(*count >= 0);
            }
            held.values().sum::<i32>()
        };
        for _ in 0..40 {
            if r.below(4) == 0 {
                rack.load(&mut Box::new(Program::new(&any(&mut r))));
            }
            let frame = (r.next() * 1e6) as i64;
            rack.locate((r.below(3) > 0).then_some(Place { frame, beats: frame as f64 / BEAT as f64 }), 120.0, 4.0);
            rack.note(Note::On { frame: 0, key: r.below(128) as u8, channel: 0, velocity: 0.5 });
            rack.render(1 + r.below(3000), &mut Tape::at(0));
            take(&rack);
        }
        rack.load(&mut Box::new(Program::new(&Patch::default())));
        rack.render(16, &mut Tape::at(0));
        assert_eq!(take(&rack), 0, "seed {seed}");
    }
}

#[test]
fn the_scale_can_follow_the_keys() {
    let played = |follow: f32, notes: &[(i64, u8, f32)]| {
        let steps = (1..=8).fold(of(Kind::Steps, &[("k1", 8.0)]), |s, i| s.with(&format!("n{i}"), i as f32 - 1.0));
        let mut patch = patch([steps]);
        patch.all[crate::ALL.find("follow").unwrap()] = follow / 2.0;
        let tape = with_keys(&patch, 9 * SIXTEENTH, notes);
        starts(&tape, 0)[1..].iter().map(|n| n.1).collect::<Vec<_>>()
    };
    let chord = [(0, 62, 0.8), (0, 65, 0.8), (0, 69, 0.8), (9000, 62, 0.0), (9000, 65, 0.0), (9000, 69, 0.0)];
    assert_eq!(played(0.0, &chord), [38, 39, 41, 43, 44, 46, 48, 36]);
    assert_eq!(played(1.0, &chord), [40, 41, 43, 45, 46, 48, 50, 38], "D minor, also after the keys are up");
    assert_eq!(played(2.0, &chord), [41, 45, 50, 53, 57, 62, 65, 38], "only D, F and A");
    assert_eq!(played(2.0, &[]), [38, 39, 41, 43, 44, 46, 48, 36]);
}
