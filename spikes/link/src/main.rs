//! Tests iceoryx2 as the link between synths. Results are in docs/design.md, section 7.
//!
//! `link-spike probe`                    which folders can this process share through?
//! `link-spike run <root> [seconds]`     writer and readers as separate processes, then a crash
//! `link-spike write|read <root> <seconds> [race]`
//!
//! Every sample equals its own song position, so a lost, late or torn read shows.
//! `<root>` may be `TEMP`, meaning this process's own temporary folder.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    error::Error,
    path::{Path as StdPath, PathBuf},
    process::{Child, Command, ExitCode, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use iceoryx2::prelude::*;

mod files;

#[cfg(not(feature = "stock"))]
type Link = files::Files;
#[cfg(feature = "stock")]
type Link = ipc_threadsafe::Service;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

const CHUNK: usize = 128;
const SLOTS: u32 = 256;
const BLOCK: usize = 512;

/// One slot of the ring. Slot `(position / CHUNK) % SLOTS` holds `position`.
#[derive(Debug, Clone, Copy, ZeroCopySend)]
#[repr(C)]
struct Chunk {
    position: i64,
    samples: [f32; CHUNK],
}

impl Chunk {
    const EMPTY: Self = Self {
        position: i64::MIN,
        samples: [0.0; CHUNK],
    };

    fn at(position: i64) -> Self {
        Self {
            position,
            samples: std::array::from_fn(|i| value(position, i)),
        }
    }

    fn intact(&self) -> bool {
        self.position < 0
            || self
                .samples
                .iter()
                .enumerate()
                .all(|(i, x)| *x == value(self.position, i))
    }
}

fn value(position: i64, i: usize) -> f32 {
    ((position + i as i64) & 0xFF_FFFF) as f32
}

fn slot(position: i64) -> usize {
    (position / CHUNK as i64 % i64::from(SLOTS)) as usize
}

struct CountingAllocator;
thread_local!(static ALLOCATIONS: Cell<u64> = const { Cell::new(0) });

// SAFETY: forwards to the system allocator.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// Times and allocations of the part that would run on an audio thread.
#[derive(Default)]
struct Cost {
    nanos: Vec<u64>,
    allocations: u64,
}

impl Cost {
    fn new() -> Self {
        Self {
            nanos: Vec::with_capacity(1 << 20),
            allocations: 0,
        }
    }

    fn measure<T>(&mut self, work: impl FnOnce() -> T) -> T {
        let (before, start) = (ALLOCATIONS.get(), Instant::now());
        let result = work();
        let nanos = start.elapsed().as_nanos() as u64;
        self.allocations += ALLOCATIONS.get() - before;
        if self.nanos.len() < self.nanos.capacity() {
            self.nanos.push(nanos);
        }
        result
    }

    fn report(mut self) -> String {
        self.nanos.sort_unstable();
        let at = |q: usize| {
            self.nanos
                .get(self.nanos.len() * q / 1000)
                .copied()
                .unwrap_or(0)
        };
        format!(
            "median {} ns, 99.9% {} ns, allocations {}",
            at(500),
            at(999),
            self.allocations
        )
    }
}

fn open_node(root: &StdPath) -> Result<Node<Link>> {
    let mut config = Config::default();
    let root = root.to_str().ok_or("root is not UTF-8")?;
    config
        .global
        .set_root_path(&Path::new(root.as_bytes()).map_err(|e| format!("{e:?}"))?);
    config.global.prefix = FileName::new(b"xmod1_").map_err(|e| format!("{e:?}"))?;
    NodeBuilder::new()
        .config(&config)
        .signal_handling_mode(SignalHandlingMode::Disabled)
        .create::<Link>()
        .map_err(|e| format!("{e:?}").into())
}

fn lane() -> ServiceName {
    "synth/lane".try_into().expect("a valid name")
}

fn write(root: &StdPath, seconds: f32, race: bool) -> Result<()> {
    let node = open_node(root)?;
    let mut creator = node
        .service_builder(&lane())
        .blackboard_creator::<u32>()
        .max_readers(32)
        .max_nodes(40);
    for k in 0..SLOTS {
        creator = creator.add::<Chunk>(k, Chunk::EMPTY);
    }
    let service = creator.create().map_err(|e| format!("create: {e:?}"))?;
    let writer = service
        .writer_builder()
        .create()
        .map_err(|e| format!("writer: {e:?}"))?;
    let ring = (0..SLOTS)
        .map(|k| {
            writer
                .entry::<Chunk>(&k)
                .map_err(|e| format!("entry: {e:?}").into())
        })
        .collect::<Result<Vec<_>>>()?;

    let (start, mut position, mut cost) = (Instant::now(), 0i64, Cost::new());
    while start.elapsed().as_secs_f32() < seconds {
        cost.measure(|| {
            for at in (position..position + BLOCK as i64).step_by(CHUNK) {
                ring[slot(at)].update_with_copy(Chunk::at(at));
            }
        });
        position += BLOCK as i64;
        if !race {
            sleep(Duration::from_micros(2667));
        }
    }
    let clean = cost.allocations == 0;
    println!(
        "writer: {} blocks, {}",
        position / BLOCK as i64,
        cost.report()
    );
    if clean {
        Ok(())
    } else {
        Err("the writer allocated".into())
    }
}

fn read(root: &StdPath, seconds: f32, race: bool) -> Result<()> {
    let end = Instant::now() + Duration::from_secs_f32(seconds);
    let node = open_node(root)?;
    let service = loop {
        match node
            .service_builder(&lane())
            .blackboard_opener::<u32>()
            .open()
        {
            Ok(service) => break service,
            Err(e) if Instant::now() > end => return Err(format!("open: {e:?}").into()),
            Err(_) => sleep(Duration::from_millis(10)),
        }
    };
    let reader = service
        .reader_builder()
        .create()
        .map_err(|e| format!("reader: {e:?}"))?;
    let ring = (0..SLOTS)
        .map(|k| {
            reader
                .entry::<Chunk>(&k)
                .map_err(|e| format!("entry: {e:?}").into())
        })
        .collect::<Result<Vec<_>>>()?;

    if race {
        let (mut reads, mut torn, mut random) = (0u64, 0u64, 1u32);
        while Instant::now() < end {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            torn += u64::from(!ring[(random >> 8) as usize % ring.len()].get().intact());
            reads += 1;
        }
        println!("racing reader: {reads} reads, {torn} torn");
        return if torn == 0 && reads > 0 {
            Ok(())
        } else {
            Err("torn reads".into())
        };
    }

    let block = BLOCK as i64;
    let newest = ring
        .iter()
        .map(|e| e.get().position)
        .max()
        .unwrap_or(0)
        .max(0);
    let mut position = (newest - 16_384).max(0) / block * block;
    let (mut blocks, mut lost, mut wrong, mut cost) = (0u64, 0u64, 0u64, Cost::new());
    while Instant::now() < end {
        loop {
            let mut out = [0f32; BLOCK];
            let state = cost.measure(|| {
                let mut state = std::cmp::Ordering::Equal;
                for (i, part) in out.as_chunks_mut::<CHUNK>().0.iter_mut().enumerate() {
                    let at = position + (i * CHUNK) as i64;
                    let chunk = ring[slot(at)].get();
                    state = state.then(chunk.position.cmp(&at));
                    part.copy_from_slice(&chunk.samples);
                }
                state
            });
            match state {
                std::cmp::Ordering::Less => break,
                std::cmp::Ordering::Greater => lost += 1,
                std::cmp::Ordering::Equal => {
                    let good = out
                        .iter()
                        .enumerate()
                        .all(|(i, x)| *x == value(position, i));
                    wrong += u64::from(!good);
                }
            }
            blocks += 1;
            position += block;
        }
        sleep(Duration::from_millis(3));
    }
    let clean = blocks > 0 && lost == 0 && wrong == 0 && cost.allocations == 0;
    println!(
        "reader: {blocks} blocks, {lost} lost, {wrong} wrong, {}",
        cost.report()
    );
    if clean {
        Ok(())
    } else {
        Err("bad reads".into())
    }
}

fn child(role: &str, root: &StdPath, seconds: &str, race: bool) -> Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg(role)
        .arg(root)
        .arg(seconds)
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if race {
        command.arg("race");
    }
    Ok(command.spawn()?)
}

