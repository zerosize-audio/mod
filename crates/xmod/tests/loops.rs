//! Synths that modulate each other in circles: themselves, in pairs and in rings.
//!
//! Every route is late by a fixed time and nobody waits, so a loop is an echo: it can always be computed, and always in the
//! same way.

mod common;
use common::*;
use zerosize_xmod::*;

const DELAY: usize = 512;
/// Routes have faded in.
const STEADY: usize = 12_000;

fn click(frame: u64) -> f32 {
    if frame == STEADY as u64 { 1.0 } else { 0.0 }
}

fn silence(_: u64) -> f32 {
    0.0
}

/// Synths that pass on `feedback` times what they hear, connected as `routes` says at full level.
fn studio(formats: &[Format], routes: &[(usize, usize)], feedback: f32) -> Vec<Slot> {
    let studio = Studio::loopback();
    let mut slots: Vec<Slot> = formats.iter().map(|f| Slot::new(&studio, *f)).collect();
    for (from, to) in routes {
        slots[*to].panel.connect(slots[*from].port("audio"), slots[*to].port("audio_in"), 1.0).unwrap();
    }
    for slot in &mut slots {
        (slot.synth.audio, slot.synth.feedback) = (silence, feedback);
    }
    settle(&slots);
    slots
}

/// Renders like a host that asks in any order and cuts blocks anywhere.
fn play_wildly(slots: &mut [Slot], frames: usize, seed: u64) {
    let mut random = Random(seed);
    let mut song = 0;
    while song < frames {
        settle(slots);
        let cycle = (1 + random.below(512) as usize).min(frames - song);
        let first = random.below(slots.len() as u64) as usize;
        for i in 0..slots.len() {
            let slot = (first + i) % slots.len();
            let mut at = 0;
            while at < cycle {
                let n = (1 + random.below(200) as usize).min(cycle - at);
                slots[slot].render(n, Clock { song: (song + at) as f64, playing: true, tempo: 120.0 });
                at += n;
            }
        }
        song += cycle;
    }
}

fn peak(out: &[[f32; 2]]) -> f32 {
    out.iter().fold(0.0, |peak, x| peak.max(x[0].abs()))
}

/// The delays of all audio routes in the studio.
fn delays(slots: &[Slot]) -> Vec<(RouteState, u32)> {
    slots[0].panel.status().iter().map(|s| (s.state, s.delay)).collect()
}

#[test]
fn a_loop_is_an_exact_echo_whatever_the_host_does() {
    for size in 1..=4 {
        let ring: Vec<_> = (0..size).map(|i| (i, (i + 1) % size)).collect();
        for seed in 1..=5 {
            let mut slots = studio(&vec![FORMAT; size], &ring, 0.5);
            slots[0].synth.audio = click;
            play_wildly(&mut slots, STEADY + 12 * DELAY, seed);
            // The click reaches one synth after the other, half as loud each time.
            for (i, slot) in slots.iter().enumerate() {
                for (f, x) in slot.out.iter().enumerate() {
                    let hops = f.saturating_sub(STEADY) / DELAY;
                    let arrives = f >= STEADY && (f - STEADY).is_multiple_of(DELAY) && hops > 0 && hops % size == i;
                    let expected = if arrives { 0.5f32.powi(hops as i32 - 1) } else { 0.0 };
                    assert_eq!(x[0], expected, "{size} synths, seed {seed}, synth {i}, frame {f}");
                }
            }
        }
    }
}

#[test]
fn a_tangle_of_loops_is_the_same_every_time() {
    let run = |seed| {
        // Everyone to everyone and to themselves.
        let all: Vec<_> = (0..9).map(|i| (i / 3, i % 3)).collect();
        let mut slots = studio(&[FORMAT; 3], &all, 0.0);
        // Only now: the fade-in depends on the first block.
        play_wildly(&mut slots, STEADY, seed);
        for slot in &mut slots {
            (slot.synth.audio, slot.synth.feedback) = (noise, 0.9);
        }
        play_wildly_from(&mut slots, STEADY, 20_000, seed + 100);
        slots.into_iter().map(|s| s.out).collect::<Vec<_>>()
    };
    let first = run(1);
    assert!(first.iter().all(|out| peak(out) > 1.0), "0.9 three times is a loop that grows until the limit");
    for seed in 2..=10 {
        assert!(run(seed) == first, "seed {seed}");
    }
}

fn play_wildly_from(slots: &mut [Slot], start: usize, frames: usize, seed: u64) {
    let mut random = Random(seed);
    let mut done = 0;
    while done < frames {
        let cycle = (1 + random.below(512) as usize).min(frames - done);
        let first = random.below(slots.len() as u64) as usize;
        for i in 0..slots.len() {
            let slot = (first + i) % slots.len();
            slots[slot].render(cycle, Clock { song: (start + done) as f64, playing: true, tempo: 120.0 });
        }
        done += cycle;
    }
}

