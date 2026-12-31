//! What is in shared memory: a lane for each source that somebody listens to, and a board for each instance.
//!
//! Everything read here was written by another process, so nothing in it is trusted.
//!
//! iceoryx2 connects two synths only if their types have the same names. Those are written down here, because the ones
//! that Rust makes up depend on the module, and may change with the compiler.

use std::{fmt::Debug, fs, io, path::Path};

use iceoryx2::{
    node::Node,
    port::{
        reader::{EntryHandle, Reader},
        writer::{EntryHandleMut, Writer},
    },
    prelude::*,
    service::port_factory::blackboard::PortFactory,
};
use zerosize_xmod::{
    InstanceId, Rate, RouteId,
    link::{CHUNK, CHUNKS, Chunk, Head, LaneReader, LaneWriter, LinkError},
};

use crate::files::Files;

/// Readers of one board or lane. A synth opens one for each of its routes.
pub(crate) const MAX_READERS: usize = 256;
/// Processes, or plugins with their own copy of this library, that use one board or lane.
pub(crate) const MAX_NODES: usize = 128;

/// A plain copy of [`Chunk`].
#[derive(Debug, Clone, Copy, ZeroCopySend)]
#[type_name("zerosize_xmod_link::memory::RawChunk")]
#[repr(C)]
pub(crate) struct RawChunk {
    pub(crate) position: i64,
    pub(crate) len: u32,
    pub(crate) _pad: u32,
    pub(crate) samples: [f32; CHUNK],
}

/// A plain copy of [`Head`].
#[derive(Debug, Clone, Copy, ZeroCopySend)]
#[type_name("zerosize_xmod_link::memory::RawHead")]
#[repr(C)]
pub(crate) struct RawHead {
    pub(crate) start: i64,
    pub(crate) end: i64,
    pub(crate) stream: f64,
    pub(crate) song: f64,
    pub(crate) rate: f64,
    pub(crate) trail: u32,
    /// 0 before the first block, 1 while the song stands, 2 while it plays.
    pub(crate) state: u32,
}

/// Bytes in a page of text.
pub(crate) const PAGE: usize = 4096;
/// Pages for a card.
pub(crate) const PAGES: u32 = 128;
/// Edits that wait to be read.
pub(crate) const POSTS: u32 = 128;
/// Bytes in an edit.
pub(crate) const POST: usize = 1024;
/// Routes whose state is shown.
pub(crate) const STATES: usize = 256;

#[derive(Debug, Clone, Copy, ZeroCopySend)]
#[type_name("zerosize_xmod_link::memory::Page")]
#[repr(C)]
pub(crate) struct Page(pub(crate) [u8; PAGE]);

/// Says what the rest of the board holds.
#[derive(Debug, Clone, Copy, ZeroCopySend)]
#[type_name("zerosize_xmod_link::memory::BoardHead")]
#[repr(C)]
pub(crate) struct BoardHead {
    /// Grows with every card.
    pub(crate) revision: u64,
    /// Of the card's text.
    pub(crate) hash: u64,
    pub(crate) len: u32,
    pub(crate) states: u32,
    /// Edits posted so far.
    pub(crate) posted: u64,
}

/// An edit for somebody else.
#[derive(Debug, Clone, Copy, ZeroCopySend)]
#[type_name("zerosize_xmod_link::memory::Post")]
#[repr(C)]
pub(crate) struct Post {
    pub(crate) number: u64,
    /// The receiver, and which of its lives: an edit must not reach the same synth after a restart.
    pub(crate) to: [u64; 2],
    pub(crate) session: u64,
    pub(crate) len: u64,
    pub(crate) text: [u8; POST],
}

/// How one route is doing.
#[derive(Debug, Clone, Copy, Default, ZeroCopySend)]
#[type_name("zerosize_xmod_link::memory::RawState")]
#[repr(C)]
pub(crate) struct RawState {
    pub(crate) route: u64,
    pub(crate) source: [u64; 2],
    /// From [`short`]. Not a position in the card: a reader may have skipped some destinations.
    pub(crate) dest: u32,
    pub(crate) state: u32,
    pub(crate) delay: u32,
    pub(crate) level: f32,
}

#[derive(Debug, Clone, Copy, ZeroCopySend)]
#[type_name("zerosize_xmod_link::memory::States")]
#[repr(C)]
pub(crate) struct States(pub(crate) [RawState; STATES]);

