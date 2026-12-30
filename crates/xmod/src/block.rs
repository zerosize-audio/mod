//! What a synth sees while it renders.

use std::marker::PhantomData;

use crate::{Fold, Modulate, Note, Ports, SourceInfo, Voice};

/// Which voice a source with [`Fold::Newest`] follows.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Follow {
    slot: Option<u8>,
    /// `slot` plays the newest note. Until that voice starts, the one before it goes on.
    settled: bool,
    /// The voice that `slot` took over from in this block, and the frame at which it did.
    before: Option<(u8, usize)>,
    offered: Option<u8>,
    written: bool,
}

/// The buffers behind a [`ModBlock`]. Allocated once.
#[derive(Default)]
pub(crate) struct Buffers {
    pub(crate) dests: Vec<Vec<f32>>,
    pub(crate) routed: Vec<bool>,
    pub(crate) taps: Vec<Vec<f32>>,
    pub(crate) wanted: Vec<bool>,
    pub(crate) infos: Vec<Option<SourceInfo>>,
    follow: Vec<Follow>,
    newest: Option<(u8, u8)>,
}

impl Buffers {
    pub(crate) fn new<M: Modulate>(frames: usize) -> Self {
        let (sources, dests) = (M::Source::ALL.len(), M::Dest::ALL.len());
        Self {
            dests: vec![vec![0.0; frames]; dests],
            routed: vec![false; dests],
            taps: vec![vec![0.0; frames]; sources],
            wanted: vec![false; sources],
            infos: M::Source::ALL.iter().map(|s| M::source(*s).shared()).collect(),
            follow: vec![Follow::default(); sources],
            newest: None,
        }
    }

    pub(crate) fn note_on(&mut self, key: u8, channel: u8) {
        self.newest = Some((key, channel));
        self.follow.iter_mut().for_each(|f| f.settled = false);
    }

    pub(crate) fn note(&mut self, note: &Note) {
        if let Note::On { key, channel, .. } = *note {
            self.note_on(key, channel);
        }
    }

    /// Lets the synth render one block. `routed`, `dests` and `wanted` are already set.
    pub(crate) fn render<M: Modulate>(&mut self, synth: &mut M, out: [&mut [f32]; 2]) {
        let frames = out[0].len();
        for (tap, wanted) in self.taps.iter_mut().zip(&self.wanted) {
            if *wanted {
                tap[..frames].fill(0.0);
            }
        }
        self.follow.iter_mut().for_each(|f| (f.before, f.offered, f.written) = (None, None, false));
        synth.render(&mut ModBlock { frames, buffers: self, synth: PhantomData }, out);
        for follow in &mut self.follow {
            // The followed voice has ended, or firmware plays notes that nobody sent it. Take one that sounds.
            if !follow.written {
                follow.slot = follow.offered;
            }
        }
    }
}

/// One block of modulation: offsets to read, and sources to fill in.
pub struct ModBlock<'a, M: Modulate> {
    frames: usize,
    buffers: &'a mut Buffers,
    synth: PhantomData<fn(M)>,
}

impl<M: Modulate> ModBlock<'_, M> {
    /// Frames to render, at the engine's rate.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The offset for each frame, in the destination's unit. `None` if nothing is routed there: use the ordinary, fast
    /// path, so that the output stays exactly the same.
    ///
    /// All voices get the same offset for now. Name the voice anyway; it will matter once voices are routed to voices.
    #[must_use]
    pub fn audio(&self, dest: M::Dest, _voice: Option<Voice>) -> Option<&[f32]> {
        let i = dest.index();
        self.buffers.routed[i].then(|| &self.buffers.dests[i][..self.frames])
    }

    /// The offset at one frame, for an engine that looks only once per tick. 0 if nothing is routed.
    #[must_use]
    pub fn control(&self, dest: M::Dest, voice: Option<Voice>, frame: usize) -> f32 {
        self.audio(dest, voice).map_or(0.0, |offsets| offsets[frame])
    }

    /// Is anyone listening to this source? If not, there is no need to compute it.
    #[must_use]
    pub fn wanted(&self, source: M::Source) -> bool {
        self.buffers.wanted[source.index()]
    }

    /// Where to add this voice's samples for the frames from `start` to `end`. `None` if they are not needed.
    fn target(&mut self, source: M::Source, voice: Option<Voice>, start: usize, end: usize) -> Option<&mut [f32]> {
        let i = source.index();
        let b = &mut *self.buffers;
        let info = b.infos[i].as_ref().filter(|_| b.wanted[i])?;
        let follow = &mut b.follow[i];
        if let (Fold::Newest, Some(voice)) = (info.fold, voice) {
            if !follow.settled && b.newest.is_none_or(|n| n == (voice.key, voice.channel)) {
                follow.before = follow.slot.filter(|slot| *slot != voice.slot).map(|slot| (slot, start));
                follow.slot = Some(voice.slot);
                follow.settled = true;
                if follow.before.is_some() {
                    b.taps[i][start..self.frames].fill(0.0);
                }
            }
            if let Some((slot, until)) = follow.before
                && slot == voice.slot
            {
                return (start < until).then(|| &mut b.taps[i][start..end.min(until)]);
            }
            if follow.slot != Some(voice.slot) {
                follow.offered = Some(voice.slot);
                return None;
            }
        }
        follow.written = true;
        Some(&mut b.taps[i][start..end])
    }

    /// Publishes samples of a source, starting at frame `offset`. Pass the voice for a source that belongs to voices.
    ///
    /// # Panics
    ///
    /// If the samples do not fit into the block.
    pub fn tap(&mut self, source: M::Source, voice: Option<Voice>, offset: usize, samples: &[f32]) {
        assert!(offset + samples.len() <= self.frames, "the samples fit into the block");
        if let Some(tap) = self.target(source, voice, offset, offset + samples.len()) {
            for (y, x) in tap.iter_mut().zip(samples) {
                *y += x;
            }
        }
    }

    /// Publishes one value for the whole block.
    pub fn hold(&mut self, source: M::Source, voice: Option<Voice>, value: f32) {
        if let Some(tap) = self.target(source, voice, 0, self.frames) {
            for y in tap {
                *y += value;
            }
        }
    }
}