#[test]
fn delays_in_a_loop_settle_and_never_grow() {
    // One synth renders on a worker, 2000 frames ahead. It cannot hear what the other has not rendered yet.
    let mut slots = studio(&[FORMAT; 2], &[(0, 1), (1, 0)], 0.5);
    slots[0].synth.audio = click;
    let lead = 2000;
    let clock = |song: usize| Clock { song: song as f64, playing: true, tempo: 120.0 };
    let mut early = 0;
    while early < lead {
        slots[0].render(100, clock(early));
        early += 100;
    }
    let mut settled = Vec::new();
    for block in 0..1000 {
        settle(&slots);
        slots[0].render(512, clock(lead + block * 512));
        slots[1].render(512, clock(block * 512));
        if block == 100 {
            settled = delays(&slots);
        }
    }
    assert_eq!(delays(&slots), settled);
    let mut each: Vec<u32> = settled.iter().map(|d| d.1).collect();
    each.sort_unstable();
    assert!(settled.iter().all(|d| d.0 == RouteState::Live) && each[0] == 512);
    // As late as it has to be for the synth that is ahead, and no more than one step of 64 above it.
    assert!((2000..=2000 + 512 + 64).contains(&each[1]), "{each:?}");
}

type Cut = fn(&[Slot]);

#[test]
fn a_howling_loop_is_limited_and_ends_when_it_is_cut() {
    let ring = [(0, 1), (1, 2), (2, 0)];
    let cuts: [(&str, Cut); 3] = [
        ("mute all", |slots| slots[1].panel.mute_all(true)),
        ("remove one", |slots| {
            let route = slots[0].panel.routes()[1].clone();
            slots[2].panel.remove(route.id);
        }),
        ("mute one", |slots| {
            let route = slots[0].panel.routes()[1].clone();
            slots[2].panel.put(Route { muted: true, ..route }).unwrap();
        }),
    ];
    for (name, cut) in cuts {
        let mut slots = studio(&[FORMAT; 3], &ring, 8.0);
        slots[0].synth.audio = click;
        let mut song = 0.0;
        play(&mut slots, &mut song, 200);
        for slot in &slots {
            let loudest = peak(&slot.out);
            assert!(loudest > 1.0 && loudest <= 4.0, "{name}: {loudest}");
        }
        cut(&slots);
        play(&mut slots, &mut song, 20);
        let end = slots[0].out.len() - 512;
        assert!(slots.iter().all(|s| peak(&s.out[end..]) == 0.0), "{name}");
    }
}

#[test]
fn a_loop_survives_a_synth_that_leaves_and_returns() {
    let studio = Studio::loopback();
    let mut slots: Vec<Slot> = (0..2).map(|_| Slot::new(&studio, FORMAT)).collect();
    for (from, to) in [(0, 1), (1, 0)] {
        slots[to].panel.connect(slots[from].port("audio"), slots[to].port("audio_in"), 0.5).unwrap();
    }
    for slot in &mut slots {
        slot.synth.feedback = 0.5;
    }
    let mut song = 0.0;
    play(&mut slots, &mut song, 60);
    let kept = |slots: &[Slot]| peak(&slots[0].out[slots[0].out.len() - 512..]);
    assert!(kept(&slots) > 0.1);
    let saved = slots[1].panel.save();
    drop(slots.pop());
    play(&mut slots, &mut song, 40);
    assert_eq!(kept(&slots), 0.0);
    slots.push(Slot::restore(&studio, FORMAT, Some(&saved)));
    slots[1].synth.feedback = 0.5;
    play(&mut slots, &mut song, 40);
    assert!(kept(&slots) > 0.1 && peak(&slots[1].out[30 * 512..]) > 0.1, "both routes are back");
}

#[test]
fn engines_at_other_rates_can_be_in_a_loop() {
    let at = |engine_rate| Format { engine_rate, engine_buffer: 2048, ..FORMAT };
    let formats = [at(44_100.0), at(121_212.0), FORMAT];
    let mut slots = studio(&formats, &[(0, 1), (1, 2), (2, 0)], 0.5);
    slots[0].synth.audio = |f| if f < 44_100 { noise(f) } else { 0.0 };
    let mut rendered = [0u64; 3];
    let mut early = Vec::new();
    for block in 1..=400u64 {
        settle(&slots);
        for i in 0..3 {
            let rate = formats[i].engine_rate;
            let end = (block as f64 * 512.0 * rate / 48_000.0) as u64;
            let song = (rendered[i] as f64 * 48_000.0 / rate).round();
            slots[i].render((end - rendered[i]) as usize, Clock { song, playing: true, tempo: 120.0 });
            rendered[i] = end;
        }
        if block == 60 {
            early = delays(&slots);
        }
    }
    assert_eq!(delays(&slots), early);
    assert!(early.iter().all(|d| d.0 == RouteState::Live));
    for slot in &slots {
        let out = &slot.out;
        assert!(peak(&out[out.len() / 8..out.len() / 5]) > 0.1);
        assert!(peak(&out[out.len() - 512..]) < 1e-6, "the echo dies away");
    }
}
