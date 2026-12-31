//! Who is there, what is connected, what is saved.

mod common;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

use common::*;
use zerosize_xmod::link::{ClaimError, LaneReader, LaneWriter, Link, LinkError};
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
fn every_synth_can_modulate_every_other() {
    let (studio, mut slots) = studio(3);
    let mut song = 0.0;
    slots.push(Slot::new(&studio, FORMAT));
    // The last synth makes all of the routes, also those it has nothing to do with.
    let editor = slots[3].panel.clone();
    for (from, to) in (0..4).flat_map(|from| (0..4).map(move |to| (from, to))).filter(|(from, to)| from != to) {
        slots[from].synth.control = half;
        editor.connect(slots[from].port("control"), slots[to].port("control_in"), 0.25).unwrap();
    }
    assert_eq!(hear(&mut slots, &mut song), [0.375; 4]);
    assert_eq!(slots[0].panel.clock(), Some((120.0, true)));
    let id = slots[0].panel.id();
    let from_first: Vec<_> = editor.routes().into_iter().filter(|r| r.from.instance == id).collect();
    assert_eq!(from_first.len(), 3);
    for route in from_first {
        slots[1].panel.remove(route.id);
    }
    assert_eq!(hear(&mut slots, &mut song), [0.375, 0.25, 0.25, 0.25]);
}

#[test]
fn curves_and_mute_reach_the_sound() {
    let (_studio, mut slots) = studio(2);
    let mut song = 0.0;
    slots[0].synth.control = half;
    let mut route = Route::new(slots[0].port("control"), slots[1].port("control_in"), 1.0);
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
    // Whoever muted, anyone can open them again.
    assert!(slots[1].panel.is_muted());
    slots[1].panel.mute_all(false);
    assert_eq!(hear(&mut slots, &mut song)[1], -0.25);
}

#[test]
fn changes_never_click() {
    let (_studio, mut slots) = studio(2);
    let mut song = 0.0;
    slots[0].synth.control = |_| 1.0;
    let mut route = Route::new(slots[0].port("control"), slots[1].port("control_in"), 1.0);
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
    let route = slots[1].panel.connect(slots[0].port("control"), slots[1].port("control_in"), 0.5).unwrap();
    for (to, depth) in [(1, 12.0), (2, 3.0)] {
        slots[1].panel.connect(slots[0].port("control"), slots[to].port("pitch"), depth).unwrap();
    }
    slots[0].panel.rename(slots[1].panel.id(), "Bass\n");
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
fn a_running_synth_goes_back_to_its_own_earlier_state_only() {
    let (_studio, mut slots) = studio(2);
    slots[0].synth.control = half;
    let bare = slots[1].panel.save();
    slots[1].panel.connect(slots[0].port("control"), slots[1].port("control_in"), 0.5).unwrap();
    slots[1].panel.rename(slots[1].panel.id(), "Bass");
    let routed = slots[1].panel.save();
    assert!(slots[1].panel.restore(&bare));
    assert_eq!(hear(&mut slots, &mut 0.0)[1], 0.0);
    assert_eq!((slots[1].panel.save(), slots[1].panel.can_undo()), (bare.clone(), false));
    assert!(slots[1].panel.restore(&routed));
    assert_eq!((hear(&mut slots, &mut 0.0)[1], &*slots[1].panel.name()), (0.25, "Bass"));
    for other in [&*slots[0].panel.save(), "", "{}"] {
        assert!(!slots[1].panel.restore(other));
    }
    assert_eq!(slots[1].panel.save(), routed);
}

#[test]
fn a_copied_track_is_a_synth_of_its_own() {
    let (studio, mut slots) = studio(2);
    slots[0].synth.control = half;
    let to = slots[1].port("control_in");
    slots[1].panel.connect(slots[0].port("control"), to.clone(), 0.5).unwrap();
    slots[1].panel.connect(slots[1].port("audio"), slots[1].port("audio_in"), 0.1).unwrap();
    settle(&slots);
    slots.push(Slot::restore(&studio, FORMAT, Some(&slots[1].panel.save())));
    assert_ne!(slots[1].panel.id(), slots[2].panel.id());
    assert_eq!(slots[2].panel.name(), "PROBE 3");
    assert_eq!(hear(&mut slots, &mut 0.0), [0.0, 0.25, 0.25]);
    let routes = slots[0].panel.routes();
    assert_eq!(routes.len(), 4);
    let ids: std::collections::BTreeSet<_> = routes.iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), 4);
    let own = routes.iter().filter(|r| r.to.instance == slots[2].panel.id());
    // The copy modulates itself, not the original.
    assert!(own.filter(|r| r.to == slots[2].port("audio_in")).all(|r| r.from == slots[2].port("audio")));
}

