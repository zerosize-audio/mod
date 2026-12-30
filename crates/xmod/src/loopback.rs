//! A link between instances of one process. For tests, and for hosts of our own.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicU64, Ordering::Relaxed, Ordering::Release, fence},
    },
};

use crate::{
    Card, Edit, InstanceId, Rate, RouteStatus,
    link::{CHUNK, CHUNKS, Chunk, ClaimError, Head, LaneReader, LaneWriter, Link, LinkError},
};

/// A few numbers that one thread writes and others read whole, without locks.
struct Cell<const N: usize> {
    sequence: AtomicU64,
    words: [AtomicU64; N],
}

impl<const N: usize> Cell<N> {
    fn new() -> Self {
        Self { sequence: AtomicU64::new(0), words: [const { AtomicU64::new(0) }; N] }
    }

    fn write(&self, words: &[u64; N]) {
        let before = self.sequence.load(Relaxed);
        self.sequence.store(before + 1, Relaxed);
        fence(Release);
        self.words.iter().zip(words).for_each(|(cell, word)| cell.store(*word, Relaxed));
        self.sequence.store(before + 2, Release);
    }

    /// `None` if nothing was written yet, or if the writer was in the way every time.
    fn read(&self) -> Option<[u64; N]> {
        use std::sync::atomic::Ordering::Acquire;
        (0..16).find_map(|_| {
            let before = self.sequence.load(Acquire);
            let words = std::array::from_fn(|i| self.words[i].load(Relaxed));
            fence(Acquire);
            (before > 0 && before.is_multiple_of(2) && self.sequence.load(Relaxed) == before).then_some(words)
        })
    }
}

const CHUNK_WORDS: usize = 2 + CHUNK / 2;

struct Lane {
    chunks: Box<[Cell<CHUNK_WORDS>]>,
    head: Cell<7>,
}

struct Writer(Arc<Lane>);
struct Reader(Arc<Lane>);

impl LaneWriter for Writer {
    fn chunk(&mut self, chunk: &Chunk) {
        let mut words = [0; CHUNK_WORDS];
        words[0] = chunk.position as u64;
        words[1] = u64::from(chunk.len);
        for (word, pair) in words[2..].iter_mut().zip(chunk.samples.as_chunks::<2>().0) {
            *word = u64::from(pair[0].to_bits()) | u64::from(pair[1].to_bits()) << 32;
        }
        self.0.chunks[slot(chunk.position / CHUNK as i64)].write(&words);
    }

    fn head(&mut self, h: &Head) {
        self.0.head.write(&[
            h.start as u64,
            h.end as u64,
            h.stream.to_bits(),
            h.song.to_bits(),
            u64::from(h.playing),
            h.rate.to_bits(),
            u64::from(h.trail),
        ]);
    }
}

impl LaneReader for Reader {
    fn chunk(&mut self, n: i64, out: &mut Chunk) -> bool {
        let Some(words) = self.0.chunks[slot(n)].read() else { return false };
        out.position = words[0] as i64;
        out.len = words[1] as u32;
        for (pair, word) in out.samples.as_chunks_mut::<2>().0.iter_mut().zip(&words[2..]) {
            *pair = [f32::from_bits(*word as u32), f32::from_bits((*word >> 32) as u32)];
        }
        true
    }

    fn head(&mut self) -> Option<Head> {
        let [start, end, stream, song, playing, rate, trail] = self.0.head.read()?;
        Some(Head {
            start: start as i64,
            end: end as i64,
            stream: f64::from_bits(stream),
            song: f64::from_bits(song),
            playing: playing != 0,
            rate: f64::from_bits(rate),
            trail: trail as u32,
        })
    }
}

fn slot(n: i64) -> usize {
    n.rem_euclid(CHUNKS as i64) as usize
}

#[derive(Default)]
struct Member {
    card: Option<Arc<Card>>,
    inbox: Vec<Edit>,
    status: Vec<RouteStatus>,
}

#[derive(Default)]
struct Hub {
    members: HashMap<InstanceId, Member>,
    lanes: HashMap<(InstanceId, u64), Weak<Lane>>,
}

