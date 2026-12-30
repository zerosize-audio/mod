//! The half of an instance that stays with the plugin and its editor: who is there, what is connected, what is saved.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    error::Error,
    fmt,
    marker::PhantomData,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::{
    Card, Curve, DestCard, Edit, Engine, From, InstanceId, Modulate, Ports, Rate, Route, RouteId, SourceCard, Spread,
    To, builtin,
    input::Line,
    link::{ClaimError, Link, LinkError, Outdated},
    loopback::Loopback,
    output::Publisher,
    plan::{Exchange, Input, Meter, Output, Plan, RouteState},
    route::{Saved, plain_name},
};

/// Lanes that one instance can publish at the same time.
pub const MAX_LANES: usize = 64;
/// Lanes that one instance can listen to, and routes that it can store.
pub const MAX_ROUTES: usize = 256;
/// Amounts that one instance remembers for routes to ALL that others store.
const MAX_AMOUNTS: usize = 4096;
/// Steps that UNDO goes back.
const MAX_UNDO: usize = 100;
/// Changes to the same thing that follow each other this closely are one step.
const SAME_GESTURE: Duration = Duration::from_millis(700);
/// How often an instance looks after itself.
const TICK: Duration = Duration::from_millis(15);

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
    problem: Option<Arc<str>>,
}

impl Studio {
    /// A studio on this link. Every instance looks after itself on a thread of its own.
    #[must_use]
    pub fn new(link: impl Link) -> Self {
        Self::shared(Arc::new(link))
    }

    /// The same, on a link that others use as well.
    #[must_use]
    pub fn shared(link: Arc<dyn Link>) -> Self {
        Self { link, automatic: true, problem: None }
    }

    /// A studio within this process, for tests: nothing happens until [`Panel::tick`] is called.
    #[must_use]
    pub fn loopback() -> Self {
        Self::manual(Loopback::default())
    }

    /// The same, but nothing happens until [`Panel::tick`] is called. For tests.
    #[must_use]
    pub fn manual(link: impl Link) -> Self {
        Self { automatic: false, ..Self::new(link) }
    }

    /// A studio of one, for when no link can be opened. The synth plays, and can still modulate itself. The page shows
    /// the reason.
    #[must_use]
    pub fn offline(problem: &str) -> Self {
        Self { problem: Some(problem.into()), ..Self::new(Loopback::default()) }
    }