#[test]
fn a_synth_that_was_closed_reconnects() {
    let (studio, mut slots) = studio(2);
    let mut song = 0.0;
    slots[0].synth.control = half;
    slots[1].panel.connect(slots[0].port("control"), slots[1].port("control_in"), 0.5).unwrap();
    assert_eq!(hear(&mut slots, &mut song)[1], 0.25);
    let saved = slots.remove(0).panel.save();
    play(&mut slots, &mut song, 50);
    assert_eq!(slots[0].out.last().unwrap()[1], 0.0, "nobody is there");
    assert_eq!(slots[0].panel.status(), []);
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
    let route = slots[1].panel.connect(slots[0].port("control"), slots[1].port("control_in"), 0.5).unwrap();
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
    let mut route = Route::new(slots[0].port("control"), slots[1].port("control_in"), f32::NAN);
    slots[0].panel.put(route.clone()).unwrap();
    route.id = RouteId::random();
    route.depth = 1e30;
    slots[0].panel.put(route.clone()).unwrap();
    slots[0].panel.rename(b, " \n\t ");
    slots[0].panel.connect(slots[0].port("no such port"), slots[1].port("nor this"), 1.0).unwrap();
    assert_eq!(hear(&mut slots, &mut 0.0), [0.0, 0.5]);
    assert_eq!(slots[1].panel.name(), "PROBE 2");
    let gone = Address { instance: InstanceId(1), port: "pitch".into() };
    assert_eq!(slots[0].panel.connect(slots[0].port("control"), gone, 1.0), Err(ConnectError::NotRunning));
    assert_ne!(a, b);
}

#[test]
fn a_synth_stores_only_so_many_routes() {
    let (_studio, slots) = studio(2);
    for _ in 0..MAX_ROUTES + 20 {
        slots[0].panel.connect(slots[0].port("control"), slots[1].port("control_in"), 0.001).unwrap();
    }
    settle(&slots);
    assert_eq!(slots[0].panel.routes().len(), MAX_ROUTES);
}

