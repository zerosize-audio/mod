//! Connects the synths of a computer through shared memory.
//!
//! ```no_run
//! # use zerosize_xmod::{Modulate, SynthInfo};
//! # fn plugin<MySynth: Modulate>(info: SynthInfo, saved: Option<&str>) {
//! let (engine, panel) = zerosize_xmod_link::studio().join::<MySynth>(&info, saved);
//! # }
//! ```

mod files;
mod folder;
#[cfg(test)]
mod frozen;
#[cfg(test)]
mod fuzz;
#[cfg(test)]
mod later;
mod memory;
mod register;
mod shared;
mod storage;

use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError, Weak},
};

pub use folder::default_folder;
pub use shared::Shared;
use zerosize_xmod::Studio;

/// The version of everything in shared memory. Synths with different layouts see each other, but do not connect.
///
/// Give it a new number whenever `memory.rs` changes in a way that older synths cannot read, or `iceoryx2` is updated.
pub const LAYOUT: u32 = 1;

/// The studio of this computer. All synths of the user take part, in every host that can reach the same folder.
///
/// If shared memory does not work here, the synth is alone in its studio, and
/// [`Panel::problem`](zerosize_xmod::Panel::problem) says why.
#[must_use]
pub fn studio() -> Studio {
    // The link is shared by all instances of this plugin, and closed with the last one: the host may unload us then.
    static OPEN: Mutex<Weak<Shared>> = Mutex::new(Weak::new());
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(link) = open.upgrade() {
        return Studio::shared(link);
    }
    let link = default_folder().and_then(|folder| Shared::open(&folder, LAYOUT));
    match link.map(Arc::new) {
        Ok(link) => {
            *open = Arc::downgrade(&link);
            Studio::shared(link)
        }
        Err(problem) => Studio::offline(&problem.to_string()),
    }
}

/// A studio in a folder of its own, separate from [`studio`]. For tests.
#[must_use]
pub fn studio_in(folder: &Path) -> Studio {
    match Shared::open(folder, LAYOUT) {
        Ok(link) => Studio::new(link),
        Err(problem) => Studio::offline(&problem.to_string()),
    }
}
