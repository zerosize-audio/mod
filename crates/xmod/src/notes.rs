//! Notes from one plugin to another.
//!
//! A lane carries them as it carries samples. A [`Chunk`] stands for [`CHUNK`] host frames, and its samples are up to
//! [`ROOM`] events of four numbers: frame within the chunk, kind, channel and key, velocity. Kinds that are not known
//! are skipped, so that later versions may send more than notes.
//!
//! What a route holds is remembered here. Whatever happens to the source or the route, it is released.

use std::{collections::VecDeque, ops::Range};

use serde_json::{Map, Value};

use crate::{
    Curve, Note, Route, RouteState,
    input::Now,
    link::{CHUNK, Chunk},
    plan::{Input, Plan},
};

/// The input for notes that every plugin may have. See [`Panel::accept_notes`](crate::Panel::accept_notes).
pub(crate) const INPUT: &str = "xmod.notes";

/// Numbers that make an event.
const SIZE: usize = 4;
/// Events in a chunk.
const ROOM: usize = CHUNK / SIZE;
/// Events of one source that can wait for room in a chunk.
const QUEUE: usize = 1024;
/// Notes that one source can send in a block.
pub(crate) const BLOCK: usize = 1024;
/// Keys that all routes of one plugin can hold together.
const HELD: usize = 512;
/// A velocity of 0 would be a note-off to many synths.
const SOFTEST: f32 = 1.0 / 127.0;

const OFF: f32 = 0.0;
const ON: f32 = 1.0;
const ALL_OFF: f32 = 2.0;

/// What a route for notes does to them on the way. Its depth is the velocity, from 0 to 1.
///
/// It is stored in [`Route::more`], so a plugin that knows nothing of notes keeps it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct NoteRoute {
    /// Plays everything on this MIDI channel, from 0. `None` leaves the channels as they are.
    pub channel: Option<u8>,
    /// Added to each key. Notes that fall off the keyboard are not played.
    pub semitones: i8,
}

impl NoteRoute {
    const FIELD: &str = "notes";

    fn read(route: &Route) -> Self {
        let field = |name| route.more.get(Self::FIELD)?.get(name)?.as_i64();
        Self {
            channel: field("channel").and_then(|c| u8::try_from(c).ok()).filter(|c| *c < 16),
            semitones: field("semitones").unwrap_or(0).clamp(-127, 127) as i8,
        }
    }
}

impl Route {
    /// What this route does to notes. Means nothing for other routes.
    #[must_use]
    pub fn notes(&self) -> NoteRoute {
        NoteRoute::read(self)
    }

    /// The same route with another treatment of notes. Whatever a newer version has stored beside it stays.
    #[must_use]
    pub fn with_notes(mut self, notes: NoteRoute) -> Self {
        let mut fields = match self.more.remove(NoteRoute::FIELD) {
            Some(Value::Object(fields)) => fields,
            _ => Map::new(),
        };
        fields.remove("channel");
        fields.extend(notes.channel.map(|c| ("channel".to_owned(), c.into())));
        fields.insert("semitones".to_owned(), notes.semitones.into());
        self.more.insert(NoteRoute::FIELD.to_owned(), Value::Object(fields));
        self
    }
}

/// What can happen in a lane of notes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Event {
    On { key: u8, channel: u8, velocity: f32 },
    Off { key: u8, channel: u8 },
    AllOff,
}

impl Event {
    fn write(self, frame: usize) -> [f32; SIZE] {
        let who = |key: u8, channel: u8| f32::from(u16::from(channel) * 128 + u16::from(key));
        let (kind, who, velocity) = match self {
            Self::On { key, channel, velocity } => (ON, who(key, channel), velocity),
            Self::Off { key, channel } => (OFF, who(key, channel), 0.0),
            Self::AllOff => (ALL_OFF, 0.0, 0.0),
        };
        [frame as f32, kind, who, velocity]
    }

    /// Another process may write anything.
    fn read([frame, kind, who, velocity]: [f32; SIZE]) -> Option<(usize, Self)> {
        let whole = |x: f32, below: u16| ((0.0..f32::from(below)).contains(&x) && x.fract() == 0.0).then_some(x as u16);
        let frame = whole(frame, CHUNK as u16)?;
        let who = whole(who, 16 * 128)?;
        let (key, channel) = ((who % 128) as u8, (who / 128) as u8);
        let event = match kind {
            ON if (0.0..=1.0).contains(&velocity) => Self::On { key, channel, velocity },
            OFF => Self::Off { key, channel },
            ALL_OFF => Self::AllOff,
            _ => return None,
        };
        Some((usize::from(frame), event))
    }
}

/// The events of a chunk, and when they happen.
pub(crate) fn events(chunk: &Chunk) -> impl Iterator<Item = (i64, Event)> {
    let samples = &chunk.samples[..(chunk.len as usize).min(CHUNK)];
    let events = samples.as_chunks::<SIZE>().0.iter().filter_map(|e| Event::read(*e));
    events.map(|(frame, event)| (chunk.position + frame as i64, event))
}

