//! Reading a lane at the right moment.
//!
//! Every source counts the frames it has rendered. That count, its *stream*, never jumps, so lanes are addressed by it.
//! Two plugins of one song differ by a constant number of frames, however often the song loops or jumps. The song
//! position is used once, to find that constant.

use std::time::{Duration, Instant};

use crate::{
    link::{CHUNK, CONTROL_STEP, Chunk, Head, LaneReader},
    math::{Glide, Sinc, sane_sample},
    notes::{Event, events},
    plan::RouteState,
};

/// More delay than this is a lost source, not a late one.
const MAX_DELAY: i64 = 16_384;

/// Plugins that convert rates round their song position. Smaller differences than this mean nothing.
const ROUNDING: i64 = 16;

/// A bounce waits this long for a source that has stopped.
const PATIENCE: Duration = Duration::from_millis(500);

/// Where the receiver is, and what it needs to convert.
pub(crate) struct Now<'a> {
    /// Host frames rendered before this block.
    pub(crate) stream: f64,
    pub(crate) song: f64,
    pub(crate) playing: bool,
    /// The host's sample rate.
    pub(crate) rate: f64,
    /// Host frames per engine frame.
    pub(crate) ratio: f64,
    /// The longest block the host may ask for.
    pub(crate) host_buffer: i64,
    pub(crate) offline: bool,
    pub(crate) sinc: Option<&'a Sinc>,
}

/// A lane being read.
pub(crate) struct Line {
    reader: Box<dyn LaneReader>,
    /// The source's stream minus ours, for the same moment of the song.
    offset: Option<i64>,
    /// The offset comes from the song, not from who happened to render first.
    by_song: bool,
    /// Another offset that the song suggests, and for how many frames it has.
    doubt: (i64, f64),
    delay: i64,
    /// Host frames by which we wait longer than the source's synth.
    lead: i64,
    seen: i64,
    /// Frames that were missing since the source last moved.
    missing: i64,
    stalled: f64,
    /// A bounce has waited for the source in vain.
    gave_up: bool,
    chunk: Chunk,
    last: f32,
    /// Everything before this frame of the source's stream was read. Only for notes.
    read: Option<i64>,
    presence: Glide,
    pub(crate) gain: Glide,
}

impl Line {
    pub(crate) fn new(reader: Box<dyn LaneReader>) -> Self {
        let mut presence = Glide::default();
        presence.go(1.0, 1);
        presence.next();
        Self {
            reader,
            offset: None,
            by_song: false,
            doubt: (0, 0.0),
            delay: 0,
            lead: 0,
            seen: i64::MIN,
            missing: 0,
            stalled: 0.0,
            gave_up: false,
            chunk: Chunk::EMPTY,
            last: 0.0,
            read: None,
            presence,
            gain: Glide::default(),
        }
    }

    pub(crate) fn delay(&self) -> u32 {
        self.delay as u32
    }

    /// Look for the source again, because our own stream or format has changed.
    pub(crate) fn unlock(&mut self) {
        self.offset = None;
    }

    /// The plugins have begun to wait longer, or less.
    pub(crate) fn set_lead(&mut self, lead: i64) {
        if std::mem::replace(&mut self.lead, lead) != lead {
            self.offset = None;
        }
    }

