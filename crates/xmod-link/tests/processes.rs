//! Synths in processes of their own, as in different hosts.

#[path = "../../xmod/tests/common/mod.rs"]
mod common;
#[path = "../../xmod/tests/common/player.rs"]
mod player;

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use common::*;
use zerosize_xmod::*;

/// A new folder. The space is on purpose: `Application Support` has one too.
fn folder() -> PathBuf {
    std::env::temp_dir().join("xmod test").join(RouteId::random().to_string())
}

/// How many boards and lanes there are, those of dead synths too.
fn boards(folder: &Path) -> usize {
    let layouts = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path().join("blackboards"));
    let files = layouts.filter_map(|boards| std::fs::read_dir(boards).ok()).flatten().flatten();
    files.filter(|file| file.path().extension().is_some_and(|x| x == "blackboard_data")).count()
}

/// Two instances of one plugin, in the folder that real plugins use.
const DEFAULT: &str = "default";

/// Runs in the other process: renders in real time, and answers questions.
#[test]
#[ignore = "started by the other tests"]
fn child() {
    let Some(folder) = std::env::var_os("XMOD_FOLDER") else { return };
    let saved = std::env::var("XMOD_SAVED").ok();
    let is_default = folder == DEFAULT;
    let studio = if is_default { zerosize_xmod_link::studio() } else { zerosize_xmod_link::studio_in(folder.as_ref()) };
    let _second = is_default.then(|| Slot::new(&zerosize_xmod_link::studio(), FORMAT));
    let mut slot = Slot::restore(&studio, FORMAT, saved.as_deref());
    assert_eq!(slot.panel.problem(), None);
    slot.wait = slot.panel.wait(&FORMAT);
    // One clock for all processes, so that everybody knows what everybody else plays.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let start = now.as_millis() as u64 * 48 / 512 * 512;
    let mut exact = 0;
    let (send, questions) = channel();
    std::thread::spawn(move || {
        std::io::stdin().lines().map_while(Result::ok).try_for_each(|line| send.send(line)).ok();
        // The parent is gone.
        std::process::exit(0);
    });
    println!("\n> ready");
    let started = Instant::now();
    let mut song = 0.0;
    loop {
        while started.elapsed().as_secs_f64() * 48_000.0 > song {
            slot.out.clear();
            let heard = start as f64 + song - f64::from(slot.wait.frames());
            slot.synth.frame = heard as u64;
            slot.render(512, Clock { song: heard, playing: true, tempo: 120.0 });
            let id = slot.panel.id();
            let delay = slot.panel.status().iter().find(|s| s.synth == id).map_or(0, |s| s.delay);
            let first = heard as u64 - u64::from(delay);
            let is_exact = (first..).zip(&slot.out).all(|(frame, out)| out[0] == noise(frame));
            exact = if is_exact { exact + 1 } else { 0 };
            song += 512.0;
        }
        for question in questions.try_iter() {
            let answer = if question == "exact" { (exact > 100).to_string() } else { answer(&mut slot, &question) };
            println!("\n> {answer}");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn answer(slot: &mut Slot, question: &str) -> String {
    let words: Vec<&str> = question.split(' ').collect();
    let panel = &slot.panel;
    let id = |text: &str| text.parse::<InstanceId>().unwrap();
    match words[..] {
        ["id"] => panel.id().to_string(),
        ["names"] => panel.instances().iter().map(|c| c.name.clone()).collect::<Vec<_>>().join(", "),
        ["save"] => panel.save(),
        ["heard"] => slot.out.last().map_or(0.0, |x| x[1]).to_string(),
        ["synths"] => panel.instances().len().to_string(),
        ["routes"] => panel.routes().len().to_string(),
        ["states"] => format!("{:?}", panel.status().iter().map(|s| s.state).collect::<Vec<_>>()),
        ["send", value] => {
            slot.synth.control = if value == "half" { |_| 0.5 } else { |_| 1.0 };
            "ok".into()
        }
        ["outdated"] => panel.outdated().len().to_string(),
        ["wait"] => slot.wait.frames().to_string(),
        ["connect", from, to] => {
            let from = Address { instance: id(from), port: "control".into() };
            let to = Address { instance: id(to), port: "control_in".into() };
            format!("{:?}", panel.connect(from, to, 0.5).is_ok())
        }
        ["listen", from] => {
            let from = Address { instance: id(from), port: "audio".into() };
            format!("{:?}", panel.connect(from, slot.port("audio_in"), 1.0).is_ok())
        }
        ["depth", to, depth] => {
            let mut route = panel.routes().into_iter().find(|r| r.to.instance == id(to)).unwrap();
            route.depth = depth.parse().unwrap();
            format!("{:?}", panel.put(route).is_ok())
        }
        ["clear"] => {
            let own = panel.routes().into_iter().filter(|r| r.to.instance == panel.id());
            own.for_each(|r| panel.remove(r.id));
            "ok".into()
        }
        ["undo"] => panel.undo().to_string(),
        _ => panic!("{question}"),
    }
}

/// Runs in the other process: plays a melody, or listens to one, in blocks of any size.
#[test]
#[ignore = "started by the other tests"]
fn child_with_notes() {
    let Some(folder) = std::env::var_os("XMOD_FOLDER") else { return };
    let studio = zerosize_xmod_link::studio_in(folder.as_ref());
    let score = if std::env::var_os("XMOD_PLAYS").is_some() { player::melody } else { player::silence };
    let mut slot = player::Slot::new(&studio, FORMAT, score).waiting();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let (start, started) = (now.as_millis() as u64 * 48, Instant::now());
    let (send, questions) = channel();
    std::thread::spawn(move || {
        std::io::stdin().lines().map_while(Result::ok).try_for_each(|line| send.send(line)).ok();
        std::process::exit(0);
    });
    println!("\n> ready");
    let (mut random, mut done, mut right) = (Random(start | 1), 0, 0);
    loop {
        while started.elapsed().as_secs_f64() * 48_000.0 > done as f64 {
            let frames = 1 + random.below(512);
            let heard = start + done - u64::from(slot.wait.frames());
            slot.synth.frame = heard;
            let (first, before) = (slot.frames, slot.synth.heard.len());
            slot.render(frames as usize, (start + done) as f64, true);
            done += frames;
            // After a stumble of this computer notes stay late, always by the delay that the page shows.
            let delay = u64::from(slot.panel.status().first().map_or(0, |s| s.delay));
            let source = heard - delay;
            // Everything that was played, against everything that should have been.
            let played = slot.synth.heard[before..].iter().map(|(frame, note)| (source + frame - first, *note));
            let expected = (source..source + frames).filter_map(|f| player::melody(f).map(|n| n.map(|n| (f, n))));
            right = if played.eq(expected.flatten()) { right + 1 } else { 0 };
        }
        for question in questions.try_iter() {
            let answer = match question.split(' ').collect::<Vec<_>>()[..] {
                ["id"] => slot.panel.id().to_string(),
                ["synths"] => slot.panel.instances().len().to_string(),
                // About a second, with 50 notes.
                ["exact"] => (right > 200).to_string(),
                ["held"] => slot.held().len().to_string(),
                ["listen", from] => {
                    let from = Address { instance: from.parse().unwrap(), port: "seq1".into() };
                    slot.panel.connect(from, slot.port("xmod.notes"), 1.0).is_ok().to_string()
                }
                _ => panic!("{question}"),
            };
            println!("\n> {answer}");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

struct Synth {
    process: Child,
    questions: ChildStdin,
    answers: Receiver<String>,
}

impl Drop for Synth {
    fn drop(&mut self) {
        self.kill();
    }
}

impl Synth {
    fn start(folder: &Path, saved: Option<&str>) -> Self {
        Self::start_build(&std::env::current_exe().unwrap(), folder, saved)
    }

    fn start_build(program: &Path, folder: &Path, saved: Option<&str>) -> Self {
        let mut command = Self::command(program);
        command.env("XMOD_FOLDER", folder);
        if let Some(saved) = saved {
            command.env("XMOD_SAVED", saved);
        }
        Self::run(command)
    }

    /// Uses `studio()`, as a plugin does, for a user with this home on a system with that shared folder.
    fn plugin(home: &Path, system: &Path) -> Self {
        Self::plugin_build(&std::env::current_exe().unwrap(), home, system)
    }

    fn plugin_build(program: &Path, home: &Path, system: &Path) -> Self {
        let mut command = Self::command(program);
        command.env("XMOD_FOLDER", DEFAULT);
        command.envs(["HOME", "LOCALAPPDATA"].map(|name| (name, home))).env_remove("XDG_DATA_HOME");
        command.envs(["TMPDIR", "ProgramData", "XDG_RUNTIME_DIR"].map(|name| (name, system)));
        Self::run(command)
    }

    fn command(program: &Path) -> Command {
        Self::command_for(program, "child")
    }

    fn command_for(program: &Path, child: &str) -> Command {
        let mut command = Command::new(program);
        command.args(["--exact", child, "--ignored", "--nocapture"]);
        command
    }

    fn with_notes(folder: &Path, plays: bool) -> Self {
        let mut command = Self::command_for(&std::env::current_exe().unwrap(), "child_with_notes");
        command.env("XMOD_FOLDER", folder);
        if plays {
            command.env("XMOD_PLAYS", "1");
        }
        Self::run(command)
    }

    fn run(mut command: Command) -> Self {
        let mut process = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let (send, answers) = channel();
        std::thread::spawn(move || {
            let lines = output.lines().map_while(Result::ok);
            lines.filter_map(|l| l.strip_prefix("> ").map(str::to_owned)).try_for_each(|l| send.send(l)).ok();
        });
        let synth = Self { questions: process.stdin.take().unwrap(), process, answers };
        assert_eq!(synth.answers.recv_timeout(Duration::from_secs(20)).as_deref(), Ok("ready"));
        synth
    }

    fn ask(&mut self, question: &str) -> String {
        writeln!(self.questions, "{question}").unwrap();
        self.answers.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|e| panic!("{question}: {e}"))
    }

    /// Asks until the answer is the expected one.
    #[track_caller]
    fn expect(&mut self, question: &str, expected: &str) {
        let started = Instant::now();
        loop {
            let answer = self.ask(question);
            if answer == expected {
                return;
            }
            assert!(started.elapsed().as_secs() < 20, "{question}: {answer} instead of {expected}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Ends it like a crash.
    fn kill(&mut self) {
        self.process.kill().ok();
        self.process.wait().ok();
    }
}

#[test]
fn one_process_moves_two_others_and_a_third_edits() {
    let folder = folder();
    let [mut a, mut b, mut c] = [(); 3].map(|()| Synth::start(&folder, None));
    let [id, at_b, at_c] = [&mut a, &mut b, &mut c].map(|synth| synth.ask("id"));
    for synth in [&mut a, &mut b, &mut c] {
        synth.expect("synths", "3");
    }
    a.ask("send half");
    for target in [&at_c, &at_b] {
        assert_eq!(a.ask(&format!("connect {id} {target}")), "true");
    }
    b.expect("heard", "0.25");
    c.expect("heard", "0.25");
    assert_eq!(a.ask("heard"), "0");
    c.expect("routes", "2");
    // Each of them can change any route, also one between two others.
    c.ask(&format!("depth {at_b} -1"));
    b.expect("heard", "-0.5");
    c.expect("heard", "0.25");
    c.ask("undo");
    b.expect("heard", "0.25");
    a.expect("states", "[Live, Live]");
}

#[test]
fn a_crash_frees_the_id_and_the_project_reconnects() {
    let folder = folder();
    let mut a = Synth::start(&folder, None);
    let mut b = Synth::start(&folder, None);
    let (id, target) = (a.ask("id"), b.ask("id"));
    b.expect("synths", "2");
    a.ask("send half");
    b.ask(&format!("connect {id} {target}"));
    b.expect("heard", "0.25");

    let saved = a.ask("save");
    let mut copy = Synth::start(&folder, Some(&saved));
    assert_ne!(copy.ask("id"), id, "a copied track gets an id of its own");
    copy.kill();

    a.kill();
    b.expect("synths", "1");
    b.expect("heard", "0");
    let mut again = Synth::start(&folder, Some(&saved));
    assert_eq!(again.ask("id"), id);
    again.ask("send half");
    b.expect("heard", "0.25");

    // The memory of the two dead ones is freed. What stays is a board for each living one, and a lane.
    // (A few empty files may stay as well: iceoryx2 overlooks a tag that it was just writing.)
    let started = Instant::now();
    while boards(&folder) != 3 {
        assert!(started.elapsed().as_secs() < 20, "{} instead of 3", boards(&folder));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Plugins of one user meet without being told where, whatever letters the user's name has. Other users are not there.
#[test]
fn plugins_find_each_other_by_themselves() {
    // Short, because a path in macOS' temporary folder is long already.
    let base = std::env::temp_dir().join(format!("x{:08x}", RouteId::random().0 as u32));
    let [ann, jose, zoe, system] = ["ann", "José", "Zoë", "sys"].map(|name| base.join(name));
    for folder in [&ann, &jose, &zoe, &system] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let start = |home: &Path| [(); 2].map(|()| Synth::plugin(home, &system));
    let (mut anns, mut joses, mut zoe) = (start(&ann), start(&jose), Synth::plugin(&zoe, &system));
    for synth in anns.iter_mut().chain(&mut joses) {
        synth.expect("synths", "4");
    }
    zoe.expect("synths", "2");
    let shared = std::fs::read_dir(system.join("Zerosize Audio")).unwrap().count();
    assert_eq!(shared, 2, "only those with other letters in their name use the system's folder");
    // Synths that are installed look exactly there. This must never change.
    let home = if cfg!(windows) {
        ""
    } else if cfg!(target_os = "macos") {
        "Library/Application Support"
    } else {
        ".local/share"
    };
    let register = |base: PathBuf, name: &str| base.join("Zerosize Audio").join(name).join("register/register.lock");
    assert!(register(ann.join(home), "xmod").is_file());
    let data = if home.is_empty() { jose.clone() } else { jose.join(home) };
    // FNV-1a.
    let hash = data.as_os_str().as_encoded_bytes().iter();
    let hash = hash.fold(0xCBF2_9CE4_8422_2325, |h: u64, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01B3));
    assert!(register(system, &format!("xmod-{hash:016x}")).is_file());
}

#[test]
fn audio_is_exact_and_on_time_between_processes() {
    let folder = folder();
    let [mut a, mut b, mut c] = [(); 3].map(|()| Synth::start(&folder, None));
    let (id_a, id_b) = (a.ask("id"), b.ask("id"));
    c.expect("synths", "3");
    b.expect("synths", "3");
    // A chain: each knows how long the one before waits.
    assert_eq!(b.ask(&format!("listen {id_a}")), "true");
    b.expect("wait", "704");
    assert_eq!(c.ask(&format!("listen {id_b}")), "true");
    c.expect("wait", "1408");
    a.expect("wait", "0");
    b.expect("exact", "true");
    c.expect("exact", "true");
}

#[test]
fn notes_are_exact_between_processes_and_end_with_their_source() {
    let folder = folder();
    let (mut a, mut b) = (Synth::with_notes(&folder, true), Synth::with_notes(&folder, false));
    let id = a.ask("id");
    b.expect("synths", "2");
    assert_eq!(b.ask(&format!("listen {id}")), "true");
    b.expect("exact", "true");
    // One note of the melody always sounds.
    b.expect("held", "1");
    a.kill();
    b.expect("held", "0");
    let mut again = Synth::with_notes(&folder, true);
    let id = again.ask("id");
    b.expect("synths", "2");
    assert_eq!(b.ask(&format!("listen {id}")), "true");
    b.expect("exact", "true");
}

#[cfg(unix)]
fn signal(synth: &Synth, name: &str) {
    assert!(Command::new("kill").args([name, &synth.process.id().to_string()]).status().unwrap().success());
}

/// A host can hang, or be stopped in a debugger. It holds its place, but nobody waits for it.
#[cfg(unix)]
#[test]
fn a_frozen_process_harms_nobody_and_comes_back() {
    let folder = folder();
    let [mut a, mut b] = [(); 2].map(|()| Synth::start(&folder, None));
    let (id, target) = (a.ask("id"), b.ask("id"));
    b.expect("synths", "2");
    a.ask("send half");
    b.ask(&format!("connect {id} {target}"));
    b.expect("heard", "0.25");
    signal(&a, "-STOP");
    // A control stays where it was.
    b.expect("states", "[Stopped]");
    assert_eq!(b.ask("heard"), "0.25");
    let mut late = Synth::start(&folder, None);
    let at_late = late.ask("id");
    late.expect("synths", "3");
    b.ask("send half");
    b.expect("synths", "3");
    late.ask(&format!("connect {target} {at_late}"));
    late.expect("heard", "0.25");
    signal(&a, "-CONT");
    b.expect("states", "[Live, Live]");
    a.ask("send one");
    b.expect("heard", "0.5");
}

/// A cleaner may delete our folder at any time. Those who run lose each other, those who start then do not.
#[cfg(unix)]
#[test]
fn a_deleted_folder_only_costs_the_connection() {
    let folder = folder();
    let [mut a, mut b] = [(); 2].map(|()| Synth::start(&folder, None));
    let (id, target) = (a.ask("id"), b.ask("id"));
    b.expect("synths", "2");
    a.ask("send half");
    b.ask(&format!("connect {id} {target}"));
    b.expect("heard", "0.25");
    let saved = [&mut a, &mut b].map(|synth| synth.ask("save"));
    // The synths may add a file while we delete.
    while folder.exists() {
        std::fs::remove_dir_all(&folder).ok();
    }
    b.expect("synths", "1");
    a.expect("synths", "1");
    b.ask("routes");
    drop((a, b));
    let [mut a, mut b] = saved.each_ref().map(|saved| Synth::start(&folder, Some(saved)));
    a.ask("send half");
    b.expect("heard", "0.25");
}

/// Users do not update all their synths on one day. `versions.sh` builds this test from an older commit, and starts this.
#[test]
#[ignore = "started by versions.sh"]
fn an_older_build_takes_part() {
    let older = PathBuf::from(std::env::var_os("XMOD_OLDER").expect("the older test program"));
    let layout: u32 = std::env::var("XMOD_OLDER_LAYOUT").unwrap().parse().unwrap();
    let folder = folder();
    let mut old = Synth::start_build(&older, &folder, None);
    let mut new = Synth::start(&folder, None);
    let (at_old, at_new) = (old.ask("id"), new.ask("id"));
    if layout != zerosize_xmod_link::LAYOUT {
        new.expect("outdated", "1");
        old.expect("outdated", "1");
        assert_eq!((new.ask("synths"), old.ask("synths")), ("1".into(), "1".into()));
        return;
    }
    for synth in [&mut old, &mut new] {
        synth.expect("synths", "2");
        synth.ask("send half");
    }
    // Each asks the other for a route by post, and sends.
    assert_eq!(old.ask(&format!("connect {at_old} {at_new}")), "true");
    assert_eq!(new.ask(&format!("connect {at_new} {at_old}")), "true");
    for synth in [&mut old, &mut new] {
        synth.expect("heard", "0.25");
        synth.expect("states", "[Live, Live]");
    }
    // Each edits what the other keeps.
    old.ask(&format!("depth {at_new} -1"));
    new.expect("heard", "-0.5");
    new.ask(&format!("depth {at_old} 1"));
    old.expect("heard", "0.5");
    // Each opens the other's project.
    let saved = [old.ask("save"), new.ask("save")];
    drop((old, new));
    let mut new = Synth::start(&folder, Some(&saved[0]));
    let mut old = Synth::start_build(&older, &folder, Some(&saved[1]));
    assert_eq!((new.ask("id"), old.ask("id")), (at_old, at_new));
    for (synth, heard) in [(&mut old, "-0.5"), (&mut new, "0.5")] {
        synth.expect("synths", "2");
        synth.expect("routes", "2");
        synth.expect("states", "[Live, Live]");
        assert_ne!(synth.ask("heard"), heard, "nobody sends half yet");
    }
    old.ask("send half");
    new.ask("send half");
    old.expect("heard", "-0.5");
    new.expect("heard", "0.5");
    drop((old, new));

    // Both look in the same place, without being told.
    let base = std::env::temp_dir().join(format!("x{:08x}", RouteId::random().0 as u32));
    std::fs::create_dir_all(&base).unwrap();
    let mut old = Synth::plugin_build(&older, &base, &base);
    let mut new = Synth::plugin(&base, &base);
    old.expect("synths", "4");
    new.expect("synths", "4");
}

/// Ports for notes are newer than some synths. Those do not see them, and everything else works.
#[test]
#[ignore = "needs an older build: see `tests/versions.sh`"]
fn an_older_build_does_not_mind_notes() {
    let older = PathBuf::from(std::env::var_os("XMOD_OLDER").expect("the older test program"));
    let folder = folder();
    let mut old = Synth::start_build(&older, &folder, None);
    let (mut a, mut b) = (Synth::with_notes(&folder, true), Synth::with_notes(&folder, false));
    let mut new = Synth::start(&folder, None);
    for synth in [&mut old, &mut a, &mut b, &mut new] {
        synth.expect("synths", "4");
    }
    let (at_old, at_new, id) = (old.ask("id"), new.ask("id"), a.ask("id"));
    b.ask(&format!("listen {id}"));
    b.expect("exact", "true");
    old.expect("routes", "1");
    old.ask("send half");
    new.ask("send half");
    old.ask(&format!("connect {at_old} {at_new}"));
    old.ask(&format!("connect {at_new} {at_old}"));
    old.expect("heard", "0.25");
    new.expect("heard", "0.25");
    old.expect("routes", "3");
    b.expect("exact", "true");
}

/// Hosts start, crash and hang while others connect. `XMOD_CHAOS_SECONDS` sets how long. Afterwards all is well.
#[cfg(unix)]
#[test]
fn a_wild_evening_ends_in_order() {
    let seconds = std::env::var("XMOD_CHAOS_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    let seed = std::env::var("XMOD_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    println!("seed {seed}, {seconds} s");
    let mut random = Random(seed);
    let folder = folder();
    let mut synths: Vec<Synth> = (0..3).map(|_| Synth::start(&folder, None)).collect();
    let mut projects: Vec<String> = Vec::new();
    let started = Instant::now();
    while started.elapsed().as_secs() < seconds {
        let any = random.below(synths.len() as u64) as usize;
        match random.below(6) {
            // A crash, at any moment.
            0 if synths.len() > 2 => drop(synths.swap_remove(any)),
            1 if synths.len() < 7 => synths.push(Synth::start(&folder, None)),
            // Somebody opens a project again, perhaps one that is open already.
            2 if synths.len() < 7 && !projects.is_empty() => {
                let project = &projects[random.below(projects.len() as u64) as usize];
                synths.push(Synth::start(&folder, Some(project)));
            }
            3 => projects.push(synths[any].ask("save")),
            4 => {
                signal(&synths[any], "-STOP");
                std::thread::sleep(Duration::from_millis(random.below(200)));
                signal(&synths[any], "-CONT");
            }
            _ => {
                let other = random.below(synths.len() as u64) as usize;
                let (from, to) = (synths[any].ask("id"), synths[other].ask("id"));
                // This may be refused: one of them may not have seen the other yet.
                synths[any].ask(&format!("connect {from} {to}"));
            }
        }
    }

    let count = synths.len();
    let ids: Vec<String> = synths.iter_mut().map(|s| s.ask("id")).collect();
    assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), count, "each has an id of its own");
    for synth in &mut synths {
        synth.expect("synths", &count.to_string());
        synth.expect("outdated", "0");
    }
    // Some requests may still be on their way, so once is not enough.
    let started = Instant::now();
    loop {
        for synth in &mut synths {
            synth.ask("clear");
        }
        std::thread::sleep(Duration::from_millis(200));
        if synths.iter_mut().map(|s| s.ask("routes")).all(|routes| routes == "0") {
            break;
        }
        assert!(started.elapsed().as_secs() < 20, "there are routes that nobody can remove");
    }
    for synth in &mut synths {
        synth.ask("send half");
    }
    for (synth, from) in synths.iter_mut().zip(ids.iter().cycle().skip(1)) {
        let to = synth.ask("id");
        assert_eq!(synth.ask(&format!("connect {from} {to}")), "true");
    }
    for synth in &mut synths {
        synth.expect("heard", "0.25");
        synth.expect("states", &format!("[{}]", vec!["Live"; count].join(", ")));
    }
    // A board and a lane for each, and nothing of the dead ones.
    let started = Instant::now();
    while boards(&folder) != 2 * count {
        assert!(started.elapsed().as_secs() < 20, "{} instead of {}", boards(&folder), 2 * count);
        std::thread::sleep(Duration::from_millis(50));
    }
}
