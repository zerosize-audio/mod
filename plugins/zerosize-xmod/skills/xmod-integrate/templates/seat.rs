//! The synth's place in the studio, between the host's thread, the renderer and the project.
//!
//! - The plugin calls [`Seat::prepare`] when the host sets the sample rate, not when it is created: hosts also create
//!   plugins just to look at them.
//! - The plugin gives [`Seat::load`] what the project says, and saves [`Seat::save`] with it.
//! - The renderer owns a [`Renderer`] and uses it instead of calling the synth.
//! - The editor keeps its page only as long as the seat stays the same: see `page.md`.

use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};

use zerosize_xmod::{Clock, Engine, Format, Modulate, Note, Panel, Studio, SynthInfo, Wait};

/// What the renderer needs to take part.
enum Wiring<M: Modulate> {
    Join(Box<Engine<M>>),
    Format(Format),
}

pub struct Seat<M: Modulate> {
    info: SynthInfo,
    /// Read without waiting on the render thread.
    to_renderer: mpsc::Sender<Wiring<M>>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    panel: Option<Panel>,
    /// What the project says, until the synth takes its place.
    loaded: Option<String>,
}

impl<M: Modulate> Seat<M> {
    pub fn new(info: SynthInfo) -> (Self, Renderer<M>) {
        let (to_renderer, wiring) = mpsc::channel();
        let renderer = Renderer { wiring, engine: None, format: None };
        (Self { info, to_renderer, state: Mutex::default() }, renderer)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the synth's place, or goes back to the one that a project remembers. Call it every time the host sets up
    /// audio. `studio` is `zerosize_xmod_link::studio` in a plugin, and `Studio::loopback` in a test.
    pub fn prepare(&self, studio: impl FnOnce() -> Studio, format: Format) {
        let mut state = self.state();
        let loaded = state.loaded.take();
        let stays = state.panel.as_ref().is_some_and(|panel| loaded.as_ref().is_none_or(|saved| panel.restore(saved)));
        if !stays {
            // The old one leaves first: its id may be the one that the project remembers.
            state.panel = None;
            let (engine, panel) = studio().join(&self.info, loaded.as_deref());
            state.panel = Some(panel);
            self.to_renderer.send(Wiring::Join(Box::new(engine))).ok();
        }
        self.to_renderer.send(Wiring::Format(format)).ok();
    }

    /// The host has loaded a project or preset. It takes effect with the next [`Self::prepare`], so call that too if the
    /// host does not.
    pub fn load(&self, saved: String) {
        self.state().loaded = Some(saved);
    }

    /// For the project. `None` before the synth has a place: then save nothing.
    pub fn save(&self) -> Option<String> {
        let state = self.state();
        // A project that was not taken over yet is newer than what the synth has.
        state.loaded.clone().or_else(|| state.panel.as_ref().map(Panel::save))
    }

    /// The synth leaves the studio when the last clone of this is dropped, so nobody may keep one.
    pub fn panel(&self) -> Option<Panel> {
        self.state().panel.clone()
    }

    /// How long the plugin has to delay its input: see `timing.md`. Ask after every [`Self::prepare`] and give it to the
    /// audio thread, which must not wait for the lock here.
    pub fn wait(&self) -> Wait {
        self.state().panel.as_ref().map(Panel::wait).unwrap_or_default()
    }
}

/// Renders the synth, connected once there is something to connect to.
pub struct Renderer<M: Modulate> {
    wiring: mpsc::Receiver<Wiring<M>>,
    engine: Option<Box<Engine<M>>>,
    format: Option<Format>,
}

impl<M: Modulate> Renderer<M> {
    /// Takes over what the seat has set up. Allocates: call it where the renderer may do that, which is a worker's loop,
    /// or the host's call that sets up audio right after [`Seat::prepare`].
    pub fn follow(&mut self) {
        while let Ok(wiring) = self.wiring.try_recv() {
            match wiring {
                Wiring::Join(engine) => self.engine = Some(engine),
                Wiring::Format(format) => self.format = Some(format),
            }
            if let (Some(engine), Some(format)) = (&mut self.engine, self.format) {
                engine.prepare(format);
            }
        }
    }

    /// `plain` is how the plugin rendered before it had XMOD.
    pub fn render(
        &mut self,
        synth: &mut M,
        clock: Clock,
        notes: &[Note],
        macros: [f32; 4],
        [left, right]: [&mut [f32]; 2],
        plain: impl FnOnce(&mut M, [&mut [f32]; 2]),
    ) {
        match &mut self.engine {
            Some(engine) if self.format.is_some() => engine.render(synth, clock, notes, macros, [left, right]),
            _ => plain(synth, [left, right]),
        }
    }
}