    /// Fills `out` with the source, at the engine's rate. The state is `Waiting` or `OtherRate` if there is no signal.
    pub(crate) fn fetch(&mut self, now: &Now<'_>, control: bool, window: &mut [f32], out: &mut [f32]) -> RouteState {
        let Some(head) = self.reader.head().filter(Head::is_plausible) else { return RouteState::Waiting };
        let moved = head.end != self.seen;
        self.seen = head.end;
        if head.rate != now.rate {
            return if control { self.newest_value(&head, out) } else { RouteState::OtherRate };
        }
        if moved {
            self.make_up(now);
        }
        let host_frames = out.len() as f64 * now.ratio;
        let look = match (control, now.sinc) {
            (true, _) => CONTROL_STEP,
            (false, None) => 0,
            (false, Some(sinc)) => sinc.half() as i64 + 1,
        };
        let offset = self.align(&head, now, look, host_frames);

        let start = now.stream + offset as f64 - self.delay as f64;
        let step = if control { CONTROL_STEP as f64 } else { 1.0 };
        let (start, ratio) = (start / step, now.ratio / step);
        let end = start + (out.len() - 1) as f64 * ratio;
        let (first, last) = match (control, now.sinc) {
            (true, _) => (start.floor() as i64, end.floor() as i64 + 1),
            (false, None) => (start.floor() as i64, end.floor() as i64),
            (false, Some(s)) => (start.floor() as i64 + 1 - s.half() as i64, end.floor() as i64 + s.half() as i64),
        };

        if first * (step as i64) < head.start {
            return RouteState::Waiting;
        }
        let needed = (last + 1) * step as i64;
        let missing = needed - if now.offline { self.wait_for(needed, &head) } else { head.end };
        let window = &mut window[..(last + 1 - first) as usize];
        if missing > 0 || !self.read(first, window) {
            if missing <= 0 || self.delay > MAX_DELAY {
                // So old that it has been overwritten.
                self.offset = None;
            }
            self.missing = self.missing.max(missing);
            self.stalled += host_frames;
            if !control {
                self.presence.go(0.0, (0.005 * now.rate / now.ratio) as u32);
            }
            for y in out {
                *y = self.last * self.presence.next();
            }
            return if self.stalled < 0.1 * now.rate { RouteState::Late } else { RouteState::Stopped };
        }

        self.presence.go(1.0, (0.005 * now.rate / now.ratio) as u32);
        for (i, y) in out.iter_mut().enumerate() {
            let x = start + i as f64 * ratio;
            let k = (x.floor() as i64 - start.floor() as i64) as usize;
            let fraction = (x - x.floor()) as f32;
            let value = match (control, now.sinc) {
                (true, _) => window[k] + (window[k + 1] - window[k]) * fraction,
                (false, None) => window[k],
                (false, Some(sinc)) => sinc.at(&window[k..], fraction),
            };
            self.last = value;
            *y = value * self.presence.next();
        }
        RouteState::Live
    }

    /// The source goes on after something was missing.
    fn make_up(&mut self, now: &Now<'_>) {
        // A gap longer than any delay is not lateness: the streams have come apart.
        if (1..=MAX_DELAY).contains(&self.missing) && self.stalled < 0.1 * now.rate {
            self.delay += (self.missing + 63) / 64 * 64;
        } else if self.missing > 0 {
            self.offset = None;
        }
        (self.missing, self.stalled, self.gave_up) = (0, 0.0, false);
    }

    /// Passes on the notes of a block of this many engine frames. One that comes late is played at once, and none is
    /// played twice.
    pub(crate) fn fetch_notes(
        &mut self,
        now: &Now<'_>,
        frames: usize,
        play: &mut impl FnMut(u32, Event),
    ) -> RouteState {
        let Some(head) = self.reader.head().filter(Head::is_plausible) else { return RouteState::Waiting };
        let moved = head.end != self.seen;
        self.seen = head.end;
        if head.rate != now.rate {
            self.read = None;
            return RouteState::OtherRate;
        }
        if moved {
            self.make_up(now);
        }
        let host_frames = frames as f64 * now.ratio;
        // Where rates are converted, both sides round.
        let offset = self.align(&head, now, i64::from(now.sinc.is_some()), host_frames);
        let start = now.stream + offset as f64 - self.delay as f64;
        let (first, needed) = (start.floor() as i64, (start + host_frames).floor() as i64);
        if needed <= head.start {
            return RouteState::Waiting;
        }
        let end = if now.offline { self.wait_for(needed, &head) } else { head.end };

        let from = self.read.unwrap_or(first).max(head.start);
        let from = if (from - first).abs() <= MAX_DELAY {
            from
        } else {
            // The streams have come apart. Nobody knows what happened in between.
            play(0, Event::AllOff);
            first
        };
        let until = needed.min(end).max(from);
        let chunks = from.div_euclid(CHUNK as i64)..=(until - 1).div_euclid(CHUNK as i64);
        for n in chunks.filter(|_| until > from) {
            if !self.reader.chunk(n, &mut self.chunk) || self.chunk.position != n * CHUNK as i64 {
                play(0, Event::AllOff);
                continue;
            }
            for (position, event) in events(&self.chunk).filter(|(p, _)| (from..until).contains(p)) {
                let frame = ((position as f64 - start) / now.ratio).round().max(0.0);
                play((frame as u32).min(frames as u32 - 1), event);
            }
        }
        self.read = Some(until);

        if needed <= end {
            return RouteState::Live;
        }
        self.missing = self.missing.max(needed - end);
        self.stalled += host_frames;
        if self.stalled < 0.1 * now.rate { RouteState::Late } else { RouteState::Stopped }
    }

