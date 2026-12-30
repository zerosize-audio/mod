//! Tests that every synth runs. They find what the compiler cannot see: a parameter that nobody declared, a source that
//! stays silent, a destination that does nothing, sound that changes although nothing is routed.
//!
//! ```no_run
//! # use zerosize_xmod::{Modulate, conformance::Conformance};
//! # fn example<MySynth: Modulate>(new: fn() -> MySynth, play: fn(&mut MySynth, u8, bool)) {
//! Conformance::<MySynth>::new(new, play)
//!     .ids("lfo\nosc1\ncutoff\npitch\n") // include_str!("xmod-ids.txt")
//!     .check()
//!     .unwrap();
//! # }
//! ```

use std::{collections::BTreeSet, fmt};

use crate::{Modulate, PortId, Ports, Rate, Share, block::Buffers, builtin, math::sane_sample};

/// What is wrong with a synth. One line for each problem.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Problems(pub Vec<String>);

impl fmt::Display for Problems {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|p| writeln!(f, "- {p}"))
    }
}

impl std::error::Error for Problems {}

type Stereo = Vec<[f32; 2]>;
type Play<M> = Box<dyn Fn(&mut M, u8, bool)>;

/// Checks a synth. See the [module](self).
pub struct Conformance<M: Modulate> {
    new: Box<dyn Fn() -> M>,
    play: Play<M>,
    ids: Option<String>,
    baseline: Option<Stereo>,
    exempt: Vec<(&'static str, &'static str)>,
    frames: usize,
    block: usize,
}

impl<M: Modulate> Conformance<M> {
    /// `new` makes a synth with a patch that uses as many ports as possible. `play` starts (`true`) or stops a key.
    /// Both must do the same every time.
    pub fn new(new: impl Fn() -> M + 'static, play: impl Fn(&mut M, u8, bool) + 'static) -> Self {
        Self {
            new: Box::new(new),
            play: Box::new(play),
            ids: None,
            baseline: None,
            exempt: Vec::new(),
            frames: 48_000,
            block: 64,
        }
    }

    /// The list of all port ids, one per line, that is kept in the repository. Projects store ids: this finds one that
    /// was renamed or deleted. Get the first list from [`id_list`].
    #[must_use]
    pub fn ids(mut self, list: &str) -> Self {
        self.ids = Some(list.to_owned());
        self
    }

    /// What the synth rendered before XMOD was added, playing [`the test notes`](Self::render_plain). The output
    /// without routes must be the same to the last bit.
    #[must_use]
    pub fn baseline(mut self, output: Vec<[f32; 2]>) -> Self {
        self.baseline = Some(output);
        self
    }

    /// A port that has no effect in the test patch, and why. It is not listened to or moved.
    #[must_use]
    pub fn exempt(mut self, id: &'static str, why: &'static str) -> Self {
        self.exempt.push((id, why));
        self
    }

    /// Frames to render for each check, 48 000 if not set, and the length of a block, 64 if not set.
    ///
    /// # Panics
    ///
    /// If one of them is 0.
    #[must_use]
    pub fn length(mut self, frames: usize, block: usize) -> Self {
        assert!(frames > 0 && block > 0);
        (self.frames, self.block) = (frames, block);
        self
    }

    /// Renders the test notes with nothing routed: keys 48, 55 and 64 one after another, all released after two thirds.
    #[must_use]
    pub fn render_plain(&self) -> Vec<[f32; 2]> {
        self.run(&mut self.buffers()).0
    }

    fn buffers(&self) -> Buffers {
        Buffers::new::<M>(self.block)
    }

    /// Returns the output, and for each source the lowest and highest value and whether it was always finite.
    fn run(&self, buffers: &mut Buffers) -> (Stereo, Vec<(f32, f32, bool)>) {
        let mut synth = (self.new)();
        let mut seen = vec![(f32::MAX, f32::MIN, true); M::Source::ALL.len()];
        let mut output = Vec::with_capacity(self.frames);
        let (mut left, mut right) = (vec![0.0; self.block], vec![0.0; self.block]);
        let blocks = self.frames.div_ceil(self.block);
        let keys = [48, 55, 64];
        for block in 0..blocks {
            for (i, key) in keys.into_iter().enumerate() {
                if block == i * blocks / 12 {
                    (self.play)(&mut synth, key, true);
                    buffers.note_on(key, 0);
                }
                if block == blocks * 2 / 3 {
                    (self.play)(&mut synth, key, false);
                }
            }
            left.fill(0.0);
            right.fill(0.0);
            buffers.render(&mut synth, [&mut left, &mut right]);
            output.extend(left.iter().zip(&right).map(|(l, r)| [*l, *r]));
            for (i, seen) in seen.iter_mut().enumerate().filter(|(i, _)| buffers.wanted[*i]) {
                for x in &buffers.taps[i] {
                    *seen = (seen.0.min(*x), seen.1.max(*x), seen.2 && x.is_finite());
                }
            }
        }
        (output, seen)
    }

