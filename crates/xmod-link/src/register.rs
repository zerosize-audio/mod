//! Who is running. The files here never change their format, so synths of every version can see each other.
//!
//! For each instance there are two files: `<id>.lock`, locked for as long as it runs, and
//! `<id>.<session>.<layout>.json`, which says who it is. The system drops the lock when a process ends, however it ends.

use std::{
    collections::HashMap,
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use zerosize_xmod::{
    InstanceId,
    link::{Outdated, plain_name},
};

/// Another process holds the register only for moments. This long means something is wrong.
const PATIENCE: Duration = Duration::from_secs(1);

/// One running instance.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Entry {
    pub(crate) id: InstanceId,
    /// Differs each time the instance starts.
    pub(crate) session: u64,
    pub(crate) layout: u32,
}

impl Entry {
    pub(crate) fn file(&self) -> String {
        format!("{}.{:016x}.{}.json", self.id, self.session, self.layout)
    }

    pub(crate) fn parse(file: &str) -> Option<Self> {
        let mut parts = file.strip_suffix(".json")?.split('.');
        let entry = Self {
            id: parts.next()?.parse().ok()?,
            session: u64::from_str_radix(parts.next()?, 16).ok()?,
            layout: parts.next()?.parse().ok()?,
        };
        (entry.file() == file).then_some(entry)
    }
}

/// What the page shows of a synth that it cannot reach.
#[derive(Clone, Serialize, Deserialize, Debug)]
struct Who {
    name: String,
    synth: String,
    version: String,
}

/// The folder with these files.
#[derive(Debug)]
pub(crate) struct Register(PathBuf);

/// A place in the register, taken for as long as this lives.
#[derive(Debug)]
pub(crate) struct Place {
    pub(crate) entry: Entry,
    folder: PathBuf,
    lock: Option<File>,
}

impl Drop for Place {
    fn drop(&mut self) {
        // What cannot be removed now is removed by the next synth that looks.
        drop(fs::remove_file(self.folder.join(self.entry.file())));
        drop(self.lock.take());
    }
}

fn open(path: &Path) -> io::Result<File> {
    File::options().read(true).write(true).create(true).truncate(false).open(path)
}

impl Register {
    pub(crate) fn new(folder: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&folder)?;
        let register = Self(folder);
        // Find out now if locks do not work here.
        register.whole()?;
        Ok(register)
    }

    /// Held while files come and go, so that nobody mistakes a synth that is just starting for one that has died.
    fn whole(&self) -> io::Result<File> {
        let file = open(&self.0.join("register.lock"))?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) if started.elapsed() < PATIENCE => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn lock_file(&self, id: InstanceId) -> PathBuf {
        self.0.join(format!("{id}.lock"))
    }

    /// Takes a place. `Ok(None)` if this id is running already.
    pub(crate) fn enter(&self, entry: Entry) -> io::Result<Option<Place>> {
        let _whole = self.whole()?;
        let lock = open(&self.lock_file(entry.id))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Place { entry, folder: self.0.clone(), lock: Some(lock) })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    /// Tells everybody that this instance can be reached now, or that it has a new name.
    pub(crate) fn announce(&self, entry: &Entry, name: &str, synth: &str, version: &str) -> io::Result<()> {
        let who = Who { name: name.into(), synth: synth.into(), version: version.into() };
        let path = self.0.join(entry.file());
        let draft = path.with_extension("draft");
        fs::write(&draft, serde_json::to_vec(&who)?)?;
        fs::rename(&draft, &path)
    }

    /// Every instance that has announced itself. Some of them may have died.
    pub(crate) fn entries(&self) -> Vec<Entry> {
        let files = fs::read_dir(&self.0).into_iter().flatten().flatten();
        files.filter_map(|f| Entry::parse(f.file_name().to_str()?)).collect()
    }

    /// Removes the files of instances that have died. Returns whether there were any.
    pub(crate) fn clean(&self) -> io::Result<bool> {
        let _whole = self.whole()?;
        let mut found = false;
        for file in fs::read_dir(&self.0)?.flatten() {
            let name = file.file_name();
            let id = name.to_str().and_then(|n| n.split_once('.')).and_then(|(id, _)| id.parse::<InstanceId>().ok());
            let Some(id) = id else { continue };
            let path = self.lock_file(id);
            let is_free = match File::options().read(true).write(true).open(&path) {
                Ok(lock) => lock.try_lock().is_ok(),
                Err(e) => e.kind() == io::ErrorKind::NotFound,
            };
            if is_free {
                found |= file.path() != path;
                drop(fs::remove_file(file.path()));
            }
        }
        Ok(found)
    }

    /// Those that cannot be reached: `strange` ones, and all with other layouts only. A synth may be there with several
    /// layouts, so that older ones can still reach it.
    pub(crate) fn outdated(&self, layout: u32, entries: &[Entry], strange: &[Entry]) -> Vec<Outdated> {
        let mut found = HashMap::new();
        for entry in entries.iter().filter(|e| e.layout != layout) {
            if !entries.iter().any(|e| e.id == entry.id && e.layout == layout) {
                let newest = found.entry(entry.id).or_insert(entry);
                *newest = if entry.layout > newest.layout { entry } else { newest };
            }
        }
        found.extend(strange.iter().map(|e| (e.id, e)));
        let mut all: Vec<Outdated> = found
            .into_values()
            .filter_map(|e| {
                let text = fs::read(self.0.join(e.file())).ok()?;
                let Who { name, synth, version } = serde_json::from_slice(&text).ok()?;
                let [name, synth, version] = [name, synth, version].map(|text| plain_name(&text));
                Some(Outdated { name, synth, version, is_older: e.layout < layout })
            })
            .collect();
        all.sort();
        all
    }
}
