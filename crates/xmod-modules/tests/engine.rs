//! Racks in the engine of the SDK, as in the plugin: they move and play each other, and never touch the heap.
#![allow(unsafe_code)]

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use zerosize_xmod::{Address, Clock, Engine, Format, Note, Panel, Studio, SynthInfo, Wait};
use zerosize_xmod_modules::{Kind, NotesFrom, Patch, Place, Program, Rack, Slot};

thread_local! {
    static COUNT: Cell<Option<u32>> = const { Cell::new(None) };
}

struct Counting;

fn count() {
    COUNT.with(|c| c.set(c.get().map(|n| n + 1)));
}

// SAFETY: everything is passed on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller keeps the contract.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        count();
        // SAFETY: the caller keeps the contract.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const FORMAT: Format = Format { host_rate: 48_000.0, engine_rate: 48_000.0, host_buffer: 512, engine_buffer: 512 };

/// A plugin with a rack.
struct Plugin {
    rack: Rack,
    engine: Engine<Rack>,
    panel: Panel,
    wait: Wait,
    notes: Vec<(f64, Note)>,
    out: Vec<f32>,
}

impl Plugin {
    fn new(studio: &Studio, patch: &Patch) -> Self {
        let (mut engine, panel) = studio.join(&SynthInfo { name: "XMOD", version: "1" }, None);
        engine.prepare(FORMAT);
        panel.accept_notes();
        let wait = panel.wait(&FORMAT);
        let (notes, out) = (Vec::with_capacity(4096), Vec::with_capacity(1 << 20));
        Self { rack: Rack::new(48_000.0, patch), engine, panel, wait, notes, out }
    }

    fn port(&self, port: &str) -> Address {
        Address { instance: self.panel.id(), port: port.into() }
    }

    /// Renders a block without touching the heap.
    fn render(&mut self, song: f64, frames: usize, playing: bool, program: Option<&mut Box<Program>>) {
        let (mut left, mut right) = ([0.0; 512], [0.0; 512]);
        COUNT.with(|c| c.set(Some(0)));
        if let Some(program) = program {
            self.rack.load(program);
        }
        let song = song - f64::from(self.wait.frames());
        let clock = Clock { song, playing, tempo: 120.0 };
        let (rack, notes) = (&mut self.rack, &mut self.notes);
        rack.locate(playing.then_some(Place { frame: song as i64, beats: song / 24_000.0 }), 120.0, 4.0);
        self.engine.notes(clock, frames, |note| {
            notes.push((song + f64::from(note.frame()), note));
            rack.note(note);
        });
        self.engine.render(rack, clock, &[], [0.0; 4], [&mut left[..frames], &mut right[..frames]]);
        assert_eq!(COUNT.with(Cell::take), Some(0), "rendering touched the heap");
        self.out.extend(&left[..frames]);
    }
}

fn settle(plugins: &[Plugin]) {
    for _ in 0..4 {
        for plugin in plugins {
            plugin.panel.tick();
        }
    }
}

fn patch(slots: impl IntoIterator<Item = Slot>) -> Patch {
    let mut patch = Patch::default();
    for (place, slot) in patch.slots.iter_mut().zip(slots) {
        *place = Some(slot);
    }
    patch
}

#[test]
fn one_plugin_moves_and_plays_another() {
    let studio = Studio::loopback();
    let up = Slot::new(Kind::Lfo).with("k7", 0.0).with("k8", 1.0);
    let sender = patch([Slot::new(Kind::Steps).with("n2", 7.0), up]);
    let mut env = Slot::new(Kind::Env).with("k2", 0.0).with("k5", 1.0).with("k6", 0.0).with("k8", 0.0);
    (env.notes, env.monitor) = (NotesFrom::Keys, true);
    let mut still = Slot::new(Kind::Lfo).with("k7", 0.0);
    still.monitor = true;
    let receiver = patch([env, still]);
    let mut plugins = [Plugin::new(&studio, &sender), Plugin::new(&studio, &receiver)];
    settle(&plugins);
    let [a, b] = &plugins;
    b.panel.connect(a.port("slot1.notes"), b.port("xmod.notes"), 1.0).unwrap();
    b.panel.connect(a.port("slot2.a"), b.port("slot2.k8"), 0.25).unwrap();
    let mut song = 0.0;
    for _ in 0..400 {
        settle(&plugins);
        for plugin in &mut plugins {
            plugin.render(song, 256, true, None);
        }
        song += 256.0;
    }
    let receiver = &plugins[1];
    let late = f64::from(receiver.wait.frames());
    assert!(late > 0.0, "the one that is moved waits");
    let starts: Vec<_> = receiver.notes.iter().filter(|n| matches!(n.1, Note::On { .. }) && n.0 > 48_000.0).collect();
    assert!(starts.len() >= 8);
    for (frame, note) in starts {
        assert_eq!(frame % 6000.0, 0.0, "every note is on its step");
        let Note::On { key, .. } = note else { unreachable!() };
        assert_eq!(*key, if (frame / 6000.0) as i64 % 16 == 1 { 48 } else { 36 });
    }
    // Moved by half of the way from -1 to 1, and heard at a quarter.
    let low = receiver.out[50_000..].iter().copied().fold(f32::MAX, f32::min);
    let high = receiver.out[50_000..].iter().copied().fold(f32::MIN, f32::max);
    assert!((low - 0.125).abs() < 1e-3, "{low}");
    assert!((high - 0.375).abs() < 1e-3, "the envelope on top: {high}");
}

#[test]
fn rendering_does_not_touch_the_heap() {
    COUNT.with(|c| c.set(Some(0)));
    drop(std::hint::black_box(Box::new(1)));
    assert_eq!(COUNT.with(Cell::take), Some(2), "the counter works");

    let any = |seed: usize| {
        let mut patch = patch((0..16).map(|i| Slot::new(Kind::ALL[(i * (seed + 1) + seed) % 4])));
        for i in 1..16 {
            patch.route(&format!("slot{i}.c"), &format!("slot{}.clock", i + 1), 1.0).unwrap();
            patch.route(&format!("slot{}.a", 17 - i), &format!("slot{i}.k{}", i % 8 + 1), 0.5).unwrap();
            patch.slots[i].as_mut().unwrap().notes = NotesFrom::Slot(i as u8 - 1);
        }
        patch
    };
    let studio = Studio::loopback();
    let mut plugins = [0, 1].map(|seed| Plugin::new(&studio, &any(seed)));
    settle(&plugins);
    let [a, b] = &plugins;
    b.panel.connect(a.port("slot1.notes"), b.port("xmod.notes"), 1.0).unwrap();
    for (from, to) in [("slot2.a", "slot2.k8"), ("slot3.audio", "slot1.clock"), ("slot4.c", "slot5.reset")] {
        b.panel.connect(a.port(from), b.port(to), 0.5).unwrap();
        a.panel.connect(b.port(from), a.port(to), 0.5).unwrap();
    }
    let mut song = 0.0;
    for i in 0..400_usize {
        settle(&plugins);
        let frames = 1 + i * 37 % 512;
        for (k, plugin) in plugins.iter_mut().enumerate() {
            let mut program = (i % 9 == 0).then(|| Box::new(Program::new(&any((i + k) % 5))));
            plugin.render(song, frames, i % 50 < 40, program.as_mut());
            plugin.notes.clear();
        }
        song += frames as f64;
        if i % 23 == 0 {
            // A jump, back and forth.
            song = (i * 7919 % 1_000_000) as f64;
        }
    }
}
