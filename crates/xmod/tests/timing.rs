//! What is heard must not depend on how a host cuts up time, or on whom it asks first.

mod common;
use common::*;
use zerosize_xmod::*;

const FRAMES: usize = 60_000;
/// Routes fade in at the start. From here on everything is steady.
const STEADY: usize = 12_000;

/// Two synths that modulate each other, both also hear a third. The host uses blocks up to 512 frames.
fn studio_run(seed: Option<u64>, loop_at: Option<f64>) -> Vec<Vec<[f32; 2]>> {
    let studio = Studio::loopback();
    let mut slots: Vec<Slot> = (0..3).map(|_| Slot::new(&studio, FORMAT)).collect();
    for (from, to) in [(0, 1), (1, 0), (2, 0), (2, 1), (1, 1)] {
        let (from, to) = (&slots[from], &slots[to]);
        from.panel.connect(from.port("audio"), to.port("audio_in"), 0.5).unwrap();
        from.panel.connect(from.port("control"), to.port("control_in"), 0.25).unwrap();
    }
    settle(&slots);
    let mut random = Random(seed.unwrap_or(1));
    let (mut done, mut song) = (0, 1000.0);
    while done < FRAMES {
        let mut cycle = 512.min(FRAMES - done);
        if seed.is_some() {
            cycle = cycle.min(1 + random.below(512) as usize);
        }
        if let Some(end) = loop_at {
            cycle = cycle.min((end - song) as usize);
        }
        let first = if seed.is_some() { random.below(3) as usize } else { 0 };
        for i in 0..3 {
            let slot = &mut slots[(first + i) % 3];
            let mut at = 0;
            while at < cycle {
                // Plugins also cut their blocks, for notes and automation.
                let n = if seed.is_some() { (1 + random.below(200) as usize).min(cycle - at) } else { cycle };
                slot.render(n, Clock { song: song + at as f64, playing: true, tempo: 120.0 });
                at += n;
            }
        }
        done += cycle;
        song += cycle as f64;
        if loop_at == Some(song) {
            song = 1000.0;
        }
    }
    slots.into_iter().map(|s| s.out).collect()
}

#[test]
fn order_and_block_sizes_do_not_matter() {
    let expected = studio_run(None, None);
    assert!(expected[0][STEADY..].iter().any(|x| x[0] != 0.0 && x[1] != 0.0));
    for seed in 1..=20 {
        for (i, (a, b)) in expected.iter().zip(studio_run(Some(seed), None)).enumerate() {
            let wrong = (STEADY..FRAMES).find(|f| a[*f] != b[*f]);
            assert_eq!(wrong, None, "seed {seed}, synth {i}");
        }
    }
}

#[test]
fn a_looping_song_does_not_disturb_routes() {
    let expected = studio_run(None, None);
    for seed in 1..=10 {
        for (a, b) in expected.iter().zip(studio_run(Some(seed), Some(4321.0))) {
            assert_eq!(a[STEADY..], b[STEADY..], "seed {seed}");
        }
    }
}

fn pair(source: Format, receiver: Format) -> Vec<Slot> {
    let studio = Studio::loopback();
    let slots = vec![Slot::new(&studio, source), Slot::new(&studio, receiver)];
    slots[1].panel.connect(slots[0].port("audio"), slots[1].port("audio_in"), 1.0).unwrap();
    slots[1].panel.connect(slots[0].port("control"), slots[1].port("control_in"), 1.0).unwrap();
    settle(&slots);
    slots
}

fn delays(slot: &Slot) -> Vec<(RouteState, u32)> {
    {
        let status = slot.panel.status();
        let routes = slot.panel.routes();
        let of = |r: &Route| status.iter().find(|s| s.route == r.id).map(|s| (s.state, s.delay));
        routes.iter().filter_map(of).collect()
    }
}

