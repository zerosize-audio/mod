//! Making routes arrive on time.
//!
//! A source is only known after it was rendered, so a synth that follows it has to run behind it. It **waits**: it
//! delays its own input, and tells the host, which then starts its track that much earlier. A synth without incoming
//! routes does not wait. In a chain, each synth waits for the one before it. In a loop nobody can be last, so routes
//! inside a loop stay late, and all synths of the loop wait equally long for what comes from outside.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
};

use crate::{Card, InstanceId, Rate, SourceCard};

/// The longest wait, in host frames.
pub const MAX_WAIT: u32 = 12_288;

/// Waits are multiples of this.
const STEP: u32 = 64;

/// How long a synth has to delay its input: notes, controllers, automation and audio. The plugin adds it to the latency
/// that it reports. A default one is 0 for ever.
///
/// Clones show the same number. Nobody who keeps one keeps the synth in the studio.
#[derive(Clone, Default, Debug)]
pub struct Wait(Arc<AtomicU32>);

impl Wait {
    /// Host frames, 0 while nothing modulates the synth. Ask once at the start of every buffer.
    ///
    /// It changes when routes do, and never by itself while the song plays. Neither locks nor allocates.
    #[must_use]
    pub fn frames(&self) -> u32 {
        self.0.load(Relaxed)
    }

    pub(crate) fn set(&self, frames: u32) {
        self.0.store(frames, Relaxed);
    }
}

/// Which synth moves which, by routes that are not muted.
pub(crate) struct Graph {
    /// From a source to its receivers.
    edges: HashMap<InstanceId, HashSet<InstanceId>>,
}

impl Graph {
    pub(crate) fn new(cards: &[Arc<Card>]) -> Self {
        let mut edges: HashMap<_, HashSet<_>> = HashMap::new();
        if cards.iter().any(|c| c.mute_all) {
            return Self { edges };
        }
        let sends = |r: &crate::Route, notes: bool| {
            let source = cards.iter().find(|c| c.id == r.from.instance);
            // One that is not open yet counts: a project loads its synths one by one, and some hosts ask only once.
            let fits = |s: &SourceCard| s.id == r.from.port && (s.rate == Rate::Notes) == notes;
            source.is_none_or(|c| c.sources.iter().any(fits))
        };
        for card in cards {
            let known = |r: &crate::Route| card.dests.iter().find(|d| d.id == r.to.port);
            let moves = |r: &crate::Route| known(r).is_some_and(|d| sends(r, d.rate == Rate::Notes));
            for route in card.routes.iter().filter(|r| !r.muted && moves(r)) {
                edges.entry(route.from.instance).or_default().insert(card.id);
            }
        }
        Self { edges }
    }

    /// Everybody that a synth moves, directly or through others. Itself only if it is in a loop.
    fn reach(&self, from: InstanceId) -> HashSet<InstanceId> {
        let mut seen = HashSet::new();
        let mut open = vec![from];
        while let Some(id) = open.pop() {
            open.extend(self.edges.get(&id).into_iter().flatten().copied().filter(|to| seen.insert(*to)));
        }
        seen
    }

    /// The synths in a loop with this one, itself included.
    pub(crate) fn loop_of(&self, id: InstanceId) -> HashSet<InstanceId> {
        let mut all: HashSet<_> = self.reach(id).into_iter().filter(|other| self.reach(*other).contains(&id)).collect();
        all.insert(id);
        all
    }

    /// The synths that move this one directly.
    pub(crate) fn sources(&self, id: InstanceId) -> impl Iterator<Item = InstanceId> {
        self.edges.iter().filter(move |(_, to)| to.contains(&id)).map(|(from, _)| *from)
    }
}

/// Rounds a wait up, so that small changes do not bother the host.
pub(crate) fn whole(frames: u32) -> u32 {
    frames.saturating_add(STEP - 1) / STEP * STEP
}

/// Holds events back until they are due. For synths that render on the host's audio thread: those with a worker only
/// add the wait to the time that each event has already.
///
/// Neither locks nor allocates after [`new`](Self::new).
#[derive(Debug)]
pub struct Later<T> {
    events: VecDeque<(u64, T)>,
}

