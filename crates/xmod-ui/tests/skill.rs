//! The templates in the integration skill have to compile and do what they say.

#[allow(dead_code, missing_docs)]
#[path = "../../../plugins/zerosize-xmod/skills/xmod-integrate/templates/seat.rs"]
mod seat;

use example_native::Native;
use seat::Seat;
use zerosize_xmod::{Clock, Format, Studio, SynthInfo};

const INFO: SynthInfo = SynthInfo { name: "NATIVE", version: "1" };
const FORMAT: Format = Format { host_rate: 48_000.0, engine_rate: 48_000.0, host_buffer: 64, engine_buffer: 64 };

#[test]
fn a_seat_follows_the_host() {
    let studio = Studio::loopback();
    let (seat, mut renderer) = Seat::<Native>::new(INFO);
    let mut synth = Native::new(48_000.0);
    synth.note_on(48);
    let mut render = |renderer: &mut seat::Renderer<Native>| {
        let (mut left, mut right) = ([0.0; 64], [0.0; 64]);
        let clock = Clock { song: 0.0, playing: true, tempo: 99.0 };
        renderer.render(&mut synth, clock, &[], [0.0; 4], [&mut left, &mut right], |_, [left, _]| left.fill(0.5));
        left[63]
    };
    assert_eq!((seat.save(), render(&mut renderer)), (None, 0.5), "no place yet: it plays as before");

    let _ = seat.prepare(|| studio.clone(), FORMAT);
    renderer.follow();
    assert_ne!(render(&mut renderer), 0.5);
    assert_eq!(seat.panel().unwrap().clock(), Some((99.0, true)));
    let (id, bare) = (seat.panel().unwrap().id(), seat.save().unwrap());

    // The host goes back to an earlier state of the same synth, then loads another project.
    seat.panel().unwrap().rename(id, "Bass");
    assert_ne!(seat.save().unwrap(), bare);
    seat.load(bare.clone());
    let _ = seat.prepare(|| studio.clone(), FORMAT);
    assert_eq!((seat.panel().unwrap().id(), seat.save()), (id, Some(bare)));
    let (other, _renderer) = Seat::<Native>::new(INFO);
    let _ = other.prepare(Studio::loopback, FORMAT);
    seat.load(other.save().unwrap());
    let _ = seat.prepare(|| studio.clone(), FORMAT);
    assert_eq!(seat.save(), other.save());
    assert_eq!(studio.join::<Native>(&INFO, None).1.instances().len(), 2, "the old one has left");
}
