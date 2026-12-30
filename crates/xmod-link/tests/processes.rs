//! Synths in processes of their own, as in different hosts.

#[path = "../../xmod/tests/common/mod.rs"]
mod common;

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

use common::*;
use zerosize_xmod::*;

/// A new folder. The space is on purpose: `Application Support` has one too.
fn folder() -> PathBuf {
    std::env::temp_dir().join("xmod test").join(RouteId::random().to_string())
}

/// Runs in the other process: renders in real time, and answers questions.
#[test]
#[ignore = "started by the other tests"]
fn child() {
    let Some(folder) = std::env::var_os("XMOD_FOLDER") else { return };
    let saved = std::env::var("XMOD_SAVED").ok();
    let studio = zerosize_xmod_link::studio_in(Path::new(&folder));
    let mut slot = Slot::restore(&studio, FORMAT, saved.as_deref());
    assert_eq!(slot.panel.problem(), None);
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
            slot.render(512, Clock { song, playing: true, tempo: 120.0 });
            song += 512.0;
        }
        for question in questions.try_iter() {
            println!("\n> {}", answer(&mut slot, &question));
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
        ["save"] => panel.save(),
        ["heard"] => slot.out.last().map_or(0.0, |x| x[1]).to_string(),
        ["synths"] => panel.instances().len().to_string(),
        ["routes"] => panel.routes().len().to_string(),
        ["states"] => format!("{:?}", panel.status().iter().map(|s| s.state).collect::<Vec<_>>()),
        ["send", value] => {
            slot.synth.control = if value == "half" { |_| 0.5 } else { |_| 1.0 };
            "ok".into()
        }
        ["connect", from, to] => {
            let from = From::Port { instance: id(from), port: "control".into() };
            let to = match to {
                "ALL" => To::All(DestRole::Shape),
                to => To::Port { instance: id(to), port: "control_in".into() },
            };
            format!("{:?}", panel.connect(from, to, 0.5).is_ok())
        }
        ["depth", depth] => {
            let mut route = panel.routes()[0].clone();
            route.depth = depth.parse().unwrap();
            format!("{:?}", panel.put(route).is_ok())
        }
        ["undo"] => panel.undo().to_string(),
        _ => panic!("{question}"),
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
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "child", "--ignored", "--nocapture"]).env("XMOD_FOLDER", folder);
        if let Some(saved) = saved {
            command.env("XMOD_SAVED", saved);
        }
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
    let id = a.ask("id");
    for synth in [&mut a, &mut b, &mut c] {
        synth.expect("synths", "3");
    }
    a.ask("send half");
    assert_eq!(b.ask(&format!("connect {id} ALL")), "true");
    b.expect("heard", "0.25");
    c.expect("heard", "0.25");
    assert_eq!(a.ask("heard"), "0");
    c.expect("routes", "1");
    // The route is stored at A and heard at B and C. Each of them can change it.
    c.ask("depth -1");
    b.expect("heard", "-0.5");
    c.expect("heard", "-0.5");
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
}
