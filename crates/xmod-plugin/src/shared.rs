//! What the window, the host and the audio thread share.
//!
//! The patch lives behind a lock that the audio thread never takes. Every change is compiled and handed over in a box;
//! what the audio thread does comes back through a triple buffer.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use parking_lot::{Mutex, RwLock};
use triple_buffer::{Input, Output, triple_buffer};
use zerosize_xmod_modules::{KNOBS, OUTPUTS, Patch, Program, Rack, SLOTS};

use crate::params::Controls;

/// A compiled patch on its way to the audio thread.
pub struct Package {
    /// The patch.
    pub program: Box<Program>,
    /// What the host's parameters were. Those that the change itself moves may arrive later, so that only what differs
    /// from this counts.
    pub seen: Controls,
}

/// How things are, for the window.
#[derive(Clone, Copy, Default, Debug)]
pub struct Telemetry {
    /// Where the song is, in quarter notes.
    pub beat: f64,
    /// Beats per minute.
    pub tempo: f64,
    /// The length of a bar in quarter notes.
    pub bar: f64,
    /// Whether the host's song plays.
    pub playing: bool,
    /// The outputs of all slots.
    pub outputs: [[f32; OUTPUTS]; SLOTS],
    /// The knobs of all slots, with what moves them.
    pub heard: [[f32; KNOBS]; SLOTS],
    /// Where the patterns are.
    pub steps: [Option<u8>; SLOTS],
}

impl Telemetry {
    /// Asks `rack`. Never waits or allocates.
    pub fn write(&mut self, rack: &Rack, tempo: f64, bar: f64, playing: bool) {
        *self = Self {
            beat: rack.beat(),
            tempo,
            bar,
            playing,
            outputs: std::array::from_fn(|slot| rack.outputs(slot).unwrap_or_default()),
            heard: std::array::from_fn(|slot| std::array::from_fn(|k| rack.heard(slot, k).unwrap_or(0.0))),
            steps: std::array::from_fn(|slot| rack.step(slot).map(|step| step as u8)),
        };
    }
}

/// Between the threads that edit and the one that plays.
#[derive(Default)]
struct Mail {
    new: Option<Box<Package>>,
    /// What the audio thread is done with.
    spent: Option<Box<Package>>,
}

/// The patch and what belongs to it.
pub struct Shared {
    patch: RwLock<Patch>,
    mail: Mutex<Mail>,
    telemetry: Mutex<Output<Telemetry>>,
    panic: AtomicBool,
    /// Counts patches that came from the host, so that an open window forgets what it knows.
    loads: AtomicU32,
}

impl Shared {
    /// An empty patch, and the audio thread's end of the telemetry.
    #[must_use]
    pub fn new() -> (Self, Input<Telemetry>) {
        let (input, output) = triple_buffer(&Telemetry { tempo: 120.0, bar: 4.0, ..Telemetry::default() });
        let shared = Self {
            patch: RwLock::default(),
            mail: Mutex::default(),
            telemetry: Mutex::new(output),
            panic: AtomicBool::new(false),
            loads: AtomicU32::new(0),
        };
        (shared, input)
    }

    /// The patch as it was edited last.
    #[must_use]
    pub fn patch(&self) -> Patch {
        self.patch.read().clone()
    }

    /// Replaces the patch and sends it to the audio thread. `seen` is what the host's parameters are now.
    pub(crate) fn store(&self, patch: Patch, seen: &Controls) {
        let package = Box::new(Package { program: Box::new(Program::new(&patch)), seen: *seen });
        let mut place = self.patch.write();
        *place = patch;
        // Still under the lock, so that packages leave in the order of the changes.
        let mut mail = self.mail.lock();
        let old = (mail.new.replace(package), mail.spent.take());
        drop(mail);
        // Freed here, while the audio thread can have the mail.
        drop((place, old));
    }

    /// Fetches the newest package into `mine` (audio thread), and leaves the one that was there for another thread to
    /// free. Returns whether there was one. Never waits, allocates or frees.
    pub(crate) fn fetch(&self, mine: &mut Option<Box<Package>>) -> bool {
        let Some(mut mail) = self.mail.try_lock() else { return false };
        // What is spent goes back as soon as there is room.
        if mail.spent.is_none() {
            mail.spent = mine.take();
        }
        if mine.is_some() || mail.new.is_none() {
            return false;
        }
        *mine = mail.new.take();
        true
    }

    /// The newest from the audio thread.
    #[must_use]
    pub fn telemetry(&self) -> Telemetry {
        *self.telemetry.lock().read()
    }

    /// Ends all notes with the next block.
    pub fn panic(&self) {
        self.panic.store(true, Ordering::Release);
    }

    pub(crate) fn take_panic(&self) -> bool {
        self.panic.load(Ordering::Acquire) && self.panic.swap(false, Ordering::AcqRel)
    }

    /// Takes a patch from the host's project.
    pub(crate) fn load(&self, patch: Patch) {
        // The host sets the knobs by itself. Until then, the patch has them.
        let seen = Controls { macros: [f32::NAN; _], knobs: [[f32::NAN; _]; _] };
        self.store(patch, &seen);
        self.loads.fetch_add(1, Ordering::Relaxed);
    }

    /// How many patches came from the host.
    #[must_use]
    pub fn loads(&self) -> u32 {
        self.loads.load(Ordering::Relaxed)
    }

    /// What a knob's value means with the module that is there.
    #[must_use]
    pub fn text(&self, slot: usize, knob: usize, x: f32) -> String {
        let patch = self.patch.read();
        let module = patch.slots[slot].as_ref();
        let span = module.and_then(|m| m.kind.span(knob, &m.values));
        span.map_or_else(|| "-".to_owned(), |span| span.text(x))
    }

    /// The value that a text means.
    #[must_use]
    pub fn typed(&self, slot: usize, knob: usize, text: &str) -> Option<f32> {
        let patch = self.patch.read();
        let module = patch.slots[slot].as_ref()?;
        module.kind.span(knob, &module.values)?.read(text)
    }
}