#[test]
fn the_delay_is_exact() {
    let mut slots = pair(FORMAT, FORMAT);
    play(&mut slots, &mut 0.0, 60);
    assert_eq!(delays(&slots[1]), [(RouteState::Live, 512), (RouteState::Live, 512 + 32)]);
    for f in STEADY as u64..60 * 512 {
        let [audio, control] = slots[1].out[f as usize];
        assert_eq!(audio, noise(f - 512));
        assert!((control - slow(f - 544)).abs() < 1e-6);
    }
}

#[test]
fn a_source_that_comes_too_late_raises_the_delay_once() {
    let mut slots = pair(FORMAT, FORMAT);
    let mut song = 0.0;
    play(&mut slots, &mut song, 30);
    // From now on the source's host is two blocks behind.
    let clock = |song| Clock { song, playing: true, tempo: 120.0 };
    slots[1].render(512, clock(song));
    slots[1].render(512, clock(song + 512.0));
    for i in 0..60 {
        let at = song + 512.0 * f64::from(i);
        slots[0].render(512, clock(at));
        slots[1].render(512, clock(at + 1024.0));
    }
    let delay = 1024;
    assert_eq!(delays(&slots[1]), [(RouteState::Live, delay), (RouteState::Live, delay + 32)]);
    let out = &slots[1].out;
    for f in 40 * 512..out.len() as u64 {
        assert_eq!(out[f as usize][0], noise(f - u64::from(delay)));
    }
}

#[test]
fn a_source_that_stops_fades_and_comes_back() {
    let mut slots = pair(FORMAT, FORMAT);
    let mut song = 0.0;
    play(&mut slots, &mut song, 40);
    for _ in 0..40 {
        slots[1].render(512, Clock { song, playing: true, tempo: 120.0 });
        song += 512.0;
    }
    let held = &slots[1].out[60 * 512..];
    assert!(held.iter().all(|x| x[0] == 0.0), "audio is silent");
    assert!(held.iter().all(|x| x[1] == held[0][1] && x[1] > 0.0), "control holds its value");
    assert!(delays(&slots[1]).iter().all(|d| d.0 == RouteState::Stopped));
    // The source missed 40 blocks. The song tells where it belongs.
    play(&mut slots, &mut song, 40);
    assert_eq!(delays(&slots[1]), [(RouteState::Live, 512), (RouteState::Live, 544)]);
    let out = &slots[1].out;
    for f in 100 * 512..out.len() as u64 {
        assert_eq!(out[f as usize][0], noise(f - 40 * 512 - 512));
    }
}

#[test]
fn a_song_that_starts_puts_streams_in_place() {
    let mut slots = pair(FORMAT, FORMAT);
    // Stopped, and the receiver is asked first.
    for _ in 0..20 {
        settle(&slots);
        let clock = Clock { song: 0.0, playing: false, tempo: 120.0 };
        slots[1].render(512, clock);
        slots[0].render(512, clock);
    }
    play(&mut slots, &mut 0.0, 40);
    let out = &slots[1].out;
    for f in 30 * 512..out.len() as u64 {
        assert_eq!(out[f as usize][0], noise(f - 512));
    }
}

fn sine(frame: u64, rate: f64) -> f32 {
    (std::f64::consts::TAU * 997.0 * frame as f64 / rate).sin() as f32
}

