//! The link itself.

use std::{
    collections::{HashMap, VecDeque},
    fmt,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path as FilePath,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use iceoryx2::{
    identifiers::UniqueNodeId,
    node::{DeadNodeView, Node, NodeState, NodeView},
    prelude::*,
};
use zerosize_xmod::{
    Card, Edit, InstanceId, Rate, RouteId, RouteState, RouteStatus,
    link::{ClaimError, LaneReader, LaneWriter, Link, LinkError, Outdated},
};

use crate::{
    files::Files,
    folder::check,
    memory::{Board, Lane, OpenBoard, OpenLane, POSTS, RawState, join, short, split},
    register::{Entry, Place, Register},
};

/// How often to look for synths that came or went.
const LOOK: Duration = Duration::from_millis(100);
/// How often to look for synths that died.
const CLEAN: Duration = Duration::from_millis(1000);
/// A synth that nobody understands after this long is shown as one that cannot be reached.
const STRANGE: Duration = Duration::from_secs(3);
/// How long to wait before trying again what has failed. Each try writes to the disk.
const AGAIN: Duration = Duration::from_millis(500);
/// How often to try to free what a dead synth has left behind.
const TRIES: u32 = 5;
/// Edits that a synth sends at once. A board holds four times as many, and the others look as often as we do: none of
/// them misses one.
const AT_ONCE: usize = POSTS as usize / 4;

/// An instance that lives in this copy of the library.
struct Member {
    place: Place,
    board: Board,
    card: Option<Arc<Card>>,
    announced: String,
    /// Edits from other members.
    inbox: Vec<Edit>,
    /// Edits for synths elsewhere that have not been sent yet.
    outbox: VecDeque<(InstanceId, u64, Vec<u8>)>,
    /// Edits already read from each other board.
    seen: HashMap<Entry, u64>,
    status: Vec<RouteStatus>,
}

/// An instance somewhere else.
struct Peer {
    board: OpenBoard,
    revision: u64,
    card: Option<Arc<Card>>,
    /// The ids of its destinations, by their short form.
    dests: HashMap<u32, String>,
}

struct State {
    members: HashMap<InstanceId, Member>,
    peers: HashMap<Entry, Peer>,
    outdated: Vec<Outdated>,
    /// Those with our layout that have not shown a card yet: since when, and the last try to open their board.
    strange: HashMap<Entry, (Instant, Option<Instant>)>,
    /// Lanes that could not be opened, and when.
    closed: HashMap<(InstanceId, u64), Instant>,
    looked: Option<Instant>,
    cleaned: Instant,
    /// How many more times to free what dead synths have left behind.
    tries: u32,
    /// The nodes that looked dead the last time.
    dead: Vec<UniqueNodeId>,
}

/// Connects the synths that use the same folder.
pub struct Shared {
    layout: u32,
    pub(crate) register: Register,
    state: Mutex<State>,
    // Last: everything else was made with it.
    pub(crate) node: Node<Files>,
}

impl fmt::Debug for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shared").field("layout", &self.layout).field("register", &self.register).finish_non_exhaustive()
    }
}

