//! Plays a program.

use std::ops::Range;

use zerosize_xmod::Note;

use crate::{
    module::{Ctx, Event, Events, Held, Input, Kind, Lane, OUTPUTS, Out, Reach, Shared, State, TICK},
    patch::{ALL, INS, KNOBS, MACROS, NotesFrom, Patch, SLOTS},
    program::{ALL_NODE, IN_NODES, MACRO_NODES, NODES, Program, Setting, Tap, Target, Wire},
    scale::Scale,
    time::Song,
};

/// Every slot.
const SLOT_BITS: u32 = (1 << SLOTS) - 1;

/// The most work that a jump may cost, counted in [`Reach::cost`]: about a millisecond, as it has to fit into a block.
const RUN_UP: i64 = 8192;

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
    /// Takes some samples of a slot, which begin at this frame of the block.
    fn slot(&mut self, slot: usize, monitor: bool, first: usize, lanes: [&[f32]; OUTPUTS]);
    /// Takes a note of a slot.
    fn note(&mut self, slot: usize, note: Note);
}

fn keys_in(keys: u128) -> impl Iterator<Item = u8> {
    (0..128).filter(move |key| keys & 1 << key != 0)
}

/// Keys from outside that wait for the next tick.
struct Queue {
    /// Each with the frames until it is due.
    list: [(usize, Event); Self::SIZE],
    len: usize,
}

impl Queue {
    const SIZE: usize = 512;

    fn push(&mut self, due: usize, event: Event) {
        // Ends always find room.
        if self.len < if event.on { Self::SIZE / 2 } else { Self::SIZE } {
            self.list[self.len] = (due, event);
            self.len += 1;
        }
    }

    /// Takes out what is due within `frames`, and calls `take` with it.
    fn due(&mut self, frames: usize, mut take: impl FnMut(usize, Event)) {
        let mut kept = 0;
        for i in 0..self.len {
            let (due, event) = self.list[i];
            if due < frames {
                take(due, event);
            } else {
                self.list[kept] = (due, event);
                kept += 1;
            }
        }
        self.len = kept;
    }

    fn pass(&mut self, frames: usize) {
        self.list[..self.len].iter_mut().for_each(|(due, _)| *due = due.saturating_sub(frames));
    }
}

/// Plays a patch. Belongs to the thread that renders, where it neither allocates nor waits.
///
/// Before each block, say where the song is with [`locate`](Self::locate) and pass on the keys with
/// [`note`](Self::note). Then let an [`Engine`](zerosize_xmod::Engine) render it.
#[cfg_attr(test, allow(clippy::struct_excessive_bools))]
pub struct Rack {
    program: Box<Program>,
    states: [State; SLOTS],
    outs: Box<[Out]>,
    keys: Box<Queue>,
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
    /// The last jump would have cost too much to be exact.
    #[cfg(test)]
    pub cut_short: bool,
}

impl Rack {
    /// A rack that plays `patch` at this sample rate. Until it hears of a song, it runs by itself.
    #[must_use]
    pub fn new(rate: f64, patch: &Patch) -> Self {
        let program = Box::new(Program::new(patch));
        Self {
            states: program.kinds.map(|kind| kind.map_or(State::Empty, State::new)),
            program,
            outs: vec![Out::SILENT; NODES].into(),
            keys: Box::new(Queue { list: [(0, Event::default()); Queue::SIZE], len: 0 }),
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
            #[cfg(test)]
            cut_short: false,
        }
    }

    /// Takes a program, and gives back the old one, which has to be dropped on another thread. Modules that are still
    /// there go on where they are.
    pub fn load(&mut self, program: &mut Box<Program>) {
        std::mem::swap(&mut self.program, program);
        for (i, state) in self.states.iter_mut().enumerate() {
            let kind = self.program.kinds[i];
            if state.kind() != kind {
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
            Note::On { key, velocity, .. } => Event { at: 0, on: true, key: key % 128, velocity },
            Note::Off { key, .. } => Event { at: 0, on: false, key: key % 128, velocity: 0.0 },
        };
        self.keys.push(due, event);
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
        let mut done = 0;
        while done < frames {
            let tick = self.frame.div_euclid(TICK as i64);
            let first = self.frame.rem_euclid(TICK as i64) as usize;
            if self.jumped || self.ready != Some(tick) {
                let mut keys = Events::NONE;
                self.keys.due(TICK - first, |due, event| keys.push(Event { at: (first + due) as u8, ..event }));
                let outside = host.outside(done);
                if std::mem::take(&mut self.jumped) {
                    self.jump(tick, &outside);
                    self.resync = SLOT_BITS;
                }
                self.tick(tick, SLOT_BITS, self.fresh, &outside, &keys);
                self.fresh = 0;
                self.ready = Some(tick);
            }
            let n = (TICK - first).min(frames - done);
            self.serve(first..first + n, done, host);
            self.keys.pass(n);
            self.frame += n as i64;
            done += n;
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
            let mut play = |note| host.note(slot, note);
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
            host.slot(slot, self.program.monitor[slot], done, out.lanes.each_ref().map(|lane| &lane[part.clone()]));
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
        let states = self.states;
        self.tick(now, SLOT_BITS, SLOT_BITS, outside, &Events::NONE);
        let begins = self.begins(now, outside);
        self.states = states;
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
            self.tick(t, run, fresh, outside, &Events::NONE);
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
        let when = When { song: self.song, tick, playing: self.playing, fresh: false };
        self.states[slot].reach(&self.program.ctx(slot, kind, when, inputs, (&Events::NONE, &Held::NONE)))
    }

    /// Computes a tick of the slots in `run`. Those in `fresh` know nothing of what came before.
    fn tick(&mut self, tick: i64, run: u32, fresh: u32, outside: &Outside, keys: &Events) {
        let Self { program, states, outs, held, song, playing, .. } = self;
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
                let used = program.inputs(node, outs, outside, &mut lanes);
                let inputs = std::array::from_fn(|i| used[i].then_some(&lanes[i]));
                let played;
                let notes = match program.notes[node] {
                    NotesFrom::Off => (&Events::NONE, &Held::NONE),
                    NotesFrom::Keys => (keys, &Held::NONE),
                    NotesFrom::Slot(from) => {
                        played = outs[usize::from(from)].notes;
                        (&played, &held[usize::from(from)])
                    }
                };
                let when = When { song: *song, tick, playing: *playing, fresh: fresh & 1 << node != 0 };
                states[node].run(&program.ctx(node, kind, when, inputs, notes), &mut outs[node]);
            } else if node != ALL_NODE {
                let value = match node.checked_sub(IN_NODES.start) {
                    Some(i) => outside.ins[i],
                    None => program.values[node].heard[0],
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
}

impl Program {
    fn ctx<'a>(
        &'a self,
        slot: usize,
        kind: Kind,
        when: When,
        inputs: [Option<&'a Lane>; Input::COUNT],
        (notes, held): (&'a Events, &'a Held),
    ) -> Ctx<'a> {
        let When { song, tick, playing, fresh } = when;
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
            shared: self.shared(),
        }
    }

    fn shared(&self) -> Shared {
        let heard = &self.values[ALL_NODE].heard;
        let at = |i: usize| ALL.single[i].span.at(heard[i]);
        let section = at(4) as i32;
        Shared {
            swing: f64::from(at(0)) / 100.0,
            scale: Scale::new(at(1) as usize, at(2) as usize),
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
            None => IN_NODES.contains(&tap.node),
        }
    }
}