pub(crate) const fn split(id: InstanceId) -> [u64; 2] {
    [id.0 as u64, (id.0 >> 64) as u64]
}

pub(crate) const fn join([low, high]: [u64; 2]) -> InstanceId {
    InstanceId(low as u128 | (high as u128) << 64)
}

/// FNV-1a. Finds a card that was read while it changed.
pub(crate) fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01B3))
}

/// Stands for the id of a port.
pub(crate) fn short(port: &str) -> u32 {
    hash(port.as_bytes()) as u32
}

fn error(e: impl Debug) -> LinkError {
    format!("{e:?}").into()
}

type Entry<T> = EntryHandle<Files, u32, T>;
type EntryMut<T> = EntryHandleMut<Files, u32, T>;
type Service = PortFactory<Files, u32>;
type Creator = iceoryx2::service::builder::blackboard::Creator<u32, Files>;

pub(crate) fn name(kind: &str, id: InstanceId, serial: u64) -> Result<ServiceName, LinkError> {
    ServiceName::new(&format!("{kind}/{id}/{serial:016x}")).map_err(error)
}

/// More than a board takes, with all that belongs to it.
const BOARD_SPACE: usize = 2 << 20;
/// More than a lane takes.
const LANE_SPACE: usize = 512 << 10;
/// More than a new reader takes in the files of others.
const READER_SPACE: usize = 64 << 10;

/// Fails if the disk is full. Without this, the first write to memory that has no place on the disk would end the host.
fn reserve(node: &Node<Files>, bytes: usize) -> Result<(), LinkError> {
    let folder = Path::new(std::str::from_utf8(node.config().global.root_path().as_bytes())?);
    let file = folder.join(format!("space_{}", RouteId::random()));
    let written = fs::write(&file, vec![0x5A; bytes]);
    let removed = fs::remove_file(&file);
    written.and(removed).map_err(|e: io::Error| format!("no space for shared memory: {e}").into())
}

/// Memory keeps two copies of each value. Writes both now, so that no later write needs new space on the disk.
fn settle<T: Copy + ZeroCopySend>(entry: EntryMut<T>, value: T) -> EntryMut<T> {
    for _ in 0..2 {
        entry.update_with_copy(value);
    }
    entry
}

fn open(node: &Node<Files>, name: &ServiceName) -> Result<(Service, Reader<Files, u32>), LinkError> {
    reserve(node, READER_SPACE)?;
    let service = node.service_builder(name).blackboard_opener::<u32>().open().map_err(error)?;
    let reader = service.reader_builder().create().map_err(error)?;
    Ok((service, reader))
}

fn entry<T: Copy + ZeroCopySend>(reader: &Reader<Files, u32>, key: u32) -> Result<Entry<T>, LinkError> {
    reader.entry::<T>(&key).map_err(error)
}

fn entry_mut<T: Copy + ZeroCopySend>(writer: &Writer<Files, u32>, key: u32) -> Result<EntryMut<T>, LinkError> {
    writer.entry::<T>(&key).map_err(error)
}

pub(crate) const HEAD: u32 = u32::MAX;
pub(crate) const STATE: u32 = u32::MAX - 1;

/// Writes a lane. The fields before `service` go first when it is dropped.
pub(crate) struct Lane {
    ring: Vec<EntryMut<RawChunk>>,
    head: EntryMut<RawHead>,
    _writer: Writer<Files, u32>,
    _service: Service,
}

impl Lane {
    pub(crate) fn create(node: &Node<Files>, id: InstanceId, serial: u64, _rate: Rate) -> Result<Self, LinkError> {
        Self::create_with(node, id, serial, |creator| creator)
    }

    /// With what a later version may `add`.
    pub(crate) fn create_with(
        node: &Node<Files>,
        id: InstanceId,
        serial: u64,
        add: impl FnOnce(Creator) -> Creator,
    ) -> Result<Self, LinkError> {
        let empty = RawChunk { position: i64::MIN, len: 0, _pad: 0, samples: [0.0; CHUNK] };
        let head = RawHead { start: 0, end: 0, stream: 0.0, song: 0.0, rate: 0.0, trail: 0, state: 0 };
        let name = name("lane", id, serial)?;
        reserve(node, LANE_SPACE)?;
        let mut creator = node.service_builder(&name).blackboard_creator::<u32>();
        creator = creator.max_readers(MAX_READERS).max_nodes(MAX_NODES).add::<RawHead>(HEAD, head);
        for slot in 0..CHUNKS as u32 {
            creator = creator.add::<RawChunk>(slot, empty);
        }
        let service = add(creator).create().map_err(error)?;
        let writer = service.writer_builder().create().map_err(error)?;
        let ring = (0..CHUNKS as u32).map(|slot| Ok(settle(entry_mut(&writer, slot)?, empty)));
        let ring = ring.collect::<Result<_, LinkError>>()?;
        Ok(Self { ring, head: settle(entry_mut(&writer, HEAD)?, head), _writer: writer, _service: service })
    }
}

