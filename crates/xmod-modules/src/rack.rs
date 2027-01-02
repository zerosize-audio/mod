//! Plays a program.

use std::ops::Range;

use zerosize_xmod::Note;

use crate::{
    midi::{Controller, Midi, Sender},
    module::{BANDS, Ctx, Event, Events, Held, Input, Kind, Lane, Memory, OUTPUTS, Out, Reach, Shared, State, TICK},
    patch::{ALL, INS, KNOBS, MACROS, NotesFrom, Patch, SLOTS},
    program::{ALL_NODE, IN_NODES, MACRO_NODES, MIDI_NODES, NODES, Program, Setting, Tap, Target, Wire},
    scale::Scale,
    time::Song,
};

/// Every slot.
const SLOT_BITS: u32 = (1 << SLOTS) - 1;

/// The most work that a jump may cost, counted in [`Reach::cost`]: about a millisecond, as it has to fit into a block.
const RUN_UP: i64 = 5000;

/// Where the song is at the start of a block.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    /// In frames from the start of the song.
    pub frame: i64,
    /// In quarter notes from the start of the song.
    pub beats: f64,
}

/// What comes from other plugins, as it is at the start of a tick.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Outside {
    pub knobs: [[f32; KNOBS]; SLOTS],
    pub clock: [Option<f32>; SLOTS],
    pub reset: [Option<f32>; SLOTS],
    pub ins: [f32; INS],
}

/// What the rack renders for.
pub(crate) trait Host {
    /// What others send at this frame of the block.
    fn outside(&mut self, frame: usize) -> Outside;
    /// Writes what others let a slot hear, from this frame of the block on.
    fn sound(&mut self, slot: usize, first: usize, into: &mut [f32]);
    /// Takes some samples of a slot, which begin at this frame of the block. `monitor` is for the loudspeaker.
    fn slot(&mut self, slot: usize, monitor: Option<&[f32]>, first: usize, lanes: [&[f32]; OUTPUTS]);
    /// Takes a note of a slot.
    fn note(&mut self, slot: usize, note: Note);
}

fn keys_in(keys: u128) -> impl Iterator<Item = u8> {
    (0..128).filter(move |key| keys & 1 << key != 0)
}

/// Things from outside that wait for the next tick.
struct Queue<T, const N: usize> {
    /// Each with the frames until it is due.
    list: [(usize, T); N],
    len: usize,
}

impl<T: Copy, const N: usize> Queue<T, N> {
    fn new(nothing: T) -> Self {
        Self { list: [(0, nothing); N], len: 0 }
    }

    /// Takes it if there are fewer than `most`.
    fn push(&mut self, due: usize, item: T, most: usize) {
        if self.len < most.min(N) {
            self.list[self.len] = (due, item);
            self.len += 1;
        }
    }

    /// Takes out what is due within `frames`, and calls `take` with it.
    fn due(&mut self, frames: usize, mut take: impl FnMut(usize, T)) {
        let mut kept = 0;
        for i in 0..self.len {
            let (due, item) = self.list[i];
            if due < frames {
                take(due, item);
            } else {
                self.list[kept] = (due, item);
                kept += 1;
            }
        }
        self.len = kept;
    }

    fn pass(&mut self, frames: usize) {
        self.list[..self.len].iter_mut().for_each(|(due, _)| *due = due.saturating_sub(frames));
    }
}

const WAITING: usize = 512;

/// What comes from the user and the host, as modules hear it.
struct Ears {
    midi: Midi,
    /// The last tick of the sidechain, and of what each slot hears through XMOD. The sound of this tick may not be there
    /// yet, as it can end in the next block.
    side: Lane,
    sounds: [Lane; SLOTS],
    /// Keys of the host's that are held, a bit for each.
    keys: u128,
    /// The lowest of the last chord, and its notes, a bit for each of the twelve.
    root: Option<u8>,
    chord: u16,
}

impl Ears {
    fn take(&mut self, event: Event) {
        let bit = 1 << event.key;
        if !event.on {
            self.keys &= !bit;
            return;
        }
        if self.keys == 0 {
            (self.root, self.chord) = (None, 0);
        }
        self.keys |= bit;
        self.root = Some(self.root.map_or(event.key, |root| root.min(event.key)));
        self.chord |= 1 << (event.key % 12);
    }

