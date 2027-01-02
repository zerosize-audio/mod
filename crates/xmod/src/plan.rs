//! What the engine has to do: which lanes to read and write. Made in the background, handed to the audio thread.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed},
};

use crate::{Curve, NoteRoute, Wait, input::Line, output::Publisher};

/// How a route is doing.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(u8)]
pub enum RouteState {
    /// Nothing has arrived yet.
    #[default]
    Waiting,
    /// Working.
    Live,
    /// The source's data came too late just now. The route waits a little longer from here on.
    Late,
    /// The source has stopped rendering.
    Stopped,
    /// An audio route between hosts that run at different sample rates.
    OtherRate,
    /// The source's synth already sends as many sources as it can.
    NoLane,
}

impl RouteState {
    /// Every state, in order.
    pub const ALL: [Self; 6] = [Self::Waiting, Self::Live, Self::Late, Self::Stopped, Self::OtherRate, Self::NoLane];
}

/// Written by the engine, read by the page.
#[derive(Default)]
pub(crate) struct Meter {
    state: AtomicU8,
    delay: AtomicU32,
    level: AtomicU32,
}

impl Meter {
    pub(crate) fn set(&self, state: RouteState, delay: u32, level: f32) {
        self.state.store(state as u8, Relaxed);
        self.delay.store(delay, Relaxed);
        self.level.store(level.to_bits(), Relaxed);
    }

    pub(crate) fn get(&self) -> (RouteState, u32, f32) {
        let state = RouteState::ALL[usize::from(self.state.load(Relaxed))];
        (state, self.delay.load(Relaxed), f32::from_bits(self.level.load(Relaxed)))
    }
}

/// One lane to read, and the destination it moves.
pub(crate) struct Input {
    pub(crate) key: u64,
    pub(crate) dest: usize,
    /// 0 for a route that is muted or about to go.
    pub(crate) gain: f32,
    pub(crate) curve: Curve,
    pub(crate) bipolar: bool,
    pub(crate) control: bool,
    /// Not a signal but notes, and what the route does to them.
    pub(crate) notes: Option<NoteRoute>,
    /// Host frames by which this synth waits longer than the source's.
    pub(crate) lead: i64,
    pub(crate) meter: Arc<Meter>,
    /// `None` if the engine already has it, from the plan before.
    pub(crate) line: Option<Line>,
}

/// One source to publish.
pub(crate) struct Output {
    pub(crate) key: u64,
    /// The synth's own sources come first, then the built-in ones.
    pub(crate) source: usize,
    pub(crate) control: bool,
    /// `None` if the engine already has it, from the plan before.
    pub(crate) publisher: Option<Publisher>,
}

/// Both lists are sorted by key.
#[derive(Default)]
pub(crate) struct Plan {
    pub(crate) inputs: Vec<Input>,
    pub(crate) outputs: Vec<Output>,
}

impl Plan {
    /// Moves everything that goes on from the old plan into this one. Does not allocate.
    fn take_over(&mut self, old: &mut Self) {
        for new in self.inputs.iter_mut().filter(|i| i.line.is_none()) {
            if let Ok(i) = old.inputs.binary_search_by_key(&new.key, |i| i.key) {
                std::mem::swap(&mut new.line, &mut old.inputs[i].line);
            }
        }
        for new in self.outputs.iter_mut().filter(|o| o.publisher.is_none()) {
            if let Ok(i) = old.outputs.binary_search_by_key(&new.key, |o| o.key) {
                std::mem::swap(&mut new.publisher, &mut old.outputs[i].publisher);
            }
        }
    }
}

#[derive(Default)]
struct Slot {
    incoming: Option<Plan>,
    retired: Option<Plan>,
}

/// Where plans change hands. The engine never waits, and never frees memory: it gives the old plan back.
#[derive(Default)]
pub(crate) struct Exchange {
    slot: Mutex<Slot>,
    /// Frames the engine has rendered.
    pub(crate) frames: AtomicU64,
    /// The host's tempo, negative while the song stands.
    pub(crate) clock: AtomicU32,
    /// The host's longest block and sample rate, if the plugin can wait. 0 if not.
    pub(crate) host_buffer: AtomicU32,
    pub(crate) host_rate: AtomicU32,
    /// Host frames by which the plugin has to delay its input.
    pub(crate) wait: Wait,
}

impl Exchange {
    /// Background: drops what the engine gave back, and takes back a plan that it has not picked up yet.
    pub(crate) fn withdraw(&self) -> Option<Plan> {
        let (incoming, retired) = {
            let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
            (slot.incoming.take(), slot.retired.take())
        };
        drop(retired);
        incoming
    }

    /// Background: drops what the engine gave back.
    pub(crate) fn collect(&self) {
        let retired = self.slot.lock().unwrap_or_else(PoisonError::into_inner).retired.take();
        drop(retired);
    }

    /// Background.
    pub(crate) fn send(&self, plan: Plan) {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner).incoming = Some(plan);
    }

    /// Engine: switches to a new plan if there is one and nobody is using the slot right now.
    ///
    /// There is always room for the old one: [`withdraw`](Self::withdraw) has emptied the slot before each `send`.
    pub(crate) fn adopt(&self, plan: &mut Plan) {
        let Ok(mut slot) = self.slot.try_lock() else { return };
        if slot.retired.is_none()
            && let Some(mut new) = slot.incoming.take()
        {
            new.take_over(plan);
            slot.retired = Some(std::mem::replace(plan, new));
        }
    }
}
