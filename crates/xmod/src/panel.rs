//! The half of an instance that stays with the plugin and its editor: who is there, what is connected, what is saved.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    error::Error,
    fmt,
    marker::PhantomData,
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

use crate::{
    Card, Curve, DestCard, Edit, Engine, From, InstanceId, Modulate, Ports, Rate, Route, RouteId, SourceCard, To,
    builtin,
    input::Line,
    link::Link,
    loopback::Loopback,
    output::Publisher,
    plan::{Exchange, Input, Meter, Output, Plan, RouteState},
    route::Saved,
};

/// Lanes that one instance can publish at the same time.
pub const MAX_LANES: usize = 64;
/// Lanes that one instance can listen to, and routes that it can store.
pub const MAX_ROUTES: usize = 256;

/// The name and version of a synth.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SynthInfo {
    /// Such as `VXT`.
    pub name: &'static str,
    /// The plugin's version.
    pub version: &'static str,
}

/// All instances that can reach each other.
#[derive(Clone)]
pub struct Studio {
    link: Arc<dyn Link>,
    automatic: bool,
}

impl Studio {
    /// A studio on this link. Every instance looks after itself on a thread of its own.
    #[must_use]
    pub fn new(link: impl Link) -> Self {
        Self { link: Arc::new(link), automatic: true }
    }

    /// A studio within this process, for tests: nothing happens until [`Panel::tick`] is called.
    #[must_use]
    pub fn loopback() -> Self {
        Self { link: Arc::new(Loopback::default()), automatic: false }
    }

    /// Adds an instance. `saved` is what [`Panel::save`] returned when the project was saved.
    ///
    /// If the saved id belongs to an instance that is running, this is a copy of it: it gets an id of its own.
    #[must_use]
    pub fn join<M: Modulate>(&self, info: &SynthInfo, saved: Option<&str>) -> (Engine<M>, Panel) {
        let saved = saved.and_then(Saved::parse);
        let fresh = || loop {
            let id = InstanceId::random();
            if self.link.claim(id).is_ok() {
                break id;
            }
        };
        let (id, copied_from) = match &saved {
            Some(s) if self.link.claim(s.id).is_ok() => (s.id, None),
            Some(s) => (fresh(), Some(s.id)),
            None => (fresh(), None),
        };
        let (mut routes, mut amounts, name) = saved.map_or_else(Default::default, |s| (s.routes, s.amounts, s.name));
        routes.truncate(MAX_ROUTES);
        for route in &mut routes {
            let old = route.id;
            *route = route.clone().sanitized();
            if let Some(original) = copied_from {
                *route = route.clone().moved(original, id);
                if let Some(amount) = amounts.remove(&old) {
                    amounts.insert(route.id, amount);
                }
            }
        }
        routes.retain(|r| r.keeper() == Some(id));
        let name = if name.is_empty() || copied_from.is_some() { self.free_name(info.name) } else { name };

        let own = M::Source::ALL.iter().map(|s| M::source(*s).shared());
        let sources = own.chain(builtin::INFOS.map(Some)).map(|i| i.as_ref().map(SourceCard::from)).collect();
        let dests = M::Dest::ALL.iter().map(|d| M::dest(*d).shared().as_ref().map(DestCard::from)).collect();
        let exchange = Arc::new(Exchange::default());
        let engine = Engine::new(Arc::clone(&exchange));
        let state = State {
            name,
            synth: *info,
            sources,
            dests,
            routes,
            amounts,
            mute_all: false,
            card: None,
            inputs: HashMap::new(),
            outputs: BTreeMap::new(),
            next_key: 0,
            signature: Vec::new(),
            waiting: Vec::new(),
        };
        let inner = Arc::new(Inner { id, link: Arc::clone(&self.link), exchange, state: Mutex::new(state) });
        let panel = Panel(inner);
        panel.tick();
        if self.automatic {
            let instance = Arc::downgrade(&panel.0);
            let watch = move || {
                while let Some(inner) = instance.upgrade() {
                    Panel(inner).tick();
                    std::thread::sleep(Duration::from_millis(15));
                }
            };
            // Without the thread the synth still plays, only its routes do not change.
            drop(std::thread::Builder::new().name("xmod".into()).spawn(watch));
        }
        (engine, panel)
    }

    fn free_name(&self, synth: &str) -> String {
        let taken: BTreeSet<String> = self.link.cards().iter().map(|c| c.name.clone()).collect();
        let mut names = (1..=taken.len() + 1).map(|n| format!("{synth} {n}"));
        names.find(|name| !taken.contains(name)).unwrap_or_default()
    }
}