/// The notes of one source in one block, in order of time. Never allocates after [`new`](Self::new).
#[derive(Default)]
pub(crate) struct Tap {
    pub(crate) notes: Vec<Note>,
    /// There were too many. Nobody knows what is still held.
    pub(crate) lost: bool,
}

impl Tap {
    pub(crate) fn new() -> Self {
        Self { notes: Vec::with_capacity(BLOCK), lost: false }
    }

    pub(crate) fn clear(&mut self) {
        self.notes.clear();
        self.lost = false;
    }

    /// Voices are rendered one by one, so notes may come in any order.
    pub(crate) fn push(&mut self, note: Note) {
        if self.notes.len() == self.notes.capacity() {
            self.lost = true;
            return;
        }
        let at = self.notes.partition_point(|n| n.frame() <= note.frame());
        self.notes.insert(at, note);
    }
}

/// Events on their way into a lane.
pub(crate) struct Writing {
    waiting: VecDeque<(i64, Event)>,
}

impl Writing {
    pub(crate) fn new() -> Self {
        Self { waiting: VecDeque::with_capacity(QUEUE) }
    }

    fn add(&mut self, position: i64, event: Event) {
        if self.waiting.len() == self.waiting.capacity() {
            self.waiting.clear();
            self.waiting.push_back((position, Event::AllOff));
        } else {
            self.waiting.push_back((position, event));
        }
    }

    /// Takes the notes of a block that covers these host frames.
    pub(crate) fn take(&mut self, tap: &Tap, now: &Now<'_>, block: &Range<i64>) {
        for note in &tap.notes {
            let position = (now.stream + f64::from(note.frame()) * now.ratio).floor() as i64;
            let position = position.min(block.end - 1).max(block.start);
            self.add(
                position,
                match *note {
                    Note::On { key, channel, velocity, .. } => {
                        let velocity = crate::math::sane(velocity).clamp(0.0, 1.0);
                        Event::On { key: key & 127, channel: channel & 15, velocity }
                    }
                    Note::Off { key, channel, .. } => Event::Off { key: key & 127, channel: channel & 15 },
                },
            );
        }
        if tap.lost {
            self.add(block.end - 1, Event::AllOff);
        }
    }

    /// Adds what belongs into this chunk and has room there. The rest comes at the beginning of the next one.
    /// Nothing is written before `from`, which others have read already.
    pub(crate) fn fill(&mut self, chunk: &mut Chunk, from: i64) {
        let end = chunk.position + CHUNK as i64;
        while (chunk.len as usize) < ROOM * SIZE
            && let Some((position, event)) = self.waiting.pop_front_if(|(position, _)| *position < end)
        {
            let frame = (position.max(from).max(chunk.position) - chunk.position) as usize;
            let at = chunk.len as usize;
            chunk.samples[at..at + SIZE].copy_from_slice(&event.write(frame));
            chunk.len += SIZE as u32;
        }
    }
}

/// An event that has arrived.
#[derive(Clone, Copy)]
struct Arrived {
    frame: u32,
    order: u32,
    input: usize,
    event: Event,
}

/// A key that a route holds.
#[derive(Clone, Copy)]
struct Held {
    /// The [key](Input::key) of the input.
    input: u64,
    /// Channel and key as they were sent.
    sent: (u8, u8),
    /// The same as they were played.
    played: (u8, u8),
}

/// The notes that come in by all routes.
pub(crate) struct Arrivals {
    arrived: Vec<Arrived>,
    held: Vec<Held>,
}

impl Arrivals {
    pub(crate) fn new() -> Self {
        Self { arrived: Vec::new(), held: Vec::new() }
    }

    pub(crate) fn prepare(&mut self) {
        self.arrived.reserve_exact(BLOCK.saturating_sub(self.arrived.len()));
        self.held.reserve_exact(HELD.saturating_sub(self.held.len()));
    }

    /// Takes one key back. The synth hears of it only if no other route holds the same one.
    fn release(&mut self, i: usize, frame: u32, out: &mut impl FnMut(Note)) {
        let (channel, key) = self.held.swap_remove(i).played;
        if !self.held.iter().any(|h| h.played == (channel, key)) {
            out(Note::Off { frame, key, channel });
        }
    }

    fn release_all(&mut self, frame: u32, out: &mut impl FnMut(Note), which: impl Fn(u64) -> bool) {
        for i in (0..self.held.len()).rev() {
            if which(self.held[i].input) {
                self.release(i, frame, out);
            }
        }
    }

