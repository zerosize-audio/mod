//! What a rack plays.

mod modules;

use zerosize_xmod::Note;

use crate::{
    Kind, NotesFrom, OUTPUTS, Patch, Place, Program, Rack, SLOTS, Slot,
    chance::{hash, random},
    rack::{Host, Outside},
};

const RATE: f64 = 48_000.0;
/// At 120 beats per minute.
const BEAT: i64 = 24_000;
const SIXTEENTH: i64 = BEAT / 4;

/// Writes down everything.
#[derive(Clone, Default)]
struct Tape {
    start: i64,
    frame: i64,
    slots: Vec<Vec<[f32; OUTPUTS]>>,
    /// Frame, slot, key, and the velocity if it starts.
    notes: Vec<(i64, usize, u8, Option<f32>)>,
    outside: Outside,
    /// What others let slots hear.
    sound: Option<fn(i64) -> f32>,
}

impl Host for Tape {
    fn outside(&mut self, _: usize) -> Outside {
        self.outside
    }

    fn sound(&mut self, _: usize, first: usize, into: &mut [f32]) {
        if let Some(sound) = self.sound {
            into.iter_mut().zip(self.frame + first as i64..).for_each(|(y, frame)| *y = sound(frame));
        }
    }

    fn slot(&mut self, slot: usize, _: Option<&[f32]>, first: usize, lanes: [&[f32]; OUTPUTS]) {
        self.slots.resize(SLOTS, Vec::new());
        assert_eq!(self.slots[slot].len() as i64, self.frame - self.start + first as i64, "no gaps");
        self.slots[slot].extend((0..lanes[0].len()).map(|i| lanes.map(|lane| lane[i])));
    }

    fn note(&mut self, slot: usize, note: Note) {
        let frame = self.frame + i64::from(note.frame());
        self.notes.push(match note {
            Note::On { key, velocity, .. } => (frame, slot, key, Some(velocity)),
            Note::Off { key, .. } => (frame, slot, key, None),
        });
    }
}

impl Tape {
    fn at(start: i64) -> Self {
        Self { start, frame: start, ..Self::default() }
    }

    fn output(&self, slot: usize, output: usize) -> Vec<f32> {
        self.slots[slot].iter().map(|x| x[output]).collect()
    }

    /// Frames at which an output goes above a half.
    fn rises(&self, slot: usize, output: usize) -> Vec<i64> {
        let mut before = 0.0;
        let rises = self.output(slot, output).into_iter().enumerate().filter_map(|(i, x)| {
            let rises = before <= 0.5 && x > 0.5;
            before = x;
            rises.then_some(self.start + i as i64)
        });
        rises.collect()
    }

    /// Every note that starts also ends, and never twice.
    fn assert_notes_end(&self) {
        assert_eq!(self.assert_notes_end_or_held(), [0; SLOTS], "nothing hangs");
    }

    /// The keys that are still held.
    fn assert_notes_end_or_held(&self) -> [u128; SLOTS] {
        let mut held = [0_u128; SLOTS];
        for (frame, slot, key, velocity) in &self.notes {
            let bit = 1 << key;
            assert_eq!(held[*slot] & bit != 0, velocity.is_none(), "key {key} of slot {slot} at {frame}");
            held[*slot] ^= bit;
        }
        held
    }
}

/// Plays a song that moves, in blocks whose lengths come from `block`.
fn play(rack: &mut Rack, tape: &mut Tape, until: i64, mut block: impl FnMut() -> usize) {
    while tape.frame < until {
        let n = block().min((until - tape.frame) as usize);
        rack.locate(Some(Place { frame: tape.frame, beats: tape.frame as f64 / BEAT as f64 }), 120.0, 4.0);
        rack.render(n, tape);
        tape.frame += n as i64;
    }
}

fn record(patch: &Patch, frames: i64) -> Tape {
    let mut tape = Tape::at(0);
    play(&mut Rack::new(RATE, patch), &mut tape, frames, || 512);
    tape
}

fn patch(slots: impl IntoIterator<Item = Slot>) -> Patch {
    let mut patch = Patch::default();
    for (place, slot) in patch.slots.iter_mut().zip(slots) {
        *place = Some(slot);
    }
    patch
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 += 1;
        random(&[self.0, 77])
    }

    fn below(&mut self, n: usize) -> usize {
        self.0 += 1;
        (hash(&[self.0, 78]) % n as u64) as usize
    }
}

fn any_slot(r: &mut Random) -> Slot {
    let mut slot = Slot::new(Kind::ALL[r.below(Kind::ALL.len())]);
    for (i, x) in slot.values.iter_mut().enumerate() {
        if r.below(4) > 0 {
            *x = slot.kind.table().get(i).unwrap().0.span.snap(r.next());
        }
    }
    for i in 0..slot.values.len() {
        slot.values[i] = slot.kind.span(i, &slot.values).unwrap().snap(slot.values[i]);
    }
    slot
}

fn any_patch(seed: u64) -> (Patch, Random, usize) {
    let mut r = Random(seed << 20);
    let mut patch = Patch::default();
    for (x, param) in patch.all.iter_mut().zip(crate::ALL.single) {
        *x = param.span.snap(r.next());
    }
    patch.macros = [0; 4].map(|_| r.next());
    let used = 2 + r.below(SLOTS - 1);
    for place in patch.slots.iter_mut().take(used) {
        *place = Some(any_slot(&mut r));
    }
    (patch, r, used)
}

