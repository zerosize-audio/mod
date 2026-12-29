//! Who is there, what is connected, what is saved.

mod common;
use common::*;
use zerosize_xmod::*;

fn studio(n: usize) -> (Studio, Vec<Slot>) {
    let studio = Studio::loopback();
    let slots = (0..n).map(|_| Slot::new(&studio, FORMAT)).collect();
    (studio, slots)
}

/// Plays, and returns what each synth hears at the end.
fn hear(slots: &mut [Slot], song: &mut f64) -> Vec<f32> {
    play(slots, song, 50);
    slots.iter().map(|s| s.out.last().unwrap()[1]).collect()
}

fn half(_: u64) -> f32 {
    0.5
}

#[test]
fn everyone_sees_everyone() {
    let (_studio, mut slots) = studio(3);
    settle(&slots);
    let cards = slots[1].panel.instances();
    assert_eq!(cards.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["PROBE 1", "PROBE 2", "PROBE 3"]);
    let sources: Vec<_> = cards[0].sources.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(sources[..4], ["audio", "control", "xmod.audio", "xmod.level"]);
    assert_eq!(sources.len(), 11);
    assert_eq!(cards[0].dests.len(), 3);
    slots.remove(0);
    assert_eq!(slots[1].panel.instances().len(), 2);
}

#[test]
fn one_to_all_reaches_all_and_latecomers() {
    let (studio, mut slots) = studio(3);
    let mut song = 0.0;
    slots[0].synth.control = half;
    // A synth that has nothing to do with the route makes it.
    let route = slots[2].panel.connect(slots[0].from("control"), To::All(DestRole::Shape), 0.5).unwrap();
    assert_eq!(hear(&mut slots, &mut song), [0.0, 0.25, 0.25]);

    slots.push(Slot::new(&studio, FORMAT));
    assert_eq!(hear(&mut slots, &mut song), [0.0, 0.25, 0.25, 0.25]);

    slots[0].panel.set_amount(slots[1].panel.id(), route, -0.5);
    assert_eq!(hear(&mut slots, &mut song), [0.0, -0.125, 0.25, 0.25]);

    let mut changed = slots[3].panel.routes()[0].clone();
    (changed.new_synths_join, changed.include_self) = (false, true);
    slots[3].panel.put(changed).unwrap();
    settle(&slots);
    slots.push(Slot::new(&studio, FORMAT));
    // The sender never had an amount of its own, so it is a newcomer as well.
    assert_eq!(hear(&mut slots, &mut song), [0.0, -0.125, 0.25, 0.25, 0.0]);
    slots[1].panel.set_amount(slots[0].panel.id(), route, 1.0);
    assert_eq!(hear(&mut slots, &mut song)[0], 0.25);

    slots[4].panel.remove(route);
    assert_eq!(hear(&mut slots, &mut song), [0.0; 5]);
    assert_eq!(slots[0].panel.routes(), []);
}

#[test]
fn all_to_one_adds_up() {
    let (_studio, mut slots) = studio(4);
    for slot in &mut slots {
        slot.synth.control = half;
    }
    let to = slots[0].to("control_in");
    slots[0].panel.connect(From::All(SourceRole::Lfo), to, 0.25).unwrap();
    assert_eq!(hear(&mut slots, &mut 0.0), [0.375, 0.0, 0.0, 0.0]);
    let all = slots[0].panel.connect(From::All(SourceRole::Lfo), To::All(DestRole::Shape), 1.0);
    assert_eq!(all, Err(ConnectError::AllToAll));
}

#[test]
fn spread_delays_one_synth_after_another() {
    let (_studio, mut slots) = studio(4);
    let mut route = Route::new(slots[0].from("control"), To::All(DestRole::Shape), 1.0);
    route.spread_ms = 10.0;
    slots[0].panel.put(route).unwrap();
    let heard = hear(&mut slots, &mut 0.0);
    for i in [1, 2] {
        assert!((heard[i] - heard[i + 1] - slow(480)).abs() < 1e-6);
    }
}

#[test]
fn curves_and_mute_reach_the_sound() {
    let (_studio, mut slots) = studio(2);
    let mut song = 0.0;
    slots[0].synth.control = half;
    let mut route = Route::new(slots[0].from("control"), slots[1].to("control_in"), 1.0);
    route.curve = Curve { shape: Shape::Squared, inverted: true };
    slots[0].panel.put(route.clone()).unwrap();
    assert_eq!(hear(&mut slots, &mut song)[1], -0.25);
    route.muted = true;
    slots[0].panel.put(route.clone()).unwrap();
    assert_eq!(hear(&mut slots, &mut song)[1], 0.0);
    route.muted = false;
    slots[0].panel.put(route).unwrap();
    slots[0].panel.mute_all(true);
    assert_eq!(hear(&mut slots, &mut song)[1], 0.0);
    slots[0].panel.mute_all(false);
    assert_eq!(hear(&mut slots, &mut song)[1], -0.25);
}