    /// Reads all lanes for a block of this many engine frames, and plays what is in them in order of time.
    pub(crate) fn receive(&mut self, plan: &mut Plan, now: &Now<'_>, frames: usize, out: &mut impl FnMut(Note)) {
        let is_open = |key: u64| {
            let input = plan.inputs.binary_search_by_key(&key, |i| i.key);
            input.is_ok_and(|i| plan.inputs[i].line.is_some() && plan.inputs[i].gain != 0.0)
        };
        self.release_all(0, out, |key| !is_open(key));

        let (arrived, mut lost) = (&mut self.arrived, false);
        arrived.clear();
        for (i, input) in plan.inputs.iter_mut().enumerate().filter(|(_, input)| input.notes.is_some()) {
            let Some(line) = &mut input.line else { continue };
            let mut add = |frame, event| {
                if arrived.len() == arrived.capacity() {
                    lost = true;
                } else {
                    arrived.push(Arrived { frame, order: arrived.len() as u32, input: i, event });
                }
            };
            line.set_lead(input.lead);
            let state = line.fetch_notes(now, frames, &mut add);
            input.meter.set(state, line.delay(), input.meter.get().2);
            if matches!(state, RouteState::Stopped | RouteState::OtherRate) {
                add(0, Event::AllOff);
            }
        }
        self.arrived.sort_unstable_by_key(|a| (a.frame, a.order));
        for i in 0..self.arrived.len() {
            let Arrived { frame, input, event, .. } = self.arrived[i];
            self.play(&plan.inputs[input], frame, event, out);
        }
        if lost {
            self.release_all(frames.saturating_sub(1) as u32, out, |_| true);
        }
        for input in plan.inputs.iter().filter(|i| i.notes.is_some()) {
            if !self.held.iter().any(|h| h.input == input.key) {
                let (state, delay, _) = input.meter.get();
                input.meter.set(state, delay, 0.0);
            }
        }
    }

    fn play(&mut self, input: &Input, frame: u32, event: Event, out: &mut impl FnMut(Note)) {
        let Some(route) = input.notes else { return };
        let find = |held: &[Held], sent| held.iter().position(|h| h.input == input.key && h.sent == sent);
        match event {
            Event::On { key, channel, velocity } => {
                let sent = (channel, key);
                let moved = i16::from(key) + i16::from(route.semitones);
                let Some(key) = u8::try_from(moved).ok().filter(|k| *k < 128) else { return };
                let velocity = loudness(input.curve, velocity, input.gain);
                let played = (route.channel.unwrap_or(channel), key);
                if input.gain == 0.0 {
                    return;
                }
                // The same key again, and its note-off was for the one before.
                if let Some(i) = find(&self.held, sent) {
                    self.release(i, frame, out);
                }
                if self.held.len() == self.held.capacity() {
                    return;
                }
                self.held.push(Held { input: input.key, sent, played });
                let (state, delay, _) = input.meter.get();
                input.meter.set(state, delay, velocity);
                out(Note::On { frame, key, channel: played.0, velocity });
            }
            Event::Off { key, channel } => {
                if let Some(i) = find(&self.held, (channel, key)) {
                    self.release(i, frame, out);
                }
            }
            Event::AllOff => self.release_all(frame, out, |key| key == input.key),
        }
    }
}

fn loudness(curve: Curve, velocity: f32, gain: f32) -> f32 {
    (curve.apply(velocity, false) * gain.abs()).clamp(SOFTEST, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Address, InstanceId};

    fn route() -> Route {
        let end = |port: &str| Address { instance: InstanceId(7), port: port.into() };
        Route::new(end("a"), end(INPUT), 1.0)
    }

    #[test]
    fn a_route_remembers_what_it_does_to_notes() {
        assert_eq!(route().notes(), NoteRoute::default());
        let all = [(None, 0), (Some(15), -12), (Some(0), 127)];
        for notes in all.map(|(channel, semitones)| NoteRoute { channel, semitones }) {
            let text = serde_json::to_string(&route().with_notes(notes)).unwrap();
            assert_eq!(serde_json::from_str::<Route>(&text).unwrap().notes(), notes);
        }
    }

    #[test]
    fn nonsense_and_news_in_a_route_do_no_harm() {
        for (text, channel, semitones) in [
            ("7", None, 0),
            (r#"{"channel":16,"semitones":"x"}"#, None, 0),
            (r#"{"channel":-1,"semitones":-9000}"#, None, -127),
        ] {
            let mut route = route();
            route.more.insert("notes".into(), serde_json::from_str(text).unwrap());
            assert_eq!(route.notes(), NoteRoute { channel, semitones });
        }
        let mut newer = route();
        newer.more.insert("notes".into(), serde_json::json!({"channel": 3, "strum": 5}));
        let changed = newer.with_notes(NoteRoute { channel: None, semitones: 1 });
        assert_eq!(changed.more["notes"], serde_json::json!({"semitones": 1, "strum": 5}));
    }

    #[test]
    fn events_survive_the_lane_and_nonsense_does_not() {
        for event in
            [Event::On { key: 127, channel: 15, velocity: 0.3 }, Event::Off { key: 0, channel: 9 }, Event::AllOff]
        {
            assert_eq!(Event::read(event.write(127)), Some((127, event)));
        }
        let good = Event::On { key: 60, channel: 1, velocity: 0.5 }.write(5);
        for (i, bad) in [(0, 128.0), (0, -1.0), (0, 0.5), (1, 3.0), (2, 2048.0), (3, 1.5), (3, -0.1)] {
            let mut event = good;
            event[i] = bad;
            assert_eq!(Event::read(event), None, "{event:?}");
            for odd in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                event[i] = odd;
                assert_eq!(Event::read(event), None, "{event:?}");
            }
        }
    }
}