/// Why two ports could not be connected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConnectError {
    /// ALL to ALL is not offered.
    AllToAll,
    /// The synth that would store the route is not running.
    NotRunning,
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AllToAll => "a route from ALL to ALL is not possible",
            Self::NotRunning => "the synth that would keep this route is not running",
        })
    }
}

impl Error for ConnectError {}

/// How one source of a route is doing at this synth.
#[derive(Clone, PartialEq, Debug)]
pub struct RouteStatus {
    /// The synth that sends.
    pub source: InstanceId,
    /// The destination here.
    pub dest: String,
    /// Is it working?
    pub state: RouteState,
    /// How late the source is heard, in host frames.
    pub delay: u32,
    /// How far it moves the destination, in the destination's unit.
    pub level: f32,
}

/// Identifies a lane that is read for a destination.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Wire {
    route: RouteId,
    source: InstanceId,
    port: String,
    serial: u64,
    dest: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Setting {
    gain: f32,
    curve: Curve,
    bipolar: bool,
    control: bool,
    extra_ms: f32,
}

/// Where a handle is: in a plan that was sent, or already in the engine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    New,
    Sent,
    Engine,
}

struct Wired {
    key: u64,
    place: Place,
    setting: Setting,
    meter: Arc<Meter>,
    /// Fading out since this frame and this moment.
    leaving: Option<(u64, Instant)>,
}

struct State {
    name: String,
    synth: SynthInfo,
    /// By index. `None` is not shared.
    sources: Vec<Option<SourceCard>>,
    dests: Vec<Option<DestCard>>,
    routes: Vec<Route>,
    amounts: BTreeMap<RouteId, f32>,
    mute_all: bool,
    card: Option<Arc<Card>>,
    inputs: HashMap<Wire, Wired>,
    /// By index of the source.
    outputs: BTreeMap<usize, (u64, Place)>,
    next_key: u64,
    signature: Vec<(u64, Option<Setting>)>,
    /// Lanes that do not exist yet.
    waiting: Vec<(RouteId, InstanceId, usize)>,
}

struct Inner {
    id: InstanceId,
    link: Arc<dyn Link>,
    exchange: Arc<Exchange>,
    state: Mutex<State>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.link.leave(self.id);
    }
}

/// Belongs to the plugin and its editor. Clones are the same instance.
///
/// The instance leaves the studio when the last clone is dropped.
#[derive(Clone)]
pub struct Panel(Arc<Inner>);

impl Panel {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// This instance's unique id.
    #[must_use]
    pub fn id(&self) -> InstanceId {
        self.0.id
    }

    /// The name the user sees.
    #[must_use]
    pub fn name(&self) -> String {
        self.state().name.clone()
    }

    /// Everything to keep in the plugin's saved state.
    #[must_use]
    pub fn save(&self) -> String {
        let s = self.state();
        let saved = Saved {
            format: Saved::FORMAT,
            id: self.0.id,
            name: s.name.clone(),
            routes: s.routes.clone(),
            amounts: s.amounts.clone(),
        };
        serde_json::to_string(&saved).unwrap_or_default()
    }

    /// Every running instance with its ports and routes, this one included, sorted by name.
    #[must_use]
    pub fn instances(&self) -> Vec<Arc<Card>> {
        let mut cards = self.0.link.cards();
        cards.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
        cards
    }

    /// Every route in the studio.
    #[must_use]
    pub fn routes(&self) -> Vec<Route> {
        self.instances().iter().flat_map(|c| c.routes.clone()).collect()
    }

    /// Connects any two synths, or one and all. Neither has to be this one.
    ///
    /// # Errors
    ///
    /// If the route is not possible.
    pub fn connect(&self, from: From, to: To, depth: f32) -> Result<RouteId, ConnectError> {
        let route = Route::new(from, to, depth);
        let id = route.id;
        self.put(route).map(|()| id)
    }

    /// Adds a route, or replaces the one with the same id.
    ///
    /// # Errors
    ///
    /// If the route is not possible.
    pub fn put(&self, route: Route) -> Result<(), ConnectError> {
        let keeper = route.keeper().ok_or(ConnectError::AllToAll)?;
        if !self.0.link.cards().iter().any(|c| c.id == keeper) {
            return Err(ConnectError::NotRunning);
        }
        self.edit(keeper, Edit::Put(route));
        Ok(())
    }

    /// Removes a route, wherever it is stored.
    pub fn remove(&self, route: RouteId) {
        for card in self.0.link.cards().iter().filter(|c| c.routes.iter().any(|r| r.id == route)) {
            self.edit(card.id, Edit::Remove(route));
        }
    }

