//! The half of an instance that renders.

use std::{
    marker::PhantomData,
    sync::{Arc, atomic::Ordering::Relaxed},
};

use crate::{
    DestInfo, Modulate, Ports, Unit,
    block::Buffers,
    builtin::{self, Builtins},
    input::{Line, Now},
    math::{Sinc, soft_limit},
    notes::Arrivals,
    output::{History, Publisher, Steps},
    plan::{Exchange, Plan, RouteState},
};

/// Sample rates and the largest blocks. Known before the plugin renders.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Format {
    /// The host's sample rate.
    pub host_rate: f64,
    /// The rate at which the synth's engine renders.
    pub engine_rate: f64,
    /// The longest block the host may ask for, in host frames. Sets how late a route is.
    pub host_buffer: usize,
    /// The longest block given to [`Engine::render`], in engine frames.
    pub engine_buffer: usize,
}

/// When a block belongs to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Clock {
    /// Song position, in host frames, of the **input** that this block renders. A synth that renders on a worker thread
    /// sends the position along with the block.
    pub song: f64,
    /// The song is moving.
    pub playing: bool,
    /// Beats per minute, 120 if the host does not say.
    pub tempo: f64,
}

/// A note, as the plugin received it. `frame` counts engine frames from the start of the block.
#[derive(Clone, Copy, PartialEq, Debug)]
#[allow(missing_docs)]
pub enum Note {
    On { frame: u32, key: u8, channel: u8, velocity: f32 },
    Off { frame: u32, key: u8, channel: u8 },
}

impl Note {
    /// When it happens, in engine frames from the start of the block.
    #[must_use]
    pub fn frame(&self) -> u32 {
        match *self {
            Self::On { frame, .. } | Self::Off { frame, .. } => frame,
        }
    }
}

/// Renders a synth with its modulation. Move it to the thread that renders.
///
/// After [`prepare`](Self::prepare) it never allocates, and never waits for another thread unless it is
/// [offline](Self::set_offline).
pub struct Engine<M: Modulate> {
    exchange: Arc<Exchange>,
    plan: Plan,
    format: Option<Format>,
    offline: bool,
    /// The song moved in the last block.
    played: bool,
    /// Host frames before the current format, and engine frames since.
    stream: (f64, u64),
    buffers: Buffers,
    dests: Vec<Option<DestInfo>>,
    builtins: Builtins,
    builtin_taps: Vec<Vec<f32>>,
    builtin_wanted: [bool; builtin::COUNT],
    steps: Vec<(u32, Steps)>,
    histories: Vec<History>,
    to_host: Option<Sinc>,
    from_host: Option<Sinc>,
    window: Vec<f32>,
    signal: Vec<f32>,
    arrivals: Arrivals,
    synth: PhantomData<fn(M)>,
}

impl<M: Modulate> Engine<M> {
    pub(crate) fn new(exchange: Arc<Exchange>) -> Self {
        Self {
            exchange,
            plan: Plan::default(),
            format: None,
            offline: false,
            played: false,
            stream: (0.0, 0),
            buffers: Buffers::new::<M>(0),
            dests: M::Dest::ALL.iter().map(|d| M::dest(*d).shared()).collect(),
            builtins: Builtins::default(),
            builtin_taps: Vec::new(),
            builtin_wanted: [false; builtin::COUNT],
            steps: Vec::new(),
            histories: Vec::new(),
            to_host: None,
            from_host: None,
            window: Vec::new(),
            signal: Vec::new(),
            arrivals: Arrivals::new(),
            synth: PhantomData,
        }
    }

    /// Allocates everything. Call it when the host sets the sample rate and buffer size, before rendering.
    ///
    /// The keys that were held count as released, since a host that stops audio may never send their note-offs.
    ///
    /// # Panics
    ///
    /// If a rate is not positive or a buffer is empty.
    pub fn prepare(&mut self, format: Format) {
        assert!(format.host_rate > 0.0 && format.engine_rate > 0.0, "{format:?}");
        assert!(format.host_buffer > 0 && format.engine_buffer > 0, "{format:?}");
        let ratio = format.host_rate / format.engine_rate;
        self.stream = (self.host_stream().ceil(), 0);
        let frames = format.engine_buffer;
        let glides = |ms: f32| (f64::from(ms) * 0.001 * format.engine_rate) as u32;
        self.buffers = Buffers::new::<M>(frames);
        let infos = self.buffers.infos.iter().copied().chain(builtin::INFOS.map(Some));
        self.steps = infos.map(|i| (i.map_or(0, |i| glides(i.glide_ms)), Steps::default())).collect();
        self.to_host = Sinc::new(format.engine_rate, format.host_rate);
        self.from_host = Sinc::new(format.host_rate, format.engine_rate);
        self.histories = self.steps.iter().map(|_| History::new(self.to_host.as_ref(), frames)).collect();
        self.builtins.prepare(format.engine_rate);
        self.builtin_taps = vec![vec![0.0; frames]; builtin::COUNT];
        let margin = self.from_host.as_ref().map_or(0, |s| 2 * s.half()) + 4;
        self.window = vec![0.0; (frames as f64 * ratio).ceil() as usize + margin];
        self.signal = vec![0.0; frames];
        self.arrivals.prepare();
        self.plan.inputs.iter_mut().filter_map(|i| i.line.as_mut()).for_each(Line::unlock);
        self.plan.outputs.iter_mut().filter_map(|o| o.publisher.as_mut()).for_each(Publisher::restart);
        self.format = Some(format);
    }