/// A patch that may do everything.
fn wild_patch(seed: u64) -> Patch {
    let (mut patch, mut r, used) = any_patch(seed);
    let formulas = [
        "sin(beat / 4) * k1",
        "slew(x, 0.01) + hold(b, a > 0)",
        "delay(a, 0.1) * vel + gate",
        "rand(bar * 4) + noise(t * 3) * every(1 / 2)",
        "if(note > 60, c, d + 0.01) % 1",
        "fold(tri(beat) * 3) ^ 2 / k2",
    ];
    for slot in patch.slots.iter_mut().flatten() {
        slot.notes = match r.below(3) {
            0 => NotesFrom::Off,
            1 => NotesFrom::Keys,
            _ => NotesFrom::Slot(r.below(used) as u8),
        };
        if slot.kind == Kind::Formula {
            slot.formulas = [0; 4].map(|_| crate::Formula::new(formulas[r.below(formulas.len())]));
        }
    }
    patch.midi[3] = Some(crate::Controller::Cc(20));
    for _ in 0..r.below(40) {
        let from = match r.below(8) {
            0 => format!("macro{}", 1 + r.below(4)),
            1 => format!("midi{}", 1 + r.below(8)),
            _ => format!("slot{}.{}", 1 + r.below(used), ["a", "b", "c", "d"][r.below(4)]),
        };
        let to = r.below(used);
        let kind = patch.slots[to].as_ref().unwrap().kind;
        let inputs = kind.inputs();
        let id = if r.below(3) == 0 && !inputs.is_empty() {
            inputs[r.below(inputs.len())].id().to_owned()
        } else {
            kind.table().id(r.below(kind.table().len())).unwrap()
        };
        let route = patch.route(&from, &format!("slot{}.{id}", to + 1), 2.0 * r.next() - 1.0).unwrap();
        route.curve.inverted = r.below(4) == 0;
    }
    patch
}

/// Any patch, without what [docs/plugin.md] names as depending on the past.
fn exact_patch(seed: u64) -> Patch {
    let (mut patch, mut r, used) = any_patch(seed);
    for slot in patch.slots.iter_mut().flatten() {
        let kind = slot.kind;
        let mut set = |id: &str, value: f32| assert!(slot.set(id, value), "{id}");
        match kind {
            // So short that an attack is over before the next one.
            Kind::Env => {
                for (id, seconds) in [("k1", 0.01), ("k2", 0.01), ("k3", 0.01), ("k4", 0.2), ("k6", 0.2)] {
                    set(id, seconds * r.next());
                }
                set("mode", r.below(2) as f32);
                set("time", 0.0);
            }
            Kind::Steps => {
                set("k3", 0.3 + 0.7 * r.next());
                set("step", 10.0 + 5.0 * r.next());
            }
            Kind::Hold => set("k1", 6.0 + 14.0 * r.next()),
            Kind::Curve => set("play", r.below(3) as f32),
            Kind::Math => set("k6", 0.0),
            Kind::Arp => {
                set("s2", 1.0);
                set("k4", 0.3 + 0.7 * r.next());
            }
            Kind::Turing => set("k5", 0.3 + 0.7 * r.next()),
            Kind::Melody => set("k6", 0.6 * r.next()),
            _ => {}
        }
    }
    let letters = ["a", "b", "c", "d"];
    for _ in 0..r.below(24) {
        let to = r.below(used);
        let kind = patch.slots[to].as_ref().unwrap().kind;
        // Routes go up, so that there are no loops.
        let from = match r.below(5) {
            0 => format!("macro{}", 1 + r.below(4)),
            _ if to == 0 => continue,
            _ => format!("slot{}.{}", 1 + r.below(to), letters[r.below(4)]),
        };
        let id = kind.table().id(r.below(kind.table().len())).unwrap();
        let slot = patch.slots[to].as_mut().unwrap();
        // Where the settings are read when a step starts, they must not decide whether there is a note: nobody knows then
        // which was the last.
        let only: &[&str] = match kind {
            // A free LFO whose rate moves.
            Kind::Lfo => {
                assert!(slot.set("mode", 0.0));
                if ["mode", "k2", "k5", "start"].contains(&id.as_str()) { &[] } else { &[&id] }
            }
            // Values that are kept although their chance has changed since.
            Kind::Hold => {
                assert!(slot.set("k2", 1.0) && slot.set("k5", 0.0));
                if ["k2", "k5"].contains(&id.as_str()) { &[] } else { &[&id] }
            }
            Kind::Steps => {
                assert!(slot.set("k5", 1.0));
                for i in 1..=64 {
                    assert!(slot.set(&format!("s{i}"), 1.0) && slot.set(&format!("c{i}"), 1.0));
                }
                if id.starts_with(['s', 'c']) || id == "k5" { &[] } else { &[&id] }
            }
            Kind::Env => &["k5"],
            Kind::Curve | Kind::Drift | Kind::Divide | Kind::Math => &[&id],
            Kind::Formula => &["k1", "k2", "k3", "k4", "phrase", "seed"],
            Kind::Follow | Kind::Keys | Kind::Chaos | Kind::Cells => &["k7", "k8"],
            Kind::Euclid => &["v1", "v2", "v3", "v4", "n1", "n2"],
            Kind::Arp => {
                assert!(slot.set("k4", 1.0) && slot.set("k7", 0.0));
                &["k2"]
            }
            Kind::Turing => {
                assert!(slot.set("k5", 1.0) && slot.set("k7", 0.0));
                &["k4", "k8"]
            }
            Kind::Melody => {
                assert!(slot.set("k6", 0.0));
                &["k3", "k8"]
            }
            Kind::Chords => &["k5", "k7"],
            Kind::Echo => &["k1", "k3"],
        };
        let depends = [(Kind::Curve, "play"), (Kind::Math, "k6")].contains(&(kind, &id));
        if depends || !only.contains(&id.as_str()) {
            continue;
        }
        let route = patch.route(&from, &format!("slot{}.{id}", to + 1), 2.0 * r.next() - 1.0).unwrap();
        route.curve.inverted = r.below(2) == 0;
    }
    for to in 1..used {
        let from = r.below(to);
        let plays = patch.slots[from].as_ref().unwrap().kind == Kind::Steps;
        if patch.slots[to].as_ref().unwrap().kind == Kind::Env && plays {
            if r.below(2) == 0 {
                patch.route(&format!("slot{}.c", from + 1), &format!("slot{}.clock", to + 1), 1.0).unwrap();
            } else {
                patch.slots[to].as_mut().unwrap().notes = NotesFrom::Slot(from as u8);
            }
        }
    }
    assert_eq!(Program::new(&patch).loops(), [] as [Vec<usize>; 0]);
    patch
}