    /// The scale that the keys ask for. What was played last stays.
    fn scale(&self, follows: usize, root: usize, scale: usize) -> Scale {
        let played = self.root.map(|root| usize::from(root) % 12);
        match follows {
            1 => Scale::new(played.unwrap_or(root), scale),
            2 => played.and_then(|root| Scale::of(root, self.chord)).unwrap_or_else(|| Scale::new(root, scale)),
            _ => Scale::new(root, scale),
        }
    }
}

/// Plays a patch. Belongs to the thread that renders, where it neither allocates nor waits.
///
/// Before each block, say where the song is with [`locate`](Self::locate) and pass on the keys with
/// [`note`](Self::note). Then let an [`Engine`](zerosize_xmod::Engine) render it.
#[cfg_attr(test, allow(clippy::struct_excessive_bools))]
pub struct Rack {
    program: Box<Program>,
    states: Box<[State]>,
    /// Room for the states while a jump tries something.
    spare: Box<[State]>,
    memories: Box<[Memory]>,
    outs: Box<[Out]>,
    keys: Box<Queue<Event, WAITING>>,
    controls: Box<Queue<(Controller, f32), WAITING>>,
    /// The controller that was moved last, and how often any was.
    moved: Option<(u32, Controller)>,
    ears: Box<Ears>,
    /// The sidechain of the next block.
    side: Vec<f32>,
    sender: Sender,
    /// For each slot, the keys that were held before the tick, and those that the others know of.
    held: Box<[Held; SLOTS]>,
    sent: [u128; SLOTS],
    song: Song,
    /// The next frame to play.
    frame: i64,
    /// The tick that is in `outs`.
    ready: Option<i64>,
    playing: bool,
    run: bool,
    /// Modules that start anew with the next tick, a bit for each slot.
    fresh: u32,
    jumped: bool,
    /// Slots whose notes have to end, and start again if they are still held.
    resync: u32,
    /// Slots that a button starts again.
    restart: u32,
    /// The last jump would have cost too much to be exact.
    #[cfg(test)]
    pub cut_short: bool,
}

impl Rack {
    /// Frames of a block for which there is a sidechain.
    const LONGEST: usize = 16_384;

    /// A rack that plays `patch` at this sample rate. Until it hears of a song, it runs by itself.
    #[must_use]
    pub fn new(rate: f64, patch: &Patch) -> Self {
        let program = Box::new(Program::new(patch));
        Self {
            states: program.kinds.iter().map(|kind| kind.map_or(State::Empty, State::new)).collect(),
            spare: vec![State::Empty; SLOTS].into(),
            memories: vec![Memory::NEW; SLOTS].into(),
            program,
            outs: vec![Out::SILENT; NODES].into(),
            keys: Box::new(Queue::new(Event::default())),
            controls: Box::new(Queue::new((Controller::Bend, 0.0))),
            moved: None,
            ears: Box::new(Ears {
                midi: Midi::default(),
                side: [0.0; TICK],
                sounds: [[0.0; TICK]; SLOTS],
                keys: 0,
                root: None,
                chord: 0,
            }),
            side: Vec::with_capacity(Self::LONGEST),
            sender: Sender::new(),
            held: Box::new([Held::NONE; SLOTS]),
            sent: [0; SLOTS],
            song: Song::new(rate, 120.0, 4.0),
            frame: 0,
            ready: None,
            playing: true,
            run: true,
            fresh: 0,
            jumped: true,
            resync: 0,
            restart: 0,
            #[cfg(test)]
            cut_short: false,
        }
    }

    /// Takes a program, and gives back the old one, which has to be dropped on another thread. Modules that are still
    /// there go on where they are.
    pub fn load(&mut self, program: &mut Box<Program>) {
        std::mem::swap(&mut self.program, program);
        self.sender.change(&program.outs, &self.program.outs);
        for (i, state) in self.states.iter_mut().enumerate() {
            let kind = self.program.kinds[i];
            // Keys that it holds would never be let go by someone else.
            let other_keys = state.is_live() && self.program.notes[i] != program.notes[i];
            if state.kind() != kind || other_keys {
                *state = kind.map_or(State::Empty, State::new);
                self.outs[i] = Out::SILENT;
                self.held[i].keys = 0;
                self.fresh |= 1 << i;
                self.resync |= 1 << i;
            }
        }
    }