    /// Whether the host bounces, which it does as fast as it can. Then [`render`](Self::render) waits for a source that is not
    /// ready, up to half a second, so that the bounce sounds like the song. Otherwise it never waits.
    pub const fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    fn host_stream(&self) -> f64 {
        self.stream.0 + self.format.map_or(0.0, |f| self.stream.1 as f64 * f.host_rate / f.engine_rate)
    }

    /// Passes on the notes that other plugins play on this one, in order of time. `frame` counts engine frames from the
    /// start of the block.
    ///
    /// Call it once before the frames are rendered, with the clock and the length that [`render`](Self::render) gets
    /// next, or the sum of the lengths if the plugin cuts the block into pieces. Treat the notes like those of the host,
    /// but do not delay them by the [wait](crate::Wait): they are in time with the modulation already. Pass them to
    /// `render` as well.
    ///
    /// Nothing comes before the plugin has called [`Panel::accept_notes`](crate::Panel::accept_notes). Every note that
    /// starts also ends, whatever happens to its source or to the route.
    pub fn notes(&mut self, clock: Clock, frames: usize, mut play: impl FnMut(Note)) {
        let Some(format) = self.format.filter(|_| frames > 0) else { return };
        self.exchange.adopt(&mut self.plan);
        self.follow_song(clock.playing);
        let now = Now {
            stream: self.host_stream(),
            song: clock.song,
            playing: clock.playing,
            rate: format.host_rate,
            ratio: format.host_rate / format.engine_rate,
            host_buffer: format.host_buffer as i64,
            offline: self.offline,
            sinc: self.from_host.as_ref(),
        };
        self.arrivals.receive(&mut self.plan, &now, frames, &mut play);
    }

    /// Renders one block of engine frames.
    ///
    /// `notes` are in order of time. They are only for the SDK's own sources, such as the gate, and for [`Fold::Newest`](crate::Fold::Newest):
    /// the synth starts and stops its notes itself. A plugin that cuts the host's buffer at each note passes the note with
    /// the block that begins with it. The block may be empty: then the synth renders 0 frames, as it would alone. `macros` are the plugin's four macro parameters, from 0 to 1. Without routes the synth renders exactly as it
    /// would alone. Before [`prepare`](Self::prepare) nothing is modulated.
    ///
    /// # Panics
    ///
    /// If the two channels differ in length.
    pub fn render(&mut self, synth: &mut M, clock: Clock, notes: &[Note], macros: [f32; 4], out: [&mut [f32]; 2]) {
        let [left, right] = out;
        assert_eq!(left.len(), right.len(), "both channels have the same length");
        let Some(format) = self.format else {
            self.buffers.render(synth, [left, right]);
            return;
        };
        if left.is_empty() {
            for note in notes {
                self.buffers.note(note);
                self.builtins.note(note);
            }
            self.buffers.render(synth, [left, right]);
            return;
        }
        let length = left.len();
        let blocks = left.chunks_mut(format.engine_buffer).zip(right.chunks_mut(format.engine_buffer));
        for (i, (left, right)) in blocks.enumerate() {
            let first = i * format.engine_buffer;
            let next = first + left.len();
            let begin = notes.partition_point(|n| (n.frame() as usize) < first);
            // A note past the end belongs to the last block.
            let end = if next == length { notes.len() } else { notes.partition_point(|n| (n.frame() as usize) < next) };
            let song =
                clock.song + if clock.playing { first as f64 * format.host_rate / format.engine_rate } else { 0.0 };
            self.block(synth, &format, Clock { song, ..clock }, (&notes[begin..end], first), macros, [left, right]);
        }
    }

