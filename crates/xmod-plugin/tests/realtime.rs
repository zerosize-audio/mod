//! The audio thread neither allocates nor frees, whatever happens to the patch meanwhile.

#[path = "../examples/support/demo.rs"]
mod demo;
#[path = "../examples/support/headless.rs"]
mod headless;

use headless::{BLOCK, Rig};
use nice_assert_no_alloc::assert_no_alloc;
use xmod::player::Song;
use zerosize_xmod::{Note, Studio};
use zerosize_xmod_modules::{Controller, Kind, Patch, Slot};

/// The framework installs the watching allocator, which ends the process. Make sure it does,
/// in a process of its own.
#[test]
#[cfg(debug_assertions)]
fn the_watch_is_on() {
    const CHILD: &str = "XMOD_ALLOCATE_ON_PURPOSE";
    if std::env::var_os(CHILD).is_some() {
        assert_no_alloc(|| drop(std::hint::black_box(vec![1_u8])));
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args(["--exact", "the_watch_is_on"])
        .env(CHILD, "1")
        .output()
        .expect("runs");
    assert!(!child.status.success());
}

#[test]
fn playing_never_allocates() {
    let mut rig = Rig::new(Studio::loopback);
    let params = rig.params().clone();
    let full = |i: usize| {
        let mut patch = Patch::default();
        for (k, slot) in patch.slots.iter_mut().enumerate() {
            *slot = Some(Slot::new(Kind::ALL[(i + k) % Kind::ALL.len()]));
        }
        patch
    };
    let side: [f32; BLOCK] = std::array::from_fn(headless::drums);
    let mut sent = 0;
    for i in 0..400 {
        // Sometimes faster than they are fetched.
        for _ in 0..i % 4 {
            params.edit(&rig.gui.param_setter(), |patch| {
                *patch = match i % 3 {
                    0 if i % 2 == 0 => demo::more(),
                    0 => demo::patch(),
                    1 => full(i),
                    _ => Patch::default(),
                };
            });
        }
        if i % 7 == 0 {
            params.shared.panic();
        }
        let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
        let at = (i % 50 < 40).then_some(((i * BLOCK) as f64, None));
        let song = Song { at, tempo: 60.0 + i as f64, bar: 3.0 };
        assert_no_alloc(|| {
            for key in 0..12 {
                rig.player.note(Note::On { frame: key, key: 60 + key as u8, channel: 0, velocity: 0.5 });
                rig.player.note(Note::Off { frame: key + 200, key: 60 + key as u8, channel: 0 });
            }
            for (at, controller) in
                [Controller::Bend, Controller::Pressure, Controller::Cc(1), Controller::Cc(74)].into_iter().enumerate()
            {
                rig.player.control(50 * at as u32, controller, (i % 10) as f32 / 10.0);
            }
            // Not every host connects the sidechain.
            let side = (i % 5 > 0).then_some([&side[..], &side[..]]);
            assert!(rig.player.process(song, side, [&mut left, &mut right]));
            sent += rig.player.host_notes().count();
        });
        assert!(left.iter().chain(&right).all(|x| x.is_finite()));
    }
    assert!(sent > 0, "notes went to the host");
}
