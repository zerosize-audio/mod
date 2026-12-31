//! A synth that is modulated waits for its sources, and says so. Then nothing is late.

use std::time::{Duration, Instant};

mod common;
use common::*;
use zerosize_xmod::*;

/// One block and the reserve, in steps of 64.
const HOP: u32 = 704;

/// A plugin that does what [`Panel::wait`] says. Returns the wait.
fn render(slot: &mut Slot, frames: usize, song: f64, playing: bool) -> u32 {
    let wait = slot.wait.frames();
    slot.render(frames, Clock { song: song - f64::from(wait), playing, tempo: 120.0 });
    wait
}

fn waiting(slot: Slot) -> Slot {
    Slot { wait: slot.panel.wait(&FORMAT), ..slot }
}

fn studio(count: usize, routes: &[(usize, usize)]) -> Vec<Slot> {
    let studio = Studio::loopback();
    let slots: Vec<_> = (0..count).map(|_| waiting(Slot::new(&studio, FORMAT))).collect();
    connect(&slots, routes);
    slots
}

fn connect(slots: &[Slot], routes: &[(usize, usize)]) {
    for (from, to) in routes {
        let (from, to) = (&slots[*from], &slots[*to]);
        to.panel.connect(from.port("audio"), to.port("audio_in"), 1.0).unwrap();
        to.panel.connect(from.port("control"), to.port("control_in"), 1.0).unwrap();
    }
    // A chain gets longer from one synth to the next.
    (0..4).for_each(|_| settle(slots));
}

/// Plays in random order and blocks, and works in the background as well.
fn play_wildly(slots: &mut [Slot], song: &mut f64, frames: usize, random: &mut Random) {
    let mut done = 0;
    while done < frames {
        let cycle = (1 + random.below(512) as usize).min(frames - done);
        settle(slots);
        let (first, count) = (random.below(slots.len() as u64) as usize, slots.len());
        for i in 0..count {
            render(&mut slots[(first + i) % count], cycle, *song, true);
        }
        *song += cycle as f64;
        done += cycle;
    }
}

fn waits(slots: &[Slot]) -> Vec<u32> {
    slots.iter().map(|s| s.wait.frames()).collect()
}

/// How late the audio of each synth is, by the routes that it stores.
fn delays(slot: &Slot) -> Vec<(RouteState, u32)> {
    let all = slot.panel.status().into_iter().filter(|s| s.synth == slot.panel.id() && s.dest == "audio_in");
    all.map(|s| (s.state, s.delay)).collect()
}

/// Every sample arrives with the sample of the same moment of the song.
fn assert_on_time(slots: &[Slot], from: usize, to: usize, start: usize) {
    let (source, receiver) = (slots[from].wait.frames(), slots[to].wait.frames());
    for f in start as u64..slots[to].out.len() as u64 {
        let [audio, control] = slots[to].out[f as usize];
        let then = f + u64::from(source) - u64::from(receiver);
        assert_eq!(audio, noise(then), "{from} to {to}, frame {f}");
        assert!((control - slow(then)).abs() < 1e-6, "{from} to {to}, frame {f}");
    }
}

#[test]
fn a_chain_is_on_time_in_any_order() {
    for seed in 1..=20 {
        let mut slots = studio(3, &[(0, 1), (1, 2)]);
        assert_eq!(waits(&slots), [0, HOP, 2 * HOP], "only who receives waits");
        play_wildly(&mut slots, &mut 0.0, 40_000, &mut Random(seed));
        for (from, to) in [(0, 1), (1, 2)] {
            assert_eq!(delays(&slots[to]), [(RouteState::Live, 0)], "seed {seed}");
            assert_on_time(&slots, from, to, 12_000);
        }
    }
}

#[test]
fn the_longest_way_counts() {
    let slots = studio(3, &[(0, 1), (1, 2), (0, 2)]);
    assert_eq!(waits(&slots), [0, HOP, 2 * HOP]);
}

#[test]
fn a_loop_stays_late_but_waits_for_the_others() {
    // 0 moves 1, which is in a loop with 2.
    let mut slots = studio(3, &[(0, 1), (1, 2)]);
    connect(&slots, &[(2, 1)]);
    for slot in &slots {
        slot.panel.tick();
    }
    // The loop was a chain before. While nothing plays, a wait may get shorter.
    assert_eq!(waits(&slots), [0, HOP, HOP]);
    play_wildly(&mut slots, &mut 0.0, 40_000, &mut Random(5));
    let mut late: Vec<_> = delays(&slots[1]).iter().map(|d| d.1).collect();
    late.sort_unstable();
    assert_eq!(late, [0, 512]);
    assert_eq!(delays(&slots[2]), [(RouteState::Live, 512)]);
    assert_eq!(waits(&slots), [0, HOP, HOP]);
    // On its own a loop does not wait: it would gain nothing.
    assert_eq!(waits(&studio(2, &[(0, 1), (1, 0), (1, 1)])), [0, 0]);
}

