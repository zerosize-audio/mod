//! The plugin among others: it moves one and plays it, and the project brings the routes back.

#[path = "../examples/support/clap.rs"]
mod clap;
#[path = "../examples/support/demo.rs"]
mod demo;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use clap::Instance;
use xmod::seat::use_studio;
use zerosize_xmod::{Address, Clock, Engine, Format, InstanceId, Note, Panel, Studio, SynthInfo};
use zerosize_xmod_modules::{Patch, Place, Rack};

const ID: &std::ffi::CStr = c"com.zerosize-audio.xmod";
const FRAMES: usize = 256;
/// What anything here may take that waits for the plugins' background threads.
const PATIENCE: Duration = Duration::from_secs(20);

/// A studio that only this process knows. Each instance opens it anew, as if it ran in another process.
fn studio() -> Studio {
    zerosize_xmod_link::studio_in(&folder())
}

fn folder() -> PathBuf {
    std::env::temp_dir().join(format!("xmod-plugin-{}", std::process::id()))
}

/// Tries until it works out.
fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let begin = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(begin.elapsed() < PATIENCE, "never: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Another synth, which hears everything: a rack of its own, on the SDK alone.
struct Synth {
    rack: Rack,
    engine: Engine<Rack>,
    panel: Panel,
    keys: Vec<u8>,
}

impl Synth {
    fn new() -> Self {
        let (mut engine, panel) = studio().join(&SynthInfo { name: "SYNTH", version: "1" }, None);
        assert_eq!(panel.problem(), None);
        panel.accept_notes();
        engine.prepare(Format {
            host_rate: 48_000.0,
            engine_rate: 48_000.0,
            host_buffer: FRAMES,
            engine_buffer: FRAMES,
        });
        let mut patch = Patch::default();
        patch.slots[0] = demo::patch().slots[0].clone();
        Self { rack: Rack::new(48_000.0, &patch), engine, panel, keys: Vec::new() }
    }

    fn play(&mut self, beat: f64) {
        let clock = Clock { song: beat * 24_000.0, playing: true, tempo: 120.0 };
        self.rack.locate(Some(Place { frame: clock.song as i64, beats: beat }), 120.0, 4.0);
        let keys = &mut self.keys;
        self.engine.notes(clock, FRAMES, |note| {
            if let Note::On { key, .. } = note {
                keys.push(key);
            }
        });
        let (mut left, mut right) = ([0.0; FRAMES], [0.0; FRAMES]);
        self.engine.render(&mut self.rack, clock, &[], [0.0; 4], [&mut left, &mut right]);
    }

    fn other(&self) -> Option<InstanceId> {
        self.panel.instances().iter().map(|card| card.id).find(|id| *id != self.panel.id())
    }
}

#[test]
fn it_moves_and_plays_another_synth() {
    use_studio(studio);
    let mut synth = Synth::new();
    let p = Instance::new(ID, 48_000.0);
    let state = demo::project(serde_json::from_slice(&p.save()[8..]).expect("JSON"), &demo::patch());
    let text = state.to_string();
    let mut bytes = (text.len() as u64).to_le_bytes().to_vec();
    bytes.extend(text.bytes());
    p.load(&bytes);
    let id = wait_for("XMOD is there", || synth.other());

    // The others see what is in the slots, by name, and nothing of the empty ones.
    wait_for("the outputs have names", || {
        let cards = synth.panel.instances();
        let card = cards.iter().find(|card| card.id == id)?;
        let has = |group: &str| card.sources.iter().any(|s| s.group.to_uppercase().contains(group));
        (has("TIDE") && has("BASS LINE")).then_some(())
    });
    let port = |instance, port: &str| Address { instance, port: port.to_owned() };
    let me = synth.panel.id();
    synth.panel.connect(port(id, "slot3.notes"), port(me, "xmod.notes"), 1.0).expect("a route");
    synth.panel.connect(port(id, "slot1.a"), port(me, "slot1.k8"), 0.5).expect("a route");

    let mut beat = 0.0;
    let mut play = |synth: &mut Synth, p: &Instance| {
        p.process(FRAMES, Some(beat), None);
        synth.play(beat);
        beat += FRAMES as f64 / 24_000.0;
    };
    let base = synth.rack.heard(0, 7).expect("a knob");
    let mut most = 0.0_f32;
    wait_for("it is moved and played", || {
        play(&mut synth, &p);
        most = most.max((synth.rack.heard(0, 7).expect("a knob") - base).abs());
        (most > 0.02 && synth.keys.len() > 8).then_some(())
    });
    // D dorian, as the patch says.
    let dorian = [2, 4, 5, 7, 9, 11, 0];
    assert!(synth.keys.iter().all(|key| dorian.contains(&(key % 12))), "{:?}", synth.keys);

    // The project brings it back under its old identity, so that the routes hold.
    let saved = p.save();
    drop(p);
    wait_for("it is gone", || synth.other().is_none().then_some(()));
    let p = Instance::new(ID, 48_000.0);
    p.load(&saved);
    assert_eq!(wait_for("it is back", || synth.other().filter(|other| *other == id)), id);
    synth.keys.clear();
    wait_for("it plays again", || {
        play(&mut synth, &p);
        (synth.keys.len() > 8).then_some(())
    });
    drop((p, synth));
    // What is left would only take up room.
    std::fs::remove_dir_all(folder()).ok();
}
