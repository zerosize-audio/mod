//! Rendering never allocates and never frees, not even while routes change.
#![allow(unsafe_code)]

mod common;
#[path = "common/player.rs"]
mod player;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use common::*;
use zerosize_xmod::*;

thread_local! {
    static COUNT: Cell<Option<u32>> = const { Cell::new(None) };
}

fn count() {
    COUNT.with(|c| c.set(c.get().map(|n| n + 1)));
}

struct Counting;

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

#[test]
fn rendering_does_not_touch_the_heap() {
    COUNT.with(|c| c.set(Some(0)));
    drop(std::hint::black_box(Box::new(1)));
    assert_eq!(COUNT.with(Cell::take), Some(2), "the counter works");

    let studio = Studio::loopback();
    let formats = [48_000.0, 44_100.0, 96_000.0].map(|engine_rate| Format { engine_rate, ..FORMAT });
    let mut slots = formats.map(|f| Slot::new(&studio, f));
    let mut random = Random(5);
    let (mut left, mut right) = (vec![0.0; 1500], vec![0.0; 1500]);
    let notes =
        [Note::On { frame: 3, key: 60, channel: 0, velocity: 1.0 }, Note::Off { frame: 9, key: 60, channel: 0 }];
    let (mut song, mut live) = (0.0, 0);
    for _ in 0..500 {
        let [a, b] = [0; 2].map(|_| random.below(3) as usize);
        match random.below(12) {
            0 | 1 => {
                let from = ["audio", "control", "xmod.audio", "xmod.level"][random.below(4) as usize];
                let to = ["audio_in", "control_in", "pitch"][random.below(3) as usize];
                slots[a].panel.connect(slots[a].port(from), slots[b].port(to), 0.1).unwrap();
            }
            2 => drop(slots[a].panel.connect(slots[a].port("control"), slots[b].port("pitch"), 1.0)),
            3 | 4 => {
                let routes = slots[a].panel.routes();
                if let Some(route) = routes.get(random.below(8) as usize) {
                    slots[a].panel.remove(route.id);
                }
            }
            _ => {}
        }
        for slot in &mut slots {
            if random.below(3) > 0 {
                slot.panel.tick();
            }
            let n = 1 + random.below(1500) as usize;
            let out = [&mut left[..n], &mut right[..n]];
            COUNT.with(|c| c.set(Some(0)));
            slot.engine.render(&mut slot.synth, Clock { song, playing: true, tempo: 120.0 }, &notes, [0.5; 4], out);
            assert_eq!(COUNT.with(Cell::take), Some(0));
            live += usize::from(slot.synth.pitch.is_some());
        }
        song += 750.0;
    }
    assert!(live > 300, "routes were active: {live}");
}

#[test]
fn notes_do_not_touch_the_heap_either() {
    let studio = Studio::loopback();
    // Up to four a frame: more than there is room for.
    let busy = |f: u64| (f % 700 < 400).then(|| [player::on((f % 128) as u8, 0.5), player::off((f % 99) as u8)]);
    let mut slots = [0; 3].map(|_| player::Slot::new(&studio, FORMAT, busy).waiting());
    let mut random = Random(7);
    let (mut left, mut right) = (vec![0.0; 512], vec![0.0; 512]);
    let (mut song, mut played) = (0.0, 0);
    for _ in 0..600 {
        let [a, b] = [0; 2].map(|_| random.below(3) as usize);
        match random.below(8) {
            0 | 1 => drop(slots[a].panel.connect(slots[a].port("seq1"), slots[b].port("xmod.notes"), 1.0)),
            2 => {
                if let Some(route) = slots[a].panel.routes().get(random.below(4) as usize) {
                    slots[a].panel.remove(route.id);
                }
            }
            _ => {}
        }
        let n = 1 + random.below(512) as usize;
        for slot in &mut slots {
            if random.below(3) > 0 {
                slot.panel.tick();
            }
            let clock = Clock { song, playing: true, tempo: 120.0 };
            COUNT.with(|c| c.set(Some(0)));
            slot.engine.notes(clock, n, |_| played += 1);
            slot.engine.render(&mut slot.synth, clock, &[], [0.0; 4], [&mut left[..n], &mut right[..n]]);
            assert_eq!(COUNT.with(Cell::take), Some(0));
        }
        song += n as f64;
    }
    assert!(played > 10_000, "routes were active: {played}");
}
