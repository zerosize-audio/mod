//! What the window, the host and the audio thread share.
//!
//! The patch lives behind a lock that the audio thread never takes. Every change is compiled and handed over in a box;
//! what the audio thread does comes back through a triple buffer.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use parking_lot::{Mutex, RwLock};
use triple_buffer::{Input, Output, triple_buffer};
use zerosize_xmod_modules::{Controller, KNOBS, OUTPUTS, Patch, Program, Rack, SLOTS, Scale, Sound};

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
#[derive(Clone, Copy, Debug)]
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
    /// The notes that each slot holds, a bit for each key.
    pub held: [u128; SLOTS],
    /// The keys of the host's that are held.
    pub keys: u128,
    /// What each FOLLOW hears.
    pub sounds: [Option<Sound>; SLOTS],
    /// The wheel, the pressure, and all controllers.
    pub bend: f32,
    /// From 0 to 1.
    pub pressure: f32,
    /// From 0 to 1, by their numbers.
    pub controllers: [f32; 128],
    /// The controller that was moved last, with a number that changes each time.
    pub moved: Option<(u32, Controller)>,
    /// The scale as it is now.
    pub scale: Scale,
    /// What NEW SEED EVERY has come to.
    pub section: u64,
}

impl Default for Telemetry {
    fn default() -> Self {
        Self {
            beat: 0.0,
            tempo: 120.0,
            bar: 4.0,
            playing: false,
            outputs: Default::default(),
            heard: Default::default(),
            steps: Default::default(),
            held: Default::default(),
            keys: 0,
            sounds: Default::default(),
            bend: 0.0,
            pressure: 0.0,
            controllers: [0.0; 128],
            moved: None,
            scale: Scale::new(0, 0),
            section: 0,
        }
    }
}

impl Telemetry {
    /// Where a controller stands.
    #[must_use]
    pub fn controller(&self, controller: Controller) -> f32 {
        match controller {
            Controller::Bend => self.bend,
            Controller::Pressure => self.pressure,
            Controller::Cc(n) => self.controllers[usize::from(n) % 128],
        }
    }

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
            held: std::array::from_fn(|slot| rack.held(slot)),
            keys: rack.host_keys(),
            sounds: std::array::from_fn(|slot| rack.sound(slot)),
            bend: rack.controller(Controller::Bend),
            pressure: rack.controller(Controller::Pressure),
            controllers: std::array::from_fn(|n| rack.controller(Controller::Cc(n as u8))),
            moved: rack.moved(),
            scale: rack.scale(),
            section: rack.section(),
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
    /// Slots that start again, a bit for each.
    restarts: AtomicU32,
    /// Counts patches that came from the host, so that an open window forgets what it knows.
    loads: AtomicU32,
}

impl Shared {
    /// An empty patch, and the audio thread's end of the telemetry.
    #[must_use]
    pub fn new() -> (Self, Input<Telemetry>) {
        let (input, output) = triple_buffer(&Telemetry::default());
        let shared = Self {
            patch: RwLock::default(),
            mail: Mutex::default(),
            telemetry: Mutex::new(output),
            panic: AtomicBool::new(false),
            restarts: AtomicU32::new(0),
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

    /// Starts a slot again with the next block. KEYS lets go of all keys.
    pub fn restart(&self, slot: usize) {
        self.restarts.fetch_or(1 << slot, Ordering::AcqRel);
    }

    pub(crate) fn take_restarts(&self) -> u32 {
        if self.restarts.load(Ordering::Acquire) == 0 { 0 } else { self.restarts.swap(0, Ordering::AcqRel) }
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