    /// Adds an instance. `saved` is what [`Panel::save`] returned when the project was saved.
    ///
    /// If the saved id belongs to an instance that is running, this is a copy of it: it gets an id of its own.
    #[must_use]
    pub fn join<M: Modulate>(&self, info: &SynthInfo, saved: Option<&str>) -> (Engine<M>, Panel) {
        let text = saved;
        let saved = saved.and_then(Saved::parse);
        let wanted = saved.as_ref().map(|s| s.id);
        let (id, copied_from) = match self.claim(wanted) {
            Ok(id) => (id, wanted.filter(|w| *w != id)),
            Err(problem) => return Self::offline(&problem.to_string()).join(info, text),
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
        let named = !name.is_empty() && copied_from.is_none();
        let name = if named { name } else { free_name(&self.link.cards(), info.name) };

        let own = M::Source::ALL.iter().map(|s| M::source(*s).shared());
        let sources = own.chain(builtin::INFOS.map(Some)).map(|i| i.as_ref().map(SourceCard::from)).collect();
        let dests = M::Dest::ALL.iter().map(|d| M::dest(*d).shared().as_ref().map(DestCard::from)).collect();
        let exchange = Arc::new(Exchange::default());
        let engine = Engine::new(Arc::clone(&exchange));
        let state = State {
            name,
            named,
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
            status: Vec::new(),
            history: Vec::new(),
        };
        let (link, problem) = (Arc::clone(&self.link), self.problem.clone());
        let inner =
            Arc::new(Inner { id, link, problem, exchange, stop: AtomicBool::new(false), state: Mutex::new(state) });
        inner.tick();
        let worker = self.automatic.then(|| {
            let inner = Arc::clone(&inner);
            let work = move || {
                while !inner.stop.load(Relaxed) {
                    inner.tick();
                    std::thread::park_timeout(TICK);
                }
            };
            // Without the thread the synth still plays, only its routes do not change.
            std::thread::Builder::new().name("xmod".into()).spawn(work).ok()
        });
        (engine, Panel(Arc::new(Owner { inner, worker: worker.flatten() })))
    }

    /// The id that the instance had before, or a new one if that is in use.
    fn claim(&self, wanted: Option<InstanceId>) -> Result<InstanceId, LinkError> {
        for id in wanted.into_iter().chain(std::iter::repeat_with(InstanceId::random)) {
            match self.link.claim(id) {
                Ok(()) => return Ok(id),
                Err(ClaimError::Taken) => {}
                Err(ClaimError::Broken(problem)) => return Err(problem),
            }
        }
        unreachable!("the iterator has no end")
    }
}

/// The synth's name with the first number that is free.
fn free_name(cards: &[Arc<Card>], synth: &str) -> String {
    let taken: BTreeSet<&str> = cards.iter().map(|c| &*c.name).collect();
    let mut names = (1..=taken.len() + 1).map(|n| format!("{synth} {n}"));
    names.find(|name| !taken.contains(&**name)).unwrap_or_default()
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

/// How one source of a route is doing at one synth.
#[derive(Clone, PartialEq, Debug)]
pub struct RouteStatus {
    /// The route.
    pub route: RouteId,
    /// The synth that receives.
    pub synth: InstanceId,
    /// The synth that sends.
    pub source: InstanceId,
    /// The destination.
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
    /// `None` while the lane does not exist.
    lane: Option<u64>,
    dest: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Setting {
    gain: f32,
    curve: Curve,
    bipolar: bool,
    control: bool,
    spread: Spread,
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

/// A lane that this synth writes.
struct Sent {
    key: u64,
    serial: u64,
    place: Place,
}

/// When something was changed, where, and what takes it back.
type Done = (Instant, Vec<(InstanceId, Edit)>);

struct State {
    name: String,
    /// The name comes from the project or the user. If not, it may still change.
    named: bool,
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
    outputs: BTreeMap<usize, Sent>,
    next_key: u64,
    signature: Vec<(u64, Option<Setting>)>,
    /// Lanes that do not exist yet.
    waiting: Vec<(RouteId, InstanceId, usize, RouteState)>,
    /// What the others were told.
    status: Vec<RouteStatus>,
    history: Vec<Done>,
}

struct Inner {
    id: InstanceId,
    link: Arc<dyn Link>,
    problem: Option<Arc<str>>,
    exchange: Arc<Exchange>,
    stop: AtomicBool,
    state: Mutex<State>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.link.leave(self.id);
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tick(&self) {
        let mut state = self.state();
        for edit in self.link.inbox(self.id) {
            state.apply(self.id, edit);
        }
        state.update(self);
    }
}

struct Owner {
    inner: Arc<Inner>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.inner.stop.store(true, Relaxed);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            // The host may unload the plugin's code right after this.
            drop(worker.join());
        }
    }
}

/// Belongs to the plugin and its editor. Clones are the same instance.
///
/// The instance leaves the studio when the last clone is dropped. By then its thread has ended.
#[derive(Clone)]
pub struct Panel(Arc<Owner>);

impl Panel {
    fn inner(&self) -> &Inner {
        &self.0.inner
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner().state()
    }

    /// This instance's unique id.
    #[must_use]
    pub fn id(&self) -> InstanceId {
        self.inner().id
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
            id: self.id(),
            name: s.name.clone(),
            routes: s.routes.clone(),
            amounts: s.amounts.clone(),
        };
        serde_json::to_string(&saved).unwrap_or_default()
    }

    /// Every running instance with its ports and routes, this one included, sorted by name.
    #[must_use]
    pub fn instances(&self) -> Vec<Arc<Card>> {
        let mut cards = self.inner().link.cards();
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
        let cards = self.inner().link.cards();
        if !cards.iter().any(|c| c.id == keeper) {
            return Err(ConnectError::NotRunning);
        }
        let old = cards.iter().flat_map(|c| &c.routes).find(|r| r.id == route.id).cloned();
        let moved = old.as_ref().and_then(Route::keeper).filter(|old| *old != keeper);
        if let (Some(old_keeper), Some(old)) = (moved, old.clone()) {
            self.remember(vec![(keeper, Edit::Remove(route.id)), (old_keeper, Edit::Put(old))], false);
            self.edit(old_keeper, Edit::Remove(route.id));
        } else {
            self.remember(vec![(keeper, old.map_or(Edit::Remove(route.id), Edit::Put))], true);
        }
        self.edit(keeper, Edit::Put(route));
        Ok(())
    }

    /// Removes a route, wherever it is stored.
    pub fn remove(&self, route: RouteId) {
        for card in self.inner().link.cards() {
            if let Some(old) = card.routes.iter().find(|r| r.id == route) {
                self.remember(vec![(card.id, Edit::Put(old.clone()))], false);
                self.edit(card.id, Edit::Remove(route));
            }
        }
    }

    /// Sets how much of a route to ALL reaches one synth. 1 is all of it, and it may be negative.
    pub fn set_amount(&self, synth: InstanceId, route: RouteId, amount: f32) {
        let cards = self.inner().link.cards();
        let old = cards.iter().find(|c| c.id == synth).and_then(|c| c.amounts.get(&route));
        self.remember(vec![(synth, Edit::Amount(route, old.copied().unwrap_or(0.0)))], true);
        self.edit(synth, Edit::Amount(route, amount));
    }

    /// Renames an instance.
    pub fn rename(&self, synth: InstanceId, name: &str) {
        if let Some(card) = self.inner().link.cards().iter().find(|c| c.id == synth) {
            self.remember(vec![(synth, Edit::Rename(card.name.clone()))], false);
        }
        self.edit(synth, Edit::Rename(name.to_owned()));
    }

    /// Takes back the last change that was made on this panel. `false` if there is none.
    #[allow(clippy::must_use_candidate)]
    pub fn undo(&self) -> bool {
        let last = self.state().history.pop();
        let done = last.is_some();
        for (synth, edit) in last.into_iter().flat_map(|(_, edits)| edits) {
            self.edit(synth, edit);
        }
        done
    }

    /// Whether [`undo`](Self::undo) has anything to take back.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.state().history.is_empty()
    }