impl LaneWriter for Lane {
    fn chunk(&mut self, chunk: &Chunk) {
        let slot = (chunk.position / CHUNK as i64).rem_euclid(CHUNKS as i64) as usize;
        let Chunk { position, len, samples } = *chunk;
        self.ring[slot].update_with_copy(RawChunk { position, len, _pad: 0, samples });
    }

    fn head(&mut self, head: &Head) {
        let Head { start, end, stream, song, playing, rate, trail } = *head;
        let state = 1 + u32::from(playing);
        self.head.update_with_copy(RawHead { start, end, stream, song, rate, trail, state });
    }
}

/// Reads a lane.
pub(crate) struct OpenLane {
    ring: Vec<Entry<RawChunk>>,
    head: Entry<RawHead>,
    _reader: Reader<Files, u32>,
    _service: Service,
}

impl OpenLane {
    pub(crate) fn open(node: &Node<Files>, id: InstanceId, serial: u64) -> Result<Self, LinkError> {
        let (service, reader) = open(node, &name("lane", id, serial)?)?;
        let ring = (0..CHUNKS as u32).map(|slot| entry(&reader, slot)).collect::<Result<_, _>>()?;
        Ok(Self { ring, head: entry(&reader, HEAD)?, _reader: reader, _service: service })
    }
}

impl LaneReader for OpenLane {
    fn chunk(&mut self, n: i64, out: &mut Chunk) -> bool {
        let raw = self.ring[n.rem_euclid(CHUNKS as i64) as usize].get();
        out.position = raw.position;
        out.len = raw.len.min(CHUNK as u32);
        out.samples = raw.samples;
        true
    }

    fn head(&mut self) -> Option<Head> {
        let RawHead { start, end, stream, song, rate, trail, state } = *self.head.get();
        (state > 0).then_some(Head { start, end, stream, song, playing: state == 2, rate, trail })
    }
}

/// An instance's own board.
pub(crate) struct Board {
    pub(crate) head: BoardHead,
    head_entry: EntryMut<BoardHead>,
    states: EntryMut<States>,
    pages: Vec<EntryMut<Page>>,
    posts: Vec<EntryMut<Post>>,
    _writer: Writer<Files, u32>,
    _service: Service,
}

impl Board {
    pub(crate) fn create(node: &Node<Files>, id: InstanceId, session: u64) -> Result<Self, LinkError> {
        Self::create_with(node, id, session, |creator| creator)
    }

    /// With what a later version may `add`.
    pub(crate) fn create_with(
        node: &Node<Files>,
        id: InstanceId,
        session: u64,
        add: impl FnOnce(Creator) -> Creator,
    ) -> Result<Self, LinkError> {
        let head = BoardHead { revision: 0, hash: 0, len: 0, states: 0, posted: 0 };
        let post = Post { number: 0, to: [0; 2], session: 0, len: 0, text: [0; POST] };
        let name = name("board", id, session)?;
        reserve(node, BOARD_SPACE)?;
        let mut creator = node.service_builder(&name).blackboard_creator::<u32>();
        creator = creator.max_readers(MAX_READERS).max_nodes(MAX_NODES).add::<BoardHead>(HEAD, head);
        creator = creator.add::<States>(STATE, States([RawState::default(); STATES]));
        for key in 0..PAGES {
            creator = creator.add::<Page>(key, Page([0; PAGE]));
        }
        for key in PAGES..PAGES + POSTS {
            creator = creator.add::<Post>(key, post);
        }
        let service = add(creator).create().map_err(error)?;
        let writer = service.writer_builder().create().map_err(error)?;
        Ok(Self {
            head,
            head_entry: settle(entry_mut(&writer, HEAD)?, head),
            states: settle(entry_mut(&writer, STATE)?, States([RawState::default(); STATES])),
            pages: (0..PAGES)
                .map(|key| Ok(settle(entry_mut(&writer, key)?, Page([0; PAGE]))))
                .collect::<Result<_, LinkError>>()?,
            posts: (PAGES..PAGES + POSTS)
                .map(|key| Ok(settle(entry_mut(&writer, key)?, post)))
                .collect::<Result<_, LinkError>>()?,
            _writer: writer,
            _service: service,
        })
    }