#[test]
fn changes_never_click() {
    let (_studio, mut slots) = studio(2);
    let mut song = 0.0;
    slots[0].synth.control = |_| 1.0;
    let mut route = Route::new(slots[0].from("control"), slots[1].to("control_in"), 1.0);
    for (depth, muted) in [(1.0, false), (-1.0, false), (0.3, false), (0.3, true), (0.9, false)] {
        (route.depth, route.muted) = (depth, muted);
        slots[1].panel.put(route.clone()).unwrap();
        play(&mut slots, &mut song, 10);
    }
    slots[1].panel.remove(route.id);
    play(&mut slots, &mut song, 30);
    let step = slots[1].out.windows(2).map(|w| (w[1][1] - w[0][1]).abs()).fold(0.0, f32::max);
    // The fastest is from 1 to -1 in 10 ms, or from 0 to 1 in 5 ms: 1/240 per frame.
    assert!(step < 1.01 / 240.0 && step > 0.0, "{step}");
    assert_eq!(slots[1].out.last().unwrap()[1], 0.0);
}

#[test]
fn a_project_comes_back_as_it_was() {
    let (first, mut slots) = studio(3);
    slots[0].synth.control = half;
    let route = slots[1].panel.connect(slots[0].from("control"), slots[1].to("control_in"), 0.5).unwrap();
    let to_all = slots[1].panel.connect(slots[0].from("control"), To::All(DestRole::Pitch), 12.0).unwrap();
    slots[0].panel.rename(slots[1].panel.id(), "Bass\n");
    slots[0].panel.set_amount(slots[2].panel.id(), to_all, 0.25);
    let before = hear(&mut slots, &mut 0.0);
    let pitches = |slots: &[Slot]| slots.iter().map(|s| s.synth.pitch).collect::<Vec<_>>();
    let pitch = pitches(&slots);
    assert_eq!((before[1], &pitch[..]), (0.25, &[None, Some(6.0), Some(1.5)][..]));
    let saved: Vec<String> = slots.iter().map(|s| s.panel.save()).collect();
    drop((slots, first));

    // The host opens them in another order.
    let studio = Studio::loopback();
    let mut slots: Vec<Slot> = saved.iter().rev().map(|s| Slot::restore(&studio, FORMAT, Some(s))).collect();
    slots.reverse();
    slots[0].synth.control = half;
    assert_eq!(slots[1].panel.name(), "Bass");
    assert_eq!(hear(&mut slots, &mut 0.0), before);
    assert_eq!(pitches(&slots), pitch);
    assert!(slots[0].panel.routes().iter().any(|r| r.id == route));
}

#[test]
fn a_copied_track_is_a_synth_of_its_own() {
    let (studio, mut slots) = studio(2);
    slots[0].synth.control = half;
    let to = slots[1].to("control_in");
    slots[1].panel.connect(slots[0].from("control"), to.clone(), 0.5).unwrap();
    slots[1].panel.connect(slots[1].from("audio"), slots[1].to("audio_in"), 0.1).unwrap();
    settle(&slots);
    slots.push(Slot::restore(&studio, FORMAT, Some(&slots[1].panel.save())));
    assert_ne!(slots[1].panel.id(), slots[2].panel.id());
    assert_eq!(slots[2].panel.name(), "PROBE 3");
    assert_eq!(hear(&mut slots, &mut 0.0), [0.0, 0.25, 0.25]);
    let routes = slots[0].panel.routes();
    assert_eq!(routes.len(), 4);
    let ids: std::collections::BTreeSet<_> = routes.iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), 4);
    let own = routes.iter().filter(|r| r.keeper() == Some(slots[2].panel.id()));
    // The copy modulates itself, not the original.
    assert!(own.filter(|r| r.to == slots[2].to("audio_in")).all(|r| r.from == slots[2].from("audio")));
}

#[test]
fn a_synth_that_was_closed_reconnects() {
    let (studio, mut slots) = studio(2);
    let mut song = 0.0;
    slots[0].synth.control = half;
    let route = slots[1].panel.connect(slots[0].from("control"), slots[1].to("control_in"), 0.5).unwrap();
    assert_eq!(hear(&mut slots, &mut song)[1], 0.25);
    let saved = slots.remove(0).panel.save();
    play(&mut slots, &mut song, 50);
    assert_eq!(slots[0].out.last().unwrap()[1], 0.0, "nobody is there");
    assert_eq!(slots[0].panel.status(route), []);
    let mut back = Slot::restore(&studio, FORMAT, Some(&saved));
    back.synth.control = half;
    slots.insert(0, back);
    assert_eq!(hear(&mut slots, &mut song)[1], 0.25);
}

