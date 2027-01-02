//! The plugin, loaded the way a CLAP host loads it.

#[path = "../examples/support/clap.rs"]
mod clap;
#[path = "../examples/support/demo.rs"]
mod demo;

use clap::{Instance, ids};
use clap_sys::ext::{
    audio_ports::{CLAP_EXT_AUDIO_PORTS, clap_plugin_audio_ports},
    gui::{CLAP_EXT_GUI, clap_plugin_gui},
    note_ports::{CLAP_EXT_NOTE_PORTS, clap_plugin_note_ports},
    params::{CLAP_EXT_PARAMS, clap_plugin_params},
};
use serde_json::Value;
use zerosize_xmod_modules::{Kind, NotesFrom, Patch, Slot};

const ID: &std::ffi::CStr = c"com.zerosize-audio.xmod";

/// What the host saved. The length of the JSON comes first.
fn saved(p: &Instance) -> Value {
    serde_json::from_slice(&p.save()[8..]).expect("JSON")
}

fn load(p: &Instance, state: &Value) {
    let text = state.to_string();
    let mut bytes = (text.len() as u64).to_le_bytes().to_vec();
    bytes.extend(text.bytes());
    p.load(&bytes);
}

/// Plays a song of `beats` from its start, in blocks of uneven sizes.
fn play(p: &Instance, beats: f64, note: Option<i16>) -> Vec<f32> {
    let mut out = Vec::new();
    for n in [512, 1, 37, 256, 480].into_iter().cycle() {
        let beat = out.len() as f64 / 24_000.0;
        if beat >= beats {
            break;
        }
        let [left, right] = p.process(n, Some(beat), note.filter(|_| out.is_empty()));
        assert_eq!(left, right);
        assert!(left.iter().all(|x| x.is_finite() && x.abs() <= 8.0));
        out.extend(left);
    }
    out
}

/// An envelope that is heard, opened by `notes`.
fn heard(notes: NotesFrom) -> Slot {
    let env = Slot::new(Kind::Env).with("k2", 0.0).with("k5", 1.0).with("k6", 0.0).with("k8", 0.0);
    Slot { notes, monitor: true, ..env }
}

#[test]
fn it_is_an_instrument_with_a_sidechain() {
    clap::alone();
    assert_eq!(ids(), [ID]);
    let p = Instance::new(ID, 48_000.0);
    assert!(p.extension::<clap_plugin_gui>(CLAP_EXT_GUI).is_some());
    let audio = p.extension::<clap_plugin_audio_ports>(CLAP_EXT_AUDIO_PORTS).expect("audio ports");
    let notes = p.extension::<clap_plugin_note_ports>(CLAP_EXT_NOTE_PORTS).expect("note ports");
    // SAFETY: the extensions belong to the living plugin.
    let counts = unsafe {
        let (audio, notes) = (audio.count.expect("count"), notes.count.expect("count"));
        [audio(p.0, true), audio(p.0, false), notes(p.0, true), notes(p.0, false)]
    };
    assert_eq!(counts, [1; 4]);
    assert!(play(&p, 4.0, Some(60)).iter().all(|x| *x == 0.0), "nothing is there, so nothing is heard");
}

#[test]
fn keys_and_patterns_open_envelopes() {
    clap::alone();
    let p = Instance::new(ID, 48_000.0);
    let mut patch = Patch::default();
    patch.slots[0] = Some(heard(NotesFrom::Keys));
    load(&p, &demo::project(saved(&p), &patch));
    let silent = play(&p, 1.0, None);
    assert!(silent.iter().all(|x| *x == 0.0));
    let key = play(&p, 1.0, Some(60));
    assert!(key[1000..].iter().all(|x| *x > 0.1), "a key is held: {:?}", &key[1000..1004]);
    // A pattern of four sixteenths to the beat, half as long as their steps.
    patch.slots[0] = Some(heard(NotesFrom::Slot(4)));
    patch.slots[4] = Some(Slot::new(Kind::Steps).with("k3", 0.5));
    load(&p, &demo::project(saved(&p), &patch));
    let pattern = play(&p, 8.0, None);
    let open: Vec<usize> = (1..pattern.len()).filter(|i| pattern[i - 1] == 0.0 && pattern[*i] != 0.0).collect();
    assert!((31..=32).contains(&open.len()), "{}", open.len());
    // The first frame of an opening envelope is still zero.
    assert!(open.iter().all(|i| i % 6000 <= 64), "{open:?}");
}

