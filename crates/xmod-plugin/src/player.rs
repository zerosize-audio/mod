//! What happens on the audio thread, apart from the host.

use std::sync::Arc;

use triple_buffer::Input;
use zerosize_xmod::{Clock, Format, LateInput, LateValue, Later, Note};
use zerosize_xmod_modules::{Controller, Place, Rack, SLOTS};

use crate::{
    params::{Controls, XmodParams},
    seat::{self, Wiring},
    shared::{Package, Shared, Telemetry},
};

/// Notes that can wait for their time, and those of one block.
const WAITING: usize = 4096;
const NOTES: usize = 1024;
/// Notes of one block for the host.
const SENT: usize = 2048;
/// Updates of the window per second.
const TELEMETRY_HZ: f64 = 90.0;

/// Where the host's song is at the start of a block.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Song {
    /// In frames, and in quarter notes if the host knows. `None` if it stands.
    pub at: Option<(f64, Option<f64>)>,
    /// Beats per minute.
    pub tempo: f64,
    /// The length of a bar in quarter notes.
    pub bar: f64,
}

/// Plays the patch, and everything that it takes to be on time with the other plugins.
pub struct Player {
    params: Arc<XmodParams>,
    telemetry: Input<Telemetry>,
    rack: Option<Rack>,
    /// A program that is done with, for another thread to free.
    spent: Option<Box<Package>>,
    wiring: Wiring,
    /// The host's notes and controls, which wait for what other plugins send.
    notes: Later<Note>,
    controls: LateValue<Controls>,
    /// Wheels and controllers, and the sidechain, which wait too.
    moves: Later<(Controller, f32)>,
    side: LateInput,
    /// The sidechain of this block.
    heard: [Vec<f32>; 2],
    /// The notes of the last block for the host, by their frames.
    sent: Vec<(usize, Note)>,
    /// What the rack was told last.
    applied: Controls,
    /// The notes of this block.
    due: Vec<Note>,
    /// Frames since the plugin was made.
    now: u64,
    rate: f64,
    /// Frames until the window is told how things are.
    until_report: usize,
}

fn at(note: Note, frame: u32) -> Note {
    match note {
        Note::On { key, channel, velocity, .. } => Note::On { frame, key, channel, velocity },
        Note::Off { key, channel, .. } => Note::Off { frame, key, channel },
    }
}

impl Default for Player {
    fn default() -> Self {
        let (shared, telemetry) = Shared::new();
        Self {
            params: Arc::new(XmodParams::new(Arc::new(shared))),
            telemetry,
            rack: None,
            spent: None,
            wiring: Wiring::default(),
            notes: Later::new(WAITING),
            controls: LateValue::new(),
            moves: Later::new(WAITING),
            side: LateInput::new(),
            heard: Default::default(),
            sent: Vec::with_capacity(SENT),
            applied: Controls::default(),
            due: Vec::with_capacity(NOTES),
            now: 0,
            rate: 48_000.0,
            until_report: 0,
        }
    }
}

impl Player {
    /// The parameters, which hold everything that the window shows.
    #[must_use]
    pub const fn params(&self) -> &Arc<XmodParams> {
        &self.params
    }

    /// Gets ready to play. Not for the audio thread.
    pub fn start(&mut self, rate: f64, buffer: usize, offline: bool) {
        self.rate = rate;
        // The patch as it is now: what waits in the mail is no newer.
        self.rack = Some(Rack::new(rate, &self.params.patch()));
        self.applied = self.params.controls();
        let buffer = buffer.max(1);
        self.heard = [(); 2].map(|()| Vec::with_capacity(buffer));
        self.side.clear();
        let format = Format { host_rate: rate, engine_rate: rate, host_buffer: buffer, engine_buffer: buffer };
        let seat = &self.params.xmod;
        seat.describe(&self.params.shared.patch());
        seat.prepare(seat::studio, format, offline);
        seat.follow(&mut self.wiring);
        if let Some(engine) = &mut self.wiring.engine {
            engine.prepare(format);
            engine.set_offline(offline);
        }
    }

    /// Plays nothing until it is [started](Self::start) again.
    pub fn stop(&mut self) {
        self.rack = None;
    }

    /// Ends all notes, as after a jump of the song.
    pub fn reset(&mut self) {
        self.notes.clear();
        self.side.clear();
        if let Some(rack) = &mut self.rack {
            rack.panic();
        }
    }