#[test]
fn automatic_mode_needs_no_ticks() {
    let studio = Studio::new(Loopback::default());
    let mut slots: Vec<Slot> = (0..2).map(|_| Slot::new(&studio, FORMAT)).collect();
    slots[0].synth.control = half;
    slots[0].panel.connect(slots[0].port("control"), slots[1].port("control_in"), 0.5).unwrap();
    let started = std::time::Instant::now();
    let mut song = 0.0;
    while slots[1].out.last().is_none_or(|x| x[1] != 0.25) {
        assert!(started.elapsed().as_secs() < 20, "no connection");
        for slot in &mut slots {
            slot.render(512, Clock { song, playing: true, tempo: 120.0 });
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
    let (from, to, panel) = (a.port("control"), b.port("control_in"), a.panel.clone());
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
                        slot.render(128, Clock { song, playing: true, tempo: 120.0 });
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

#[test]
fn undo_takes_back_edits_at_any_synth() {
    let (_studio, mut slots) = studio(3);
    let mut song = 0.0;
    slots[0].synth.control = half;
    let editor = slots[2].panel.clone();
    let id = editor.connect(slots[0].port("control"), slots[1].port("control_in"), 0.5).unwrap();
    assert_eq!(hear(&mut slots, &mut song)[1], 0.25);
    // A slider is dragged: many changes, one step.
    let mut route = editor.routes()[0].clone();
    for depth in [0.6, 0.7, 0.8, 1.0] {
        route.depth = depth;
        editor.put(route.clone()).unwrap();
        settle(&slots);
    }
    editor.remove(id);
    assert_eq!(hear(&mut slots, &mut song)[1], 0.0);
    for expected in [0.5, 0.25, 0.0] {
        assert!(editor.undo());
        assert_eq!(hear(&mut slots, &mut song)[1], expected);
    }
    assert!(!editor.undo() && !editor.can_undo());
}

#[test]
fn undo_brings_a_route_back_to_the_synth_it_came_from() {
    let (_studio, mut slots) = studio(3);
    let mut song = 0.0;
    slots[0].synth.control = half;
    let editor = slots[0].panel.clone();
    editor.connect(slots[0].port("control"), slots[1].port("control_in"), 0.5).unwrap();
    settle(&slots);
    let mut route = editor.routes()[0].clone();
    route.to = slots[2].port("control_in");
    editor.put(route).unwrap();
    assert_eq!(hear(&mut slots, &mut song), [0.0, 0.0, 0.25]);
    editor.undo();
    assert_eq!(hear(&mut slots, &mut song), [0.0, 0.25, 0.0]);
    assert_eq!(editor.routes().len(), 1);
}

#[test]
fn impossible_routes_are_refused_with_a_reason() {
    let (_studio, slots) = studio(1);
    let gone = Address { instance: InstanceId::random(), port: "x".into() };
    let refused = slots[0].panel.connect(slots[0].port("control"), gone, 1.0).unwrap_err().to_string();
    assert_eq!(refused, "the synth that would keep this route is not running");
}

#[test]
fn an_engine_that_was_never_prepared_plays_without_routes() {
    let (mut engine, _panel) = Studio::manual(Loopback::default()).join::<Probe>(&INFO, None);
    let (mut left, mut right) = ([1.0; 8], [1.0; 8]);
    let clock = Clock { song: 0.0, playing: false, tempo: 120.0 };
    engine.render(&mut Probe::default(), clock, &[], [0.0; 4], [&mut left, &mut right]);
    assert_eq!((left, right), ([0.0; 8], [0.0; 8]));
}

#[test]
fn everyone_sees_how_routes_are_doing() {
    let (_studio, mut slots) = studio(3);
    slots[0].synth.control = half;
    let route = slots[0].panel.connect(slots[0].port("control"), slots[1].port("control_in"), 0.5).unwrap();
    play(&mut slots, &mut 0.0, 20);
    settle(&slots);
    let seen = slots[2].panel.status();
    assert_eq!(seen, slots[1].panel.status());
    assert_eq!((seen[0].route, seen[0].synth, seen[0].source), (route, slots[1].panel.id(), slots[0].panel.id()));
    assert_eq!((seen[0].state, seen[0].delay, seen[0].level), (RouteState::Live, 544, 0.25));
}

#[test]
fn a_studio_without_a_link_still_plays() {
    let studio = Studio::offline("the folder cannot be written");
    let mut slot = Slot::new(&studio, FORMAT);
    slot.render(512, Clock { song: 0.0, playing: true, tempo: 120.0 });
    assert_eq!(slot.panel.problem(), Some("the folder cannot be written"));
    assert_eq!(slot.panel.instances().len(), 1);
}

mod many {
    use zerosize_xmod::*;

    ports! {
        #[rustfmt::skip]
        pub enum Source {
            S00, S01, S02, S03, S04, S05, S06, S07, S08, S09, S10, S11, S12, S13, S14, S15, S16, S17, S18, S19, S20, S21, S22,
            S23, S24, S25, S26, S27, S28, S29, S30, S31, S32, S33, S34, S35, S36, S37, S38, S39, S40, S41, S42, S43, S44, S45,
            S46, S47, S48, S49, S50, S51, S52, S53, S54, S55, S56, S57, S58, S59, S60, S61, S62, S63, S64, S65, S66, S67, S68,
        }
    }
    ports! { pub enum Dest {} }

    pub struct Many;

    impl Modulate for Many {
        type Source = Source;
        type Dest = Dest;
        fn source(source: Source) -> Share<SourceInfo> {
            let id: &'static str = format!("{source:?}").to_lowercase().leak();
            let (group, name, rate, scope, fold) = ("MANY", id, Rate::Control, Scope::Global, Fold::Sum);
            let (glide_ms, bipolar) = (0.0, true);
            Share::Shared(SourceInfo { id: PortId(id), group, name, rate, scope, fold, glide_ms, bipolar })
        }
        fn dest(dest: Dest) -> Share<DestInfo> {
            match dest {}
        }
        fn inventory(&self) -> Vec<String> {
            Vec::new()
        }
        fn render(&mut self, _: &mut ModBlock<'_, Self>, _: [&mut [f32]; 2]) {}
    }
}

#[test]
fn a_synth_sends_64_sources_and_says_so() {
    let studio = Studio::loopback();
    let (_engine, many) = studio.join::<many::Many>(&INFO, None);
    let slot = Slot::new(&studio, FORMAT);
    for i in 0..69 {
        let from = Address { instance: many.id(), port: format!("s{i:02}") };
        slot.panel.connect(from, slot.port("control_in"), 0.1).unwrap();
    }
    for _ in 0..4 {
        many.tick();
        slot.panel.tick();
    }
    let states: Vec<_> = slot.panel.status().iter().map(|s| s.state).collect();
    assert_eq!(states.iter().filter(|s| **s == RouteState::NoLane).count(), 69 - MAX_LANES);
    assert_eq!(states.len(), 69);
}

#[test]
fn samples_that_are_far_too_loud_stay_harmless() {
    let (_studio, mut slots) = studio(2);
    // Finite, but the curve squares it, and two routes with opposite signs would make a NaN.
    slots[0].synth.control = |_| f32::MAX;
    for depth in [1.0, -1.0] {
        let mut route = Route::new(slots[0].port("control"), slots[1].port("control_in"), depth);
        route.curve.shape = Shape::Squared;
        slots[1].panel.put(route).unwrap();
    }
    let heard = hear(&mut slots, &mut 0.0);
    assert!(heard[1].is_finite());
    assert!(slots[1].panel.status().iter().all(|s| s.level.is_finite()));
}

/// A link on which nobody sees the others until all have joined, as when synths start at the same moment.
struct Late(Loopback, Arc<AtomicBool>);

impl Link for Late {
    fn cards(&self) -> Vec<Arc<Card>> {
        if self.1.load(Relaxed) { self.0.cards() } else { Vec::new() }
    }
    fn claim(&self, id: InstanceId) -> Result<(), ClaimError> {
        self.0.claim(id)
    }
    fn leave(&self, id: InstanceId) {
        self.0.leave(id);
    }
    fn publish(&self, card: Arc<Card>) {
        self.0.publish(card);
    }
    fn post(&self, from: InstanceId, to: InstanceId, edit: Edit) {
        self.0.post(from, to, edit);
    }
    fn inbox(&self, id: InstanceId) -> Vec<Edit> {
        self.0.inbox(id)
    }
    fn publish_status(&self, id: InstanceId, status: &[RouteStatus]) {
        self.0.publish_status(id, status);
    }
    fn status(&self) -> Vec<RouteStatus> {
        self.0.status()
    }
    fn create_lane(&self, id: InstanceId, serial: u64, rate: Rate) -> Result<Box<dyn LaneWriter>, LinkError> {
        self.0.create_lane(id, serial, rate)
    }
    fn open_lane(&self, id: InstanceId, serial: u64) -> Option<Box<dyn LaneReader>> {
        self.0.open_lane(id, serial)
    }
}

#[test]
fn synths_that_start_at_once_get_different_names() {
    let visible = Arc::new(AtomicBool::new(false));
    let studio = Studio::manual(Late(Loopback::default(), Arc::clone(&visible)));
    let slots: Vec<Slot> = (0..5).map(|_| Slot::new(&studio, FORMAT)).collect();
    // This name was chosen, so it stays, although another synth has it.
    slots[4].panel.rename(slots[4].panel.id(), "PROBE 1");
    slots[4].panel.tick();
    assert!(slots.iter().all(|s| s.panel.name() == "PROBE 1"));
    visible.store(true, Relaxed);
    settle(&slots);
    assert_eq!(slots[4].panel.name(), "PROBE 1");
    let names = |slots: &[Slot]| slots.iter().map(|s| s.panel.name()).collect::<Vec<_>>();
    let settled = names(&slots);
    let others: std::collections::BTreeSet<_> = settled[..4].iter().collect();
    assert_eq!(others.len(), 4, "{settled:?}");
    settle(&slots);
    assert_eq!(names(&slots), settled, "and then they stay");
}

/// A link that panics now and then, like a library with a bug.
#[derive(Default)]
struct Shaky {
    rounds: std::sync::atomic::AtomicU32,
}

impl Link for Shaky {
    fn claim(&self, _: InstanceId) -> Result<(), ClaimError> {
        Ok(())
    }
    fn leave(&self, _: InstanceId) {}
    fn publish(&self, _: Arc<Card>) {}
    fn cards(&self) -> Vec<Arc<Card>> {
        Vec::new()
    }
    fn post(&self, _: InstanceId, _: InstanceId, _: Edit) {}
    fn inbox(&self, _: InstanceId) -> Vec<Edit> {
        let round = self.rounds.fetch_add(1, Relaxed);
        // Not in `join`, which ticks once itself.
        assert!(!(1..4).contains(&round), "on purpose");
        Vec::new()
    }
    fn publish_status(&self, _: InstanceId, _: &[RouteStatus]) {}
    fn status(&self) -> Vec<RouteStatus> {
        Vec::new()
    }
    fn create_lane(&self, _: InstanceId, _: u64, _: Rate) -> Result<Box<dyn LaneWriter>, LinkError> {
        Err("none".into())
    }
    fn open_lane(&self, _: InstanceId, _: u64) -> Option<Box<dyn LaneReader>> {
        None
    }
}

#[test]
fn a_panic_in_the_link_does_not_end_the_background_work() {
    let link = Arc::new(Shaky::default());
    let info = SynthInfo { name: "S", version: "1" };
    let (_engine, panel) = Studio::shared(link.clone()).join::<Probe>(&info, None);
    let started = std::time::Instant::now();
    while link.rounds.load(Relaxed) < 10 {
        assert!(started.elapsed().as_secs() < 10, "the thread has ended");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_ne!(panel.save(), "");
}

/// Panics once, when the counter comes down to 1.
struct OneBug(Loopback, Arc<AtomicUsize>);

impl OneBug {
    fn call(&self) -> &Loopback {
        let left = self.1.load(Relaxed);
        self.1.store(left.saturating_sub(1), Relaxed);
        assert!(left != 1, "on purpose");
        &self.0
    }
}

impl Link for OneBug {
    fn claim(&self, id: InstanceId) -> Result<(), ClaimError> {
        self.0.claim(id)
    }
    fn leave(&self, id: InstanceId) {
        self.0.leave(id);
    }
    fn publish(&self, card: Arc<Card>) {
        self.call().publish(card);
    }
    fn cards(&self) -> Vec<Arc<Card>> {
        self.call().cards()
    }
    fn post(&self, from: InstanceId, to: InstanceId, edit: Edit) {
        self.0.post(from, to, edit);
    }
    fn inbox(&self, id: InstanceId) -> Vec<Edit> {
        self.call().inbox(id)
    }
    fn publish_status(&self, id: InstanceId, status: &[RouteStatus]) {
        self.call().publish_status(id, status);
    }
    fn status(&self) -> Vec<RouteStatus> {
        self.0.status()
    }
    fn create_lane(&self, id: InstanceId, serial: u64, rate: Rate) -> Result<Box<dyn LaneWriter>, LinkError> {
        self.call().create_lane(id, serial, rate)
    }
    fn open_lane(&self, id: InstanceId, serial: u64) -> Option<Box<dyn LaneReader>> {
        self.call().open_lane(id, serial)
    }
}

/// One route goes and one comes while the link panics, and in the end each synth hears what it should.
#[test]
fn no_panic_in_the_link_leaves_a_route_silent() {
    let quietly = |panel: &Panel| drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| panel.tick())));
    for bug in 1.. {
        let calls = Arc::new(AtomicUsize::new(0));
        let studio = Studio::manual(OneBug(Loopback::default(), Arc::clone(&calls)));
        let mut slots: Vec<Slot> = (0..3).map(|_| Slot::new(&studio, FORMAT)).collect();
        for slot in &mut slots {
            slot.synth.control = half;
        }
        let mut song = 0.0;
        let old = slots[1].panel.connect(slots[0].port("control"), slots[1].port("control_in"), 0.5).unwrap();
        assert_eq!(hear(&mut slots, &mut song), [0.0, 0.25, 0.0]);
        slots[1].panel.remove(old);
        slots[2].panel.connect(slots[0].port("control"), slots[2].port("control_in"), 0.5).unwrap();
        slots[0].panel.connect(slots[1].port("control"), slots[0].port("control_in"), -0.5).unwrap();
        calls.store(bug, Relaxed);
        for _ in 0..4 {
            for slot in &slots {
                quietly(&slot.panel);
            }
        }
        let is_last = calls.swap(0, Relaxed) > 0;
        assert_eq!(hear(&mut slots, &mut song), [-0.25, 0.0, 0.25], "a panic in call {bug}");
        if is_last {
            assert!(bug > 20, "only {bug} calls");
            break;
        }
    }
}

/// A project as the first synths saved it. It opens for ever.
#[test]
fn the_first_saved_projects_still_open() {
    const SAVED: &str = r#"{"format":1,"id":"000000000000000000000000000000aa","name":"Bass","routes":[{"id":"21e03514ebe2d1b8",
        "from":{"instance":"000000000000000000000000000000bb","port":"control"},
        "to":{"instance":"000000000000000000000000000000aa","port":"control_in"},
        "depth":0.5,"curve":{"shape":"Squared","inverted":true},"muted":true}]}"#;
    let slot = Slot::restore(&Studio::loopback(), FORMAT, Some(SAVED));
    assert_eq!((slot.panel.id(), slot.panel.name().as_str()), (InstanceId(0xAA), "Bass"));
    let [route] = &slot.panel.routes()[..] else { panic!() };
    assert_eq!((route.id, route.from.instance), (RouteId(0x21e0_3514_ebe2_d1b8), InstanceId(0xBB)));
    assert_eq!((route.depth, route.curve, route.muted), (0.5, Curve { shape: Shape::Squared, inverted: true }, true));
    let plain = |text: &str| text.replace(['\n', ' '], "");
    assert_eq!(plain(&slot.panel.save()), plain(SAVED));
}

/// An older plugin opens a newer project, is copied, goes back, and saves it. The newer one finds all of it again.
#[test]
fn an_older_synth_keeps_what_it_does_not_understand() {
    let (studio, slots) = studio(1);
    let id = slots[0].panel.id();
    let odd = |id| {
        format!(
            r#"{{"by":["new"],"from":{{"instance":"{id}","port":"lfo"}},"id":"{:016x}","to":{{"instance":"{id}","port":"pitch"}}}}"#,
            7
        )
    };
    let saved = format!(r#"{{"format":1,"id":"{id}","name":"X","routes":[{}],"scenes":[1,2]}}"#, odd(id));
    assert!(slots[0].panel.restore(&saved));
    assert_eq!(slots[0].panel.routes(), []);
    let again = slots[0].panel.save();
    assert_eq!(again, saved);
    let copy = Slot::restore(&studio, FORMAT, Some(&again));
    let copied = copy.panel.save();
    assert!(copied.contains(r#""scenes":[1,2]"#) && copied.contains(r#""by":["new"]"#), "{copied}");
    assert!(!copied.contains(&id.to_string()), "{copied}");
}
