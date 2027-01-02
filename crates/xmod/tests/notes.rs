//! Notes from one plugin play another, at the exact frame, and none of them hangs.

mod common;
#[path = "common/player.rs"]
mod player;

use common::{FORMAT, INFO, Probe, Random};
use player::*;
use zerosize_xmod::*;

fn play(slots: &mut [Slot], song: &mut f64, blocks: usize) {
    for _ in 0..blocks {
        settle(slots);
        for slot in slots.iter_mut() {
            slot.render(512, *song, true);
        }
        *song += 512.0;
    }
}

/// 0 plays 1.
fn pair(score: fn(u64) -> Option<[Note; 2]>) -> (Studio, Vec<Slot>, RouteId) {
    let studio = Studio::loopback();
    let slots = vec![Slot::new(&studio, FORMAT, score), Slot::new(&studio, FORMAT, silence)];
    let route = slots[1].panel.connect(slots[0].port("seq1"), slots[1].port("xmod.notes"), 1.0).unwrap();
    settle(&slots);
    (studio, slots, route)
}

fn change(slots: &[Slot], id: RouteId, change: impl FnOnce(Route) -> Route) {
    let route = slots[1].panel.routes().into_iter().find(|r| r.id == id).unwrap();
    slots[1].panel.put(change(route)).unwrap();
    settle(slots);
}

#[test]
fn every_note_is_heard_at_its_exact_frame_for_any_blocks() {
    for (seed, waits) in (1..=20).flat_map(|seed| [(seed, true), (seed, false)]) {
        let studio = Studio::loopback();
        let new = |score| {
            let slot = Slot::new(&studio, FORMAT, score);
            if waits { slot.waiting() } else { slot }
        };
        let mut slots = vec![new(melody), new(silence)];
        slots[1].panel.connect(slots[0].port("seq1"), slots[1].port("xmod.notes"), 1.0).unwrap();
        settle(&slots);
        let wait = slots[1].wait.frames();
        assert_eq!(wait, if waits { 704 } else { 0 });
        let (mut random, mut song) = (Random(seed), 0.0);
        while song < 60_000.0 {
            let cycle = 1 + random.below(512) as usize;
            settle(&slots);
            let first = random.below(2) as usize;
            slots[first].render(cycle, song, true);
            slots[1 - first].render(cycle, song, true);
            song += cycle as f64;
        }
        // With a wait it is the same moment of the song. Without, it is one buffer late.
        let late = u64::from(if waits { wait } else { 512 });
        let heard: Vec<_> = slots[1].synth.heard.iter().filter(|(frame, _)| *frame > 10_000).copied().collect();
        assert!(heard.len() > 90, "{}", heard.len());
        let sent = (10_001 - late..60_000).filter_map(|f| melody(f).map(|notes| (f + late, notes)));
        let sent: Vec<_> = sent.flat_map(|(frame, notes)| notes.map(|n| (frame, n))).take(heard.len()).collect();
        assert_eq!(heard, sent, "seed {seed}, waits: {waits}");
        let status = slots[1].panel.status();
        assert_eq!((status[0].state, status[0].delay), (RouteState::Live, if waits { 0 } else { 512 }));
        assert_eq!(status[0].level, 0.5);
    }
}

#[test]
fn a_route_changes_notes_on_the_way() {
    let (_studio, mut slots, route) = pair(|f| (f % 2000 == 500).then(|| [on(60, 0.5), on(120, 0.8)]));
    change(&slots, route, |r| Route { depth: 0.5, ..r.with_notes(NoteRoute { channel: Some(9), semitones: 12 }) });
    play(&mut slots, &mut 0.0, 8);
    // 120 + 12 is no key.
    let expected = Note::On { frame: 0, key: 72, channel: 9, velocity: 0.25 };
    assert_eq!(slots[1].synth.heard[0].1, expected);
    assert_eq!(slots[1].held(), [(72, 9)]);
    // The note-off finds the key that was played, whatever the route says by now.
    slots[0].synth.score = |f| (f % 2000 == 500).then(|| [off(60), off(120)]);
    change(&slots, route, |r| r.with_notes(NoteRoute::default()));
    play(&mut slots, &mut 4096.0, 8);
    assert_eq!(slots[1].held(), []);
}