    /// Sets a parameter of a slot, by its index in the module's [`Table`](crate::Table), from 0 to 1.
    pub fn set(&mut self, slot: usize, index: usize, value: f32) {
        if slot < SLOTS {
            self.set_value(slot, index, value);
        }
    }

    /// Sets a macro, from 0 to 1.
    pub fn set_macro(&mut self, number: usize, value: f32) {
        if number < MACROS {
            self.set_value(MACRO_NODES.start + number, 0, value);
        }
    }

    fn set_value(&mut self, node: usize, index: usize, value: f32) {
        let values = &mut self.program.values[node];
        if let Some(base) = values.base.get_mut(index).filter(|_| value.is_finite()) {
            *base = value.clamp(0.0, 1.0);
            values.heard[index] = *base;
        }
    }

    /// Whether everything goes on while the song stands.
    pub const fn set_run(&mut self, run: bool) {
        self.run = run;
    }

    /// Says where the next block is, `None` if the song stands. `bar` is the length of a bar in quarter notes.
    pub fn locate(&mut self, place: Option<Place>, tempo: f64, bar: f64) {
        let usable = |x: f64, low: f64, high: f64, or: f64| if x.is_finite() { x.clamp(low, high) } else { or };
        let (tempo, bar) = (usable(tempo, 1.0, 1000.0, 120.0), usable(bar, 0.25, 64.0, 4.0));
        let playing = place.is_some() || self.run;
        let here = Place { frame: self.frame, beats: self.song.beat(self.frame) };
        let Place { frame, beats } = place.filter(|p| p.beats.is_finite()).unwrap_or(here);
        self.jumped |= playing && (frame != self.frame || !self.playing);
        self.frame = frame;
        self.song.follow(frame, beats, tempo, bar);
        self.playing = playing;
    }

    /// A key of the host's. Its frame counts from the start of the next block. It is heard exactly one tick later, as
    /// the tick that it falls into may have been computed before it came.
    pub fn note(&mut self, note: Note) {
        let due = note.frame() as usize + TICK;
        let event = match note {
            Note::On { key, velocity, channel, .. } => Event { at: 0, on: true, key: key % 128, velocity, channel },
            Note::Off { key, channel, .. } => Event { at: 0, key: key % 128, channel, ..Event::default() },
        };
        // Ends always find room.
        self.keys.push(due, event, if event.on { WAITING / 2 } else { WAITING });
    }

    /// A wheel or a controller has moved: from −1 to 1 for the pitch wheel, from 0 to 1 for the others. Like keys, it is
    /// heard one tick later.
    pub fn control(&mut self, frame: u32, controller: Controller, value: f32) {
        if value.is_finite() {
            self.controls.push(frame as usize + TICK, (controller, value), WAITING);
            self.moved = Some((self.moved.map_or(1, |(count, _)| count.wrapping_add(1)), controller));
        }
    }

    /// The controller that was moved last, with a number that changes each time.
    #[must_use]
    pub const fn moved(&self) -> Option<(u32, Controller)> {
        self.moved
    }

    /// Where a controller stands, as the last tick heard it.
    #[must_use]
    pub fn controller(&self, controller: Controller) -> f32 {
        self.ears.midi.get(controller)
    }

    /// The sidechain of the next block. Without it, there is silence. FOLLOW hears it one tick later.
    pub fn sidechain(&mut self, [left, right]: [&[f32]; 2]) {
        self.side.clear();
        self.side.extend(left.iter().zip(right).take(Self::LONGEST).map(|(l, r)| f32::midpoint(*l, *r)));
    }

    /// Notes for the host, from the last block. They are not in the order of their frames.
    #[must_use]
    pub fn host_notes(&self) -> &[Note] {
        self.sender.notes()
    }

    /// Starts a slot again, like a pulse at its RESET. KEYS lets go of all keys.
    pub fn restart(&mut self, slot: usize) {
        if slot < SLOTS {
            self.restart |= 1 << slot;
        }
    }

