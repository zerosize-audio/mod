//! A link between instances of one process. For tests, and for hosts of our own.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicU64, Ordering::Relaxed, Ordering::Release, fence},
    },
};

use crate::{
    Card, Edit, InstanceId, Rate,
    link::{CHUNK, CHUNKS, Chunk, Head, LaneReader, LaneWriter, Link, LinkError, Taken},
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
    serial: u64,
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
struct Hub {
    members: HashMap<InstanceId, (Option<Arc<Card>>, Vec<Edit>)>,
    lanes: HashMap<(InstanceId, String), Weak<Lane>>,
    lanes_made: u64,
}

/// Connects the instances that share this value.
#[derive(Default)]
pub struct Loopback(Mutex<Hub>);

impl Loopback {
    fn hub(&self) -> MutexGuard<'_, Hub> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lane(&self, id: InstanceId, port: &str) -> Option<Arc<Lane>> {
        self.hub().lanes.get(&(id, port.to_owned()))?.upgrade()
    }
}

impl Link for Loopback {
    fn claim(&self, id: InstanceId) -> Result<(), Taken> {
        let mut hub = self.hub();
        if hub.members.contains_key(&id) {
            return Err(Taken);
        }
        hub.members.insert(id, (None, Vec::new()));
        Ok(())
    }

    fn leave(&self, id: InstanceId) {
        self.hub().members.remove(&id);
    }

    fn publish(&self, card: Arc<Card>) {
        if let Some(member) = self.hub().members.get_mut(&card.id) {
            member.0 = Some(card);
        }
    }

    fn cards(&self) -> Vec<Arc<Card>> {
        self.hub().members.values().filter_map(|m| m.0.clone()).collect()
    }

    fn post(&self, to: InstanceId, edit: Edit) {
        if let Some(member) = self.hub().members.get_mut(&to) {
            member.1.push(edit);
        }
    }

    fn inbox(&self, id: InstanceId) -> Vec<Edit> {
        self.hub().members.get_mut(&id).map(|m| std::mem::take(&mut m.1)).unwrap_or_default()
    }

    fn create_lane(&self, id: InstanceId, port: &str, _rate: Rate) -> Result<Box<dyn LaneWriter>, LinkError> {
        let mut hub = self.hub();
        hub.lanes.retain(|_, lane| lane.strong_count() > 0);
        hub.lanes_made += 1;
        let chunks = (0..CHUNKS).map(|_| Cell::new()).collect();
        let lane = Arc::new(Lane { serial: hub.lanes_made, chunks, head: Cell::new() });
        hub.lanes.insert((id, port.to_owned()), Arc::downgrade(&lane));
        Ok(Box::new(Writer(lane)))
    }

    fn lane_serial(&self, id: InstanceId, port: &str) -> Option<u64> {
        self.lane(id, port).map(|lane| lane.serial)
    }

    fn open_lane(&self, id: InstanceId, port: &str) -> Option<Box<dyn LaneReader>> {
        self.lane(id, port).map(|lane| Box::new(Reader(lane)) as _)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_racing_reader_never_sees_a_torn_chunk() {
        let link = Loopback::default();
        let mut writer = link.create_lane(InstanceId(1), "x", Rate::Audio).unwrap();
        let mut reader = link.open_lane(InstanceId(1), "x").unwrap();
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
        assert_eq!(link.claim(id), Ok(()));
        assert_eq!(link.claim(id), Err(Taken));
        link.leave(id);
        assert_eq!(link.claim(id), Ok(()));
        let writer = link.create_lane(id, "x", Rate::Audio).unwrap();
        let first = link.lane_serial(id, "x");
        assert!(first.is_some());
        drop(writer);
        assert_eq!(link.lane_serial(id, "x"), None);
        let _writer = link.create_lane(id, "x", Rate::Audio).unwrap();
        assert_ne!(link.lane_serial(id, "x"), first);
    }
}
