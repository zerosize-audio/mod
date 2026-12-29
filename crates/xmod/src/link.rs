//! How samples and cards get from one instance to another. Synths never see this.

use std::{error::Error, sync::Arc};

use crate::{Card, Edit, InstanceId, Rate};

/// Samples in a [`Chunk`].
pub const CHUNK: usize = 128;
/// Chunks that a lane remembers. Chunk `n` is found in slot `n % CHUNKS`.
pub const CHUNKS: usize = 256;
/// Host frames between two values of a control lane.
pub const CONTROL_STEP: i64 = 32;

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

/// The id is used by an instance that is running.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Taken;

/// Why a link could not do something.
pub type LinkError = Box<dyn Error + Send + Sync>;

/// Connects instances. Everything here is called in the background, never on the audio thread.
pub trait Link: Send + Sync + 'static {
    /// Reserves an id for as long as the instance runs.
    ///
    /// # Errors
    ///
    /// [`Taken`] if another instance has it.
    fn claim(&self, id: InstanceId) -> Result<(), Taken>;
    /// Gives the id back and forgets the instance.
    fn leave(&self, id: InstanceId);
    /// Shows this card to the others.
    fn publish(&self, card: Arc<Card>);
    /// The cards of all running instances, the caller's included.
    fn cards(&self) -> Vec<Arc<Card>>;
    /// Asks another instance for a change.
    fn post(&self, to: InstanceId, edit: Edit);
    /// Takes the changes others have asked for.
    fn inbox(&self, id: InstanceId) -> Vec<Edit>;
    /// Opens a lane for writing. It exists until the writer is dropped.
    ///
    /// # Errors
    ///
    /// If the memory cannot be created.
    fn create_lane(&self, id: InstanceId, port: &str, rate: Rate) -> Result<Box<dyn LaneWriter>, LinkError>;
    /// A number that changes whenever the lane is created anew. `None` if there is no such lane.
    fn lane_serial(&self, id: InstanceId, port: &str) -> Option<u64>;
    /// Opens a lane for reading.
    fn open_lane(&self, id: InstanceId, port: &str) -> Option<Box<dyn LaneReader>>;
}