#[test]
fn nothing_is_published_that_nobody_wants() {
    let (_studio, mut slots) = studio(2);
    let mut song = 0.0;
    let listens = |slot: &Slot| {
        let id = slot.panel.id();
        slot.panel.instances().iter().find(|c| c.id == id).unwrap().listens.len()
    };
    let route = slots[1].panel.connect(slots[0].from("control"), slots[1].to("control_in"), 0.5).unwrap();
    play(&mut slots, &mut song, 10);
    assert_eq!(listens(&slots[1]), 1);
    slots[1].panel.remove(route);
    play(&mut slots, &mut song, 1);
    assert_eq!(listens(&slots[1]), 1, "it is still fading");
    play(&mut slots, &mut song, 30);
    assert_eq!(listens(&slots[1]), 0);
}

#[test]
fn edits_from_others_are_not_trusted() {
    let studio = Studio::loopback();
    let mut slots: Vec<Slot> = (0..2).map(|_| Slot::new(&studio, FORMAT)).collect();
    slots[0].synth.control = half;
    let [a, b] = [slots[0].panel.id(), slots[1].panel.id()];
    let mut route = Route::new(slots[0].from("control"), slots[1].to("control_in"), f32::NAN);
    slots[0].panel.put(route.clone()).unwrap();
    route.id = RouteId::random();
    route.depth = 1e30;
    slots[0].panel.put(route.clone()).unwrap();
    slots[0].panel.set_amount(b, route.id, f32::INFINITY);
    slots[0].panel.rename(b, " \n\t ");
    slots[0].panel.connect(slots[0].from("no such port"), slots[1].to("nor this"), 1.0).unwrap();
    assert_eq!(hear(&mut slots, &mut 0.0), [0.0, 0.5]);
    assert_eq!(slots[1].panel.name(), "PROBE 2");
    let gone = To::Port { instance: InstanceId(1), port: "pitch".into() };
    assert_eq!(slots[0].panel.connect(slots[0].from("control"), gone, 1.0), Err(ConnectError::NotRunning));
    assert_ne!(a, b);
}

#[test]
fn a_synth_stores_only_so_many_routes() {
    let (_studio, slots) = studio(2);
    for _ in 0..MAX_ROUTES + 20 {
        slots[0].panel.connect(slots[0].from("control"), slots[1].to("control_in"), 0.001).unwrap();
    }
    settle(&slots);
    assert_eq!(slots[0].panel.routes().len(), MAX_ROUTES);
}

#[test]
fn automatic_mode_needs_no_ticks() {
    let studio = Studio::new(Loopback::default());
    let mut slots: Vec<Slot> = (0..2).map(|_| Slot::new(&studio, FORMAT)).collect();
    slots[0].synth.control = half;
    slots[0].panel.connect(slots[0].from("control"), slots[1].to("control_in"), 0.5).unwrap();
    let started = std::time::Instant::now();
    let mut song = 0.0;
    while slots[1].out.last().is_none_or(|x| x[1] != 0.25) {
        assert!(started.elapsed().as_secs() < 20, "no connection");
        for slot in &mut slots {
            slot.render(512, Clock { song, playing: true });
        }
        song += 512.0;
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn engines_and_panels_live_on_threads_of_their_own() {
    let studio = Studio::new(Loopback::default());
    let [mut a, mut b] = [Slot::new(&studio, FORMAT), Slot::new(&studio, FORMAT)];
    a.synth.control = half;
    let (from, to, panel) = (a.from("control"), b.to("control_in"), a.panel.clone());
    let done = std::sync::atomic::AtomicBool::new(false);
    let running = || !done.load(std::sync::atomic::Ordering::Relaxed);
    let pause = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    std::thread::scope(|s| {
        for slot in [&mut a, &mut b] {
            s.spawn(move || {
                let started = std::time::Instant::now();
                let mut song = 0.0;
                while running() {
                    // Two audio threads, about as fast as a real host with small blocks.
                    if started.elapsed().as_secs_f64() * 48_000.0 > song {
                        slot.render(128, Clock { song, playing: true });
                        song += 128.0;
                    } else {
                        pause(1);
                    }
                }
            });
        }
        for _ in 0..10 {
            let route = panel.connect(from.clone(), to.clone(), 0.5).unwrap();
            pause(120);
            panel.remove(route);
            pause(20);
        }
        done.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    assert!(b.out.iter().all(|x| (0.0..=0.5).contains(&x[1])), "never more than two fading routes");
    assert!(b.out.iter().any(|x| x[1] == 0.25), "the route was fully open");
}