/// Connects the instances that share this value.
#[derive(Default)]
pub struct Loopback(Mutex<Hub>);

impl Loopback {
    fn hub(&self) -> MutexGuard<'_, Hub> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Link for Loopback {
    fn claim(&self, id: InstanceId) -> Result<(), ClaimError> {
        let mut hub = self.hub();
        if hub.members.contains_key(&id) {
            return Err(ClaimError::Taken);
        }
        hub.members.insert(id, Member::default());
        Ok(())
    }

    fn leave(&self, id: InstanceId) {
        self.hub().members.remove(&id);
    }

    fn publish(&self, card: Arc<Card>) {
        if let Some(member) = self.hub().members.get_mut(&card.id) {
            member.card = Some(card);
        }
    }

    fn cards(&self) -> Vec<Arc<Card>> {
        self.hub().members.values().filter_map(|m| m.card.clone()).collect()
    }

    fn post(&self, _from: InstanceId, to: InstanceId, edit: Edit) {
        if let Some(member) = self.hub().members.get_mut(&to) {
            member.inbox.push(edit);
        }
    }

    fn inbox(&self, id: InstanceId) -> Vec<Edit> {
        self.hub().members.get_mut(&id).map(|m| std::mem::take(&mut m.inbox)).unwrap_or_default()
    }

    fn publish_status(&self, id: InstanceId, status: &[RouteStatus]) {
        if let Some(member) = self.hub().members.get_mut(&id) {
            member.status = status.to_vec();
        }
    }

    fn status(&self) -> Vec<RouteStatus> {
        self.hub().members.values().flat_map(|m| m.status.clone()).collect()
    }

    fn create_lane(&self, id: InstanceId, serial: u64, _rate: Rate) -> Result<Box<dyn LaneWriter>, LinkError> {
        let mut hub = self.hub();
        hub.lanes.retain(|_, lane| lane.strong_count() > 0);
        let chunks = (0..CHUNKS).map(|_| Cell::new()).collect();
        let lane = Arc::new(Lane { chunks, head: Cell::new() });
        hub.lanes.insert((id, serial), Arc::downgrade(&lane));
        Ok(Box::new(Writer(lane)))
    }

    fn open_lane(&self, id: InstanceId, serial: u64) -> Option<Box<dyn LaneReader>> {
        let lane = self.hub().lanes.get(&(id, serial))?.upgrade()?;
        Some(Box::new(Reader(lane)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_racing_reader_never_sees_a_torn_chunk() {
        let link = Loopback::default();
        let mut writer = link.create_lane(InstanceId(1), 5, Rate::Audio).unwrap();
        let mut reader = link.open_lane(InstanceId(1), 5).unwrap();
        std::thread::scope(|s| {
            let writing = s.spawn(move || {
                for n in 0..400_000i64 {
                    writer.chunk(&Chunk {
                        position: n * CHUNK as i64,
                        len: 128,
                        samples: [(n % 65_536) as f32; CHUNK],
                    });
                }
            });
            let (mut chunk, mut good) = (Chunk::EMPTY, 0u64);
            while !writing.is_finished() || good == 0 {
                for n in 0..CHUNKS as i64 {
                    if reader.chunk(n, &mut chunk) {
                        let expected = (chunk.position / CHUNK as i64 % 65_536) as f32;
                        assert_eq!(chunk.samples, [expected; CHUNK]);
                        good += 1;
                    }
                }
            }
        });
    }

    #[test]
    fn ids_and_lanes_end_with_their_owner() {
        let link = Loopback::default();
        let id = InstanceId(7);
        assert!(link.claim(id).is_ok());
        assert!(matches!(link.claim(id), Err(ClaimError::Taken)));
        link.leave(id);
        assert!(link.claim(id).is_ok());
        let writer = link.create_lane(id, 5, Rate::Audio).unwrap();
        assert!(link.open_lane(id, 5).is_some());
        drop(writer);
        assert!(link.open_lane(id, 5).is_none());
    }
}