    /// The notes that a slot holds, a bit for each key.
    #[must_use]
    pub fn held(&self, slot: usize) -> u128 {
        self.sent.get(slot).copied().unwrap_or(0)
    }

    /// The keys of the host's that are held, a bit for each.
    #[must_use]
    pub fn host_keys(&self) -> u128 {
        self.ears.keys
    }

    /// The scale as it is now, which may follow the keys.
    #[must_use]
    pub fn scale(&self) -> Scale {
        self.program.shared(&self.ears).scale
    }

    /// What FOLLOW hears in this slot: how loud it is in decibels, and how strong each of its bands is, from 0 to 1.
    #[must_use]
    pub fn sound(&self, slot: usize) -> Option<(f32, [f32; BANDS])> {
        self.states.get(slot)?.sound(&self.program.values[slot].heard)
    }

    /// The number of the section of the song that NEW SEED EVERY has come to.
    #[must_use]
    pub fn section(&self) -> u64 {
        let bars = self.program.shared(&self.ears).section;
        bars.map_or(0, |bars| (self.song.beat(self.frame) / (bars * self.song.bar()) + 1e-6).floor() as u64)
    }

    /// Ends all notes that are sent, with the next block.
    pub fn panic(&mut self) {
        self.resync = SLOT_BITS;
        self.held.iter_mut().for_each(|h| h.keys = 0);
        self.outs.iter_mut().for_each(|o| o.notes.clear());
    }

    /// A value from 0 to 1 with everything that moves it, as the last tick heard it.
    #[must_use]
    pub fn heard(&self, slot: usize, index: usize) -> Option<f32> {
        self.program.values.get(slot).filter(|_| slot < SLOTS)?.heard.get(index).copied()
    }

    /// Where the song is, or what runs while it stands, in quarter notes.
    #[must_use]
    pub fn beat(&self) -> f64 {
        self.song.beat(self.frame)
    }

    /// Which step of its pattern a slot is at, counted from 0. `None` if it has none, or has not started.
    #[must_use]
    pub fn step(&self, slot: usize) -> Option<usize> {
        self.states.get(slot)?.step()
    }

    /// The outputs of a slot at the end of the last tick.
    #[must_use]
    pub fn outputs(&self, slot: usize) -> Option<[f32; OUTPUTS]> {
        self.outs.get(slot).filter(|_| slot < SLOTS).map(|o| o.ends)
    }

    pub(crate) fn render(&mut self, frames: usize, host: &mut impl Host) {
        self.sender.begin();
        let mut done = 0;
        while done < frames {
            let tick = self.frame.div_euclid(TICK as i64);
            let first = self.frame.rem_euclid(TICK as i64) as usize;
            if self.jumped || self.ready != Some(tick) {
                let mut keys = Events::NONE;
                self.keys.due(TICK - first, |due, event| keys.push(Event { at: (first + due) as u8, ..event }));
                let Self { controls, ears, .. } = self;
                controls.due(TICK - first, |_, (controller, value)| ears.midi.set(controller, value));
                keys.iter().for_each(|event| ears.take(*event));
                let outside = host.outside(done);
                if std::mem::take(&mut self.jumped) {
                    self.jump(tick, &outside);
                    self.resync = SLOT_BITS;
                }
                self.play(tick, SLOT_BITS, self.fresh, &outside, Some(&keys));
                self.fresh = 0;
                self.ready = Some(tick);
            }
            let n = (TICK - first).min(frames - done);
            self.serve(first..first + n, done, host);
            self.hear(first..first + n, done, host);
            self.keys.pass(n);
            self.controls.pass(n);
            self.frame += n as i64;
            done += n;
        }
        self.side.clear();
    }

    /// Keeps the sound of these frames for the next tick.
    fn hear(&mut self, part: Range<usize>, done: usize, host: &mut impl Host) {
        let Self { ears, side, program, .. } = self;
        for (i, y) in ears.side[part.clone()].iter_mut().enumerate() {
            *y = side.get(done + i).copied().unwrap_or(0.0);
        }
        for (slot, _) in program.kinds.iter().enumerate().filter(|(_, kind)| **kind == Some(Kind::Follow)) {
            let lane = &mut ears.sounds[slot][part.clone()];
            lane.fill(0.0);
            host.sound(slot, done, lane);
        }
    }