impl Shared {
    /// Opens the link in this folder, and creates the folder if needed.
    ///
    /// # Errors
    ///
    /// If the folder cannot be used.
    pub fn open(folder: &FilePath, layout: u32) -> Result<Self, LinkError> {
        // Plugins must not write to their host's console.
        set_log_level(LogLevel::Fatal);
        let problem = |e: &dyn fmt::Display| format!("{}: {e}", folder.display());
        check(folder)?;
        let register = Register::new(folder.join("register")).map_err(|e| problem(&e))?;
        let memory = folder.join(layout.to_string());
        std::fs::create_dir_all(&memory).map_err(|e| problem(&e))?;
        let node = open_node(&memory).map_err(|e| problem(&e))?;
        let state = State {
            members: HashMap::new(),
            peers: HashMap::new(),
            outdated: Vec::new(),
            strange: HashMap::new(),
            closed: HashMap::new(),
            looked: None,
            cleaned: Instant::now(),
            tries: TRIES,
            dead: Vec::new(),
        };
        drop(register.clean());
        Ok(Self { layout, register, state: Mutex::new(state), node })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks for synths that came or went, but not too often.
    fn look(&self, state: &mut State) {
        if state.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        state.looked = Some(Instant::now());
        if state.cleaned.elapsed() > CLEAN {
            state.cleaned = Instant::now();
            if self.register.clean().unwrap_or(false) {
                // Somebody crashed.
                state.tries = TRIES;
            }
            if state.tries > 0 {
                free_dead(&self.node, &mut state.dead);
                state.tries -= 1;
            }
        }
        let entries = self.register.entries();
        let is_ours = |e: &&Entry| e.layout == self.layout && !state.members.contains_key(&e.id);
        let ours: Vec<Entry> = entries.iter().filter(is_ours).cloned().collect();
        state.peers.retain(|e, _| ours.contains(e));
        state.closed.retain(|_, tried| tried.elapsed() < AGAIN);
        state.strange.retain(|e, _| ours.contains(e) && state.peers.get(e).is_none_or(|p| p.card.is_none()));
        for entry in ours {
            if state.peers.get(&entry).is_some_and(|p| p.card.is_some()) {
                continue;
            }
            let (_, tried) = state.strange.entry(entry.clone()).or_insert_with(|| (Instant::now(), None));
            if state.peers.contains_key(&entry) || tried.is_some_and(|t| t.elapsed() < AGAIN) {
                continue;
            }
            *tried = Some(Instant::now());
            if let Ok(board) = OpenBoard::open(&self.node, entry.id, entry.session) {
                state.peers.insert(entry, Peer { board, revision: 0, card: None, dests: HashMap::new() });
            }
        }
        let strange = state.strange.iter().filter(|(_, (since, _))| since.elapsed() > STRANGE);
        let strange: Vec<Entry> = strange.map(|(e, _)| e.clone()).collect();
        let is_normal = strange.is_empty() && entries.iter().all(|e| e.layout == self.layout);
        state.outdated = if is_normal { Vec::new() } else { self.register.outdated(self.layout, &entries, &strange) };
    }
}

/// Frees the memory that crashed synths have left behind.
///
/// It waits until a synth looks dead for the second time, because one that is just starting does too, for a moment, and
/// must be left alone: iceoryx2 panics when it finds it alive after all.
///
/// To see nobody dead means little: after a crash, Windows takes its time to drop the locks.
fn free_dead(node: &Node<Files>, before: &mut Vec<UniqueNodeId>) {
    unharmed(|| {
        let mut dead = Vec::new();
        let _ = Node::<Files>::list(node.config(), |state| {
            if let NodeState::Dead(view) = state {
                dead.push(*view.id());
            }
            CallbackProgression::Continue
        });
        let seen = std::mem::replace(before, dead.clone());
        for id in dead.iter().filter(|id| seen.contains(id)) {
            // The public way takes the folder from the synth's own file. That file may be gone after an attempt that
            // came only half way, as happens on Windows, and then it would look in the wrong folder.
            let _ = DeadNodeView::<Files>::__internal_try_remove_stale_resources(id, node.config());
        }
    });
}

/// Lets no panic of this reach the host.
fn unharmed(work: impl FnOnce()) {
    drop(catch_unwind(AssertUnwindSafe(work)));
}

fn open_node(memory: &FilePath) -> Result<Node<Files>, LinkError> {
    let error = |e: &dyn fmt::Debug| LinkError::from(format!("{e:?}"));
    let path = memory.to_str().ok_or("the path is not Unicode")?;
    let mut config = Config::default();
    config.global.set_root_path(&Path::new(path.as_bytes()).map_err(|e| error(&e))?);
    config.global.prefix = FileName::new(b"xmod_").map_err(|e| error(&e))?;
    // Only through `free_dead`: these would run it on the host's threads, with nothing to stop a panic.
    config.global.service.cleanup_dead_nodes_on_open = false;
    config.global.node.cleanup_dead_nodes_on_creation = false;
    config.global.node.cleanup_dead_nodes_on_destruction = false;
    NodeBuilder::new()
        .config(&config)
        .signal_handling_mode(SignalHandlingMode::Disabled)
        .create::<Files>()
        .map_err(|e| error(&e))
}

/// A card from another process.
fn read_card(entry: &Entry, text: &[u8]) -> Option<Arc<Card>> {
    let card: Card = serde_json::from_slice(text).ok()?;
    (card.id == entry.id).then(|| Arc::new(card.sanitized()))
}

impl Link for Shared {
    fn claim(&self, id: InstanceId) -> Result<(), ClaimError> {
        let mut state = self.state();
        if state.members.contains_key(&id) {
            return Err(ClaimError::Taken);
        }
        let entry = Entry { id, session: RouteId::random().0, layout: self.layout };
        let place = self.register.enter(entry).map_err(|e| ClaimError::Broken(e.into()))?.ok_or(ClaimError::Taken)?;
        let board = Board::create(&self.node, id, place.entry.session).map_err(ClaimError::Broken)?;
        let (inbox, outbox, seen, status) = (Vec::new(), VecDeque::new(), HashMap::new(), Vec::new());
        let member = Member { place, board, card: None, announced: String::new(), inbox, outbox, seen, status };
        state.members.insert(id, member);
        Ok(())
    }

    fn leave(&self, id: InstanceId) {
        self.state().members.remove(&id);
    }

