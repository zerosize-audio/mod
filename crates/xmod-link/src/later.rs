//! What a later version may do without a new [`LAYOUT`](crate::LAYOUT), and how one with a new `LAYOUT` looks from here.
//!
//! The synths that are installed cannot be changed any more. If a test here fails, a way to go on is lost.

#[path = "../../xmod/tests/common/mod.rs"]
#[allow(clippy::duplicate_mod)]
mod common;

use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use common::{FORMAT, Slot, settle};
use iceoryx2::prelude::ZeroCopySend;
use zerosize_xmod::{
    InstanceId, Rate, RouteId, Studio,
    link::{Chunk, Head, LaneReader, LaneWriter, Link},
};

use crate::{
    LAYOUT, Shared,
    memory::{Board, Lane, MAX_NODES, MAX_READERS, OpenBoard, OpenLane},
    register::{Entry, Place},
};

fn folder() -> PathBuf {
    std::env::temp_dir().join("xmod test").join(RouteId::random().to_string())
}

fn open(folder: &std::path::Path) -> Shared {
    Shared::open(folder, LAYOUT).unwrap()
}

/// On Windows, a copy of iceoryx2 maps at most 1024 files. The two large tests share one, so they take turns.
static LARGE: Mutex<()> = Mutex::new(());

#[track_caller]
fn wait(mut until: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if until() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("this takes too long");
}

/// A synth that is built by hand.
struct Other {
    link: Shared,
    place: Place,
    board: Board,
}

const OTHER: InstanceId = InstanceId(1);

impl Other {
    fn new(folder: &std::path::Path) -> Self {
        let link = open(folder);
        let entry = Entry { id: OTHER, session: 9, layout: LAYOUT };
        let place = link.register.enter(entry).unwrap().unwrap();
        let board = Board::create(&link.node, OTHER, 9).unwrap();
        Self { link, place, board }
    }

    fn announce(&self, layout: u32) {
        let entry = Entry { layout, ..self.place.entry.clone() };
        self.link.register.announce(&entry, "Bass", "TOY", "2").unwrap();
    }
}