    /// Gives a part of the tick to the host.
    fn serve(&mut self, part: Range<usize>, done: usize, host: &mut impl Host) {
        let resync = std::mem::take(&mut self.resync);
        for (slot, sent) in self.sent.iter_mut().enumerate() {
            let (resync, out) = (resync & 1 << slot != 0, &self.outs[slot]);
            let end = |sent: &mut u128, key: u8, frame: usize, host: &mut dyn FnMut(Note)| {
                if *sent & 1 << key != 0 {
                    *sent &= !(1 << key);
                    host(Note::Off { frame: frame as u32, key, channel: 0 });
                }
            };
            let (sender, routes) = (&mut self.sender, &self.program.outs);
            let mut play = |note| {
                host.note(slot, note);
                sender.send(routes, slot, note);
            };
            if resync {
                keys_in(*sent).for_each(|key| end(sent, key, done, &mut play));
            }
            if self.program.kinds[slot].is_none() {
                continue;
            }
            if resync {
                // The song is in the middle of these.
                let mut held = self.held[slot];
                out.notes.iter().filter(|e| usize::from(e.at) < part.start).for_each(|e| held.take(*e));
                *sent = held.keys;
                for key in keys_in(held.keys) {
                    let velocity = held.velocity[usize::from(key)];
                    play(Note::On { frame: done as u32, key, channel: 0, velocity });
                }
            }
            for event in out.notes.iter().filter(|e| part.contains(&usize::from(e.at))) {
                let (frame, key) = (done + usize::from(event.at) - part.start, event.key);
                end(sent, key, frame, &mut play);
                if event.on {
                    *sent |= 1 << key;
                    play(Note::On { frame: frame as u32, key, channel: 0, velocity: event.velocity });
                }
            }
            let heard = &out.heard.as_ref().unwrap_or(&out.lanes[0])[part.clone()];
            let monitor = self.program.monitor[slot].then_some(heard);
            host.slot(slot, monitor, done, out.lanes.each_ref().map(|lane| &lane[part.clone()]));
        }
    }

    /// Brings all modules to where they would be if the song had played until `tick`.
    ///
    /// Most know that from the position alone. An envelope has to hear its gate once more, so the song is played again
    /// from a little earlier, with those modules only that matter for it.
    fn jump(&mut self, tick: i64, outside: &Outside) {
        self.outs.iter_mut().for_each(|o| *o = Out::SILENT);
        self.held.iter_mut().for_each(|h| h.keys = 0);
        self.fresh = SLOT_BITS;
        if !self.playing || tick == 0 {
            return;
        }
        let now = tick - 1;
        self.spare.copy_from_slice(&self.states);
        self.play(now, SLOT_BITS, SLOT_BITS, outside, None);
        let begins = self.begins(now, outside);
        self.states.copy_from_slice(&self.spare);
        self.held.iter_mut().for_each(|h| h.keys = 0);
        self.outs.iter_mut().for_each(|o| *o = Out::SILENT);

        // Lines start where the last one ended, so each module needs at least the tick before this one.
        let first = begins.iter().copied().min().unwrap_or(now);
        let (mut run, mut fresh) = (0, 0);
        for t in first..=now {
            for (slot, begin) in begins.iter().enumerate() {
                if *begin == t {
                    (run, fresh) = (run | 1 << slot, fresh | 1 << slot);
                }
            }
            self.play(t, run, fresh, outside, None);
            fresh = 0;
        }
        self.fresh = 0;
    }