    /// `reverse`: what takes the change back, and at which synths.
    /// `gesture`: this may go on with the change before it, as when a slider is dragged.
    fn remember(&self, reverse: Vec<(InstanceId, Edit)>, gesture: bool) {
        let same = |a: &[(InstanceId, Edit)], b: &[(InstanceId, Edit)]| match (a, b) {
            ([(at, Edit::Put(a))], [(to, Edit::Put(b))]) => at == to && a.id == b.id,
            ([(at, Edit::Amount(a, _))], [(to, Edit::Amount(b, _))]) => at == to && a == b,
            _ => false,
        };
        let mut state = self.state();
        if let Some((time, last)) = state.history.last_mut()
            && gesture
            && same(last, &reverse)
            && time.elapsed() < SAME_GESTURE
        {
            *time = Instant::now();
            return;
        }
        if state.history.len() == MAX_UNDO {
            state.history.remove(0);
        }
        state.history.push((Instant::now(), reverse));
    }

    /// Silences every route of the studio, or stops doing so, no matter who silenced them.
    pub fn mute_all(&self, mute: bool) {
        let me = self.id();
        self.edit(me, Edit::MuteAll(mute));
        for card in self.inner().link.cards() {
            if !mute && card.mute_all && card.id != me {
                self.edit(card.id, Edit::MuteAll(false));
            }
        }
    }

    /// Are all routes silenced?
    #[must_use]
    pub fn is_muted(&self) -> bool {
        self.inner().link.cards().iter().any(|c| c.mute_all)
    }

    /// How every route of the studio is doing.
    #[must_use]
    pub fn status(&self) -> Vec<RouteStatus> {
        let me = self.id();
        let mut all = self.state().status(me);
        all.extend(self.inner().link.status().into_iter().filter(|s| s.synth != me));
        all
    }