    /// Sets how much of a route to ALL reaches one synth. 1 is all of it, and it may be negative.
    pub fn set_amount(&self, synth: InstanceId, route: RouteId, amount: f32) {
        self.edit(synth, Edit::Amount(route, amount));
    }

    /// Renames an instance.
    pub fn rename(&self, synth: InstanceId, name: &str) {
        self.edit(synth, Edit::Rename(name.to_owned()));
    }

    /// Silences every route of the studio, or stops doing so.
    pub fn mute_all(&self, mute: bool) {
        self.state().mute_all = mute;
        self.tick();
    }

    /// How a route is doing at this synth. Empty if it does not end here.
    #[must_use]
    pub fn status(&self, route: RouteId) -> Vec<RouteStatus> {
        let s = self.state();
        let dest = |i: usize| s.dests[i].as_ref().map(|d| d.id.clone()).unwrap_or_default();
        let wired = s.inputs.iter().filter(|(w, i)| w.route == route && i.leaving.is_none()).map(|(w, i)| {
            let (state, delay, level) = i.meter.get();
            RouteStatus { source: w.source, dest: dest(w.dest), state, delay, level }
        });
        let waiting = s.waiting.iter().filter(|w| w.0 == route).map(|w| RouteStatus {
            source: w.1,
            dest: dest(w.2),
            state: RouteState::Waiting,
            delay: 0,
            level: 0.0,
        });
        wired.chain(waiting).collect()
    }

    fn edit(&self, synth: InstanceId, edit: Edit) {
        if synth == self.0.id {
            self.state().apply(synth, edit);
            self.tick();
        } else {
            self.0.link.post(synth, edit);
        }
    }

    /// Does the background work once: takes edits, looks for the others, opens and closes lanes. Only needed with
    /// [`Studio::loopback`]. Never call it on the audio thread.
    pub fn tick(&self) {
        let mut state = self.state();
        for edit in self.0.link.inbox(self.0.id) {
            state.apply(self.0.id, edit);
        }
        state.update(&self.0);
    }
}

impl State {
    /// Edits come from other plugins. Nothing in them is trusted.
    fn apply(&mut self, id: InstanceId, edit: Edit) {
        match edit {
            Edit::Put(route) if route.keeper() == Some(id) => {
                let route = route.sanitized();
                if let Some(old) = self.routes.iter_mut().find(|r| r.id == route.id) {
                    *old = route;
                } else if self.routes.len() < MAX_ROUTES {
                    self.routes.push(route);
                }
            }
            Edit::Remove(route) => self.routes.retain(|r| r.id != route),
            Edit::Amount(route, amount) if amount.is_finite() && self.amounts.len() < 4096 => {
                self.amounts.insert(route, amount.clamp(-1.0, 1.0));
            }
            Edit::Put(_) | Edit::Amount(..) => {}
            Edit::Rename(name) => {
                let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
                if !name.trim().is_empty() {
                    name.trim().clone_into(&mut self.name);
                }
            }
        }
    }

    fn key(&mut self) -> u64 {
        self.next_key += 1;
        self.next_key
    }

    fn make_card(&self, id: InstanceId) -> Card {
        Card {
            id,
            name: self.name.clone(),
            synth: self.synth.name.into(),
            version: self.synth.version.into(),
            sources: self.sources.iter().flatten().cloned().collect(),
            dests: self.dests.iter().flatten().cloned().collect(),
            routes: self.routes.clone(),
            amounts: self.amounts.clone(),
            listens: Vec::new(),
            lanes_full: false,
            mute_all: self.mute_all,
        }
    }