fn noise(frame: i64) -> f32 {
    random(&[frame.cast_unsigned(), 5]) - 0.5
}

/// Keys, controllers and a sidechain, in blocks whose lengths come from `block`.
fn perform(patch: &Patch, frames: i64, seed: u64, mut block: impl FnMut() -> usize) -> Tape {
    use crate::Controller;
    let mut r = Random(seed << 30);
    let mut events: Vec<(i64, u8, f32)> = Vec::new();
    for _ in 0..40 {
        let (at, key) = ((r.next() * frames as f32) as i64, 40 + r.below(40) as u8);
        events.push((at, key, r.next().max(0.01)));
        events.push((at + 1 + (r.next() * 20_000.0) as i64, key, 0.0));
    }
    events.sort_by_key(|e| e.0);
    let (mut rack, mut tape) = (Rack::new(RATE, patch), Tape { sound: Some(noise), ..Tape::at(0) });
    while tape.frame < frames {
        let n = block().min((frames - tape.frame) as usize) as i64;
        rack.locate(Some(Place { frame: tape.frame, beats: tape.frame as f64 / BEAT as f64 }), 120.0, 4.0);
        for (at, key, velocity) in events.iter().filter(|e| (tape.frame..tape.frame + n).contains(&e.0)) {
            let frame = (at - tape.frame) as u32;
            rack.note(if *velocity > 0.0 {
                Note::On { frame, key: *key, channel: key % 4, velocity: *velocity }
            } else {
                Note::Off { frame, key: *key, channel: key % 4 }
            });
            let moved = [Controller::Bend, Controller::Pressure, Controller::Cc(64), Controller::Cc(20)];
            rack.control(frame, moved[usize::from(key % 4)], *velocity);
        }
        let side: Vec<_> = (tape.frame..tape.frame + n).map(noise).collect();
        rack.sidechain([&side, &side]);
        rack.render(n as usize, &mut tape);
        tape.frame += n;
    }
    tape
}

fn assert_same(a: &Tape, b: &Tape, what: &str, patch: &Patch) {
    let skip = (b.start - a.start) as usize;
    for (slot, (x, y)) in a.slots.iter().zip(&b.slots).enumerate() {
        let Some(module) = &patch.slots[slot] else { continue };
        let differs = x[skip..].iter().zip(y).position(|(x, y)| x.map(f32::to_bits) != y.map(f32::to_bits));
        if let Some(i) = differs {
            let routes: Vec<_> =
                patch.routes.iter().filter(|r| r.to.to_string().starts_with(&format!("slot{}.", slot + 1))).collect();
            panic!(
                "{what}: slot {} ({}) is {:?}, not {:?}, {i} frames after {}.\n{:?}\n{routes:#?}",
                slot + 1,
                module.kind.name(),
                y[i],
                x[skip + i],
                b.start,
                module
                    .values
                    .iter()
                    .take(12)
                    .enumerate()
                    .map(|(i, x)| module.kind.span(i, &module.values).unwrap().text(*x))
                    .collect::<Vec<_>>(),
            );
        }
    }
}

fn sorted(tape: &Tape) -> Vec<(i64, usize, u8, Option<f32>)> {
    let mut notes = tape.notes.clone();
    notes.sort_by_key(|n| (n.0, n.1));
    notes
}

fn blocks(seeds: std::ops::Range<u64>) {
    for seed in seeds {
        let patch = wild_patch(seed);
        let whole = perform(&patch, 4 * BEAT, seed, || 512);
        for (slot, all) in patch.slots.iter().zip(&whole.slots).filter_map(|(slot, all)| Some((slot.as_ref()?, all))) {
            let bad = all.iter().position(|x| x.iter().any(|x| !(-1.0..=1.0).contains(x)));
            assert_eq!(bad.map(|i| (i, all[i])), None, "{} in patch {seed} stays within its limits", slot.name);
        }
        let mut r = Random(seed);
        let tape = perform(&patch, 4 * BEAT, seed, || 1 + r.below(700));
        assert_same(&whole, &tape, &format!("patch {seed} in other blocks"), &patch);
        assert_eq!(sorted(&whole), sorted(&tape), "patch {seed}");
    }
}

#[test]
fn blocks_of_any_length_sound_the_same() {
    blocks(0..50);
}

#[test]
fn blocks_of_any_length_sound_the_same_in_other_patches() {
    blocks(50..100);
}

#[test]
fn a_jump_sounds_like_the_song() {
    jumps(0..40);
}

#[test]
fn a_jump_sounds_like_the_song_in_other_patches() {
    jumps(40..80);
}

#[test]
fn a_jump_sounds_like_the_song_in_still_other_patches() {
    jumps(80..120);
}