    /// The ticks with which the slots have to begin, so that all is as it should be after `now`.
    fn begins(&mut self, now: i64, outside: &Outside) -> [i64; SLOTS] {
        let mut begins = [now; SLOTS];
        // Those that are moved come first here: what moves them has to be right when they begin.
        for i in (0..self.program.order.len()).rev() {
            let node = self.program.order[i];
            if let Some(begin) = begins.get(node).copied() {
                let Reach { now: reach, always, .. } = self.reach(node, now, outside);
                let reach = if begin == now { reach } else { always };
                begins[node] = begin - (reach + TICK as i64 - 1) / TICK as i64;
            }
            let begin = if node < SLOTS { begins[node] } else { now };
            for (other, needed) in begins.iter_mut().enumerate() {
                if other != node && self.program.needs[node] & 1 << other != 0 {
                    *needed = (*needed).min(begin - 1);
                }
            }
        }
        // The song starts at 0, unless it is played from before that.
        let start = if now >= 0 { 0 } else { i64::MIN };
        begins = begins.map(|begin| begin.clamp(start, now));
        let work: i64 =
            begins.iter().enumerate().map(|(slot, begin)| (now - begin) * self.reach(slot, now, outside).cost).sum();
        #[cfg(test)]
        {
            self.cut_short = work > RUN_UP;
        }
        if work > RUN_UP {
            // All of them a little less. What is wrong then is so until the next step or gate.
            begins = begins.map(|begin| now - (now - begin) * RUN_UP / work);
        }
        begins
    }

    fn reach(&self, slot: usize, tick: i64, outside: &Outside) -> Reach {
        let Some(kind) = self.program.kinds[slot] else { return Reach::NONE };
        let mut lanes = [[0.0; TICK]; Input::COUNT];
        let used = self.program.inputs(slot, &self.outs, outside, &mut lanes);
        let inputs = std::array::from_fn(|i| used[i].then_some(&lanes[i]));
        let when = When { song: self.song, tick, playing: self.playing, fresh: false, live: false };
        self.states[slot].reach(&self.program.ctx(slot, kind, when, &self.ears, inputs, (&Events::NONE, &Held::NONE)))
    }

    /// Computes a tick of the slots in `run`. Those in `fresh` know nothing of what came before. `keys` are those of the
    /// host's, or `None` if this is only played to find out how it was.
    fn play(&mut self, tick: i64, run: u32, fresh: u32, outside: &Outside, keys: Option<&Events>) {
        let restart = if keys.is_some() { std::mem::take(&mut self.restart) } else { 0 };
        let Self { program, states, memories, outs, held, song, playing, ears, .. } = self;
        for (held, out) in held.iter_mut().zip(outs.iter()) {
            out.notes.iter().for_each(|e| held.take(*e));
        }
        for i in 0..program.order.len() {
            let node = program.order[i];
            if node < SLOTS && run & 1 << node == 0 {
                outs[node].notes.clear();
                continue;
            }
            program.move_values(node, outs, outside);
            if let Some(kind) = program.kinds.get(node).copied().flatten() {
                let mut lanes = [[0.0; TICK]; Input::COUNT];
                let mut used = program.inputs(node, outs, outside, &mut lanes);
                if restart & 1 << node != 0 {
                    // It has to be low first to rise.
                    let reset = Input::Reset as usize;
                    (lanes[reset], used[reset]) = ([1.0; TICK], true);
                    lanes[reset][0] = 0.0;
                }
                let inputs = std::array::from_fn(|i| used[i].then_some(&lanes[i]));
                let played;
                let notes = match program.notes[node] {
                    NotesFrom::Off => (&Events::NONE, &Held::NONE),
                    NotesFrom::Keys => (keys.unwrap_or(&Events::NONE), &Held::NONE),
                    NotesFrom::Slot(from) => {
                        played = outs[usize::from(from)].notes;
                        (&played, &held[usize::from(from)])
                    }
                };
                let fresh = fresh & 1 << node != 0;
                let when = When { song: *song, tick, playing: *playing, fresh, live: keys.is_some() };
                let ctx = program.ctx(node, kind, when, ears, inputs, notes);
                states[node].run(&ctx, &mut outs[node], &mut memories[node]);
            } else if node != ALL_NODE {
                let value = if let Some(i) = node.checked_sub(MIDI_NODES.start) {
                    program.midi[i].map_or(0.0, |controller| ears.midi.get(controller))
                } else if let Some(i) = node.checked_sub(IN_NODES.start) {
                    outside.ins[i]
                } else {
                    program.values[node].heard[0]
                };
                outs[node].lanes[0].fill(value);
                outs[node].ends[0] = value;
            }
        }
    }
}

/// The time of a tick.
#[derive(Clone, Copy)]
struct When {
    song: Song,
    tick: i64,
    playing: bool,
    fresh: bool,
    /// Not only played to find out how it was.
    live: bool,
}