/// The text of a card that everybody understands.
fn card(name: &str) -> String {
    format!(r#"{{"id":"{OTHER}","name":"{name}","synth":"TOY","version":"2"}}"#)
}

#[derive(Debug, Clone, Copy, ZeroCopySend)]
#[repr(C)]
struct New([u64; 9]);

#[test]
fn boards_and_lanes_may_get_new_entries_and_higher_limits() {
    let folder = folder();
    let [new, old] = [open(&folder), open(&folder)];
    let mut board = Board::create_with(&new.node, OTHER, 9, |creator| {
        let creator = creator.max_readers(2 * MAX_READERS).max_nodes(2 * MAX_NODES);
        (1000..1300).fold(creator, |c, key| c.add::<New>(key, New([7; 9])))
    })
    .unwrap();
    board.write_card(b"hello");
    let seen = OpenBoard::open(&old.node, OTHER, 9).unwrap();
    assert_eq!(seen.card(&seen.head()).as_deref(), Some(&b"hello"[..]));

    let mut lane = Lane::create_with(&new.node, OTHER, 5, |c| c.add::<New>(1000, New([7; 9]))).unwrap();
    let chunk = Chunk { position: 128, len: 128, samples: [0.5; 128] };
    let head = Head { start: 0, end: 256, stream: 128.0, song: 0.0, playing: true, rate: 48_000.0, trail: 0 };
    lane.chunk(&chunk);
    lane.head(&head);
    let mut seen = OpenLane::open(&old.node, OTHER, 5).unwrap();
    let mut read = Chunk::EMPTY;
    assert!(seen.chunk(1, &mut read));
    assert_eq!((read, seen.head()), (chunk, Some(head)));
}

/// So that synths with a new layout can still serve old ones, by being there in both.
#[test]
fn a_synth_with_two_layouts_is_reached_and_not_called_outdated() {
    let folder = folder();
    let mut other = Other::new(&folder);
    other.board.write_card(card("Bass").as_bytes());
    let slot = Slot::new(&Studio::manual(open(&folder)), FORMAT);
    let look = || {
        slot.panel.tick();
        (slot.panel.instances().len(), slot.panel.outdated())
    };
    // One newer layout, then several: it is one synth, and it is newer.
    other.announce(LAYOUT + 2);
    wait(|| look().1.len() == 1);
    other.announce(LAYOUT + 1);
    std::thread::sleep(Duration::from_millis(150));
    let (synths, outdated) = look();
    assert_eq!((synths, outdated.len(), outdated[0].is_older), (1, 1, false));
    other.announce(LAYOUT);
    wait(|| look() == (2, Vec::new()));
}

/// Whatever goes wrong with a neighbour, the page has to say something.
#[test]
fn a_synth_that_nobody_understands_is_shown() {
    let folder = folder();
    let mut other = Other::new(&folder);
    other.board.write_card(br#"{"identity":[1,2,3]}"#);
    other.announce(LAYOUT);
    let slot = Slot::new(&Studio::manual(open(&folder)), FORMAT);
    let look = || {
        slot.panel.tick();
        (slot.panel.instances().len(), slot.panel.outdated().iter().map(|o| o.name.clone()).collect::<Vec<_>>())
    };
    wait(|| look() == (1, vec!["Bass".to_owned()]));
    // It makes sense after all.
    other.board.write_card(card("Pad").as_bytes());
    wait(|| look() == (2, Vec::new()));
    // A card that makes no sense does not replace one that did.
    other.board.write_card(b"?");
    look();
    assert_eq!(look(), (2, Vec::new()));

    // Another one has no memory where it should be.
    let lost = Entry { id: InstanceId(2), session: 3, layout: LAYOUT };
    let _place = other.link.register.enter(lost.clone()).unwrap().unwrap();
    other.link.register.announce(&lost, "Lost", "TOY", "2").unwrap();
    wait(|| look() == (2, vec!["Lost".to_owned()]));
}

/// A project with 256 routes, all changed at once.
#[test]
fn no_edit_gets_lost_when_there_are_many() {
    let folder = folder();
    let slots = [(); 2].map(|()| Slot::new(&Studio::manual(open(&folder)), FORMAT));
    wait(|| {
        settle(&slots);
        slots.iter().all(|s| s.panel.instances().len() == 2)
    });
    let [a, b] = &slots;
    for _ in 0..zerosize_xmod::MAX_ROUTES {
        a.panel.connect(a.port("control"), b.port("control_in"), 0.001).unwrap();
    }
    wait(|| {
        settle(&slots);
        a.panel.routes().len() == zerosize_xmod::MAX_ROUTES
    });
    a.panel.routes().iter().for_each(|r| a.panel.remove(r.id));
    wait(|| {
        settle(&slots);
        b.panel.routes().is_empty()
    });
}

/// Beyond the limits, a synth is refused. Those who are connected notice nothing, and a place that gets free is used.
#[test]
fn the_limits_of_a_board_hold() {
    let _large = LARGE.lock().unwrap_or_else(PoisonError::into_inner);
    let folder = folder();
    let owner = open(&folder);
    let mut board = Board::create(&owner.node, OTHER, 9).unwrap();
    board.write_card(b"hello");
    let is_read = |b: &OpenBoard| b.card(&b.head()).as_deref() == Some(&b"hello"[..]);

    let mut readers: Vec<_> = (0..MAX_READERS).map(|_| OpenBoard::open(&owner.node, OTHER, 9).unwrap()).collect();
    assert!(OpenBoard::open(&owner.node, OTHER, 9).is_err());
    readers.pop();
    readers.push(OpenBoard::open(&owner.node, OTHER, 9).unwrap());
    assert!(readers.iter().all(is_read));
    drop(readers);

    // The owner is one of them.
    let nodes: Vec<_> = (1..MAX_NODES).map(|_| open(&folder)).collect();
    let mut readers: Vec<_> = nodes.iter().map(|n| OpenBoard::open(&n.node, OTHER, 9).unwrap()).collect();
    let late = open(&folder);
    assert!(OpenBoard::open(&late.node, OTHER, 9).is_err());
    readers.pop();
    assert!(is_read(&OpenBoard::open(&late.node, OTHER, 9).unwrap()));
    assert!(readers.iter().all(is_read));
}

#[test]
fn a_card_of_the_full_size_arrives_and_a_longer_one_is_refused() {
    let folder = folder();
    let [owner, other] = [open(&folder), open(&folder)];
    let mut board = Board::create(&owner.node, OTHER, 9).unwrap();
    let text: Vec<u8> = (0..zerosize_xmod::link::CARD).map(|i| (i % 251) as u8).collect();
    assert!(board.write_card(&text));
    let seen = OpenBoard::open(&other.node, OTHER, 9).unwrap();
    assert!(!board.write_card(&vec![0; zerosize_xmod::link::CARD + 1]));
    assert_eq!(seen.card(&seen.head()), Some(text));
}

/// Hundreds of synths must not use up the files that the host may open.
#[test]
fn a_large_song_keeps_few_files_open() {
    // Real plugins have a copy of iceoryx2 each, and with it a limit each.
    const EACH: usize = if cfg!(windows) { 5 } else { 12 };
    const ALL: usize = 4 * EACH;
    let _large = LARGE.lock().unwrap_or_else(PoisonError::into_inner);
    let folder = folder();
    let links: Vec<_> = (0..4).map(|_| std::sync::Arc::new(open(&folder))).collect();
    let studios: Vec<_> = links.iter().map(|link| Studio::shared(link.clone())).collect();
    let slots: Vec<_> = studios.iter().flat_map(|s| (0..EACH).map(move |_| Slot::new(s, FORMAT))).collect();
    wait(|| slots.iter().all(|s| s.panel.instances().len() == ALL));
    for (a, b) in slots.iter().zip(slots.iter().cycle().skip(EACH + 1)) {
        a.panel.connect(a.port("audio"), b.port("audio_in"), 1.0).unwrap();
    }
    wait(|| slots[0].panel.routes().len() == ALL && links.iter().all(|l| l.status().len() == ALL));
    let names: Vec<_> = slots[0].panel.instances().iter().map(|c| c.name.clone()).collect();
    assert_eq!(names.iter().collect::<std::collections::HashSet<_>>().len(), ALL, "{names:?}");
    #[cfg(target_os = "linux")]
    {
        let folder = std::fs::canonicalize(&folder).unwrap();
        let open = || {
            let files = std::fs::read_dir("/proc/self/fd").unwrap().flatten();
            files.filter(|f| std::fs::read_link(f.path()).is_ok_and(|p| p.starts_with(&folder))).count()
        };
        // A lock for each synth, and a few files for each library. The synths' threads open others for moments.
        wait(|| open() <= ALL + 4 * 4);
    }
    // Not even one of the synths is called outdated.
    assert!(links.iter().all(|l| l.outdated().is_empty()));
}

/// The memory of a lane that is read stays, even if its synth is gone.
#[test]
fn a_reader_outlives_the_writer() {
    let folder = folder();
    let [writer, reader] = [open(&folder), open(&folder)];
    let mut lane = Lane::create(&writer.node, OTHER, 5, Rate::Audio).unwrap();
    let chunk = Chunk { position: 0, len: 128, samples: [0.25; 128] };
    lane.chunk(&chunk);
    let mut seen = OpenLane::open(&reader.node, OTHER, 5).unwrap();
    drop((lane, writer));
    let mut read = Chunk::EMPTY;
    assert!(seen.chunk(0, &mut read) && read == chunk);
    drop(seen);
    assert!(OpenLane::open(&reader.node, OTHER, 5).is_err());
}