    /// `false` if the text is too long.
    pub(crate) fn write_card(&mut self, text: &[u8]) -> bool {
        if text.len() > PAGE * PAGES as usize {
            return false;
        }
        for (part, page) in text.chunks(PAGE).zip(&self.pages) {
            let mut bytes = [0; PAGE];
            bytes[..part.len()].copy_from_slice(part);
            page.update_with_copy(Page(bytes));
        }
        self.head.revision += 1;
        (self.head.hash, self.head.len) = (hash(text), text.len() as u32);
        self.head_entry.update_with_copy(self.head);
        true
    }

    /// `false` if the text is too long.
    pub(crate) fn write_post(&mut self, to: InstanceId, session: u64, text: &[u8]) -> bool {
        if text.len() > POST {
            return false;
        }
        let mut bytes = [0; POST];
        bytes[..text.len()].copy_from_slice(text);
        self.head.posted += 1;
        let number = self.head.posted;
        let post = Post { number, to: split(to), session, len: text.len() as u64, text: bytes };
        self.posts[(number % u64::from(POSTS)) as usize].update_with_copy(post);
        self.head_entry.update_with_copy(self.head);
        true
    }

    pub(crate) fn write_states(&mut self, states: &[RawState]) {
        let mut all = States([RawState::default(); STATES]);
        let count = states.len().min(STATES);
        all.0[..count].copy_from_slice(&states[..count]);
        self.states.update_with_copy(all);
        self.head.states = count as u32;
        self.head_entry.update_with_copy(self.head);
    }
}

/// Somebody else's board.
pub(crate) struct OpenBoard {
    head: Entry<BoardHead>,
    states: Entry<States>,
    pages: Vec<Entry<Page>>,
    posts: Vec<Entry<Post>>,
    _reader: Reader<Files, u32>,
    _service: Service,
}

impl OpenBoard {
    pub(crate) fn open(node: &Node<Files>, id: InstanceId, session: u64) -> Result<Self, LinkError> {
        let (service, reader) = open(node, &name("board", id, session)?)?;
        Ok(Self {
            head: entry(&reader, HEAD)?,
            states: entry(&reader, STATE)?,
            pages: (0..PAGES).map(|key| entry(&reader, key)).collect::<Result<_, _>>()?,
            posts: (PAGES..PAGES + POSTS).map(|key| entry(&reader, key)).collect::<Result<_, _>>()?,
            _reader: reader,
            _service: service,
        })
    }

    pub(crate) fn head(&self) -> BoardHead {
        *self.head.get()
    }

    /// The card's text. `None` if it is being changed right now, or makes no sense.
    pub(crate) fn card(&self, head: &BoardHead) -> Option<Vec<u8>> {
        let len = head.len as usize;
        if len == 0 || len > PAGE * PAGES as usize {
            return None;
        }
        let mut text = Vec::with_capacity(len.next_multiple_of(PAGE));
        for page in &self.pages[..len.div_ceil(PAGE)] {
            text.extend_from_slice(&page.get().0);
        }
        text.truncate(len);
        (hash(&text) == head.hash).then_some(text)
    }

    /// The texts of all edits after `seen` that are meant for this life of `to`.
    pub(crate) fn posts(&self, head: &BoardHead, seen: u64, to: InstanceId, session: u64) -> Vec<Vec<u8>> {
        let oldest = head.posted.saturating_sub(u64::from(POSTS) - 1).max(seen.saturating_add(1));
        let read = |number: u64| {
            let post = self.posts[(number % u64::from(POSTS)) as usize].get();
            let mine = post.number == number && post.to == split(to) && post.session == session;
            mine.then(|| post.text[..(post.len as usize).min(POST)].to_vec())
        };
        (oldest..=head.posted).filter_map(read).collect()
    }

    pub(crate) fn states(&self, head: &BoardHead) -> Vec<RawState> {
        self.states.get().0[..(head.states as usize).min(STATES)].to_vec()
    }
}
