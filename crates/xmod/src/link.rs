//! How samples and cards get from one instance to another. Synths never see this.

use std::{error::Error, sync::Arc};

use crate::{Card, Edit, InstanceId, Rate, RouteStatus};

/// Samples in a [`Chunk`].
pub const CHUNK: usize = 128;
/// Chunks that a lane remembers. Chunk `n` is found in slot `n % CHUNKS`.
pub const CHUNKS: usize = 256;
/// Host frames between two values of a control lane.
pub const CONTROL_STEP: i64 = 32;

/// Bytes that the text of a [`Card`] may have. A synth whose card is longer cannot be reached.
/// [Conformance](crate::conformance) checks it.
pub const CARD: usize = 512 * 1024;

pub use crate::route::plain_name;

/// A piece of a lane.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Chunk {
    /// Position of the first sample, always a multiple of [`CHUNK`].
    pub position: i64,
    /// How many samples are valid. The newest chunk grows with every block.
    pub len: u32,
    /// The samples.
    pub samples: [f32; CHUNK],
}

impl Chunk {
    /// A chunk with nothing in it.
    pub const EMPTY: Self = Self { position: i64::MIN, len: 0, samples: [0.0; CHUNK] };
}

/// What a source knows about its own time. Written after the chunks it speaks of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Head {
    /// The first host frame published. There is nothing before it.
    pub start: i64,
    /// Host frames published so far. A control lane counts frames too, not values.
    pub end: i64,
    /// Host frames the source had rendered when its newest block began. Never jumps.
    pub stream: f64,
    /// Song position at that moment. Jumps when the song does.
    pub song: f64,
    /// The song is moving.
    pub playing: bool,
    /// The host's sample rate.
    pub rate: f64,
    /// Frames by which `end` may trail the end of the source's block.
    pub trail: u32,
}

impl Head {
    /// Another process may write anything. Numbers this far out would overflow later on.
    pub(crate) fn is_plausible(&self) -> bool {
        const FAR: f64 = 1e15;
        let near = |x: f64| x.is_finite() && x.abs() < FAR;
        near(self.stream)
            && near(self.song)
            && (1.0..1e7).contains(&self.rate)
            && self.trail < 1 << 20
            && [self.start, self.end].iter().all(|x| x.unsigned_abs() < 1 << 50)
    }
}

/// Writes a lane. Called on the audio thread: must not block or allocate.
pub trait LaneWriter: Send {
    /// Stores a chunk in its slot.
    fn chunk(&mut self, chunk: &Chunk);
    /// Stores the head.
    fn head(&mut self, head: &Head);
}

/// Reads a lane. Called on the audio thread: must not block or allocate.
pub trait LaneReader: Send {
    /// Reads the slot that would hold chunk number `n`. `false` if it could not be read intact.
    fn chunk(&mut self, n: i64, out: &mut Chunk) -> bool;
    /// The newest head. `None` before the first block.
    fn head(&mut self) -> Option<Head>;
}

/// Why an instance could not get its id.
#[derive(Debug)]
pub enum ClaimError {
    /// It is used by an instance that is running.
    Taken,
    /// The link does not work.
    Broken(LinkError),
}

/// A synth that XMOD can see but not reach, because it was built with another version.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Outdated {
    /// Name the user sees.
    pub name: String,
    /// The synth.
    pub synth: String,
    /// Its version.
    pub version: String,
    /// It has the older link of the two, so it is the one to update.
    pub is_older: bool,
}

/// Why a link could not do something.
pub type LinkError = Box<dyn Error + Send + Sync>;

/// Connects instances. Everything here is called in the background, never on the audio thread.
pub trait Link: Send + Sync + 'static {
    /// Reserves an id for as long as the instance runs.
    ///
    /// # Errors
    ///
    /// If another instance has it, or if the link does not work.
    fn claim(&self, id: InstanceId) -> Result<(), ClaimError>;
    /// Gives the id back and forgets the instance.
    fn leave(&self, id: InstanceId);
    /// Shows this card to the others.
    fn publish(&self, card: Arc<Card>);
    /// The cards of all running instances, the caller's included.
    fn cards(&self) -> Vec<Arc<Card>>;
    /// Asks another instance for a change. It may leave with the next call of [`inbox`](Self::inbox).
    fn post(&self, from: InstanceId, to: InstanceId, edit: Edit);
    /// Takes the changes others have asked for.
    fn inbox(&self, id: InstanceId) -> Vec<Edit>;
    /// Shows the others how the routes that end at this instance are doing.
    fn publish_status(&self, id: InstanceId, status: &[RouteStatus]);
    /// How all routes are doing, the caller's own included.
    fn status(&self) -> Vec<RouteStatus>;
    /// Synths that are running but speak another version of this link.
    fn outdated(&self) -> Vec<Outdated> {
        Vec::new()
    }
    /// Opens a lane for writing. `serial` is random. The lane exists until the writer is dropped.
    ///
    /// # Errors
    ///
    /// If the memory cannot be created.
    fn create_lane(&self, id: InstanceId, serial: u64, rate: Rate) -> Result<Box<dyn LaneWriter>, LinkError>;
    /// Opens a lane for reading.
    fn open_lane(&self, id: InstanceId, serial: u64) -> Option<Box<dyn LaneReader>>;
}
