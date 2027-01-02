//! XMOD's place in the studio, between the host's thread, the audio thread and the project.

use std::sync::{Arc, OnceLock};

use egui::{Rect, Ui, UiBuilder};
use nice_plug::params::persist::PersistentField;
use parking_lot::Mutex;
use zerosize_xmod::{Engine, Format, Modulate, Panel, Ports, Studio, SynthInfo, Wait};
use zerosize_xmod_modules::{Dest, Input, KNOBS, Kind, OUTPUTS, Patch, Rack, Slot, Source};
use zerosize_xmod_ui::Xmod;

/// The output that is not a value but notes.
const NOTES: usize = 5;

/// The inputs of a slot after its knobs.
const CLOCK: usize = KNOBS;
const RESET: usize = KNOBS + 1;
const AUDIO_IN: usize = KNOBS + 2;

const INFO: SynthInfo = SynthInfo { name: "XMOD", version: env!("CARGO_PKG_VERSION") };

static STUDIO: OnceLock<fn() -> Studio> = OnceLock::new();

/// Take part in another studio than this computer's, for the life of the process. For tests,
/// which must not meet the instruments that the user has open.
pub fn use_studio(studio: fn() -> Studio) {
    // The first one stays.
    STUDIO.set(studio).ok();
}

/// The studio that a plugin joins.
#[must_use]
pub fn studio() -> Studio {
    STUDIO.get().map_or_else(zerosize_xmod_link::studio, |s| s())
}

/// What the audio thread needs to take part.
#[derive(Default)]
pub struct Wiring {
    /// None if the one it has goes on.
    pub engine: Option<Box<Engine<Rack>>>,
    /// How long to delay the input: only then are the routes on time.
    pub wait: Wait,
}

/// The place. There is none until the host starts the plugin, so a host that only looks for
/// plugins starts nothing.
#[derive(Clone, Default)]
pub struct Seat(Arc<Inner>);

#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    mail: Mutex<Mail>,
}

#[derive(Default)]
struct State {
    joined: Option<(Panel, Xmod)>,
    /// What the project says, until it is taken over.
    loaded: Option<String>,
    /// Known once the host has started the plugin.
    format: Option<Format>,
    wait: Wait,
    /// The host bounces.
    offline: bool,
    /// What the ports mean at the moment.
    ports: Vec<Port>,
}

/// A port as the other plugins see it. `name` is empty if it means nothing.
#[derive(Clone, PartialEq, Default)]
struct Port {
    id: &'static str,
    group: String,
    name: String,
    bipolar: bool,
}

impl Port {
    fn tell(&self, panel: &Panel) {
        let Self { id, group, name, bipolar } = self;
        // Fails only for ports that there are not, and these are all from the rack's own list.
        if name.is_empty() {
            panel.hide(id);
        } else {
            panel.describe(id, group, name, *bipolar);
        }
    }
}

/// What a knob is called. The user can name those of FORMULA.
#[must_use]
pub fn knob_name(module: &Slot, knob: usize) -> String {
    match module.knob_names.get(knob) {
        Some(own) if module.kind == Kind::Formula && !own.is_empty() => own.clone(),
        _ => module.kind.table().get(knob).map_or("", |(param, _)| param.name).to_owned(),
    }
}

/// What an input is called.
#[must_use]
pub const fn input_name(kind: Kind, input: Input) -> &'static str {
    match (input, kind) {
        (Input::Clock, Kind::Env) => "GATE",
        (Input::Clock, Kind::Math) => "HOLD",
        (Input::Clock, _) => "CLOCK",
        (Input::Reset, _) => "RESET",
        (Input::Sample, Kind::Math) => "VALUE 1",
        (Input::Sample, Kind::Echo) => "VALUE",
        (Input::Sample, Kind::Formula) => "X",
        (Input::Sample, _) => "SAMPLE",
        (Input::Second, _) => "VALUE 2",
        (Input::Third, _) => "VALUE 3",
        (Input::Fourth, _) => "VALUE 4",
    }
}

/// What a route from another plugin can reach in a slot, and what leaves it.
fn ports(patch: &Patch) -> Vec<Port> {
    let group = |slot: usize| {
        let module = patch.slots[slot].as_ref()?;
        Some((module, format!("{} {}", slot + 1, module.name)))
    };
    let sources = Source::ALL.iter().filter_map(|source| {
        let id = Rack::source(*source).shared()?.id.0;
        let (slot, output) = source.slot();
        let Some((module, group)) = group(slot) else { return Some(Port { id, ..Port::default() }) };
        let (kind, names) = (module.kind, module.kind.outputs());
        let name = match output {
            OUTPUTS => "A AS AUDIO".to_owned(),
            NOTES if kind.plays() => "NOTES".to_owned(),
            NOTES => String::new(),
            _ if names[output].len() == 1 => names[output].to_owned(),
            _ => format!("{} {}", ["A", "B", "C", "D"][output], names[output]),
        };
        let bipolar = output != NOTES && kind.is_bipolar(output % OUTPUTS, &module.values);
        Some(Port { id, group, name, bipolar })
    });
    let dests = Dest::ALL.iter().filter_map(|dest| {
        let id = Rack::dest(*dest).shared()?.id.0;
        // The inputs of the matrix always mean the same.
        let (slot, input) = dest.slot()?;
        let Some((module, group)) = group(slot) else { return Some(Port { id, ..Port::default() }) };
        let has = |input| module.kind.inputs().contains(&input);
        let name = match input {
            0..KNOBS => knob_name(module, input),
            CLOCK if has(Input::Clock) => input_name(module.kind, Input::Clock).to_owned(),
            RESET if has(Input::Reset) => "RESET".to_owned(),
            AUDIO_IN if module.kind == Kind::Follow => "AUDIO IN".to_owned(),
            _ => String::new(),
        };
        Some(Port { id, group, name, bipolar: false })
    });
    sources.chain(dests).collect()
}

