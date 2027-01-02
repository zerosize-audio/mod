//! The half of an instance that stays with the plugin and its editor: who is there, what is connected, what is saved.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    error::Error,
    fmt,
    marker::PhantomData,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::{
    Address, Card, Curve, DestCard, Edit, Engine, Format, InstanceId, Modulate, Ports, Rate, Route, RouteId,
    SourceCard, Unit, Wait, builtin,
    input::Line,
    link::{ClaimError, Link, LinkError, Outdated},
    loopback::Loopback,
    notes::{self, NoteRoute},
    output::Publisher,
    plan::{Exchange, Input, Meter, Output, Plan, RouteState},
    route::{Newer, Saved, plain_name},
    wait::{Graph, MAX_WAIT, whole},
};

/// Lanes that one instance can publish at the same time.
pub const MAX_LANES: usize = 64;
/// Lanes that one instance can listen to, and routes that it can store.
pub const MAX_ROUTES: usize = 256;
/// Steps that UNDO goes back.
const MAX_UNDO: usize = 100;
/// Changes to the same thing that follow each other this closely are one step.
const SAME_GESTURE: Duration = Duration::from_millis(700);
/// How often an instance looks after itself.
const TICK: Duration = Duration::from_millis(15);
/// Seconds after which a delay counts as lasting, if it was there in the first second of the song.
const LASTING: u32 = 3;
/// The most that a synth waits because of it, in host frames at 48 kHz. More would make it hard to play.
const MAX_LATE: u32 = 2048;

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
    ///
    /// Call it when the host sets up audio, not when it creates the plugin: hosts also create plugins just to look at them,
    /// and other synths would see those.
    #[must_use]
    pub fn join<M: Modulate>(&self, info: &SynthInfo, saved: Option<&str>) -> (Engine<M>, Panel) {
        let text = saved;
        let saved = saved.and_then(Saved::parse);
        let wanted = saved.as_ref().map(|s| s.id);
        let (id, copied_from) = match self.claim(wanted) {
            Ok(id) => (id, wanted.filter(|w| *w != id)),
            Err(problem) => return Self::offline(&problem.to_string()).join(info, text),
        };
        let name = saved.as_ref().map_or_else(String::new, |s| s.name.clone());
        let (routes, newer) = saved.map(|s| s.split(id)).unwrap_or_default();
        let named = !name.is_empty() && copied_from.is_none();
        let name = if named { name } else { free_name(&self.link.cards(), info.name) };

        let own = M::Source::ALL.iter().map(|s| M::source(*s).shared());
        let sources: Vec<_> = own.chain(builtin::INFOS.map(Some)).map(|i| i.as_ref().map(SourceCard::from)).collect();
        let dests: Vec<_> = M::Dest::ALL.iter().map(|d| M::dest(*d).shared().as_ref().map(DestCard::from)).collect();
        let exchange = Arc::new(Exchange::default());
        let engine = Engine::new(Arc::clone(&exchange));
        let state = State {
            name,
            named,
            synth: *info,
            ports: (sources.iter().flatten().cloned().collect(), dests.iter().flatten().cloned().collect()),
            sources,
            dests,
            unused: BTreeSet::new(),
            routes,
            newer,
            mute_all: false,
            card: None,
            inputs: HashMap::new(),
            outputs: BTreeMap::new(),
            next_key: 0,
            signature: Vec::new(),
            waiting: Vec::new(),
            status: Vec::new(),
            history: Vec::new(),
            late: Late::default(),
            whole: true,
        };
        let (link, problem) = (Arc::clone(&self.link), self.problem.clone());
        let inner =
            Arc::new(Inner { id, link, problem, exchange, stop: AtomicBool::new(false), state: Mutex::new(state) });
        inner.tick();
        let worker = self.automatic.then(|| {
            let inner = Arc::clone(&inner);
            let work = move || {
                while !inner.stop.load(Relaxed) {
                    // Whatever goes wrong in the link, the next round may work, and the host must not notice.
                    drop(catch_unwind(AssertUnwindSafe(|| inner.tick())));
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
    /// The synth that would store the route is not running.
    NotRunning,
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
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
    /// How late the source is heard, in host frames. 0 if the synth waits for it.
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
    notes: Option<NoteRoute>,
    lead: i64,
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

/// What was learned about sources that come later than expected.
#[derive(Default)]
struct Late {
    /// How late each one is, and the frame since which it is exactly that late.
    seen: HashMap<InstanceId, (u32, u64)>,
    /// The most that lasted.
    lasting: HashMap<InstanceId, u32>,
    /// What the wait makes up for already. Follows `lasting` only while the song stands.
    counted: HashMap<InstanceId, u32>,
    /// The frame at which the song began to move. `None` while it stands.
    began: Option<u64>,
    /// Frames rendered at the last look, and when that changed.
    frames: Option<(u64, Instant)>,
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
    /// The ids of those that mean nothing at the moment. Others do not see them.
    unused: BTreeSet<String>,
    /// The shared ones, for every card.
    ports: (Arc<[SourceCard]>, Arc<[DestCard]>),
    routes: Vec<Route>,
    newer: Newer,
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
    late: Late,
    /// No tick has stopped half way.
    whole: bool,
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
        if !std::mem::replace(&mut state.whole, false) {
            state.rewire();
        }
        state.update(self);
        state.whole = true;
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
        let saved = Saved::new(self.id(), s.name.clone(), s.routes.clone(), s.newer.clone());
        serde_json::to_string(&saved).unwrap_or_default()
    }

    /// Goes back to an earlier saved state of this same instance, as a host does for undo or for one of its own presets.
    ///
    /// Returns `false` and changes nothing if `saved` belongs to another instance or cannot be read. Then
    /// [join](Studio::join) again with it. A text that cannot be read gives a new instance without routes.
    #[must_use = "a state of another instance needs a new `join`"]
    pub fn restore(&self, saved: &str) -> bool {
        let Some(saved) = Saved::parse(saved).filter(|s| s.id == self.id()) else { return false };
        let (id, name) = (saved.id, saved.name.clone());
        let (routes, newer) = saved.split(id);
        {
            let mut state = self.state();
            (state.routes, state.newer) = (routes, newer);
            state.apply(id, Edit::Rename(name));
            state.history.clear();
        }
        self.tick();
        true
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
    pub fn connect(&self, from: Address, to: Address, depth: f32) -> Result<RouteId, ConnectError> {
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
        let keeper = route.to.instance;
        let cards = self.inner().link.cards();
        if !cards.iter().any(|c| c.id == keeper) {
            return Err(ConnectError::NotRunning);
        }
        let old = cards.iter().flat_map(|c| &c.routes).find(|r| r.id == route.id).cloned();
        let moved = old.as_ref().map(|r| r.to.instance).filter(|old| *old != keeper);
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

    /// Lets other plugins play notes on this one. By calling it the plugin promises to ask for them with
    /// [`Engine::notes`]. One that never calls it has no such input.
    ///
    /// The input has the id `xmod.notes`. Routes to it start at sources of [`Rate::Notes`]. What they do to
    /// the notes is in [`Route::notes`].
    ///
    /// Call it right after [`join`](Studio::join), before [`wait`](Self::wait).
    pub fn accept_notes(&self) {
        {
            let mut state = self.state();
            if state.dests.iter().flatten().any(|d| d.id == notes::INPUT) {
                return;
            }
            state.dests.push(Some(DestCard {
                id: notes::INPUT.into(),
                group: "SYNTH".into(),
                name: "NOTES".into(),
                rate: Rate::Notes,
                unit: Unit::Normalized,
                max_depth: 1.0,
            }));
            state.share_ports();
        }
        self.tick();
    }

    /// Says what a port is at the moment, for a plugin whose ports change their meaning. What [`Modulate`] says about it
    /// holds until then. `bipolar` only matters for sources.
    ///
    /// The others see it a moment later. Nothing is saved: call it again when a project is loaded. `false` if there is no
    /// such port.
    #[allow(clippy::must_use_candidate)]
    pub fn describe(&self, port: &str, group: &str, name: &str, bipolar: bool) -> bool {
        let (group, name) = (plain_name(group), plain_name(name));
        self.state().change_port(port, |state| {
            for s in state.sources.iter_mut().flatten().filter(|s| s.id == port) {
                (s.group, s.name, s.bipolar) = (group.clone(), name.clone(), bipolar);
            }
            for d in state.dests.iter_mut().flatten().filter(|d| d.id == port) {
                (d.group, d.name) = (group.clone(), name.clone());
            }
            state.unused.remove(port);
        })
    }

    /// Hides a port that means nothing at the moment, until it is [described](Self::describe) again. Its routes stay, but
    /// do nothing. `false` if there is no such port.
    #[allow(clippy::must_use_candidate)]
    pub fn hide(&self, port: &str) -> bool {
        self.state().change_port(port, |state| {
            state.unused.insert(port.to_owned());
        })
    }

    /// Renames an instance.
    pub fn rename(&self, synth: InstanceId, name: &str) {
        if let Some(card) = self.inner().link.cards().iter().find(|c| c.id == synth) {
            self.remember(vec![(synth, Edit::Rename(card.name.clone()))], false);
        }
        // A longer one would not fit into an edit.
        self.edit(synth, Edit::Rename(plain_name(name)));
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

    /// Asks how long the plugin has to delay its input, so that its routes arrive on time. By asking it promises to do
    /// so and to report it as latency. One that never asks gets its routes a buffer late.
    ///
    /// Call it with the format that the engine gets, each time the host prepares the plugin, and give what it returns
    /// to the audio thread. The number is right at once, also for routes of a project that was just loaded.
    #[must_use]
    pub fn wait(&self, format: &Format) -> Wait {
        let exchange = &self.inner().exchange;
        exchange.host_rate.store(format.host_rate as u32, Relaxed);
        exchange.host_buffer.store(format.host_buffer as u32, Relaxed);
        self.inner().tick();
        exchange.wait.clone()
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
    /// [`Studio::loopback`] and [`Studio::manual`]. Never call it on the audio thread.
    pub fn tick(&self) {
        self.inner().tick();
    }
}

impl State {
    /// Edits come from other plugins. Nothing in them is trusted.
    fn apply(&mut self, id: InstanceId, edit: Edit) {
        match edit {
            Edit::Put(route) if route.to.instance == id => {
                let route = route.sanitized();
                if let Some(old) = self.routes.iter_mut().find(|r| r.id == route.id) {
                    *old = route;
                } else if self.routes.len() < MAX_ROUTES {
                    self.routes.push(route);
                }
            }
            Edit::Remove(route) => self.routes.retain(|r| r.id != route),
            Edit::Put(_) => {}
            Edit::MuteAll(mute) => self.mute_all = mute,
            Edit::Rename(name) => {
                let name = plain_name(&name);
                if !name.is_empty() {
                    (self.name, self.named) = (name, true);
                }
            }
        }
    }

    /// Changes what the others see of a port. The SDK's own stay as they are.
    fn change_port(&mut self, port: &str, change: impl FnOnce(&mut Self)) -> bool {
        let sources = self.sources.iter().flatten().map(|s| &s.id);
        let mut all = sources.chain(self.dests.iter().flatten().map(|d| &d.id));
        if port.starts_with(builtin::PREFIX) || !all.any(|id| id == port) {
            return false;
        }
        change(self);
        self.share_ports();
        true
    }

    /// Makes the lists for cards anew.
    fn share_ports(&mut self) {
        let is_used = |id: &str| !self.unused.contains(id);
        self.ports = (
            self.sources.iter().flatten().filter(|s| is_used(&s.id)).cloned().collect(),
            self.dests.iter().flatten().filter(|d| is_used(&d.id)).cloned().collect(),
        );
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

    /// After a panic in the link nobody knows which lanes the engine has got. Without this, the others stay silent.
    fn rewire(&mut self) {
        self.inputs.clear();
        self.outputs.clear();
        // Like no other, so that there will be a new plan.
        self.signature = vec![(u64::MAX, None)];
        self.card = None;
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
            sources: Arc::clone(&self.ports.0),
            dests: Arc::clone(&self.ports.1),
            routes: self.routes.clone(),
            listens: Vec::new(),
            lanes: Vec::new(),
            lanes_full: false,
            mute_all: self.mute_all,
            wait: 0,
            needs: 0,
        }
    }

    /// How long this synth has to wait. See [`crate::wait`].
    fn settle_wait(&mut self, inner: &Inner, cards: &[Arc<Card>], card: &mut Card) {
        let load = |x: &AtomicU32| x.load(Relaxed);
        let (buffer, rate) = (load(&inner.exchange.host_buffer), load(&inner.exchange.host_rate));
        let before = inner.exchange.wait.frames();
        if buffer == 0 {
            inner.exchange.wait.set(0);
            return;
        }
        let graph = Graph::new(cards);
        let in_loop = graph.loop_of(inner.id);
        let sources: Vec<_> = graph.sources(inner.id).filter(|id| !in_loop.contains(id)).collect();
        let stands = self.song_stands(inner);
        self.learn(&sources, rate, inner.exchange.frames.load(Relaxed), stands);

        // One block, because the host may ask the source after us. The rest is for conversions of rates, and for
        // workers that need a moment.
        let usual = buffer + 192 * rate.div_ceil(48_000);
        let of = |id: InstanceId| cards.iter().find(|c| c.id == id).map_or(0, |c| c.wait);
        let needs = sources.iter().map(|id| of(*id) + usual + self.late.counted.get(id).unwrap_or(&0)).max();
        card.needs = needs.map_or(0, whole).min(MAX_WAIT);
        let others = cards.iter().filter(|c| c.id != inner.id && in_loop.contains(&c.id));
        let wait = others.map(|c| c.needs).fold(card.needs, u32::max);
        // Shorter only while the song stands: nobody needs it, and most hosts stumble over a new latency.
        card.wait = if stands { wait } else { wait.max(before) };
        inner.exchange.wait.set(card.wait);
    }

    fn song_stands(&mut self, inner: &Inner) -> bool {
        let playing = f32::from_bits(inner.exchange.clock.load(Relaxed)) > 0.0;
        let (now, frames) = (Instant::now(), inner.exchange.frames.load(Relaxed));
        let (last, since) = self.late.frames.unwrap_or((frames, now));
        let since = if last == frames { since } else { now };
        self.late.frames = Some((frames, since));
        !playing || now - since > Duration::from_millis(500)
    }

    /// Some hosts render tracks ahead, and some computers are slow. Then a source comes later than the wait covers, from
    /// the start of the song on. One that is late only later has stumbled, and so has one that is still booting: waiting
    /// for that would make the synth harder to play for nothing.
    fn learn(&mut self, sources: &[InstanceId], rate: u32, frame: u64, stands: bool) {
        let Late { seen, lasting, counted, began, .. } = &mut self.late;
        for map in [&mut *lasting, &mut *counted] {
            map.retain(|id, _| sources.contains(id));
        }
        if stands {
            counted.clone_from(lasting);
            seen.clear();
            *began = None;
            return;
        }
        let began = *began.get_or_insert(frame);
        let mut worst = HashMap::new();
        for (wire, wired) in &self.inputs {
            let (state, delay, _) = wired.meter.get();
            if state == RouteState::Live && wired.leaving.is_none() && sources.contains(&wire.source) {
                let worst: &mut u32 = worst.entry(wire.source).or_default();
                *worst = delay.max(*worst);
            }
        }
        seen.retain(|id, _| worst.contains_key(id));
        for (id, delay) in worst {
            let (last, since) = seen.entry(id).or_insert((delay, frame));
            if *last != delay {
                (*last, *since) = (delay, frame);
            } else if delay > 0 && *since - began < u64::from(rate) && frame - began > u64::from(LASTING * rate) {
                let total = counted.get(&id).unwrap_or(&0) + delay;
                lasting.insert(id, total.min(MAX_LATE * rate.div_ceil(48_000)));
            }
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

        self.settle_wait(inner, &cards, &mut card);
        let desired = self.desired(&cards, card.wait);
        let changed = self.settle_inputs(inner, desired, &mut card);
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
    fn desired(&self, cards: &[Arc<Card>], wait: u32) -> Vec<(Wire, Setting, RouteState)> {
        let silent = cards.iter().any(|c| c.mute_all);
        let wire = |route: &Route| {
            let dest = self.dests.iter().position(|d| d.as_ref().is_some_and(|d| d.id == route.to.port))?;
            let DestCard { max_depth: max, rate, .. } = *self.dests[dest].as_ref()?;
            let synth = cards.iter().find(|c| c.id == route.from.instance)?;
            let source = synth.sources.iter().find(|s| s.id == route.from.port)?;
            let of_notes = rate == Rate::Notes;
            if self.unused.contains(&route.to.port) || of_notes != (source.rate == Rate::Notes) {
                return None;
            }
            let gain = if silent || route.muted { 0.0 } else { route.depth };
            let setting = Setting {
                gain: crate::math::sane(gain).clamp(-max, max),
                curve: route.curve,
                bipolar: source.bipolar,
                control: source.rate == Rate::Control,
                notes: of_notes.then(|| route.notes()),
                lead: i64::from(wait) - i64::from(if synth.id == route.to.instance { wait } else { synth.wait }),
            };
            let lane = synth.lanes.iter().find(|(port, _)| *port == source.id).map(|l| l.1);
            let wire = Wire { route: route.id, source: synth.id, port: source.id.clone(), lane, dest };
            let state = if synth.lanes_full { RouteState::NoLane } else { RouteState::Waiting };
            Some((wire, setting, state))
        };
        self.routes.iter().filter_map(wire).collect()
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
            let Some(rate) = self.sources[source].as_ref().map(|s| s.rate) else { continue };
            let serial = RouteId::random().0;
            if let Ok(writer) = inner.link.create_lane(inner.id, serial, rate) {
                let key = self.key();
                let of_notes = rate == Rate::Notes;
                new.insert(key, if of_notes { Publisher::of_notes(writer) } else { Publisher::new(writer) });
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
            let Setting { gain, curve, bipolar, control, notes, lead } = wired.setting;
            let meter = Arc::clone(&wired.meter);
            plan.inputs.push(Input {
                key: wired.key,
                dest: wire.dest,
                gain,
                curve,
                bipolar,
                control,
                notes,
                lead,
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