impl<T> Later<T> {
    /// Room for this many events.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self { events: VecDeque::with_capacity(capacity) }
    }

    /// Adds an event for frame `due`. Events keep their order: none comes before one that was added earlier.
    /// If there is no room, the event comes back.
    ///
    /// # Errors
    ///
    /// If the queue is full.
    pub fn push(&mut self, due: u64, event: T) -> Result<(), T> {
        if self.events.len() == self.events.capacity() {
            return Err(event);
        }
        let due = self.events.back().map_or(due, |(last, _)| due.max(*last));
        self.events.push_back((due, event));
        Ok(())
    }

    /// The next event before frame `end`, and when it is due.
    pub fn pop_before(&mut self, end: u64) -> Option<(u64, T)> {
        if self.events.front()?.0 < end { self.events.pop_front() } else { None }
    }

    /// Whether nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Forgets everything.
    pub fn clear(&mut self) {
        self.events.clear();
    }
}

/// Delays a value that the plugin reads once per buffer, such as the macros, by the wait.
///
/// Neither locks nor allocates after [`new`](Self::new).
#[derive(Debug)]
pub struct LateValue<T> {
    changes: Later<T>,
    newest: Option<T>,
    now: Option<T>,
}

impl<T> Default for LateValue<T> {
    fn default() -> Self {
        Self { changes: Later::new(1024), newest: None, now: None }
    }
}

impl<T: Copy + PartialEq> LateValue<T> {
    /// Remembers up to 1024 changes. If there are more, some in between are left out.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the value for host frame `frame`, where a buffer starts, and returns the one that is due there.
    pub fn next(&mut self, frame: u64, value: T, wait: u32) -> T {
        if self.newest != Some(value) && self.changes.push(frame + u64::from(wait), value).is_ok() {
            self.newest = Some(value);
        }
        while let Some((_, due)) = self.changes.pop_before(frame + 1) {
            self.now = Some(due);
        }
        // The first one has nothing before it.
        *self.now.get_or_insert(value)
    }
}

/// Delays a stereo input by the wait. Without one the input passes unchanged.
///
/// Neither locks nor allocates after [`new`](Self::new).
#[derive(Debug)]
pub struct LateInput {
    ring: Vec<[f32; 2]>,
    at: usize,
}

impl Default for LateInput {
    fn default() -> Self {
        Self::new()
    }
}

impl LateInput {
    /// Remembers [`MAX_WAIT`] frames.
    #[must_use]
    pub fn new() -> Self {
        Self { ring: vec![[0.0; 2]; MAX_WAIT as usize + 1], at: 0 }
    }

    /// Takes a frame and returns the one from `wait` frames ago.
    pub fn next(&mut self, frame: [f32; 2], wait: u32) -> [f32; 2] {
        let len = self.ring.len();
        self.ring[self.at] = frame;
        let late = self.ring[(self.at + len - wait.min(MAX_WAIT) as usize) % len];
        self.at = (self.at + 1) % len;
        late
    }

    /// Forgets everything.
    pub fn clear(&mut self) {
        self.ring.fill([0.0; 2]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_value_comes_late() {
        let mut late = super::LateValue::new();
        assert_eq!(late.next(0, 1, 0), 1);
        assert_eq!(late.next(64, 2, 0), 2, "at once without a wait");
        let heard: Vec<_> = (2..7).map(|i| late.next(i * 64, i + 1, 128)).collect();
        assert_eq!(heard, [2, 2, 3, 4, 5]);
        // A shorter wait does not bring the order out of step.
        assert_eq!(late.next(448, 9, 0), 6);
        assert_eq!(late.next(512, 9, 0), 9);
        let mut full = super::LateValue::new();
        for i in 0..5_000 {
            full.next(i, i, 6_000);
        }
        assert_eq!(full.next(20_000, 4_999, 6_000), 1_023);
        full.next(20_064, 4_999, 6_000);
        assert_eq!(full.next(30_000, 4_999, 6_000), 4_999, "the last one is never lost");
    }

    use super::*;

    #[test]
    fn events_keep_their_order_when_the_wait_gets_shorter() {
        let mut later = Later::new(3);
        assert_eq!([later.push(700, 'a'), later.push(300, 'b'), later.push(900, 'c')], [Ok(()); 3]);
        assert_eq!(later.push(901, 'd'), Err('d'));
        assert_eq!(later.pop_before(700), None);
        assert_eq!([later.pop_before(701), later.pop_before(701)], [Some((700, 'a')), Some((700, 'b'))]);
        assert_eq!([later.pop_before(900), later.pop_before(901)], [None, Some((900, 'c'))]);
    }

    #[test]
    fn an_input_is_late_by_the_wait() {
        let mut input = LateInput::new();
        for i in 0..40_000u32 {
            let wait = if i < 10_000 { 0 } else { MAX_WAIT };
            let late = input.next([i as f32, -(i as f32)], wait);
            let due = i.checked_sub(wait).map_or(0.0, |i| i as f32);
            assert_eq!(late, [due, -due]);
        }
    }
}
