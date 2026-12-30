//! Two plugins in one host: each has its own copy of the link.
#![allow(unsafe_code)]

#[path = "../../xmod/tests/common/mod.rs"]
mod common;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    path::PathBuf,
    time::Duration,
};

use common::*;
use zerosize_xmod::*;
use zerosize_xmod_link::Shared;

thread_local! {
    static COUNT: Cell<Option<u32>> = const { Cell::new(None) };
}

struct Counting;

// SAFETY: everything is passed on to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        COUNT.with(|c| c.set(c.get().map(|n| n + 1)));
        // SAFETY: the caller keeps the contract.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        COUNT.with(|c| c.set(c.get().map(|n| n + 1)));
        // SAFETY: the caller keeps the contract.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn folder() -> PathBuf {
    std::env::temp_dir().join("xmod test").join(RouteId::random().to_string())
}

fn wait(slots: &[Slot], until: impl Fn() -> bool) {
    for _ in 0..500 {
        settle(slots);
        if until() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("this takes too long");
}

#[test]
fn audio_arrives_exactly_and_without_allocations() {
    let folder = folder();
    let studios = [(); 2].map(|()| Studio::manual(Shared::open(&folder, 1).unwrap()));
    let mut slots = studios.map(|s| Slot::new(&s, FORMAT));
    wait(&slots, || slots.iter().all(|s| s.panel.instances().len() == 2));
    // An edit by post, a lane each way.
    slots[0].panel.connect(slots[0].port("audio"), slots[1].port("audio_in"), 1.0).unwrap();
    slots[0].panel.connect(slots[1].port("audio"), slots[0].port("audio_in"), 1.0).unwrap();
    wait(&slots, || slots.iter().all(|s| s.panel.status().len() == 2));
    settle(&slots);
    let (mut left, mut right) = (vec![0.0; 512], vec![0.0; 512]);
    for block in 0..600 {
        for slot in &mut slots {
            COUNT.with(|c| c.set(Some(0)));
            let clock = Clock { song: f64::from(block) * 512.0, playing: true, tempo: 120.0 };
            slot.engine.render(&mut slot.synth, clock, &[], [0.0; 4], [&mut left, &mut right]);
            assert_eq!(COUNT.with(Cell::take), Some(0));
            for (i, y) in left.iter().enumerate().filter(|_| block > 30) {
                assert_eq!(*y, noise(block as u64 * 512 + i as u64 - 512));
            }
        }
    }
    let [a, b] = &slots;
    settle(&slots);
    assert_eq!(a.panel.status().len(), 2);
    assert!(b.panel.status().iter().all(|s| s.state == RouteState::Live && s.delay == 512));
}

#[test]
fn other_versions_are_seen_but_not_touched() {
    let folder = folder();
    let [old, new] = [1, 2].map(|layout| Slot::new(&Studio::manual(Shared::open(&folder, layout).unwrap()), FORMAT));
    old.panel.rename(old.panel.id(), "Bass");
    let slots = [old, new];
    wait(&slots, || slots.iter().all(|s| s.panel.outdated().len() == 1));
    let [old, new] = &slots;
    wait(&slots, || new.panel.outdated()[0].name == "Bass");
    let seen = &new.panel.outdated()[0];
    assert_eq!((seen.synth.as_str(), seen.version.as_str(), seen.is_older), ("PROBE", "1", true));
    assert!(!old.panel.outdated()[0].is_older);
    assert_eq!((old.panel.instances().len(), new.panel.instances().len()), (1, 1));
    // Nobody is outdated once the other is closed.
    let [old, new] = slots;
    drop(old);
    wait(&[], || {
        new.panel.tick();
        new.panel.outdated().is_empty()
    });
}

#[test]
fn a_folder_that_does_not_work_only_costs_the_connection() {
    let file = folder();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "not a folder").unwrap();
    let mut slot = Slot::new(&zerosize_xmod_link::studio_in(&file), FORMAT);
    let problem = slot.panel.problem().unwrap().to_owned();
    assert!(problem.contains(file.to_str().unwrap()), "{problem}");
    slot.render(512, Clock { song: 0.0, playing: true, tempo: 120.0 });
    assert_eq!(slot.out.len(), 512);
}

#[test]
fn closing_leaves_nothing_behind() {
    let folder = folder();
    let studio = Studio::manual(Shared::open(&folder, 1).unwrap());
    let mut slots = [Slot::new(&studio, FORMAT), Slot::new(&studio, FORMAT)];
    slots[0].panel.connect(slots[0].port("audio"), slots[1].port("audio_in"), 1.0).unwrap();
    play(&mut slots, &mut 0.0, 10);
    drop((slots, studio));
    drop(Shared::open(&folder, 1).unwrap());
    let mut left = Vec::new();
    let mut folders = vec![folder];
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).unwrap().flatten() {
            if file.path().is_dir() { folders.push(file.path()) } else { left.push(file.file_name()) }
        }
    }
    // What stays is of a fixed number: a lock and iceoryx2's own file, and until the next synth looks, a lock for each id.
    let stays = |f: &std::ffi::OsString| [".lock", ".global_mgmt"].iter().any(|end| f.to_str().unwrap().ends_with(end));
    assert!(left.iter().all(stays), "{left:?}");
}

#[test]
fn the_longest_path_works_and_others_are_refused_with_a_reason() {
    let base = folder();
    let long = base.join("x".repeat(129 - base.to_str().unwrap().len()));
    assert_eq!(long.to_str().unwrap().len(), 130);
    let studios = [(); 2].map(|()| Studio::manual(Shared::open(&long, 1).unwrap()));
    let slots = studios.map(|s| Slot::new(&s, FORMAT));
    slots[0].panel.connect(slots[0].port("audio"), slots[0].port("audio_in"), 1.0).unwrap();
    wait(&slots, || slots[1].panel.routes().len() == 1);

    for bad in [base.join("José"), base.join("x".repeat(200))] {
        let problem = Shared::open(&bad, 1).unwrap_err().to_string();
        assert!(problem.contains("letters other than A to Z"), "{problem}");
        assert!(!bad.exists());
    }
}
