//! What a synth shares: its ports, and the [`Modulate`] trait that declares them.

use serde::{Deserialize, Serialize};

use crate::ModBlock;

/// The permanent name of a port. Projects store it, so it must never change.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct PortId(pub &'static str);

/// How often a port's value changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Rate {
    /// One value per 32 host frames is enough.
    Control,
    /// Every sample counts.
    Audio,
}

/// Whether a port belongs to the whole synth or to each voice.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Scope {
    /// One for the whole synth.
    Global,
    /// One for each voice.
    Voice,
}

/// How the voices of a source become one signal.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Fold {
    /// The voice that plays the newest note. For LFOs and envelopes.
    Newest,
    /// All voices added up. For oscillators.
    Sum,
}

/// What a destination's offset is measured in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Unit {
    /// The parameter's own range, from 0 to 1.
    Normalized,
    /// Pitch.
    Semitones,
    /// Filter frequency.
    Octaves,
    /// Phase, in turns.
    Cycles,
    /// Thru-zero FM, as a ratio of the carrier's frequency.
    LinearFm,
    /// Added to a linear gain.
    Gain,
    /// Audio, added to a signal.
    Sample,
}

/// What a source is, so that a route can use the same one on every synth.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[allow(missing_docs)]
pub enum SourceRole {
    Audio,
    Level,
    Gate,
    Velocity,
    Note,
    Lfo,
    Env,
}

/// What a destination does, so that a route to ALL finds it on every synth.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[allow(missing_docs)]
pub enum DestRole {
    Pitch,
    Cutoff,
    Resonance,
    Shape,
    Level,
    Pan,
    AudioIn,
}

impl DestRole {
    /// The unit every destination with this role must use, so that one depth fits all synths.
    #[must_use]
    pub const fn unit(self) -> Unit {
        match self {
            Self::Pitch => Unit::Semitones,
            Self::Cutoff => Unit::Octaves,
            Self::Resonance | Self::Shape | Self::Pan => Unit::Normalized,
            Self::Level => Unit::Gain,
            Self::AudioIn => Unit::Sample,
        }
    }
}

/// Describes a source.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SourceInfo {
    /// Permanent name.
    pub id: PortId,
    /// Heading on the XMOD page.
    pub group: &'static str,
    /// Name on the XMOD page.
    pub name: &'static str,
    /// How often it changes.
    pub rate: Rate,
    /// Synth or voice.
    pub scope: Scope,
    /// How voices become one signal.
    pub fold: Fold,
    /// Time over which to smooth a source that moves in steps. 0 passes it on as it is.
    pub glide_ms: f32,
    /// −1 to 1 rather than 0 to 1.
    pub bipolar: bool,
    /// What it is.
    pub role: Option<SourceRole>,
}

/// Describes a destination.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DestInfo {
    /// Permanent name.
    pub id: PortId,
    /// Heading on the XMOD page.
    pub group: &'static str,
    /// Name on the XMOD page.
    pub name: &'static str,
    /// How often the synth reads it.
    pub rate: Rate,
    /// Synth or voice.
    pub scope: Scope,
    /// What the offset is measured in.
    pub unit: Unit,
    /// The sum of all routes stays within ± this.
    pub max_depth: f32,
    /// What it does. Several destinations of a synth may share a role.
    pub role: Option<DestRole>,
}

/// Every port is either shared, or left out for a reason that is written down.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Share<T> {
    /// Other synths can use it.
    Shared(T),
    /// They cannot.
    NotShared {
        /// Permanent name.
        id: PortId,
        /// The reason. XMOD can show it.
        why: &'static str,
    },
}

impl<T> Share<T> {
    /// The description, if the port is shared.
    pub fn shared(self) -> Option<T> {
        match self {
            Self::Shared(info) => Some(info),
            Self::NotShared { .. } => None,
        }
    }
}

/// A list of ports. Write it with [`ports!`](crate::ports), never by hand: the macro cannot leave one out.
pub trait Ports: Copy + Eq + Send + 'static {
    /// Every port, in order.
    const ALL: &'static [Self];
    /// The position in [`ALL`](Self::ALL).
    fn index(self) -> usize;
}

/// Writes an enum of ports and its [`Ports`] implementation from one list.
///
/// ```
/// zerosize_xmod::ports! {
///     /// What this synth sends.
///     pub enum Source { Lfo, Osc1, Osc2 }
/// }
/// use zerosize_xmod::Ports;
/// assert_eq!(Source::ALL, [Source::Lfo, Source::Osc1, Source::Osc2]);
/// assert_eq!(Source::Osc2.index(), 2);
/// ```
#[macro_export]
macro_rules! ports {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $($(#[$port_meta:meta])* $port:ident),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        $vis enum $name { $($(#[$port_meta])* #[allow(missing_docs)] $port),* }

        impl $crate::Ports for $name {
            const ALL: &'static [Self] = &[$(Self::$port),*];
            fn index(self) -> usize { self as usize }
        }
    };
}

/// One sounding voice, as the synth's own voice allocator sees it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Voice {
    /// The synth's voice number.
    pub slot: u8,
    /// MIDI key.
    pub key: u8,
    /// MIDI channel, from 0.
    pub channel: u8,
}

/// Implemented by every synth. It declares all ports, and renders with the offsets it is given.
///
/// The synth knows nothing about other plugins.
///
/// # Nothing can be left out
///
/// Describe ports with a `match` that has no `_` arm. A port without a description is then a compile error:
///
/// ```compile_fail,E0004
/// use zerosize_xmod::{PortId, Share, SourceInfo, ports};
/// ports! { enum Source { Lfo, Osc } }
/// fn source(s: Source) -> Share<SourceInfo> {
///     match s {
///         Source::Lfo => Share::NotShared { id: PortId("lfo"), why: "an example" },
///     }
/// }
/// ```
///
/// In [`render`](Self::render), take the voice apart field by field, with no `..`. A new oscillator or envelope is then
/// a compile error too, until someone decides what to do with it:
///
/// ```compile_fail,E0027
/// struct Voice { osc: f32, lfo: f32, new_envelope: f32 }
/// fn render(voice: &mut Voice) {
///     let Voice { osc, lfo } = voice;
/// }
/// ```
///
/// What the compiler cannot see is covered by [`conformance`](crate::conformance).
pub trait Modulate: Sized + 'static {
    /// Every oscillator, envelope, LFO and other signal of the synth.
    type Source: Ports;
    /// Every parameter of the synth.
    type Dest: Ports;

    /// Describes a source.
    fn source(source: Self::Source) -> Share<SourceInfo>;

    /// Describes a destination.
    fn dest(dest: Self::Dest) -> Share<DestInfo>;

    /// The ids of all parameters that exist at run time, for example from the plugin's parameter list or from a table in
    /// the firmware. Conformance fails if one of them is not a port.
    fn inventory(&self) -> Vec<String>;

    /// Renders [`block.frames()`](ModBlock::frames) frames at the engine's rate. Reads offsets from `block`, and gives
    /// it the sources that somebody [wants](ModBlock::wanted).
    fn render(&mut self, block: &mut ModBlock<'_, Self>, out: [&mut [f32]; 2]);
}
