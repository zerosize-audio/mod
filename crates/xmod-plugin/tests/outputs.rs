//! The MIDI page with another plugin there: notes are sent to it, changed on their way, and taken back.

#[path = "../examples/support/demo.rs"]
mod demo;
#[path = "support/desk.rs"]
mod desk;
#[path = "../examples/support/headless.rs"]
mod headless;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use desk::Desk;
use egui::pos2;
use zerosize_xmod::{Route, Studio, SynthInfo};
use zerosize_xmod_modules::Rack;

const MIDI: usize = 3;
/// What anything here may take that waits for the background threads.
const PATIENCE: Duration = Duration::from_secs(20);

fn folder() -> PathBuf {
    std::env::temp_dir().join(format!("xmod-outputs-{}", std::process::id()))
}

/// A studio that only this process knows.
fn studio() -> Studio {
    zerosize_xmod_link::studio_in(&folder())
}

/// Lets time pass until it is as it should be.
fn wait_for(desk: &mut Desk, what: &str, is: impl Fn(&Desk) -> bool) {
    let begin = Instant::now();
    while !is(desk) {
        assert!(begin.elapsed() < PATIENCE, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
        desk.frame(vec![]);
    }
    desk.wait();
}

#[test]
fn notes_go_to_another_synth() {
    let (_engine, panel) = studio().join::<Rack>(&SynthInfo { name: "NEIGHBOUR", version: "1" }, None);
    assert_eq!(panel.problem(), None);
    panel.accept_notes();
    let mut patch = demo::more();
    patch.outs.clear();
    let mut desk = Desk::among(studio, &patch, MIDI, 0);
    let routes = || -> Vec<Route> { panel.routes() };
    let it = || panel.name().to_uppercase();
    wait_for(&mut desk, "both are there", |desk| {
        desk.rig.params().xmod.panel().is_some_and(|p| {
            p.instances().iter().any(|c| c.id == panel.id() && c.dests.iter().any(|d| d.id == "xmod.notes"))
        })
    });

    desk.press("+ OUTPUT");
    desk.press("6 THEME");
    desk.press(&it());
    wait_for(&mut desk, "the route is there", |desk| routes().len() == 1 && desk.says("6 THEME"));
    let route = routes().remove(0);
    assert_eq!((route.from.port.as_str(), route.to.port.as_str(), route.depth), ("slot6.notes", "xmod.notes", 1.0));
    assert_eq!(route.notes().channel, None);

    // Channel, octave, mute.
    desk.click(pos2(520.0, 182.0));
    desk.press("7");
    wait_for(&mut desk, "its channel", |_| routes()[0].notes().channel == Some(6));
    desk.click(pos2(620.0, 182.0));
    desk.press("+2");
    wait_for(&mut desk, "its octave", |_| routes()[0].notes().semitones == 24);
    assert_eq!(routes()[0].notes().channel, Some(6), "and the channel stays");
    desk.click(pos2(1080.0, 182.0));
    wait_for(&mut desk, "its silence", |_| routes()[0].muted);

    // Another module, and then to the host instead.
    desk.press("6 THEME");
    desk.press("10 LOOP");
    wait_for(&mut desk, "its source", |_| routes()[0].from.port == "slot10.notes");
    desk.press(&it());
    desk.press("HOST MIDI");
    wait_for(&mut desk, "it goes to the host", |desk| routes().is_empty() && desk.patch().outs.len() == 1);
    assert_eq!(desk.patch().outs[0].slot, 9);

    // And back again, and away.
    desk.press("HOST MIDI");
    desk.press(&it());
    wait_for(&mut desk, "it is back", |desk| routes().len() == 1 && desk.patch().outs.is_empty());
    desk.press("DEL");
    wait_for(&mut desk, "it is gone", |_| routes().is_empty());
    drop((desk, panel));
    // What is left would only take up room.
    std::fs::remove_dir_all(folder()).ok();
}
