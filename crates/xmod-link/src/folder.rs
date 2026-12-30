//! Where the files are.

use std::{
    env,
    path::{Path, PathBuf},
};

use zerosize_xmod::link::LinkError;

/// iceoryx2 adds up to 118 characters, and panics beyond 255.
const LONGEST: usize = 130;

/// The folder that all synths of this user share. In a macOS sandbox it is the host's own copy of it.
///
/// # Errors
///
/// If this user has no folder for data.
pub fn default_folder() -> Result<PathBuf, LinkError> {
    let home = || env::home_dir().filter(|h| h.is_absolute());
    let data = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support"))
    } else {
        env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| home().map(|h| h.join(".local/share")))
    };
    let data = data.filter(|d| d.is_absolute()).ok_or("this user has no folder for data")?;
    let folder = data.join("Zerosize Audio").join("xmod");
    if usable(&folder) {
        return Ok(folder);
    }
    // A user name with other letters, such as "José". These places never have any. All but the first are private
    // already; there, the name keeps users apart.
    let user = crate::memory::hash(data.as_os_str().as_encoded_bytes());
    let place = if cfg!(windows) {
        env::var_os("ProgramData").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        Some(env::temp_dir())
    } else {
        env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
    };
    let other = place.map(|p| p.join("Zerosize Audio").join(format!("xmod-{user:016x}")));
    other.filter(|p| p.is_absolute() && usable(p)).ok_or_else(|| problem(&folder).into())
}

/// iceoryx2 takes only ASCII, on every system.
fn usable(path: &Path) -> bool {
    path.to_str().is_some_and(|p| p.len() <= LONGEST && p.is_ascii())
}

fn problem(path: &Path) -> String {
    format!("the path is too long, or has letters other than A to Z: {}", path.display())
}

/// Says what is wrong with a path that cannot be used.
pub(crate) fn check(path: &Path) -> Result<(), LinkError> {
    if usable(path) { Ok(()) } else { Err(problem(path).into()) }
}