    /// Beats per minute, and whether the song plays. `None` before the first block.
    #[must_use]
    pub fn clock(&self) -> Option<(f32, bool)> {
        let tempo = f32::from_bits(self.inner().exchange.clock.load(Relaxed));
        (tempo != 0.0).then_some((tempo.abs(), tempo > 0.0))
    }

    /// Synths that are running but cannot take part, because one of the two needs an update.
    #[must_use]
    pub fn outdated(&self) -> Vec<Outdated> {
        self.inner().link.outdated()
    }

    /// Why this synth is alone, if the link could not be opened.
    #[must_use]
    pub fn problem(&self) -> Option<&str> {
        self.inner().problem.as_deref()
    }

    fn edit(&self, synth: InstanceId, edit: Edit) {
        if synth == self.id() {
            self.state().apply(synth, edit);
            self.tick();
        } else {
            self.inner().link.post(self.id(), synth, edit);
        }
    }

    /// Does the background work once: takes edits, looks for the others, opens and closes lanes. Only needed with
    /// [`Studio::loopback`]. Never call it on the audio thread.
    pub fn tick(&self) {
        self.inner().tick();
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
            Edit::Amount(route, amount) if amount.is_finite() && self.amounts.len() < MAX_AMOUNTS => {
                self.amounts.insert(route, amount.clamp(-1.0, 1.0));
            }
            Edit::Put(_) | Edit::Amount(..) => {}
            Edit::MuteAll(mute) => self.mute_all = mute,
            Edit::Rename(name) => {
                let name = plain_name(&name);
                if !name.is_empty() {
                    (self.name, self.named) = (name, true);
                }
            }
        }
    }

    fn status(&self, me: InstanceId) -> Vec<RouteStatus> {
        let status = |route, source, dest: usize, (state, delay, level)| {
            let dest = self.dests[dest].as_ref().map(|d| d.id.clone()).unwrap_or_default();
            RouteStatus { route, synth: me, source, dest, state, delay, level }
        };
        let wired = self.inputs.iter().filter(|(_, i)| i.leaving.is_none());
        let wired = wired.map(|(w, i)| status(w.route, w.source, w.dest, i.meter.get()));
        let waiting = self.waiting.iter().map(|w| status(w.0, w.1, w.2, (w.3, 0, 0.0)));
        wired.chain(waiting).collect()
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
            lanes: Vec::new(),
            lanes_full: false,
            mute_all: self.mute_all,
        }
    }

    fn update(&mut self, inner: &Inner) {
        let mut cards: Vec<Arc<Card>> = inner.link.cards().into_iter().filter(|c| c.id != inner.id).collect();
        // Another synth took the same number at the same moment. One of the two moves on.
        if !self.named && cards.iter().any(|c| c.name == self.name && c.id < inner.id) {
            self.name = free_name(&cards, self.synth.name);
        }
        let mut card = self.make_card(inner.id);
        let mut own = card.clone();
        if let Some(last) = &self.card {
            own.lanes.clone_from(&last.lanes);
            own.lanes_full = last.lanes_full;
        }
        cards.push(Arc::new(own));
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
        let status = self.status(inner.id);
        if self.status != status {
            inner.link.publish_status(inner.id, &status);
            self.status = status;
        }
    }

    /// Every lane that should move a destination of this synth. The state is for those whose lane does not exist yet.
    fn desired(&mut self, inner: &Inner, cards: &[Arc<Card>]) -> Vec<(Wire, Setting, RouteState)> {
        let me = inner.id;
        let silent = cards.iter().any(|c| c.mute_all);
        let mut wires = Vec::new();
        for (keeper, route) in cards.iter().flat_map(|c| c.routes.iter().take(MAX_ROUTES).map(move |r| (c.id, r))) {
            let is_mine: Box<dyn Fn(&DestCard) -> bool> = match &route.to {
                To::Port { instance, port } if *instance == me && keeper == me => Box::new(move |d| d.id == *port),
                To::All(role) => Box::new(move |d| d.role == Some(*role)),
                To::Port { .. } => continue,
            };
            let mut amount = 1.0;
            let mut spread = Spread::default();
            if let (From::Port { instance, .. }, To::All(role)) = (&route.from, &route.to) {
                let takes_part = |c: &&Arc<Card>| {
                    (c.id != *instance || route.include_self) && c.dests.iter().any(|d| d.role == Some(*role))
                };
                let Some(rank) = cards.iter().filter(takes_part).position(|c| c.id == me) else { continue };
                spread = route.spread.times(rank);
                amount = match self.amounts.get(&route.id) {
                    Some(amount) => *amount,
                    None if route.new_synths_join && self.amounts.len() < MAX_AMOUNTS => {
                        *self.amounts.entry(route.id).or_insert(1.0)
                    }
                    None => 0.0,
                };
                amount = crate::math::sane(amount);
            }
            if amount == 0.0 {
                continue;
            }
            let sources: Vec<(&Card, &SourceCard)> = match &route.from {
                From::Port { instance, port } => {
                    let card = cards.iter().filter(|c| c.id == *instance);
                    card.filter_map(|c| Some((&**c, c.sources.iter().find(|s| s.id == *port)?))).collect()
                }
                From::All(role) => {
                    let others = cards.iter().filter(|c| c.id != me);
                    others.filter_map(|c| Some((&**c, c.sources.iter().find(|s| s.role == Some(*role))?))).collect()
                }
            };
            let dests = self.dests.iter().enumerate().filter_map(|(i, d)| Some((i, d.as_ref()?)));
            for (dest, info) in dests.filter(|(_, d)| is_mine(d)) {
                for (synth, source) in &sources {
                    let gain = if silent || route.muted { 0.0 } else { route.depth * amount };
                    let setting = Setting {
                        gain: crate::math::sane(gain).clamp(-info.max_depth, info.max_depth),
                        curve: route.curve,
                        bipolar: source.bipolar,
                        control: source.rate == Rate::Control,
                        spread,
                    };
                    let lane = synth.lanes.iter().find(|(port, _)| *port == source.id);
                    let wire = Wire {
                        route: route.id,
                        source: synth.id,
                        port: source.id.clone(),
                        lane: lane.map(|l| l.1),
                        dest,
                    };
                    let state = if synth.lanes_full { RouteState::NoLane } else { RouteState::Waiting };
                    wires.push((wire, setting, state));
                }
            }
        }
        wires.truncate(MAX_ROUTES);
        wires
    }

    /// Compares what is wired with what should be. Returns whether a new plan is needed.
    fn settle_inputs(&mut self, inner: &Inner, desired: Vec<(Wire, Setting, RouteState)>, card: &mut Card) -> bool {
        let mut listens = BTreeSet::new();
        let mut present = BTreeSet::new();
        self.waiting.clear();
        for (wire, setting, state) in desired {
            listens.insert((wire.source, wire.port.clone()));
            if wire.lane.is_none() {
                self.waiting.push((wire.route, wire.source, wire.dest, state));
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
            let serial = RouteId::random().0;
            if let Ok(writer) = inner.link.create_lane(inner.id, serial, info.rate) {
                let key = self.key();
                new.insert(key, Publisher::new(writer));
                self.outputs.insert(source, Sent { key, serial, place: Place::New });
                changed = true;
            }
        }
        let id = |source: usize| self.sources[source].as_ref().map(|s| s.id.clone());
        card.lanes = self.outputs.iter().filter_map(|(source, sent)| Some((id(*source)?, sent.serial))).collect();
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
            for place in places.chain(self.outputs.values_mut().map(|o| &mut o.place)) {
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
                Place::New => wire.lane.and_then(|lane| inner.link.open_lane(wire.source, lane)).map(Line::new),
            };
            if line.is_none() && wired.place != Place::Engine {
                lost.push(wire.clone());
                continue;
            }
            if wired.place == Place::New {
                wired.place = Place::Sent;
            }
            let Setting { gain, curve, bipolar, control, spread } = wired.setting;
            let meter = Arc::clone(&wired.meter);
            plan.inputs.push(Input {
                key: wired.key,
                dest: wire.dest,
                gain,
                curve,
                bipolar,
                control,
                spread,
                meter,
                line,
            });
        }
        // The source has closed its lane in this very moment. Try again next time.
        for wire in lost {
            self.inputs.remove(&wire);
        }
        for (source, Sent { key, place, .. }) in &mut self.outputs {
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