/// For looking further: `SEEDS=1000..1200 cargo test --release -p zerosize-xmod-modules more_jumps -- --ignored`.
#[test]
#[ignore = "takes long"]
fn more_jumps() {
    let seeds = std::env::var("SEEDS").expect("SEEDS is set");
    let (from, to) = seeds.split_once("..").expect("a range");
    jumps(from.parse().unwrap()..to.parse().unwrap());
}

fn jumps(seeds: std::ops::Range<u64>) {
    let (mut jumps, mut cut_short) = (0, 0);
    for seed in seeds {
        let patch = exact_patch(seed);
        let whole = record(&patch, 24 * BEAT);
        let mut r = Random(seed);
        let mut rack = Rack::new(RATE, &patch);
        for _ in 0..8 {
            let start = (r.next() * 23.0 * BEAT as f32) as i64;
            let mut tape = Tape::at(start);
            play(&mut rack, &mut tape, start + BEAT / 2, || 1 + r.below(700));
            jumps += 1;
            if rack.cut_short {
                cut_short += 1;
                continue;
            }
            assert_same(&whole, &tape, &format!("patch {seed} after a jump"), &patch);
            let later = |tape: &Tape| -> Vec<_> {
                let last = start + BEAT / 2;
                let mut notes: Vec<_> = tape.notes.iter().filter(|n| n.0 > start && n.0 < last).copied().collect();
                notes.sort_by_key(|n| (n.0, n.1));
                notes
            };
            assert_eq!(later(&whole), later(&tape), "patch {seed} from {start}");
        }
    }
    // Up to 16 modules that all move each other: some of these are more than a jump may cost.
    assert!(cut_short * 2 < jumps, "{cut_short} of {jumps} jumps were not exact");
}

/// Not a test: `cargo test --release -p zerosize-xmod-modules speed -- --ignored --nocapture`.
#[test]
#[ignore = "measures"]
fn speed() {
    use std::time::Instant;
    struct Nobody;
    impl Host for Nobody {
        fn outside(&mut self, _: usize) -> Outside {
            Outside::default()
        }
        fn sound(&mut self, _: usize, _: usize, _: &mut [f32]) {}
        fn slot(&mut self, _: usize, _: Option<&[f32]>, _: usize, _: [&[f32]; OUTPUTS]) {}
        fn note(&mut self, _: usize, _: Note) {}
    }
    let frames = 10 * RATE as usize;
    let time = |patch: &Patch| {
        let mut rack = Rack::new(RATE, patch);
        let start = Instant::now();
        rack.render(frames, &mut Nobody);
        start.elapsed().as_secs_f64() / 10.0
    };
    for kind in Kind::ALL {
        let t = time(&patch((0..16).map(|_| Slot::new(kind))));
        println!(
            "16 {:5} {:.3} % of a core, {:.0} ns a tick each",
            kind.name(),
            100.0 * t,
            t * 16.0 / RATE / 16.0 * 1e9
        );
    }
    let fast = Slot::new(Kind::Lfo).with("mode", 1.0).with("k1", 440.0);
    println!("16 LFOs at 440 Hz {:.3} %", 100.0 * time(&patch((0..16).map(|_| fast.clone()))));
    let (mut most, mut sum) = (0.0_f64, 0.0);
    for seed in 0..100 {
        let patch = exact_patch(seed);
        let t = time(&patch);
        (most, sum) = (most.max(t), sum + t);
    }
    println!("any patch {:.3} %, at most {:.3} %", sum, 100.0 * most);
    let jumps = |patch: &Patch| -> Vec<f64> {
        let mut rack = Rack::new(RATE, patch);
        let time = |i: i64| {
            let start = Instant::now();
            let place = Place { frame: i * 300_007, beats: (i * 300_007) as f64 / BEAT as f64 };
            rack.locate(Some(place), 120.0, 4.0);
            rack.render(64, &mut Nobody);
            1000.0 * start.elapsed().as_secs_f64()
        };
        (1..20).map(time).collect()
    };
    for kind in Kind::ALL {
        let most = jumps(&patch([Slot::new(kind)])).into_iter().fold(0.0, f64::max);
        println!("one {} jumps in {most:.3} ms", kind.name());
    }
    let mut times: Vec<_> = (0..100).flat_map(|seed| jumps(&exact_patch(seed))).collect();
    times.sort_by(f64::total_cmp);
    let [half, most, all] = [50, 95, 100].map(|p| times[(times.len() - 1) * p / 100]);
    println!("half of all jumps take {half:.3} ms, 95 % {most:.3} ms, the slowest {all:.3} ms");
}