    fn follow_song(&mut self, playing: bool) {
        if playing && !self.played {
            // A source may have been late once, as synths are while they boot. Those that we wait for get a new chance.
            let waited = self.plan.inputs.iter_mut().filter(|i| i.lead > 0);
            waited.filter_map(|i| i.line.as_mut()).for_each(Line::unlock);
        }
        self.played = playing;
    }

    fn block(
        &mut self,
        synth: &mut M,
        format: &Format,
        clock: Clock,
        (notes, first): (&[Note], usize),
        macros: [f32; 4],
        [left, right]: [&mut [f32]; 2],
    ) {
        self.exchange.adopt(&mut self.plan);
        self.exchange.clock.store((clock.tempo as f32 * if clock.playing { 1.0 } else { -1.0 }).to_bits(), Relaxed);
        for note in notes {
            self.buffers.note(note);
        }
        self.follow_song(clock.playing);
        let frames = left.len();
        let mut now = Now {
            stream: self.host_stream(),
            song: clock.song,
            playing: clock.playing,
            rate: format.host_rate,
            ratio: format.host_rate / format.engine_rate,
            host_buffer: format.host_buffer as i64,
            offline: self.offline,
            sinc: self.from_host.as_ref(),
        };
        Self::receive(
            &mut self.plan,
            &mut self.buffers,
            &self.dests,
            &now,
            &mut self.window,
            &mut self.signal[..frames],
        );

        let sources = M::Source::ALL.len();
        self.buffers.wanted.fill(false);
        self.builtin_wanted.fill(false);
        for output in &self.plan.outputs {
            match output.source.checked_sub(sources) {
                None => self.buffers.wanted[output.source] = true,
                Some(i) => self.builtin_wanted[i] = true,
            }
        }
        self.buffers.render(synth, [&mut *left, &mut *right]);
        let taps = &mut self.builtin_taps;
        self.builtins.render(taps, &self.builtin_wanted, [left, right], notes, first, macros);

        now.sinc = self.to_host.as_ref();
        for output in &mut self.plan.outputs {
            let Some(publisher) = &mut output.publisher else { continue };
            let i = output.source;
            if let Some(Some(tap)) = self.buffers.notes.get(i) {
                publisher.publish_notes(&now, frames, tap);
                continue;
            }
            let tap = if i < sources { &mut self.buffers.taps[i] } else { &mut self.builtin_taps[i - sources] };
            let (glide, steps) = &mut self.steps[i];
            if *glide > 0 {
                steps.smooth(&mut tap[..frames], *glide);
            }
            publisher.publish(&now, output.control, &tap[..frames], &mut self.histories[i]);
        }
        self.stream.1 += frames as u64;
        self.exchange.frames.fetch_add(frames as u64, Relaxed);
    }

    /// Adds up all routes for each destination.
    fn receive(
        plan: &mut Plan,
        buffers: &mut Buffers,
        dests: &[Option<DestInfo>],
        now: &Now<'_>,
        window: &mut [f32],
        signal: &mut [f32],
    ) {
        buffers.routed.fill(false);
        let ms = |ms: f64| (ms * 0.001 * now.rate / now.ratio) as u32;
        // Notes are asked for by `notes`.
        for input in plan.inputs.iter_mut().filter(|i| i.notes.is_none()) {
            let Some(line) = &mut input.line else { continue };
            line.set_lead(input.lead);
            let state = line.fetch(now, input.control, window, signal);
            if matches!(state, RouteState::Waiting | RouteState::OtherRate) {
                input.meter.set(state, 0, 0.0);
                continue;
            }
            let fades = line.gain.is_silent() || input.gain == 0.0;
            line.gain.go(input.gain, ms(if fades { 5.0 } else { 10.0 }));
            if line.gain.is_silent() {
                input.meter.set(state, line.delay(), 0.0);
                continue;
            }
            let sum = &mut buffers.dests[input.dest][..signal.len()];
            if !std::mem::replace(&mut buffers.routed[input.dest], true) {
                sum.fill(0.0);
            }
            let mut level = 0.0f32;
            for (y, x) in sum.iter_mut().zip(&*signal) {
                let value = input.curve.apply(*x, input.bipolar) * line.gain.next();
                level = level.max(value.abs());
                *y += value;
            }
            input.meter.set(state, line.delay(), level);
        }
        for ((sum, routed), info) in buffers.dests.iter_mut().zip(&buffers.routed).zip(dests) {
            let Some(info) = info.filter(|_| *routed) else { continue };
            for y in &mut sum[..signal.len()] {
                *y = match info.unit {
                    Unit::Sample => soft_limit(*y, info.max_depth),
                    _ => y.clamp(-info.max_depth, info.max_depth),
                };
            }
        }
    }
}