#[test]
fn notes_go_to_the_host_and_end() {
    clap::alone();
    let p = Instance::new(ID, 48_000.0);
    load(&p, &demo::project(saved(&p), &demo::more()));
    let mut sent = Vec::new();
    for block in 0..400 {
        p.exchange(512, Some(f64::from(block) * 512.0 / 24_000.0), None, None, &mut sent);
    }
    // HARMONY on the first channel, THEME on the second. The third is muted.
    let on = |channel| sent.iter().filter(|(on, c, _)| *on && *c == channel).count();
    assert!(on(0) >= 9 && on(1) >= 4, "{sent:?}");
    assert!(sent.iter().all(|(_, channel, _)| *channel < 2));
    // The song stops, and nothing hangs.
    for _ in 0..20 {
        p.exchange(512, None, None, None, &mut sent);
    }
    let mut held = std::collections::BTreeMap::new();
    for (on, channel, key) in sent {
        *held.entry((channel, key)).or_insert(0) += if on { 1 } else { -1 };
    }
    assert!(held.values().all(|count| *count <= 0), "{held:?}");
}

#[test]
fn controllers_and_the_sidechain_move_things() {
    clap::alone();
    let p = Instance::new(ID, 48_000.0);
    // What is heard is an envelope's peak, here nothing but what comes in.
    let listen = |route: Option<&str>, midi: Option<[u8; 3]>| {
        let mut patch = Patch::default();
        patch.slots[0] = Some(heard(NotesFrom::Keys).with("k4", 1.0));
        patch.slots[1] = Some(Slot::new(Kind::Follow));
        patch.midi[2] = Some(zerosize_xmod_modules::Controller::Cc(74));
        if let Some(from) = route {
            patch.route(from, "slot1.k5", -1.0).expect("both ends are there");
        }
        load(&p, &demo::project(saved(&p), &patch));
        let mut out = 0.0;
        for block in 0..60 {
            let first = block == 0;
            let note = first.then_some(60);
            let beat = Some(f64::from(block) * 512.0 / 24_000.0);
            out = p.exchange(512, beat, note, midi.filter(|_| first), &mut Vec::new())[0][511];
        }
        out
    };
    let still = listen(Some("midi3"), None);
    assert!(still > 0.2, "{still}");
    let moved = listen(Some("midi3"), Some([0xB0, 74, 127]));
    assert!(moved < 0.5 * still, "{still} {moved}");
    let other = listen(Some("midi3"), Some([0xB0, 75, 127]));
    assert!(other < 0.5 * still, "CC 74 stays where it was: {other}");
    let followed = listen(Some("slot2.a"), None);
    assert!(followed < 0.8 * still, "{still} {followed}");
}

#[test]
fn projects_come_back_whole() {
    clap::alone();
    let a = Instance::new(ID, 44_100.0);
    play(&a, 1.0, None);
    let demo = demo::project(saved(&a), &demo::patch());
    load(&a, &demo);
    play(&a, 1.0, None);
    let state = a.save();
    let text = saved(&a)["fields"]["patch"].as_str().expect("a patch").to_owned();
    assert_eq!(serde_json::from_str::<Patch>(&text).expect("a patch"), demo::patch());
    let b = Instance::new(ID, 96_000.0);
    b.load(&state);
    play(&b, 1.0, None);
    assert_eq!(b.save(), state);
    // A new one is empty, also where there was something.
    load(&b, &demo::project(saved(&b), &Patch::default()));
    play(&b, 1.0, None);
    let empty = saved(&b)["fields"]["patch"].as_str().map(serde_json::from_str::<Patch>);
    assert_eq!(empty.expect("a patch").expect("a patch"), Patch::default());
}

#[test]
fn broken_projects_break_nothing() {
    clap::alone();
    let p = Instance::new(ID, 48_000.0);
    let good = demo::project(saved(&p), &demo::patch());
    for patch in ["", "null", "{", "[1, 2]", "{\"slots\": 7}", "{\"routes\": [{\"from\": \"slot99.z\"}]}"] {
        let mut state = good.clone();
        state["fields"]["patch"] = patch.into();
        load(&p, &state);
        play(&p, 1.0, Some(60));
    }
    load(&p, &good);
    play(&p, 1.0, Some(60));
}

#[test]
fn the_parameters_are_fixed() {
    clap::alone();
    let p = Instance::new(ID, 48_000.0);
    let params: &clap_plugin_params = p.extension(CLAP_EXT_PARAMS).expect("params");
    // SAFETY: the extension belongs to the living plugin.
    let count = || unsafe { params.count.expect("count")(p.0) };
    // RUN, four macros and the knobs; the wrapper adds Bypass where a plugin has none.
    assert!((133..=134).contains(&count()), "{}", count());
    let before = count();
    load(&p, &demo::project(saved(&p), &demo::patch()));
    play(&p, 1.0, None);
    assert_eq!(count(), before);
}