impl Program {
    fn ctx<'a>(
        &'a self,
        slot: usize,
        kind: Kind,
        when: When,
        ears: &'a Ears,
        inputs: [Option<&'a Lane>; Input::COUNT],
        (notes, held): (&'a Events, &'a Held),
    ) -> Ctx<'a> {
        let When { song, tick, playing, fresh, live } = when;
        Ctx {
            heard: &self.values[slot].heard,
            table: kind.table(),
            song,
            frame: tick * TICK as i64,
            playing,
            fresh,
            inputs,
            notes,
            held,
            played: matches!(self.notes[slot], NotesFrom::Slot(_)),
            moved: self.latched[slot],
            slot,
            shared: self.shared(ears),
            midi: &ears.midi,
            audio: live.then_some([&ears.side, &ears.sounds[slot]]),
            formulas: &self.formulas[slot],
        }
    }

    fn shared(&self, ears: &Ears) -> Shared {
        let heard = &self.values[ALL_NODE].heard;
        let at = |i: usize| ALL.single[i].span.at(heard[i]);
        let section = at(4) as i32;
        Shared {
            swing: f64::from(at(0)) / 100.0,
            scale: ears.scale(at(5) as usize, at(1) as usize, at(2) as usize),
            seed: at(3) as u64,
            section: (section > 0).then(|| f64::from(1 << (section - 1))),
        }
    }

    /// Adds to the settings of a node what moves them.
    fn move_values(&mut self, node: usize, outs: &[Out], outside: &Outside) {
        let knobs = outside.knobs.get(node).unwrap_or(&[0.0; KNOBS]);
        let values = &mut self.values[node];
        for ((heard, base), more) in values.heard.iter_mut().zip(&values.base).zip(knobs) {
            *heard = (base + more).clamp(0.0, 1.0);
        }
        for target in values.targets.clone() {
            let Target { place: Setting::Value(index), wires } = self.targets[target].clone() else { continue };
            let sum: f32 = self.wires[wires].iter().map(|w| self.end(w, outs)).sum();
            let values = &mut self.values[node];
            let from = values.base[index] + knobs.get(index).unwrap_or(&0.0);
            values.heard[index] = (from + sum).clamp(0.0, 1.0);
        }
    }

    /// Fills the signals at the inputs of a slot. Returns which of them something is connected to.
    fn inputs(
        &self,
        slot: usize,
        outs: &[Out],
        outside: &Outside,
        lanes: &mut [Lane; Input::COUNT],
    ) -> [bool; Input::COUNT] {
        let mut used = [false; Input::COUNT];
        for (input, x) in [(Input::Clock, outside.clock[slot]), (Input::Reset, outside.reset[slot])] {
            if let Some(x) = x {
                lanes[input as usize].fill(x);
                used[input as usize] = true;
            }
        }
        for Target { place, wires } in &self.targets[self.values[slot].targets.clone()] {
            let Setting::Input(input) = *place else { continue };
            used[input as usize] = true;
            for wire in &self.wires[wires.clone()] {
                let by = wire.by.map_or(1.0, |by| outs[by.node].ends[by.output]);
                let bipolar = self.is_bipolar(wire.from);
                for (y, x) in lanes[input as usize].iter_mut().zip(&outs[wire.from.node].lanes[wire.from.output]) {
                    *y += by * wire.depth * wire.curve.apply(*x, bipolar);
                }
            }
        }
        used
    }

    /// What a route adds at the end of the tick.
    fn end(&self, wire: &Wire, outs: &[Out]) -> f32 {
        let end = |tap: Tap| outs[tap.node].ends[tap.output];
        let by = wire.by.map_or(1.0, end);
        by * wire.depth * wire.curve.apply(end(wire.from), self.is_bipolar(wire.from))
    }

    fn is_bipolar(&self, tap: Tap) -> bool {
        match self.kinds.get(tap.node) {
            Some(kind) => kind.is_some_and(|k| k.is_bipolar(tap.output, &self.values[tap.node].heard)),
            None if MIDI_NODES.contains(&tap.node) => self.midi[tap.node - MIDI_NODES.start] == Some(Controller::Bend),
            None => IN_NODES.contains(&tap.node),
        }
    }
}