#[test]
fn without_routes_nobody_waits() {
    let mut slots = studio(3, &[(0, 1)]);
    let (route, song) = (slots[1].panel.routes(), &mut 0.0);
    assert_eq!(waits(&slots), [0, HOP, 0]);
    // Muted while the song plays: the latency stays, so that the host does not stumble.
    play_wildly(&mut slots, song, 12_000, &mut Random(3));
    slots[2].panel.mute_all(true);
    play_wildly(&mut slots, song, 12_000, &mut Random(3));
    assert_eq!(waits(&slots), [0, HOP, 0]);
    let stop = |slots: &mut [Slot]| {
        for slot in &mut *slots {
            render(slot, 512, 0.0, false);
        }
        settle(slots);
    };
    stop(&mut slots);
    assert_eq!(waits(&slots), [0, 0, 0]);
    slots[2].panel.mute_all(false);
    settle(&slots);
    assert_eq!(waits(&slots), [0, HOP, 0]);
    // One muted route is no route either.
    for r in &route {
        slots[1].panel.put(Route { muted: true, ..r.clone() }).unwrap();
    }
    settle(&slots);
    assert_eq!(waits(&slots), [0, 0, 0]);
    for r in &route {
        slots[1].panel.put(r.clone()).unwrap();
    }
    settle(&slots);
    assert_eq!(waits(&slots), [0, HOP, 0]);
    for r in &route {
        slots[1].panel.remove(r.id);
    }
    settle(&slots);
    assert_eq!(waits(&slots), [0, 0, 0]);
}

#[test]
fn a_synth_that_cannot_wait_is_late_as_before() {
    let studio = Studio::loopback();
    let mut slots: Vec<_> = (0..3).map(|_| Slot::new(&studio, FORMAT)).collect();
    slots[0].wait = slots[0].panel.wait(&FORMAT);
    slots[2].wait = slots[2].panel.wait(&FORMAT);
    connect(&slots, &[(0, 1), (1, 2)]);
    assert_eq!(waits(&slots), [0, 0, HOP]);
    play_wildly(&mut slots, &mut 0.0, 40_000, &mut Random(9));
    assert_eq!([delays(&slots[1]), delays(&slots[2])], [[(RouteState::Live, 512)], [(RouteState::Live, 0)]]);
    assert_on_time(&slots, 1, 2, 12_000);
}

#[test]
fn a_route_that_comes_while_the_song_plays_is_on_time_soon() {
    let mut slots = studio(2, &[]);
    let song = &mut 0.0;
    play_wildly(&mut slots, song, 20_000, &mut Random(4));
    assert_eq!(waits(&slots), [0, 0]);
    connect(&slots, &[(0, 1)]);
    assert_eq!(waits(&slots), [0, HOP]);
    play_wildly(&mut slots, song, 30_000, &mut Random(4));
    assert_eq!(delays(&slots[1]), [(RouteState::Live, 0)]);
    assert_on_time(&slots, 0, 1, 35_000);
}

#[test]
fn a_source_that_is_always_late_is_waited_for_after_the_song() {
    let mut slots = studio(2, &[(0, 1)]);
    let mut song = 0.0;
    // The host has the receiver three blocks ahead.
    for _ in 0..3 {
        render(&mut slots[1], 512, song, true);
        song += 512.0;
    }
    let mut run = |slots: &mut [Slot], playing| {
        for _ in 0..400 {
            render(&mut slots[0], 512, song - 1536.0, playing);
            render(&mut slots[1], 512, song, playing);
            song += 512.0;
            settle(slots);
        }
    };
    run(&mut slots, true);
    assert_eq!(waits(&slots), [0, HOP], "never while it plays");
    let (state, delay) = delays(&slots[1])[0];
    assert!(state == RouteState::Live && delay > 0);
    render(&mut slots[1], 512, 0.0, false);
    settle(&slots);
    let longer = slots[1].wait.frames();
    assert!(longer >= HOP + delay && longer < HOP + delay + 128, "{longer}");
    run(&mut slots, true);
    assert_eq!(delays(&slots[1]), [(RouteState::Live, 0)]);
    assert_eq!(slots[1].wait.frames(), longer);
}

/// Synths fall behind while they boot, and computers stumble. That is no reason to be late for ever.
#[test]
fn a_source_that_stumbles_is_not_waited_for() {
    let mut slots = studio(2, &[(0, 1)]);
    let song = std::cell::Cell::new(0.0);
    let run = |slots: &mut [Slot], blocks, playing| {
        for _ in 0..blocks {
            for slot in slots.iter_mut() {
                render(slot, 512, song.get(), playing);
            }
            song.set(song.get() + 512.0);
            settle(slots);
        }
    };
    let stumble = |slots: &mut [Slot], playing| {
        // The receiver runs three blocks ahead, and then waits for the source.
        for i in 0..3 {
            render(&mut slots[1], 512, song.get() + f64::from(i) * 512.0, playing);
        }
        for i in 0..3 {
            render(&mut slots[0], 512, song.get() + f64::from(i) * 512.0, playing);
        }
        song.set(song.get() + 1536.0);
    };
    // Before the song, as while they boot.
    run(&mut slots, 20, false);
    stumble(&mut slots, false);
    run(&mut slots, 500, false);
    assert!(delays(&slots[1])[0].1 > 0);
    assert_eq!(waits(&slots), [0, HOP]);
    run(&mut slots, 400, true);
    assert_eq!(delays(&slots[1]), [(RouteState::Live, 0)], "the song measures anew");
    // In the middle of the song.
    stumble(&mut slots, true);
    run(&mut slots, 400, true);
    assert!(delays(&slots[1])[0].1 > 0);
    run(&mut slots, 1, false);
    assert_eq!(waits(&slots), [0, HOP]);
    run(&mut slots, 100, true);
    assert_eq!(delays(&slots[1]), [(RouteState::Live, 0)]);
}