fn keyless(tape: &Tape, slot: usize) -> Vec<(i64, u8, bool)> {
    tape.notes.iter().filter(|n| n.1 == slot).map(|n| (n.0, n.2, n.3.is_some())).collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn steps_play_on_the_frame() {
    let steps = Slot::new(Kind::Steps).with("k1", 4.0).with("k3", 0.5).with("n2", 7.0).with("s3", 0.0).with("v4", 0.95);
    let mut patch = patch([steps]);
    patch.all = crate::ALL.start();
    let tape = record(&patch, BEAT);
    // C minor, an octave up in the second step, nothing in the third.
    let s = SIXTEENTH;
    let expected = [(0, 36, true), (s / 2, 36, false), (s, 48, true), (s + s / 2, 48, false), (3 * s, 36, true)];
    assert_eq!(keyless(&tape, 0)[..5], expected);
    assert_eq!(tape.rises(0, 2), [0, s, 3 * s], "the gate");
    assert_eq!(tape.rises(0, 3), [3 * s], "an accent is a loud note");
    let cv = tape.output(0, 0);
    assert!(near(cv[s as usize], -0.2) && near(cv[2 * s as usize + 100], -0.2), "the pitch stays until the next");
}

#[test]
fn ties_ratchets_and_swing() {
    let s = SIXTEENTH;
    let steps = Slot::new(Kind::Steps).with("k1", 4.0).with("k3", 0.5).with("s2", 2.0).with("r3", 3.0).with("s4", 0.0);
    let tape = record(&patch([steps.clone()]), BEAT);
    let notes = keyless(&tape, 0);
    assert_eq!(notes[..2], [(0, 36, true), (s + s / 2, 36, false)], "a tie makes it longer");
    let hits: Vec<_> = notes[2..].iter().filter(|n| n.2).map(|n| n.0).collect();
    assert_eq!(hits, [2 * s, 2 * s + s / 3, 2 * s + 2 * s / 3]);

    let swung = record(&patch([Slot::new(Kind::Steps).with("k4", 75.0)]), BEAT);
    assert_eq!(swung.rises(0, 2), [0, s + s / 2, 2 * s, 3 * s + s / 2]);
    let full = record(&patch([Slot::new(Kind::Steps).with("k3", 1.0)]), BEAT);
    assert_eq!(full.rises(0, 2), [0, s, 2 * s, 3 * s], "the gate falls between two notes even if they touch");
}

#[test]
fn directions() {
    let order = |direction: f32| {
        let mut steps = Slot::new(Kind::Steps).with("k1", 4.0).with("direction", direction);
        (0..4).for_each(|i| assert!(steps.set(&format!("n{}", i + 1), i as f32 * 7.0)));
        let notes = keyless(&record(&patch([steps]), 2 * BEAT), 0);
        notes.iter().filter(|n| n.2).map(|n| (n.1 - 36) / 12).collect::<Vec<_>>()
    };
    assert_eq!(order(0.0), [0, 1, 2, 3, 0, 1, 2, 3]);
    assert_eq!(order(1.0), [3, 2, 1, 0, 3, 2, 1, 0]);
    assert_eq!(order(2.0), [0, 1, 2, 3, 2, 1, 0, 1]);
}

#[test]
fn chance_repeats_with_the_phrase_and_changes_with_the_seed() {
    let steps = |seed: f32| Slot::new(Kind::Steps).with("k5", 0.5).with("phrase", 1.0).with("seed", seed);
    let bar = 4 * BEAT;
    let starts = |patch: &Patch, bar_number: i64| -> Vec<i64> {
        let tape = record(patch, 4 * bar);
        let rises = tape.rises(0, 2).into_iter().filter(|f| f.div_euclid(bar) == bar_number);
        rises.map(|f| f % bar).collect()
    };
    let same = patch([steps(1.0)]);
    let first = starts(&same, 0);
    assert!((3..14).contains(&first.len()), "about half of 16: {first:?}");
    assert_eq!(first, starts(&same, 1));
    assert_ne!(first, starts(&patch([steps(2.0)]), 0));
    let mut renewed = same;
    renewed.all[crate::ALL.find("new_seed").unwrap()] = 0.2;
    assert_ne!(starts(&renewed, 0), starts(&renewed, 1), "a new seed every bar");
    assert_eq!(starts(&renewed, 1), starts(&renewed, 1));
}

#[test]
fn held_values_stay_within_their_steps() {
    let hold = Slot::new(Kind::Hold).with("k1", crate::time::division("1/16")).with("k6", 5.0).with("k2", 0.5);
    let tape = record(&patch([hold.clone()]), 16 * BEAT);
    let (mut seen, mut changes) = ([0; 5], 0);
    for output in 0..OUTPUTS {
        let values = tape.output(0, output);
        for (i, pair) in values.windows(2).enumerate() {
            if pair[0] != pair[1] {
                assert_eq!((i as i64 + 1) % SIXTEENTH, 0, "it changes only with a step");
                changes += 1;
            }
        }
        for x in values.iter().step_by(SIXTEENTH as usize) {
            let level = (x + 1.0) * 2.0;
            assert_eq!(level, level.round(), "five levels");
            seen[level as usize] += 1;
        }
    }
    assert!(seen.iter().all(|n| *n > 5), "{seen:?}");
    // Half of 256 steps, less those that happen to bring the same value again.
    assert!((60..140).contains(&changes), "{changes}");
    let slewed = record(&patch([hold.with("k5", 1.0).with("k6", 1.0)]), 4 * BEAT).output(0, 0);
    assert!(slewed.windows(2).all(|p| (p[1] - p[0]).abs() < 2.1 / SIXTEENTH as f32), "a slew has no corners");
}

#[test]
fn an_lfo_lies_on_the_beat() {
    let lfo = Slot::new(Kind::Lfo).with("k1", crate::time::division("1/4"));
    let tape = record(&patch([lfo.clone(), lfo.with("range", 1.0).with("k7", 0.5)]), 4 * BEAT);
    let at = |slot: usize, output: usize, beats: f64| tape.slots[slot][(beats * BEAT as f64) as usize][output];
    for beat in [0.0, 1.0, 3.0] {
        assert!(near(at(0, 0, beat), 0.0) && near(at(0, 0, beat + 0.25), 1.0) && near(at(0, 0, beat + 0.75), -1.0));
        assert!(near(at(0, 1, beat), 1.0), "the second output is a quarter ahead");
        assert!(near(at(1, 0, beat + 0.25), 0.5) && near(at(1, 0, beat + 0.75), 0.0));
    }
}

#[test]
fn a_fast_lfo_is_a_clean_tone() {
    let tape = record(&patch([Slot::new(Kind::Lfo).with("mode", 1.0).with("k1", 1000.0)]), BEAT);
    let (mut error, mut n) = (0.0_f32, 0.0);
    for (i, x) in tape.output(0, 0).into_iter().enumerate() {
        // RATE is stored as a 32-bit number, so the tone drifts by a hair.
        error += (x - (std::f64::consts::TAU * i as f64 / 48.0).sin() as f32).powi(2);
        n += 1.0;
    }
    assert!((error / n).sqrt() < 0.05, "{}", (error / n).sqrt());
}

#[test]
fn an_envelope_has_its_stages() {
    let env = Slot::new(Kind::Env);
    let env = env.with("k2", 0.01).with("k3", 0.01).with("k4", 0.02).with("k5", 0.5).with("k6", 0.045).with("k7", 0.0);
    // Open for 75 ms, and then closed for as long.
    let gate = Slot::new(Kind::Steps).with("k3", 0.6);
    let mut patch = patch([gate, env.clone()]);
    patch.route("slot1.c", "slot2.clock", 1.0).unwrap();
    let tape = record(&patch, SIXTEENTH * 2);
    let at = |ms: usize, output: usize| tape.slots[1][ms * 48][output];
    let levels = [(0, 0.0), (5, 0.5), (10, 1.0), (19, 1.0), (30, 0.75), (40, 0.5), (74, 0.5), (97, 0.25), (122, 0.0)];
    for (ms, level) in levels {
        assert!((at(ms, 0) - level).abs() < 0.01, "{} after {ms} ms, not {level}", at(ms, 0));
        assert!(near(at(ms, 1), 1.0 - at(ms, 0)));
    }
    assert_eq!(tape.rises(1, 2), [480, SIXTEENTH + 480], "the end of the attack");
    let end = tape.rises(1, 3)[0];
    assert!((end - (75 + 45) * 48).abs() <= 2, "the end of all: {end}");
    let peak = tape.output(1, 2).iter().take(SIXTEENTH as usize).filter(|x| **x > 0.5).count();
    assert_eq!(peak, 240, "5 ms, so that other plugins do not miss it");

    // Soft notes, and two ways to start again.
    let mut soft = patch.clone();
    soft.slots[0].as_mut().unwrap().set("v1", 0.2);
    soft.routes.clear();
    soft.slots[1].as_mut().unwrap().notes = NotesFrom::Slot(0);
    soft.slots[1].as_mut().unwrap().set("k8", 1.0);
    let tape = record(&soft, SIXTEENTH);
    assert!(near(tape.slots[1][15 * 48][0], 0.2));
}

#[test]
fn keys_start_an_envelope_also_while_the_song_stands() {
    let mut slot = Slot::new(Kind::Env).with("k2", 0.0).with("k5", 1.0).with("k6", 0.0).with("k8", 0.0);
    slot.notes = NotesFrom::Keys;
    let mut rack = Rack::new(RATE, &patch([slot]));
    rack.set_run(false);
    let mut tape = Tape::at(0);
    rack.locate(None, 120.0, 4.0);
    rack.note(Note::On { frame: 100, key: 60, channel: 0, velocity: 0.5 });
    rack.note(Note::Off { frame: 1000, key: 60, channel: 0 });
    rack.render(2000, &mut tape);
    assert_eq!(tape.rises(0, 0), [116], "exactly one tick later");
    let out = tape.output(0, 0);
    assert!(out[1015] > 0.5 && out[1016] == 0.0);
}

#[test]
fn a_standing_song_stops_the_steps_or_runs_by_itself() {
    let patch = patch([Slot::new(Kind::Steps).with("k3", 1.0), Slot::new(Kind::Lfo)]);
    for run in [false, true] {
        let mut rack = Rack::new(RATE, &patch);
        rack.set_run(run);
        let mut tape = Tape::at(0);
        play(&mut rack, &mut tape, 3000, || 100);
        rack.locate(None, 120.0, 4.0);
        rack.render(4 * SIXTEENTH as usize, &mut tape);
        let starts = tape.notes.iter().filter(|n| n.3.is_some()).count();
        assert_eq!(starts, if run { 5 } else { 1 });
        let lfo = tape.output(1, 0);
        assert_eq!(lfo[3100] == lfo[9000], !run, "a synced wave waits for the song");
        if !run {
            tape.assert_notes_end();
        }
    }
}

#[test]
fn notes_never_hang() {
    for seed in 0..40 {
        let mut r = Random(seed);
        let mut rack = Rack::new(RATE, &wild_patch(seed));
        let mut tape = Tape::at(0);
        for _ in 0..60 {
            match r.below(6) {
                0 => rack.load(&mut Box::new(Program::new(&wild_patch(r.below(40) as u64)))),
                1 => rack.panic(),
                2 => rack.set_run(r.below(2) == 0),
                _ => {}
            }
            let frame = (r.next() * 1e6) as i64;
            let place = Place { frame, beats: frame as f64 / BEAT as f64 };
            rack.locate((r.below(3) > 0).then_some(place), 60.0 + 100.0 * f64::from(r.next()), 4.0);
            let n = 1 + r.below(5000);
            rack.render(n, &mut tape);
            tape.frame += n as i64;
            (tape.start, tape.slots) = (tape.frame, Vec::new());
        }
        rack.load(&mut Box::new(Program::new(&Patch::default())));
        rack.render(16, &mut tape);
        tape.assert_notes_end();
    }
}

#[test]
fn routes_add_up() {
    let still = |offset: f32| Slot::new(Kind::Lfo).with("k7", 0.0).with("k8", offset);
    let mut patch = patch([still(0.8), still(-0.5), still(0.0)]);
    patch.macros = [0.5, 1.0, 0.0, 0.0];
    patch.route("slot1.a", "slot3.k8", 0.25).unwrap();
    let level = |patch: &Patch| record(patch, 64).slots[2][40][0];
    // Depth 1 is the whole way from -1 to 1.
    assert!(near(level(&patch), 0.4));
    patch.route("slot2.b", "slot3.k8", 0.1).unwrap();
    assert!(near(level(&patch), 0.3));
    patch.routes[0].by = Some("macro1".parse().unwrap());
    assert!(near(level(&patch), 0.1), "half as deep");
    patch.routes[1].curve.inverted = true;
    assert!(near(level(&patch), 0.3));
    patch.routes[0].muted = true;
    assert!(near(level(&patch), 0.1));
    patch.route("macro2", "macro1", 1.0).unwrap();
    patch.route("macro1", "slot3.k8", 0.5).unwrap();
    assert!(near(level(&patch), 1.0), "a moved macro moves others, and everything stays in its range");
    patch.route("slot1.a", "slot3.wrong", 0.5).unwrap();
    patch.route("slot9.a", "slot3.k1", 0.5).unwrap();
    let idle = [1, 0, 4, 5].map(|i| Program::idle(&patch, i));
    assert_eq!(idle, [None, Some(crate::Idle::Muted), Some(crate::Idle::NoSuch), Some(crate::Idle::Empty)]);
}

#[test]
fn what_moves_comes_first_and_loops_are_found() {
    let mut patch = patch((0..4).map(|_| Slot::new(Kind::Lfo)));
    for (from, to) in [(4, 3), (3, 2), (2, 1)] {
        patch.route(&format!("slot{from}.a"), &format!("slot{to}.k7"), 0.5).unwrap();
    }
    assert_eq!(Program::new(&patch).loops(), [] as [Vec<usize>; 0]);
    let order: Vec<_> = Program::new(&patch).order.iter().copied().filter(|n| *n < 4).collect();
    assert_eq!(order, [3, 2, 1, 0]);
    patch.route("slot1.a", "slot3.k2", 0.5).unwrap();
    assert_eq!(Program::new(&patch).loops(), [[0, 2, 1]], "1 moves 3, which moves 2, which moves 1");
    patch.route("slot4.b", "slot4.k1", 0.5).unwrap();
    assert_eq!(Program::new(&patch).loops(), [vec![0, 2, 1], vec![3]]);
    assert!(record(&patch, BEAT).slots.iter().flatten().flatten().all(|x| x.is_finite()));
}

#[test]
fn a_clock_from_another_slot_drives_the_steps() {
    let clock = Slot::new(Kind::Steps).with("step", crate::time::division("1/8T"));
    let mut steps = Slot::new(Kind::Steps).with("k1", 3.0);
    (0..3).for_each(|i| assert!(steps.set(&format!("n{}", i + 1), i as f32 * 7.0)));
    let mut patch = patch([clock, steps, Slot::new(Kind::Hold), Slot::new(Kind::Lfo)]);
    for slot in 2..=4 {
        patch.route("slot1.c", &format!("slot{slot}.clock"), 1.0).unwrap();
    }
    let tape = record(&patch, 2 * BEAT);
    let clock: Vec<_> = (0..6).map(|i| i * BEAT / 3).collect();
    assert_eq!(tape.rises(1, 2), clock);
    let keys: Vec<_> = keyless(&tape, 1).iter().filter(|n| n.2).map(|n| n.1).collect();
    assert_eq!(keys, [36, 48, 60, 36, 48, 60]);
    let held = tape.output(2, 0);
    let changes = held.windows(2).enumerate().filter(|(_, p)| p[0] != p[1]).map(|(i, _)| i as i64 + 1);
    assert_eq!(changes.collect::<Vec<_>>(), clock[1..]);
    // A pulse is a sixteenth, and a cycle has eight of them.
    assert!((tape.slots[3][(2 * BEAT / 3) as usize][0] - 1.0).abs() < 0.01);
}

#[test]
fn a_reset_starts_the_pattern_again() {
    let mut steps = Slot::new(Kind::Steps).with("k1", 8.0);
    (0..8).for_each(|i| assert!(steps.set(&format!("n{}", i + 1), i as f32)));
    let reset = Slot::new(Kind::Steps).with("step", crate::time::division("1/8D"));
    let mut patch = patch([reset, steps]);
    patch.route("slot1.c", "slot2.reset", 1.0).unwrap();
    let keys: Vec<_> = keyless(&record(&patch, 2 * BEAT), 1).iter().filter(|n| n.2).map(|n| n.1).collect();
    assert_eq!(keys, [36, 38, 39, 36, 38, 39, 36, 38]);
}

#[test]
fn other_plugins_reach_knobs_clocks_resets_and_the_matrix() {
    let mut steps = Slot::new(Kind::Steps).with("k1", 8.0);
    (0..8).for_each(|i| assert!(steps.set(&format!("n{}", i + 1), i as f32)));
    let still = Slot::new(Kind::Lfo).with("k7", 0.0);
    let mut patch = patch([steps.clone(), still.clone(), steps]);
    patch.route("in2", "slot2.k8", 0.5).unwrap();
    let mut rack = Rack::new(RATE, &patch);
    let mut tape = Tape::at(0);
    play(&mut rack, &mut tape, 2 * SIXTEENTH + 100, || 64);
    tape.outside.reset[0] = Some(1.0);
    tape.outside.clock[2] = Some(1.0);
    tape.outside.ins[1] = 0.5;
    play(&mut rack, &mut tape, 3 * SIXTEENTH + 100, || 64);
    tape.outside.knobs[1][7] = 0.25;
    tape.outside.reset[0] = Some(0.0);
    play(&mut rack, &mut tape, 5 * SIXTEENTH, || 64);
    let keys = |slot| keyless(&tape, slot).iter().filter(|n| n.2).map(|n| n.1).collect::<Vec<_>>();
    assert_eq!(keys(0), [36, 38, 39, 36, 38], "a reset takes effect with the next step");
    assert_eq!(keys(2), [36, 38, 39, 36], "a clock takes over from the song");
    assert!(near(tape.slots[1][2 * SIXTEENTH as usize + 200][0], 0.5), "through the matrix");
    assert!(near(tape.slots[1][4 * SIXTEENTH as usize][0], 1.0), "and directly");
}

#[test]
fn a_change_does_not_disturb_the_others() {
    let mut patch = (0..100).map(exact_patch).find(|p| p.slots[SLOTS - 1].is_none()).unwrap();
    let whole = record(&patch, 4 * BEAT);
    let mut rack = Rack::new(RATE, &patch);
    let mut tape = Tape::at(0);
    play(&mut rack, &mut tape, BEAT, || 128);
    let free = SLOTS - 1;
    patch.slots[free] = Some(Slot::new(Kind::Steps));
    rack.load(&mut Box::new(Program::new(&patch)));
    let mut tape = Tape::at(BEAT);
    play(&mut rack, &mut tape, 4 * BEAT, || 128);
    patch.slots[free] = None;
    assert_same(&whole, &tape, "with a new module", &patch);
    assert!(tape.rises(free, 2).len() >= 11, "which plays at once");
}

#[test]
fn a_patch_is_the_same_after_saving() {
    for seed in 0..50 {
        let patch = exact_patch(seed);
        let text = serde_json::to_string(&patch).unwrap();
        let again: Patch = serde_json::from_str(&text).unwrap();
        for (a, b) in patch.slots.iter().zip(&again.slots).filter_map(|(a, b)| a.as_ref().zip(b.as_ref())) {
            for (i, (x, y)) in a.values.iter().zip(&b.values).enumerate() {
                assert!((x - y).abs() < 1e-6, "{} {:?}: {x} became {y}", a.name, a.kind.table().id(i));
            }
        }
        assert_eq!(serde_json::to_string(&again).unwrap(), text);
        let (a, b) = (record(&patch, BEAT), record(&again, BEAT));
        assert_same(&a, &b, "after saving", &patch);
    }
    let mut simple = patch([Slot::new(Kind::Lfo).with("mode", 1.0).with("k1", 2.0)]);
    simple.route("macro1", "slot1.k2", 0.5).unwrap();
    let text = serde_json::to_value(&simple).unwrap();
    assert_eq!(text["slots"]["1"]["values"]["mode"], "FREE", "words, so that lists can grow");
    assert_eq!(text["slots"]["1"]["values"].as_object().unwrap().len(), 2, "only what is not as in a new one");
    assert_eq!(text["routes"][0]["to"], "slot1.k2");

    let strange = r#"{"slots":{"1":{"module":"steps","name":"X","values":{"k1":1e9,"n3":"what","s2":"TIE","later":1,
        "k99":2}},"77":{"module":"lfo","name":"Y"}},"macros":[["ONE",null]]}"#;
    assert!(serde_json::from_str::<Patch>(strange).is_err(), "null is no number");
    let strange = strange.replace("null", "-5");
    let loaded: Patch = serde_json::from_str(&strange).unwrap();
    let slot = loaded.slots[0].as_ref().unwrap();
    assert_eq!(slot.values[0], 1.0);
    assert_eq!(slot.values[slot.kind.table().find("s2").unwrap()], 1.0);
    record(&loaded, BEAT);
}