    /// A bounce runs as fast as it can, and a source that renders on a worker may need a moment. Returns where its data
    /// ends then.
    fn wait_for(&mut self, needed: i64, head: &Head) -> i64 {
        let began = Instant::now();
        let mut end = head.end;
        while end < needed && !self.gave_up {
            std::thread::sleep(Duration::from_micros(100));
            match self.reader.head().filter(Head::is_plausible) {
                Some(new) if new.end >= end => end = new.end,
                _ => self.gave_up = true,
            }
            // It may have stopped for good. Once it moves again, it is waited for again.
            self.gave_up |= began.elapsed() > PATIENCE;
        }
        self.seen = end;
        end
    }

    /// Finds the constant between the two streams. `look`: how far past the block we have to read.
    fn align(&mut self, head: &Head, now: &Now<'_>, look: i64, host_frames: f64) -> i64 {
        // What we render now, we got `lead` frames earlier than the source got what it renders now.
        let streams = (head.stream - now.stream).round() as i64 - self.lead;
        // Two hosts have two songs. Then the song says nothing about our streams.
        let by_song = (head.playing && now.playing)
            .then(|| ((head.stream - head.song) - (now.stream - now.song)).round() as i64)
            .filter(|by_song| (by_song - streams).abs() <= MAX_DELAY);
        if let (Some(offset), Some(by_song)) = (self.offset, by_song) {
            // When the song jumps, one of the two gets there first. Only a lasting difference counts.
            let again = (by_song - self.doubt.0).abs() <= ROUNDING;
            if (by_song - offset).abs() <= ROUNDING {
                (self.doubt, self.by_song) = ((0, 0.0), true);
            } else if !self.by_song || (again && self.doubt.1 > 0.1 * now.rate + self.lead.abs() as f64) {
                self.offset = None;
            } else {
                self.doubt = (by_song, if again { self.doubt.1 } else { 0.0 } + host_frames);
            }
        }
        if let Some(offset) = self.offset {
            return offset;
        }
        let offset = by_song.unwrap_or(streams);
        (self.offset, self.by_song) = (Some(offset), by_song.is_some());
        self.doubt = (0, 0.0);
        self.missing = 0;
        // Whoever waits long enough is not late.
        self.delay = (now.host_buffer + look + i64::from(head.trail) - self.lead).max(0);
        offset
    }

    fn read(&mut self, first: i64, out: &mut [f32]) -> bool {
        let mut done = 0;
        while done < out.len() {
            let at = first + done as i64;
            let (n, skip) = (at.div_euclid(CHUNK as i64), at.rem_euclid(CHUNK as i64) as usize);
            let count = (CHUNK - skip).min(out.len() - done);
            let part = &mut out[done..done + count];
            let position = n * CHUNK as i64;
            let has_it = |chunk: &Chunk| chunk.position == position && chunk.len as usize >= skip + count;
            let ready = has_it(&self.chunk) || (self.reader.chunk(n, &mut self.chunk) && has_it(&self.chunk));
            if !ready {
                self.chunk.position = i64::MIN;
                return false;
            }
            for (y, x) in part.iter_mut().zip(&self.chunk.samples[skip..]) {
                *y = sane_sample(*x);
            }
            done += count;
        }
        true
    }

    /// A control source in a host with another sample rate: positions mean nothing, so follow its newest value.
    fn newest_value(&mut self, head: &Head, out: &mut [f32]) -> RouteState {
        let mut value = [self.last];
        if !self.read(head.end / CONTROL_STEP - 1, &mut value) {
            return RouteState::Waiting;
        }
        let step = (value[0] - self.last) / out.len() as f32;
        for y in out {
            self.last += step;
            *y = self.last;
        }
        self.last = value[0];
        RouteState::Live
    }
}