#[test]
fn whatever_ends_a_route_ends_its_notes() {
    type End = fn(&mut Vec<Slot>, RouteId);
    let ends: [(&str, End); 8] = [
        ("muted", |slots, route| change(slots, route, |r| Route { muted: true, ..r })),
        ("no depth", |slots, route| change(slots, route, |r| Route { depth: 0.0, ..r })),
        ("all muted", |slots, _| slots[0].panel.mute_all(true)),
        ("removed", |slots, route| slots[1].panel.remove(route)),
        ("closed", |slots, _| drop(slots.remove(0))),
        ("hidden", |slots, _| assert!(slots[0].panel.hide("seq1"))),
        ("moved", |slots, route| {
            change(slots, route, |mut r| {
                r.from.port = "seq2".into();
                r
            });
        }),
        ("stalled", |slots, _| {
            for _ in 0..20 {
                slots[1].render(512, 0.0, true);
            }
        }),
    ];
    for (name, end) in ends {
        let (_studio, mut slots, route) = pair(|f| (f == 3000).then(|| [on(60, 0.5), on(64, 0.5)]));
        play(&mut slots, &mut 0.0, 12);
        assert_eq!(slots[1].held(), [(60, 2), (64, 2)], "{name}");
        end(&mut slots, route);
        settle(&slots);
        let receiver = slots.last_mut().unwrap();
        receiver.render(512, 0.0, true);
        receiver.panel.tick();
        receiver.render(512, 0.0, true);
        assert_eq!(receiver.held(), [], "{name}");
    }
}

#[test]
fn a_key_that_two_routes_hold_ends_with_the_last_one() {
    let (_studio, mut slots, route) = pair(|f| (f == 3000).then(|| [on(60, 0.5), on(64, 0.5)]));
    slots[1].panel.connect(slots[0].port("seq2"), slots[1].port("xmod.notes"), 1.0).unwrap();
    play(&mut slots, &mut 0.0, 12);
    let offs = |slot: &Slot| slot.synth.heard.iter().filter(|(_, n)| matches!(n, Note::Off { .. })).count();
    slots[1].panel.remove(route);
    play(&mut slots, &mut 6144.0, 4);
    assert_eq!((slots[1].held(), offs(&slots[1])), (vec![(60, 2), (64, 2)], 0));
    slots[0].synth.score = |f| f.is_multiple_of(1000).then(|| [off(60), off(64)]);
    play(&mut slots, &mut 8192.0, 4);
    assert_eq!((slots[1].held(), offs(&slots[1])), (vec![], 2));
}

/// More than a chunk has room for come a little later. Far too many are dropped, but nothing hangs.
#[test]
fn a_flood_of_notes_is_harmless() {
    let burst = |f: u64| (2000..2100).contains(&f).then(|| [on((f - 2000) as u8, 0.5), off((f - 2000) as u8)]);
    let (_studio, mut slots, _) = pair(burst);
    play(&mut slots, &mut 0.0, 16);
    assert_eq!(slots[1].synth.heard.len(), 200, "none is lost");
    assert_eq!(slots[1].held(), []);

    let flood = |f: u64| (2000..9000).contains(&f).then(|| [on((f % 128) as u8, 0.5), on((f % 99) as u8, 0.5)]);
    let (_studio, mut slots, _) = pair(flood);
    play(&mut slots, &mut 0.0, 18);
    slots[0].synth.score = |f| f.is_multiple_of(2).then(|| [off((f / 2 % 128) as u8), off(0)]);
    play(&mut slots, &mut 9216.0, 80);
    assert_eq!(slots[1].held(), []);
}

#[test]
fn a_song_that_loops_and_stops_neither_repeats_nor_hangs_notes() {
    for seed in 1..=20 {
        let (_studio, mut slots, _) = pair(melody);
        slots = slots.into_iter().map(Slot::waiting).collect();
        let (mut random, mut song) = (Random(seed), 0.0);
        for _ in 0..400 {
            let cycle = 1 + random.below(512) as usize;
            settle(&slots);
            let playing = random.below(8) > 0;
            for slot in &mut slots {
                slot.render(cycle, song, playing);
            }
            song = if random.below(30) == 0 { random.below(90_000) as f64 } else { song + cycle as f64 };
        }
        // Each key is heard once per time it was sent, and only the last one sounds.
        assert!(slots[1].held().len() <= 1, "seed {seed}");
        let ons = slots[1].synth.heard.iter().filter(|(_, n)| matches!(n, Note::On { .. })).count() as u64;
        let sent = slots[0].synth.frame / 1000;
        assert!((sent.saturating_sub(4)..=sent).contains(&ons), "seed {seed}: {ons} of {sent}");
    }
}