#[test]
fn a_ring_of_waits_does_not_grow() {
    // Every synth moves every other one. All are in one loop.
    let all: Vec<_> = (0..4).flat_map(|a| (0..4).map(move |b| (a, b))).collect();
    let mut slots = studio(4, &all);
    for _ in 0..50 {
        settle(&slots);
    }
    assert_eq!(waits(&slots), [0; 4]);
    play_wildly(&mut slots, &mut 0.0, 5_000, &mut Random(8));
    assert_eq!(waits(&slots), [0; 4]);
}

#[test]
fn a_long_chain_ends_at_the_limit() {
    let chain: Vec<_> = (0..23).map(|i| (i, i + 1)).collect();
    let slots = studio(24, &chain);
    (0..6).for_each(|_| settle(&slots));
    assert_eq!(slots[2].wait.frames(), 2 * HOP);
    assert_eq!(slots[23].wait.frames(), MAX_WAIT);
}

#[test]
fn a_project_has_its_latency_before_the_other_synths_are_there() {
    let slots = studio(2, &[(0, 1)]);
    let saved: Vec<_> = slots.iter().map(|s| s.panel.save()).collect();
    drop(slots);
    let studio = Studio::loopback();
    let receiver = waiting(Slot::restore(&studio, FORMAT, Some(&saved[1])));
    assert_eq!(receiver.wait.frames(), HOP, "at once");
    let source = waiting(Slot::restore(&studio, FORMAT, Some(&saved[0])));
    let mut slots = [source, receiver];
    settle(&slots);
    assert_eq!(waits(&slots), [0, HOP]);
    play_wildly(&mut slots, &mut 0.0, 20_000, &mut Random(2));
    assert_eq!(delays(&slots[1]), [(RouteState::Live, 0)]);
}

/// The source renders on a worker that is sometimes slow, and the host takes no notice.
fn bounce(offline: bool, blocks: usize, stops_after: usize) -> (Slot, Duration) {
    let mut slots = studio(2, &[(0, 1)]);
    let (mut receiver, mut source) = (slots.pop().unwrap(), slots.pop().unwrap());
    receiver.engine.set_offline(offline);
    // The first block tells the receiver that there is a source at all.
    render(&mut source, 512, 0.0, true);
    let (to_worker, jobs) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let mut random = Random(7);
        for song in jobs {
            if random.below(4) == 0 {
                std::thread::sleep(Duration::from_millis(2));
            }
            render(&mut source, 512, song, true);
        }
        source
    });
    let began = Instant::now();
    for block in 0..blocks {
        let song = (block * 512) as f64;
        if (1..stops_after).contains(&block) {
            to_worker.send(song).unwrap();
        }
        render(&mut receiver, 512, song, true);
    }
    let time = began.elapsed();
    drop(to_worker);
    drop(worker.join().unwrap());
    (receiver, time)
}

#[test]
fn a_bounce_misses_nothing() {
    let (receiver, _) = bounce(true, 400, 400);
    assert_eq!(delays(&receiver), [(RouteState::Live, 0)]);
    let wait = u64::from(receiver.wait.frames());
    for f in 12_000..receiver.out.len() as u64 {
        assert_eq!(receiver.out[f as usize][0], noise(f - wait), "frame {f}");
    }
    // The same without waiting: the test would notice.
    let (receiver, _) = bounce(false, 400, 400);
    assert!((12_000..receiver.out.len()).any(|f| receiver.out[f][0] != noise(f as u64 - wait)));
}

#[test]
fn a_bounce_does_not_hang_on_a_source_that_stops() {
    let (receiver, time) = bounce(true, 400, 50);
    assert_eq!(receiver.out.last().unwrap()[0], 0.0);
    // Audio and control are waited for once each.
    assert!(time < Duration::from_secs(3), "{time:?}");
}

#[test]
fn a_loop_does_not_stall_a_bounce() {
    // Each hears the other, so each could wait for what the other has yet to render.
    let mut slots = studio(2, &[(0, 1), (1, 0)]);
    for slot in &mut slots {
        slot.engine.set_offline(true);
    }
    let began = Instant::now();
    play_wildly(&mut slots, &mut 0.0, 60_000, &mut Random(5));
    assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
    for slot in &slots {
        assert_eq!(delays(slot)[0].0, RouteState::Live);
    }
}
