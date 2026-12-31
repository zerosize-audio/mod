//! A synth without sound or window. Start it in several terminals and watch the synths find and move each other.
//!
//! `studio [seconds] [synths]` ends after some seconds, with an error if it did not see exactly that many synths, or
//! did not receive from each of the others. The sandbox test in CI uses that.

use std::{
    collections::BTreeSet,
    process::ExitCode,
    time::{Duration, Instant},
};

use example_native::Native;
use zerosize_xmod::{Address, Clock, Format, RouteState, SynthInfo};

const RATE: f64 = 48_000.0;
const BLOCK: usize = 512;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1).map(|a| a.parse::<usize>().expect("a number"));
    let (seconds, expected) = (args.next(), args.next());

    let (mut engine, panel) =
        zerosize_xmod_link::studio().join::<Native>(&SynthInfo { name: "NATIVE", version: "1.0" }, None);
    if let Some(problem) = panel.problem() {
        println!("XMOD is off: {problem}");
        return ExitCode::FAILURE;
    }
    println!("{} plays in {}", panel.name(), zerosize_xmod_link::default_folder().unwrap_or_default().display());
    engine.prepare(Format {
        host_rate: RATE,
        engine_rate: RATE,
        host_buffer: BLOCK,
        engine_buffer: BLOCK,
        waits: false,
    });
    let mut synth = Native::new(RATE as f32);
    synth.note_on(48);
    let mut met = BTreeSet::from([panel.id()]);

    let (started, mut song, mut said) = (Instant::now(), 0.0, String::new());
    let (mut most, mut received) = (0, 0);
    while seconds.is_none_or(|s| started.elapsed().as_secs_f64() < s as f64) {
        while started.elapsed().as_secs_f64() * RATE > song {
            let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
            let clock = Clock { song, playing: true, tempo: 120.0 };
            engine.render(&mut synth, clock, &[], [0.0; 4], [&mut left, &mut right]);
            song += BLOCK as f64;
        }
        // This synth's LFO moves the cutoff of every synth that turns up.
        for card in panel.instances().iter().filter(|c| met.insert(c.id)) {
            let port = |instance, port: &str| Address { instance, port: port.into() };
            // It may have closed in this moment.
            panel.connect(port(panel.id(), "lfo"), port(card.id, "cutoff"), 2.0).ok();
        }
        let names: Vec<String> = panel.instances().iter().map(|c| c.name.clone()).collect();
        let status = panel.status();
        let live = status.iter().filter(|s| s.synth == panel.id() && s.state == RouteState::Live).count();
        (most, received) = (most.max(names.len()), received.max(live));
        let now = format!("{}. This one receives from {live}", names.join(", "));
        if now != said {
            println!("{now}");
            said = now;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let is_right = expected.is_none_or(|n| most == n && received + 1 == n);
    println!("Saw {most} synths, received from {received}: {}", if is_right { "as expected" } else { "WRONG" });
    if is_right { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