    fn update(&mut self, inner: &Inner) {
        let mut card = self.make_card(inner.id);
        let mut cards: Vec<Arc<Card>> = inner.link.cards().into_iter().filter(|c| c.id != inner.id).collect();
        cards.push(Arc::new(card.clone()));
        cards.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));

        let desired = self.desired(inner, &cards);
        let changed = self.settle_inputs(inner, desired, &mut card);
        card.amounts.clone_from(&self.amounts);
        let new_lanes = self.settle_outputs(inner, &cards, &mut card);
        self.send_plan(inner, changed, new_lanes);

        if self.card.as_deref() != Some(&card) {
            let card = Arc::new(card);
            self.card = Some(Arc::clone(&card));
            inner.link.publish(card);
        }
    }

    /// Every lane that should move a destination of this synth. The serial is 0 while the lane does not exist.
    fn desired(&mut self, inner: &Inner, cards: &[Arc<Card>]) -> Vec<(Wire, Setting)> {
        let me = inner.id;
        let silent = cards.iter().any(|c| c.mute_all);
        let mut wires = Vec::new();
        for (keeper, route) in cards.iter().flat_map(|c| c.routes.iter().map(move |r| (c.id, r))) {
            let is_mine: Box<dyn Fn(&DestCard) -> bool> = match &route.to {
                To::Port { instance, port } if *instance == me && keeper == me => Box::new(move |d| d.id == *port),
                To::All(role) => Box::new(move |d| d.role == Some(*role)),
                To::Port { .. } => continue,
            };
            let mut amount = 1.0;
            let mut extra_ms = 0.0;
            if let (From::Port { instance, .. }, To::All(role)) = (&route.from, &route.to) {
                let takes_part = |c: &&Arc<Card>| {
                    (c.id != *instance || route.include_self) && c.dests.iter().any(|d| d.role == Some(*role))
                };
                let Some(rank) = cards.iter().filter(takes_part).position(|c| c.id == me) else { continue };
                extra_ms = rank as f32 * route.spread_ms;
                amount = match self.amounts.get(&route.id) {
                    Some(amount) => *amount,
                    None if route.new_synths_join => *self.amounts.entry(route.id).or_insert(1.0),
                    None => 0.0,
                };
            }
            if amount == 0.0 {
                continue;
            }
            let sources: Vec<(InstanceId, &SourceCard)> = match &route.from {
                From::Port { instance, port } => {
                    let card = cards.iter().filter(|c| c.id == *instance);
                    card.filter_map(|c| Some((c.id, c.sources.iter().find(|s| s.id == *port)?))).collect()
                }
                From::All(role) => {
                    let others = cards.iter().filter(|c| c.id != me);
                    others.filter_map(|c| Some((c.id, c.sources.iter().find(|s| s.role == Some(*role))?))).collect()
                }
            };
            let dests = self.dests.iter().enumerate().filter_map(|(i, d)| Some((i, d.as_ref()?)));
            for (dest, info) in dests.filter(|(_, d)| is_mine(d)) {
                for (source, card) in &sources {
                    let gain = if silent || route.muted { 0.0 } else { route.depth * amount };
                    let setting = Setting {
                        gain: gain.clamp(-info.max_depth, info.max_depth),
                        curve: route.curve,
                        bipolar: card.bipolar,
                        control: card.rate == Rate::Control,
                        extra_ms,
                    };
                    let serial = inner.link.lane_serial(*source, &card.id).unwrap_or(0);
                    let wire = Wire { route: route.id, source: *source, port: card.id.clone(), serial, dest };
                    wires.push((wire, setting));
                }
            }
        }
        wires.truncate(MAX_ROUTES);
        wires
    }

    /// Compares what is wired with what should be. Returns whether a new plan is needed.
    fn settle_inputs(&mut self, inner: &Inner, desired: Vec<(Wire, Setting)>, card: &mut Card) -> bool {
        let mut listens = BTreeSet::new();
        let mut present = BTreeSet::new();
        self.waiting.clear();
        for (wire, setting) in desired {
            listens.insert((wire.source, wire.port.clone()));
            if wire.serial == 0 {
                self.waiting.push((wire.route, wire.source, wire.dest));
                continue;
            }
            let key = if let Some(wired) = self.inputs.get_mut(&wire) {
                (wired.setting, wired.leaving) = (setting, None);
                wired.key
            } else {
                let key = self.key();
                let wired = Wired { key, place: Place::New, setting, meter: Arc::default(), leaving: None };
                self.inputs.insert(wire, wired);
                key
            };
            present.insert(key);
        }
        // What is no longer wanted fades out before it goes.
        let frames = inner.exchange.frames.load(Relaxed);
        self.inputs.retain(|wire, wired| {
            if present.contains(&wired.key) {
                return true;
            }
            let (frame, moment) = *wired.leaving.get_or_insert_with(|| (frames, Instant::now()));
            wired.setting.gain = 0.0;
            let gone = frames > frame + 9600 || moment.elapsed() > Duration::from_secs(1) || wired.place == Place::New;
            if !gone {
                listens.insert((wire.source, wire.port.clone()));
            }
            !gone
        });
        card.listens = listens.into_iter().collect();
        let mut signature: Vec<_> = self.inputs.values().map(|w| (w.key, Some(w.setting))).collect();
        signature.sort_by_key(|(key, _)| *key);
        let changed = signature != self.signature;
        self.signature = signature;
        changed
    }

    /// Opens a lane for every source that somebody listens to. Returns new lanes, and whether the set has changed.
    fn settle_outputs(
        &mut self,
        inner: &Inner,
        cards: &[Arc<Card>],
        card: &mut Card,
    ) -> (HashMap<u64, Publisher>, bool) {
        let others = cards.iter().filter(|c| c.id != inner.id).flat_map(|c| &c.listens);
        let wanted: BTreeSet<&str> =
            others.chain(&card.listens).filter(|(id, _)| *id == inner.id).map(|(_, port)| port.as_str()).collect();
        let index = |port: &str| self.sources.iter().position(|s| s.as_ref().is_some_and(|s| s.id == port));
        let wanted: BTreeSet<usize> = wanted.into_iter().filter_map(index).collect();

        let before = self.outputs.len();
        self.outputs.retain(|source, _| wanted.contains(source));
        let mut changed = before != self.outputs.len();
        let mut new = HashMap::new();
        for source in wanted {
            if self.outputs.contains_key(&source) {
                continue;
            }
            if self.outputs.len() >= MAX_LANES {
                card.lanes_full = true;
                break;
            }
            let Some(info) = &self.sources[source] else { continue };
            if let Ok(writer) = inner.link.create_lane(inner.id, &info.id, info.rate) {
                let key = self.key();
                new.insert(key, Publisher::new(writer));
                self.outputs.insert(source, (key, Place::New));
                changed = true;
            }
        }
        (new, changed)
    }

    fn send_plan(&mut self, inner: &Inner, inputs_changed: bool, lanes: (HashMap<u64, Publisher>, bool)) {
        let (mut publishers, outputs_changed) = lanes;
        if !inputs_changed && !outputs_changed {
            inner.exchange.collect();
            return;
        }
        // Either the engine has the last plan by now, or we get it back with everything in it.
        let mut readers = HashMap::new();
        if let Some(plan) = inner.exchange.withdraw() {
            readers.extend(plan.inputs.into_iter().filter_map(|i| Some((i.key, i.line?))));
            publishers.extend(plan.outputs.into_iter().filter_map(|o| Some((o.key, o.publisher?))));
        } else {
            let places = self.inputs.values_mut().map(|w| &mut w.place);
            for place in places.chain(self.outputs.values_mut().map(|o| &mut o.1)) {
                if *place == Place::Sent {
                    *place = Place::Engine;
                }
            }
        }
        let mut plan = Plan::default();
        let mut lost = Vec::new();
        for (wire, wired) in &mut self.inputs {
            let line = match wired.place {
                Place::Engine => None,
                Place::Sent => readers.remove(&wired.key),
                Place::New => inner.link.open_lane(wire.source, &wire.port).map(Line::new),
            };
            if line.is_none() && wired.place != Place::Engine {
                lost.push(wire.clone());
                continue;
            }
            if wired.place == Place::New {
                wired.place = Place::Sent;
            }
            let Setting { gain, curve, bipolar, control, extra_ms } = wired.setting;
            let meter = Arc::clone(&wired.meter);
            plan.inputs.push(Input {
                key: wired.key,
                dest: wire.dest,
                gain,
                curve,
                bipolar,
                control,
                extra_ms,
                meter,
                line,
            });
        }
        // The source has closed its lane in this very moment. Try again next time.
        for wire in lost {
            self.inputs.remove(&wire);
        }
        for (source, (key, place)) in &mut self.outputs {
            let publisher = if *place == Place::Engine { None } else { publishers.remove(key) };
            if *place == Place::New {
                *place = Place::Sent;
            }
            let control = self.sources[*source].as_ref().is_some_and(|s| s.rate == Rate::Control);
            plan.outputs.push(Output { key: *key, source: *source, control, publisher });
        }
        plan.inputs.sort_by_key(|i| i.key);
        plan.outputs.sort_by_key(|o| o.key);
        inner.exchange.send(plan);
    }
}

// The engine moves to the audio thread, and the panel is shared with the editor.
const _: () = {
    const fn send<T: Send>() {}
    const fn sync<T: Sync>() {}
    const fn engine<M: Modulate>(_: PhantomData<M>) {
        send::<Engine<M>>();
    }
    send::<Panel>();
    sync::<Panel>();
    let _ = engine::<Never>;
};

/// A synth without ports, only for the check above.
struct Never;
crate::ports! { enum Nothing {} }

impl Modulate for Never {
    type Source = Nothing;
    type Dest = Nothing;
    fn source(source: Nothing) -> crate::Share<crate::SourceInfo> {
        match source {}
    }
    fn dest(dest: Nothing) -> crate::Share<crate::DestInfo> {
        match dest {}
    }
    fn inventory(&self) -> Vec<String> {
        Vec::new()
    }
    fn render(&mut self, _: &mut crate::ModBlock<'_, Self>, _: [&mut [f32]; 2]) {}
}