/// Between the main thread and the audio thread.
#[derive(Default)]
struct Mail {
    wiring: Option<Wiring>,
    /// What the audio thread is done with, for another thread to free.
    spent: Option<Wiring>,
}

impl State {
    /// Take the place that a loaded project remembers, or any. Returns a new engine if it is
    /// another place than before.
    fn take_place(&mut self, studio: impl FnOnce() -> Studio, format: &Format) -> Wiring {
        let loaded = self.loaded.take();
        let stays =
            self.joined.as_ref().is_some_and(|(panel, _)| loaded.as_ref().is_none_or(|saved| panel.restore(saved)));
        let mut engine = None;
        if !stays {
            // The old one leaves first: its id may be the one that the project remembers.
            self.joined = None;
            let (mut new, panel) = studio().join::<Rack>(&INFO, loaded.as_deref());
            if let Some(problem) = panel.problem() {
                nice_plug::nice_log!("XMOD: {problem}");
            }
            // Keys from other plugins, which play like those of the host.
            panel.accept_notes();
            self.ports.iter().for_each(|port| port.tell(&panel));
            new.prepare(*format);
            new.set_offline(self.offline);
            engine = Some(Box::new(new));
            self.joined = Some((panel.clone(), Xmod::new(panel)));
        }
        let wait = self.joined.as_ref().map(|(panel, _)| panel.wait(format)).unwrap_or_default();
        self.wait = wait.clone();
        Wiring { engine, wait }
    }
}

impl Seat {
    /// Each time the host starts the plugin. Not from the audio thread.
    pub fn prepare(&self, studio: impl FnOnce() -> Studio, format: Format, offline: bool) {
        let mut state = self.0.state.lock();
        state.format = Some(format);
        state.offline = offline;
        let wiring = state.take_place(studio, &format);
        self.post(wiring);
    }

    fn post(&self, new: Wiring) {
        let mut mail = self.0.mail.lock();
        let spent = mail.spent.take();
        let waiting = mail.wiring.take().and_then(|old| old.engine);
        // An engine that was never fetched still counts, unless there is a newer one.
        let (engine, unused) = match new.engine {
            Some(engine) => (Some(engine), waiting),
            None => (waiting, None),
        };
        mail.wiring = Some(Wiring { engine, wait: new.wait });
        drop(mail);
        // Freed here, while the audio thread can have the lock.
        drop((spent, unused));
    }

    /// Bring `mine` up to date (audio thread). Never waits, allocates or frees.
    pub fn follow(&self, mine: &mut Wiring) {
        let Some(mut mail) = self.0.mail.try_lock() else {
            return;
        };
        if let Some(new) = mail.wiring.take() {
            // `post` took what was spent before, so nothing is overwritten here.
            mail.spent = Some(Wiring {
                engine: new.engine.and_then(|engine| mine.engine.replace(engine)),
                wait: std::mem::replace(&mut mine.wait, new.wait),
            });
        }
    }

    /// Once the plugin has its place.
    #[must_use]
    pub fn panel(&self) -> Option<Panel> {
        let state = self.0.state.lock();
        state.joined.as_ref().map(|(panel, _)| panel.clone())
    }

    /// Tells the other plugins what is in the slots of `patch`.
    pub fn describe(&self, patch: &Patch) {
        let mut state = self.0.state.lock();
        let new = ports(patch);
        let old = std::mem::replace(&mut state.ports, new);
        if let Some((panel, _)) = &state.joined {
            let known = |port: &Port| old.iter().any(|old| old == port);
            state.ports.iter().filter(|port| !known(port)).for_each(|port| port.tell(panel));
        }
    }

    /// How many frames our input waits for those that modulate us.
    #[must_use]
    pub fn wait(&self) -> u32 {
        self.0.state.lock().wait.frames()
    }

    /// Goes back one step on the page. Returns whether there was one.
    #[allow(clippy::must_use_candidate)]
    pub fn undo(&self) -> bool {
        self.panel().is_some_and(|panel| panel.undo())
    }

    /// Draw the readouts of the page's header.
    pub fn readouts(&self, ui: &mut Ui) {
        if let Some((_, page)) = &self.0.state.lock().joined {
            page.readouts(ui);
        }
    }

    /// Draw the buttons of the page's header.
    pub fn tools(&self, ui: &mut Ui) {
        if let Some((_, page)) = &self.0.state.lock().joined {
            page.tools(ui);
        }
    }

    /// Draw the page.
    pub fn show(&self, ui: &mut Ui, at: Rect) {
        match &mut self.0.state.lock().joined {
            Some((_, page)) => page.show(ui, at),
            None => {
                zerosize_ui::body(
                    &mut ui.new_child(UiBuilder::new().max_rect(at)),
                    "XMOD starts when the host starts the plugin.",
                );
            }
        }
    }
}

/// The host saves the id, the name and the routes with the project.
impl PersistentField<'_, String> for Seat {
    fn set(&self, saved: String) {
        if saved.is_empty() {
            // Saved before there was a place: it says nothing about routes.
            return;
        }
        let mut state = self.0.state.lock();
        state.loaded = Some(saved);
        // A host may load a project after it has started the plugin, and says no more then.
        if let Some(format) = state.format {
            let wiring = state.take_place(studio, &format);
            self.post(wiring);
        }
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&String) -> R,
    {
        let state = self.0.state.lock();
        // What was not taken over yet is newer than what there is.
        let joined = || state.joined.as_ref().map(|(panel, _)| panel.save());
        f(&state.loaded.clone().or_else(joined).unwrap_or_default())
    }
}