#[test]
fn a_trace_shows_what_will_be_played() {
    use crate::{Stretch, Trace};
    let lfo = Slot::new(Kind::Lfo).with("k1", crate::time::division("1/2"));
    let patch = patch([lfo, Slot::new(Kind::Steps).with("k5", 0.6).with("n3", 7.0), Slot::new(Kind::Hold)]);
    let tape = record(&patch, 8 * BEAT);
    let trace = Trace::new(&patch, Stretch { from: 4.0, beats: 4.0, tempo: 120.0, bar: 4.0 }, 1000);
    for (i, x) in trace.output(0, 1).iter().enumerate() {
        let real = tape.slots[0][((4.0 + i as f64 * 0.004) * BEAT as f64) as usize][1];
        assert!((x - real).abs() < 0.03, "{x} is {real} at {i}");
    }
    let starts = tape.notes.iter().filter(|n| n.0 >= 4 * BEAT && n.3.is_some());
    let real: Vec<_> = starts.map(|n| (n.2, (n.0 as f32 / BEAT as f32 - 4.0) / 4.0)).collect();
    let drawn: Vec<_> = trace.notes(1).collect();
    assert_eq!(drawn.len(), real.len());
    for (drawn, (key, at)) in drawn.iter().zip(real) {
        assert_eq!(drawn.key, key);
        assert!((drawn.at[0] - at).abs() < 0.002 && drawn.at[1] > drawn.at[0]);
    }
    assert_eq!(trace.output(3, 0), [0.0; 1000]);
}

#[test]
fn a_rack_knows_its_step() {
    let mut rack = Rack::new(RATE, &patch([Slot::new(Kind::Steps).with("k1", 5.0), Slot::new(Kind::Lfo)]));
    for frame in [0, 7 * SIXTEENTH + 200, 8 * SIXTEENTH, 100 * SIXTEENTH + 5] {
        rack.locate(Some(Place { frame, beats: frame as f64 / BEAT as f64 }), 120.0, 4.0);
        // Four bars are a phrase, where the pattern starts anew.
        rack.render(16, &mut Tape::at(frame));
        let n = frame / SIXTEENTH % 64;
        assert_eq!((rack.step(0), rack.step(1)), (Some((n % 5) as usize), None));
    }
}