#[test]
fn engines_may_run_at_any_rate() {
    type Wave = fn(u64) -> f32;
    let engine = |engine_rate, engine_buffer| Format { engine_rate, engine_buffer, ..FORMAT };
    let rates: [(f64, Wave); 3] =
        [(44_100.0, |f| sine(f, 44_100.0)), (48_000.0, |f| sine(f, 48_000.0)), (121_212.0, |f| sine(f, 121_212.0))];
    for (from, wave) in rates {
        for (to, _) in rates {
            let mut slots = pair(engine(from, 2048), engine(to, 2048));
            slots[0].synth.audio = wave;
            let mut rendered = [0u64; 2];
            for block in 1..=100u64 {
                settle(&slots);
                // The receiver first: that is the harder order.
                for (i, rate) in [(1, to), (0, from)] {
                    // Like a plugin that renders only as many frames as this host block needs.
                    let end = (block as f64 * 512.0 * rate / 48_000.0) as u64;
                    let song = rendered[i] as f64 * 48_000.0 / rate;
                    slots[i].render(
                        (end - rendered[i]) as usize,
                        Clock { song: song.round(), playing: true, tempo: 120.0 },
                    );
                    rendered[i] = end;
                }
                // The delay is right from the start: nothing comes late, ever.
                let late = delays(&slots[1]).first().is_some_and(|d| d.0 == RouteState::Late);
                assert!(!late, "{from} to {to}, block {block}");
            }
            let state = delays(&slots[1])[0];
            assert_eq!(state.0, RouteState::Live, "{from} to {to}");
            // Compare with the sine at the delayed moment.
            let out = &slots[1].out;
            let start = out.len() / 2;
            let error = out[start..].iter().enumerate().map(|(i, x)| {
                let seconds = (start + i) as f64 / to - f64::from(state.1) / 48_000.0;
                (f64::from(x[0]) - (std::f64::consts::TAU * 997.0 * seconds).sin()).abs()
            });
            let error = error.fold(0.0, f64::max);
            println!("{from} to {to}: delay {}, error {error:.5}", state.1);
            assert!(error < 0.003, "{from} to {to}: {error}");
        }
    }
}

#[test]
fn hosts_with_different_rates_share_control_only() {
    let format = Format { host_rate: 44_100.0, engine_rate: 44_100.0, ..FORMAT };
    let mut slots = pair(format, FORMAT);
    play(&mut slots, &mut 0.0, 40);
    let states: Vec<_> = delays(&slots[1]).iter().map(|d| d.0).collect();
    assert_eq!(states, [RouteState::OtherRate, RouteState::Live]);
    let last = slots[1].out.last().unwrap();
    assert_eq!(last[0], 0.0);
    assert!((last[1] - slow(40 * 512)).abs() < 1e-3);
}

#[test]
fn a_new_format_while_playing_is_no_problem() {
    let mut slots = pair(FORMAT, FORMAT);
    let mut song = 0.0;
    play(&mut slots, &mut song, 20);
    for (engine_rate, engine_buffer) in [(44_100.0, 700), (96_000.0, 100), (48_000.0, 64)] {
        for slot in &mut slots {
            slot.engine.prepare(Format { engine_rate, engine_buffer, ..FORMAT });
        }
        play(&mut slots, &mut song, 40);
        assert!(delays(&slots[1]).iter().all(|d| d.0 == RouteState::Live), "{engine_rate}");
    }
}

#[test]
fn nonsense_from_a_source_stays_there() {
    let mut slots = pair(FORMAT, FORMAT);
    slots[0].synth.audio = |f| [f32::NAN, f32::INFINITY, 1e30, -1e30][f as usize % 4];
    slots[0].synth.control = |_| f32::NAN;
    play(&mut slots, &mut 0.0, 40);
    let [low, high] = slots[1].out.iter().fold([0.0f32; 2], |[a, b], x| [a.min(x[0]), b.max(x[0])]);
    assert!((-4.0..-3.9).contains(&low) && (3.9..=4.0).contains(&high), "{low} {high}");
    assert!(slots[1].out.iter().all(|x| x[1] == 0.0));
}

#[test]
fn a_loop_of_two_synths_stays_within_limits() {
    let mut slots = pair(FORMAT, FORMAT);
    slots[0].panel.connect(slots[1].port("audio"), slots[0].port("audio_in"), 4.0).unwrap();
    for slot in &mut slots {
        slot.synth.feedback = 4.0;
    }
    play(&mut slots, &mut 0.0, 200);
    assert!(slots.iter().flat_map(|s| &s.out).all(|x| x[0].abs() <= 4.0));
    assert!(slots[0].out.last().unwrap()[0].abs() > 1.0);
}