    fn publish(&self, card: Arc<Card>) {
        let mut state = self.state();
        let Some(member) = state.members.get_mut(&card.id) else { return };
        if let Ok(text) = serde_json::to_vec(&*card) {
            member.board.write_card(&text);
        }
        if member.announced != card.name
            && self.register.announce(&member.place.entry, &card.name, &card.synth, &card.version).is_ok()
        {
            member.announced.clone_from(&card.name);
        }
        member.card = Some(card);
    }

    fn cards(&self) -> Vec<Arc<Card>> {
        let mut state = self.state();
        self.look(&mut state);
        for (entry, peer) in &mut state.peers {
            let head = peer.board.head();
            if head.revision != peer.revision
                && let Some(text) = peer.board.card(&head)
            {
                // One that makes no sense now does not later either.
                peer.revision = head.revision;
                if let Some(card) = read_card(entry, &text) {
                    peer.dests = card.dests.iter().map(|d| (short(&d.id), d.id.clone())).collect();
                    peer.card = Some(card);
                }
            }
        }
        let own = state.members.values().filter_map(|m| m.card.clone());
        own.chain(state.peers.values().filter_map(|p| p.card.clone())).collect()
    }

    fn post(&self, from: InstanceId, to: InstanceId, edit: Edit) {
        let mut state = self.state();
        if let Some(member) = state.members.get_mut(&to) {
            member.inbox.push(edit);
            return;
        }
        let session = state.peers.keys().find(|e| e.id == to).map(|e| e.session);
        if let Some((session, sender)) = session.zip(state.members.get_mut(&from))
            && let Ok(text) = serde_json::to_vec(&edit)
        {
            sender.outbox.push_back((to, session, text));
        }
    }

    fn inbox(&self, id: InstanceId) -> Vec<Edit> {
        let mut state = self.state();
        let State { members, peers, .. } = &mut *state;
        let Some(member) = members.get_mut(&id) else { return Vec::new() };
        for (to, session, text) in member.outbox.drain(..AT_ONCE.min(member.outbox.len())) {
            member.board.write_post(to, session, &text);
        }
        let mut edits = std::mem::take(&mut member.inbox);
        member.seen.retain(|e, _| peers.contains_key(e));
        for (entry, peer) in peers {
            let head = peer.board.head();
            let seen = member.seen.entry(entry.clone()).or_insert(0);
            if head.posted != *seen {
                let texts = peer.board.posts(&head, *seen, id, member.place.entry.session);
                edits.extend(texts.iter().filter_map(|text| serde_json::from_slice(text).ok()));
                *seen = head.posted;
            }
        }
        edits
    }

    fn publish_status(&self, id: InstanceId, status: &[RouteStatus]) {
        let mut state = self.state();
        let Some(member) = state.members.get_mut(&id) else { return };
        let raw = |s: &RouteStatus| {
            let (route, source, dest, state) = (s.route.0, split(s.source), short(&s.dest), s.state as u32);
            RawState { route, source, dest, state, delay: s.delay, level: s.level }
        };
        let all: Vec<RawState> = status.iter().map(raw).collect();
        member.board.write_states(&all);
        member.status = status.to_vec();
    }

    fn status(&self) -> Vec<RouteStatus> {
        let state = self.state();
        let own = state.members.values().flat_map(|m| m.status.clone());
        let others = state.peers.values().filter_map(|p| Some((p, p.card.as_ref()?))).flat_map(|(peer, card)| {
            let states = peer.board.states(&peer.board.head()).into_iter();
            states.filter_map(|s| {
                Some(RouteStatus {
                    route: RouteId(s.route),
                    synth: card.id,
                    source: join(s.source),
                    dest: peer.dests.get(&s.dest)?.clone(),
                    state: *RouteState::ALL.get(s.state as usize)?,
                    delay: s.delay,
                    level: if s.level.is_finite() { s.level } else { 0.0 },
                })
            })
        });
        own.chain(others).collect()
    }

    fn outdated(&self) -> Vec<Outdated> {
        self.state().outdated.clone()
    }

    fn create_lane(&self, id: InstanceId, serial: u64, rate: Rate) -> Result<Box<dyn LaneWriter>, LinkError> {
        Ok(Box::new(Lane::create(&self.node, id, serial, rate)?))
    }

    fn open_lane(&self, id: InstanceId, serial: u64) -> Option<Box<dyn LaneReader>> {
        if self.state().closed.get(&(id, serial)).is_some_and(|tried| tried.elapsed() < AGAIN) {
            return None;
        }
        let lane = OpenLane::open(&self.node, id, serial);
        if lane.is_err() {
            self.state().closed.insert((id, serial), Instant::now());
        }
        Some(Box::new(lane.ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_in_the_library_stays_here() {
        unharmed(|| panic!("on purpose"));
    }
}