    /// By how many frames everything is late, so that what comes from other plugins is on time. May change at the start
    /// of each block.
    pub fn wait(&mut self) -> u32 {
        self.params.xmod.follow(&mut self.wiring);
        self.wiring.wait.frames()
    }

    /// Takes a note of the host's. Its frame counts from the start of the next block.
    pub fn note(&mut self, note: Note) {
        let when = self.now + u64::from(note.frame()) + u64::from(self.wiring.wait.frames());
        if self.notes.push(when, note).is_err() && self.due.len() < NOTES {
            // Too many to hold back. Early is better than a key that hangs.
            self.due.push(at(note, 0));
        }
    }

    /// Takes a move of a wheel or a controller, like [`note`](Self::note).
    pub fn control(&mut self, frame: u32, controller: Controller, value: f32) {
        let when = self.now + u64::from(frame) + u64::from(self.wiring.wait.frames());
        // If there are thousands of them, one less is not heard.
        self.moves.push(when, (controller, value)).ok();
    }

    /// The notes of the last block for the host, in the order of their frames.
    pub fn host_notes(&self) -> impl Iterator<Item = Note> {
        self.sent.iter().map(|(_, note)| *note)
    }

    /// Plays a block. `side` is the sidechain, if the host has something there. Returns `false` if it was not started.
    /// Never waits or allocates.
    pub fn process(&mut self, song: Song, side: Option<[&[f32]; 2]>, [left, right]: [&mut [f32]; 2]) -> bool {
        let wait = self.wait();
        let Self { params, wiring, due, .. } = self;
        let Some(rack) = &mut self.rack else { return false };
        if params.shared.fetch(&mut self.spent)
            && let Some(package) = &mut self.spent
        {
            rack.load(&mut package.program);
            self.applied = package.seen;
        }
        if params.shared.take_panic() {
            rack.panic();
        }
        let restarts = params.shared.take_restarts();
        (0..SLOTS).filter(|slot| restarts >> slot & 1 == 1).for_each(|slot| rack.restart(slot));
        rack.set_run(params.run.value());
        let controls = self.controls.next(self.now, params.controls(), wait);
        controls.changes(&self.applied, rack);
        self.applied = controls;

        let frames = left.len();
        let end = self.now + frames as u64;
        while due.len() < NOTES
            && let Some((when, note)) = self.notes.pop_before(end)
        {
            due.push(at(note, when.saturating_sub(self.now) as u32));
        }
        while let Some((when, (controller, value))) = self.moves.pop_before(end) {
            rack.control(when.saturating_sub(self.now) as u32, controller, value);
        }
        self.heard.iter_mut().for_each(Vec::clear);
        for i in 0..frames.min(self.heard[0].capacity()) {
            let frame = side.map_or([0.0; 2], |side| side.map(|lane| lane.get(i).copied().unwrap_or(0.0)));
            let late = self.side.next(frame, wait);
            self.heard.iter_mut().zip(late).for_each(|(lane, x)| lane.push(x));
        }
        rack.sidechain(self.heard.each_ref().map(Vec::as_slice));

        let Song { at, tempo, bar } = song;
        let beats_per_frame = tempo / (60.0 * self.rate);
        let place = at.map(|(frame, beats)| {
            let beats = beats.unwrap_or(frame * beats_per_frame) - f64::from(wait) * beats_per_frame;
            Place { frame: frame as i64 - i64::from(wait), beats }
        });
        rack.locate(place, tempo, bar);
        for note in due.iter() {
            rack.note(*note);
        }
        if let Some(engine) = &mut wiring.engine {
            let clock = Clock { song: place.map_or(0.0, |p| p.frame as f64), playing: place.is_some(), tempo };
            engine.notes(clock, frames, |note| rack.note(note));
            engine.render(rack, clock, due, controls.macros, [left, right]);
        } else {
            left.fill(0.0);
            right.fill(0.0);
        }
        due.clear();
        self.now = end;
        self.sent.clear();
        self.sent.extend(rack.host_notes().iter().copied().enumerate().take(SENT));
        // An end and a start in the same frame stay as they came.
        self.sent.sort_unstable_by_key(|(i, note)| (note.frame(), *i));

        if self.until_report <= frames {
            self.telemetry.input_buffer_mut().write(rack, tempo, bar, place.is_some());
            self.telemetry.publish();
            self.until_report = (self.rate / TELEMETRY_HZ) as usize;
        } else {
            self.until_report -= frames;
        }
        true
    }
}