    /// Runs all checks.
    ///
    /// # Errors
    ///
    /// Everything that is wrong.
    pub fn check(&self) -> Result<(), Problems> {
        let mut problems = self.declarations();
        // Behaviour means little while names are wrong, but it is still worth knowing.
        problems.extend(self.behaviour());
        if problems.is_empty() { Ok(()) } else { Err(Problems(problems)) }
    }

    fn declarations(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut ids = BTreeSet::new();
        for (id, why) in all::<M>() {
            let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c);
            if id.0.is_empty() || !id.0.chars().all(allowed) {
                problems.push(format!("{:?}: an id is made of a-z, 0-9, '.', '_' and '-'", id.0));
            }
            if id.0.starts_with(builtin::PREFIX) {
                problems.push(format!("{}: ids that start with {:?} belong to the SDK", id.0, builtin::PREFIX));
            }
            if !ids.insert(id.0) {
                problems.push(format!("{}: two ports have this id", id.0));
            }
            if why.is_some_and(|w| w.trim().is_empty()) {
                problems.push(format!("{}: is not shared, and there is no reason", id.0));
            }
        }
        for info in M::Source::ALL.iter().filter_map(|s| M::source(*s).shared()) {
            if info.name.is_empty() || info.group.is_empty() {
                problems.push(format!("{}: needs a name and a group", info.id.0));
            }
            if !(0.0..=1000.0).contains(&info.glide_ms) {
                problems.push(format!("{}: glide_ms is {}", info.id.0, info.glide_ms));
            }
        }
        for info in M::Dest::ALL.iter().filter_map(|d| M::dest(*d).shared()) {
            if info.name.is_empty() || info.group.is_empty() {
                problems.push(format!("{}: needs a name and a group", info.id.0));
            }
            if !(info.max_depth.is_finite() && info.max_depth > 0.0) {
                problems.push(format!("{}: max_depth is {}", info.id.0, info.max_depth));
            }
        }
        for id in (self.new)().inventory() {
            if !ids.contains(id.as_str()) {
                problems.push(format!("{id}: the synth has this parameter, but it is not a port"));
            }
        }
        for (id, why) in &self.exempt {
            if !ids.contains(id) || why.trim().is_empty() {
                problems.push(format!("{id}: an exemption needs a port and a reason"));
            }
        }
        if let Some(list) = &self.ids {
            let list: BTreeSet<&str> = list.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            for id in list.difference(&ids) {
                problems.push(format!("{id}: is in the list of ids, but there is no such port. Projects still use it"));
            }
            for id in ids.difference(&list) {
                problems.push(format!("{id}: is a new port. Add it to the list of ids"));
            }
        }
        problems
    }

    fn behaviour(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let plain = self.render_plain();
        if plain != self.render_plain() {
            problems.push("the synth does not render the same twice, so nothing else can be checked".to_owned());
            return problems;
        }
        if plain.iter().all(|x| *x == [0.0; 2]) {
            problems.push("the synth is silent while keys 48, 55 and 64 are held".to_owned());
        }
        if self.baseline.as_ref().is_some_and(|b| *b != plain) {
            problems.push("without routes, the output is not what it was before XMOD".to_owned());
        }
        let exempt = |id: PortId| self.exempt.iter().any(|(e, _)| *e == id.0);

        let mut buffers = self.buffers();
        buffers.wanted.fill(true);
        let (listened, seen) = self.run(&mut buffers);
        if listened != plain {
            problems.push("listening to the sources changes the output".to_owned());
        }
        for (source, (low, high, finite)) in M::Source::ALL.iter().zip(seen) {
            let Some(info) = M::source(*source).shared().filter(|i| !exempt(i.id)) else { continue };
            let id = info.id.0;
            // Audio may peak higher when voices add up.
            let limit = if info.rate == Rate::Audio { 16.0 } else { 1.01 };
            let floor = if info.bipolar { -limit } else { -0.01 };
            if !finite {
                problems.push(format!("{id}: publishes values that are not numbers"));
            } else if low == 0.0 && high == 0.0 {
                problems.push(format!("{id}: is declared as a source, but publishes nothing"));
            } else if low < floor || high > limit {
                problems.push(format!("{id}: goes from {low} to {high}, outside {floor} to {limit}"));
            }
        }

        for dest in M::Dest::ALL {
            let Some(info) = M::dest(*dest).shared().filter(|i| !exempt(i.id)) else { continue };
            let moves = [0.5, -0.5].into_iter().any(|part| {
                let mut buffers = self.buffers();
                buffers.routed[dest.index()] = true;
                buffers.dests[dest.index()].fill(part * info.max_depth);
                let output = self.run(&mut buffers).0;
                if output.iter().flatten().any(|x| !x.is_finite()) {
                    problems.push(format!("{}: moving it makes the output infinite", info.id.0));
                }
                output != plain
            });
            if !moves {
                problems.push(format!("{}: is declared as a destination, but moving it changes nothing", info.id.0));
            }
        }
        // Everything that is wrong with one ring is usually wrong with the others too.
        problems.extend((0..=M::Source::ALL.len()).find_map(|shift| self.feedback(shift).err()));
        problems
    }

    /// The synth in feedback loops, as when it modulates itself or modulates a neighbour that modulates it: every
    /// destination follows a source at full depth, one block late. `shift` says which source; the last one is the output.
    /// The routes end after half of the time, and then the synth has to play as if nothing had been.
    fn feedback(&self, shift: usize) -> Result<(), String> {
        /// What other synths would not hear any more either.
        const LOUDEST: f32 = 64.0;
        let mut synth = (self.new)();
        let mut buffers = self.buffers();
        buffers.wanted.fill(true);
        let sources = M::Source::ALL.len() + 1;
        let (mut left, mut right) = (vec![0.0; self.block], vec![0.0; self.block]);
        let blocks = self.frames.div_ceil(self.block).max(8);
        let mut alive = false;
        for block in 0..blocks {
            let looping = block < blocks / 2;
            if block == 0 || block == blocks * 3 / 4 {
                (self.play)(&mut synth, 48, true);
                buffers.note_on(48, 0);
            } else if block == blocks / 2 {
                (self.play)(&mut synth, 48, false);
            }
            for (i, dest) in M::Dest::ALL.iter().enumerate() {
                let Some(info) = M::dest(*dest).shared() else { continue };
                buffers.routed[i] = looping;
                let from = buffers.taps.get((i + shift) % sources).unwrap_or(&left);
                let depth = if (i + shift).is_multiple_of(2) { info.max_depth } else { -info.max_depth };
                for (y, x) in buffers.dests[i].iter_mut().zip(from) {
                    *y = (sane_sample(*x) * depth).clamp(-info.max_depth, info.max_depth);
                }
            }
            left.fill(0.0);
            right.fill(0.0);
            buffers.render(&mut synth, [&mut left, &mut right]);
            let output = || left.iter().chain(&right);
            let ring = || {
                let name = M::Source::ALL.get(shift % sources).and_then(|s| M::source(*s).shared());
                name.map_or("the output", |info| info.id.0)
            };
            if output().any(|x| !x.is_finite()) {
                return Err(format!("a feedback loop that starts at {} makes the output infinite", ring()));
            }
            if output().any(|x| x.abs() > LOUDEST) {
                return Err(format!("a feedback loop that starts at {} grows without limit", ring()));
            }
            alive |= block >= blocks * 3 / 4 && output().any(|x| *x != 0.0);
        }
        if alive { Ok(()) } else { Err("after a feedback loop, the synth stays silent".to_owned()) }
    }
}

/// Every port, and the reason if it is not shared.
fn all<M: Modulate>() -> impl Iterator<Item = (PortId, Option<&'static str>)> {
    let sources = M::Source::ALL.iter().map(|s| match M::source(*s) {
        Share::Shared(info) => (info.id, None),
        Share::NotShared { id, why } => (id, Some(why)),
    });
    let dests = M::Dest::ALL.iter().map(|d| match M::dest(*d) {
        Share::Shared(info) => (info.id, None),
        Share::NotShared { id, why } => (id, Some(why)),
    });
    sources.chain(dests)
}

/// The ids of all ports, one per line. Keep it in the repository and pass it to [`Conformance::ids`].
#[must_use]
pub fn id_list<M: Modulate>() -> String {
    let ids: BTreeSet<&str> = all::<M>().map(|(id, _)| id.0).collect();
    ids.into_iter().flat_map(|id| [id, "\n"]).collect()
}