fn run(root: &StdPath, seconds: f32) -> Result<()> {
    let long = (seconds + 1.5).to_string();
    let short = seconds.to_string();
    let finish = |children: Vec<Child>| -> Result<()> {
        let mut failed = 0;
        for mut c in children {
            failed += u32::from(!c.wait()?.success());
        }
        if failed == 0 {
            Ok(())
        } else {
            Err(format!("{failed} processes failed").into())
        }
    };

    println!("-- one writer, three readers");
    let writer = child("write", root, &long, false)?;
    sleep(Duration::from_millis(500));
    let mut all = (0..3)
        .map(|_| child("read", root, &short, false))
        .collect::<Result<Vec<_>>>()?;
    all.push(writer);
    finish(all)?;

    println!("-- racing at full speed");
    let writer = child("write", root, &long, true)?;
    sleep(Duration::from_millis(500));
    finish(vec![
        child("read", root, &short, true)?,
        child("read", root, &short, true)?,
        writer,
    ])?;

    println!("-- writer killed, then replaced");
    let mut victim = child("write", root, "60", false)?;
    sleep(Duration::from_millis(1000));
    victim.kill()?;
    victim.wait()?;
    let writer = child("write", root, &long, false)?;
    sleep(Duration::from_millis(500));
    finish(vec![child("read", root, &short, false)?, writer])
}

fn probe() -> Result<()> {
    let mut roots = vec![("own temp folder", std::env::temp_dir())];
    if let Some(home) = std::env::home_dir() {
        roots.push(("home", home.join("xmod-probe")));
        roots.push((
            "Application Support",
            home.join("Library/Application Support/xmod-probe"),
        ));
    }
    for shared in [
        "/tmp",
        "/private/tmp/xmod-probe",
        "/Users/Shared/xmod-probe",
    ] {
        roots.push(("shared", PathBuf::from(shared)));
    }
    for (kind, root) in roots {
        let made = std::fs::create_dir_all(&root).map_err(|e| e.to_string());
        let verdict = made.and_then(|()| open_node(&root).map(|_| ()).map_err(|e| e.to_string()));
        println!(
            "probe: {kind} {}: {}",
            root.display(),
            verdict.map_or_else(|e| format!("NO ({e})"), |()| "yes".into())
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    set_log_level(LogLevel::Fatal);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = match args.get(1).map(String::as_str) {
        Some("TEMP") | None => std::env::temp_dir().join("xmod"),
        Some(path) => PathBuf::from(path),
    };
    let seconds = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4.0);
    let race = args.get(3).is_some_and(|a| a == "race");
    let result = match args.first().map(String::as_str) {
        Some("probe") => probe(),
        Some("run") => std::fs::create_dir_all(&root)
            .map_err(Into::into)
            .and_then(|()| run(&root, seconds)),
        Some("write") => write(&root, seconds, race),
        Some("read") => read(&root, seconds, race),
        _ => Err("use: probe | run | write | read".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("FAILED: {e}");
            ExitCode::FAILURE
        }
    }
}