#[test]
fn engines_may_run_at_any_rate() {
    for (source, receiver) in [(44_100.0, 48_000.0), (48_000.0, 96_000.0), (96_000.0, 44_100.0)] {
        let studio = Studio::loopback();
        let format = |engine_rate| Format { engine_rate, engine_buffer: 2048, ..FORMAT };
        let mut slots = vec![Slot::new(&studio, format(source), melody), Slot::new(&studio, format(receiver), silence)];
        slots[1].panel.connect(slots[0].port("seq1"), slots[1].port("xmod.notes"), 1.0).unwrap();
        for block in 0..600u32 {
            settle(&slots);
            for (slot, rate) in slots.iter_mut().zip([source, receiver]) {
                let end = (f64::from(block + 1) * 256.0 * rate / 48_000.0) as u64;
                slot.render((end - slot.frames) as usize, f64::from(block) * 256.0, true);
            }
        }
        // In seconds, the distance between two notes stays what it was.
        let ons = slots[1].synth.heard.iter().filter(|(_, n)| matches!(n, Note::On { .. }));
        let times: Vec<_> = ons.map(|(frame, _)| *frame as f64 / receiver).skip(2).collect();
        assert!(times.len() > 100);
        for pair in times.windows(2) {
            let (is, should) = (pair[1] - pair[0], 1000.0 / source);
            assert!((is - should).abs() * 48_000.0 <= 3.0, "{source} to {receiver}: {is} instead of {should}");
        }
        assert!(slots[1].held().len() <= 1);
    }
}

#[test]
fn notes_and_signals_do_not_mix() {
    let (_studio, mut slots, _) = pair(silence);
    let panel = &slots[1].panel;
    let wrong = panel.connect(slots[0].port("lfo"), slots[1].port("xmod.notes"), 1.0).unwrap();
    let other = panel.connect(slots[0].port("seq1"), slots[1].port("level"), 1.0).unwrap();
    play(&mut slots, &mut 0.0, 10);
    let routes: Vec<_> = slots[1].panel.status().iter().map(|s| s.route).collect();
    assert!(!routes.contains(&wrong) && !routes.contains(&other));
    assert_eq!(slots[1].synth.heard, []);
}

/// A plugin that does not ask for notes is to the others exactly what it was before there were any.
#[test]
fn nobody_gets_an_input_for_notes_unasked() {
    let studio = Studio::loopback();
    let (_engine, panel) = studio.join::<Probe>(&INFO, None);
    let text = serde_json::to_string(&*panel.instances()[0]).unwrap();
    assert!(!text.contains("otes"), "{text}");
    panel.accept_notes();
    panel.accept_notes();
    let card = &panel.instances()[0];
    assert_eq!(card.dests.iter().filter(|d| d.id == "xmod.notes").count(), 1);
    assert_eq!(card.dests.last().unwrap().rate, Rate::Notes);
}

#[test]
fn a_port_changes_its_name_while_it_runs() {
    let (_studio, mut slots, _) = pair(silence);
    let route = slots[1].panel.connect(slots[0].port("lfo"), slots[1].port("level"), 1.0).unwrap();
    let find = |slots: &[Slot], port: &str| {
        let card = slots[1].panel.instances().into_iter().find(|c| c.id == slots[0].panel.id()).unwrap();
        card.sources.iter().find(|s| s.id == port).cloned()
    };
    assert_eq!(find(&slots, "lfo").unwrap().name, "lfo");
    assert!(slots[0].panel.describe("lfo", "MODULATORS", "TURING", true));
    settle(&slots);
    let now = find(&slots, "lfo").unwrap();
    assert_eq!((&*now.group, &*now.name, now.bipolar, now.rate), ("MODULATORS", "TURING", true, Rate::Control));
    let works = |slots: &[Slot]| slots[1].panel.status().iter().any(|s| s.route == route);
    assert!(works(&slots));

    assert!(slots[0].panel.hide("lfo"));
    play(&mut slots, &mut 0.0, 4);
    assert_eq!(find(&slots, "lfo"), None);
    assert!(!works(&slots));
    assert!(slots[1].panel.routes().iter().any(|r| r.id == route), "the route stays for when the port comes back");
    assert!(slots[0].panel.describe("lfo", "MODULATORS", "CELLS", false));
    settle(&slots);
    assert!(works(&slots));

    // Names are short, and only ports of one's own have them.
    assert!(slots[1].panel.describe("level", "X", &"Y".repeat(500), false));
    settle(&slots);
    assert_eq!(slots[1].panel.instances().iter().flat_map(|c| c.dests.iter()).map(|d| d.name.len()).max(), Some(40));
    for port in ["xmod.audio", "xmod.notes", "nothing"] {
        assert!(!slots[0].panel.describe(port, "A", "B", true) && !slots[0].panel.hide(port), "{port}");
    }
}
