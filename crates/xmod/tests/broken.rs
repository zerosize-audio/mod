//! Conformance has to find what is wrong with these synths.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use zerosize_xmod::{conformance::Conformance, *};

const FINE: u8 = 0;
const SILENT_SOURCE: u8 = 1;
const DEAD_DEST: u8 = 2;
const NEW_PARAMETER: u8 = 3;
const TAP_CHANGES_SOUND: u8 = 4;
const NOT_REPEATABLE: u8 = 5;
const OUT_OF_RANGE: u8 = 6;
const INFINITE: u8 = 7;
const BREAKS_IN_A_LOOP: u8 = 8;
const DIES_IN_A_LOOP: u8 = 9;
const HOWLS: u8 = 10;
/// Ignores the level if `mute` is set, as a patch may.
const ONE_PATCH: u8 = 11;

ports! { enum Source { Osc, Hidden } }
ports! { enum Dest { Level, Pitch } }

#[derive(Default)]
struct Toy<const BUG: u8> {
    on: i32,
    phase: f32,
    offset: f32,
    broken: bool,
    mute: bool,
}

static MADE: AtomicU8 = AtomicU8::new(0);

impl<const BUG: u8> Modulate for Toy<BUG> {
    type Source = Source;
    type Dest = Dest;

    fn source(source: Source) -> Share<SourceInfo> {
        match source {
            Source::Osc => Share::Shared(SourceInfo {
                id: PortId("osc"),
                group: "OSC",
                name: "OSC",
                rate: Rate::Audio,
                scope: Scope::Global,
                fold: Fold::Sum,
                glide_ms: 0.0,
                bipolar: true,
            }),
            Source::Hidden => Share::NotShared { id: PortId("hidden"), why: "for the test" },
        }
    }

    fn dest(dest: Dest) -> Share<DestInfo> {
        let (id, unit) = match dest {
            Dest::Level => ("level", Unit::Gain),
            Dest::Pitch => ("pitch", Unit::Semitones),
        };
        let (group, name, rate, scope) = ("OUT", id, Rate::Audio, Scope::Global);
        Share::Shared(DestInfo { id: PortId(id), group, name, rate, scope, unit, max_depth: 12.0 })
    }

    fn inventory(&self) -> Vec<String> {
        let mut all = vec!["level".to_owned(), "pitch".to_owned()];
        all.extend((BUG == NEW_PARAMETER).then(|| "chorus".to_owned()));
        all
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, [left, right]: [&mut [f32]; 2]) {
        let wanted = block.wanted(Source::Osc);
        for i in 0..block.frames() {
            let pitch = block.control(Dest::Pitch, None, i);
            self.phase = (self.phase + 0.01 * (pitch / 12.0).exp2()).fract();
            let wave = 2.0 * self.phase - 1.0;
            if BUG != SILENT_SOURCE {
                block.tap(Source::Osc, None, i, &[if BUG == OUT_OF_RANGE { 100.0 * wave } else { wave }]);
            }
            let offset = if BUG == DEAD_DEST || self.mute { 0.0 } else { block.control(Dest::Level, None, i) };
            left[i] = wave * (0.3 + offset) * if self.on > 0 { 1.0 } else { 0.0 };
            if BUG == INFINITE && offset != 0.0 {
                left[i] /= 0.0;
            }
            if BUG == TAP_CHANGES_SOUND && wanted {
                left[i] *= 0.99;
            }
            // These only fail once an offset swings, as it does in a loop.
            self.broken |= offset * self.offset < 0.0;
            self.offset = offset;
            if self.broken {
                match BUG {
                    BREAKS_IN_A_LOOP => left[i] = f32::NAN,
                    DIES_IN_A_LOOP => left[i] = 0.0,
                    HOWLS => left[i] *= 1000.0,
                    _ => {}
                }
            }
            right[i] = left[i];
        }
    }
}

fn check<const BUG: u8>(ids: &str) -> Vec<String> {
    let new = || {
        let phase = if BUG == NOT_REPEATABLE { f32::from(MADE.fetch_add(1, Relaxed)) / 256.0 } else { 0.0 };
        Toy::<BUG> { on: 0, phase, offset: 0.0, broken: false, mute: false }
    };
    let play = |toy: &mut Toy<BUG>, _, on| toy.on += if on { 1 } else { -1 };
    Conformance::new(new, play).ids(ids).length(4800, 64).check().err().map_or_else(Vec::new, |p| p.0)
}

const IDS: &str = "hidden\nlevel\nosc\npitch\n";

#[track_caller]
fn finds(problems: &[String], expected: &str) {
    assert!(problems.len() == 1 && problems[0].contains(expected), "{problems:?} should be only {expected:?}");
}

#[test]
fn a_good_synth_passes() {
    assert_eq!(check::<FINE>(IDS), [""; 0]);
}

#[test]
fn every_bug_is_found() {
    finds(&check::<SILENT_SOURCE>(IDS), "osc: is declared as a source, but publishes nothing");
    finds(&check::<DEAD_DEST>(IDS), "level: is declared as a destination, but moving it changes nothing");
    finds(&check::<NEW_PARAMETER>(IDS), "chorus: the synth has this parameter, but it is not a port");
    finds(&check::<TAP_CHANGES_SOUND>(IDS), "listening to the sources changes the output");
    finds(&check::<NOT_REPEATABLE>(IDS), "does not render the same twice");
    finds(&check::<OUT_OF_RANGE>(IDS), "osc: goes from");
    finds(&check::<BREAKS_IN_A_LOOP>(IDS), "makes the output infinite");
    finds(&check::<DIES_IN_A_LOOP>(IDS), "after a feedback loop, the synth stays silent");
    finds(&check::<HOWLS>(IDS), "grows without limit");
    assert!(check::<INFINITE>(IDS)[0].contains("makes the output infinite"));
}

#[test]
fn a_renamed_port_is_found() {
    let problems = check::<FINE>("hidden\nvolume\nosc\npitch\n");
    assert_eq!(problems.len(), 2);
    assert!(problems[0].starts_with("volume: is in the list of ids, but there is no such port"));
    assert!(problems[1].starts_with("level: is a new port"));
}

#[test]
fn a_changed_sound_is_found() {
    let new = Toy::<FINE>::default;
    let play = |toy: &mut Toy<FINE>, _, on| toy.on += if on { 1 } else { -1 };
    let mut baseline = Conformance::new(new, play).length(4800, 64).render_plain();
    let check = |b: &Vec<[f32; 2]>| Conformance::new(new, play).length(4800, 64).baseline(b.clone()).check();
    assert_eq!(check(&baseline), Ok(()));
    baseline[2000][0] += 1e-6;
    finds(&check(&baseline).unwrap_err().0, "the output is not what it was before XMOD");
}

/// Its declarations are wrong in every way there is.
struct Muddled;

ports! { enum Out { Shouting, Reserved, NoReason, Nameless, Glide, Endless, Wordy } }
ports! { enum In { Twice, Again, Nameless, Depth } }

impl Modulate for Muddled {
    type Source = Out;
    type Dest = In;

    fn source(source: Out) -> Share<SourceInfo> {
        let (id, name, glide_ms) = match source {
            Out::Shouting => ("LFO 1", "LFO", 0.0),
            Out::Reserved => ("xmod.lfo", "LFO", 0.0),
            Out::NoReason => return Share::NotShared { id: PortId("secret"), why: " " },
            Out::Nameless => ("nameless_out", "", 0.0),
            Out::Glide => ("glide", "GLIDE", f32::NAN),
            Out::Endless => ("an_id_that_is_so_long_that_a_route_with_two_of_them_leaves_no_room_for_more", "LFO", 0.0),
            Out::Wordy => ("wordy", "A NAME THAT IS LONGER THAN THE FORTY LETTERS THAT OTHERS SEE", 0.0),
        };
        let (rate, scope, fold) = (Rate::Control, Scope::Global, Fold::Newest);
        let id = PortId(id);
        Share::Shared(SourceInfo { id, group: "OUT", name, rate, scope, fold, glide_ms, bipolar: true })
    }

    fn dest(dest: In) -> Share<DestInfo> {
        let (id, name, max_depth) = match dest {
            In::Twice | In::Again => ("twice", "TWICE", 1.0),
            In::Nameless => ("nameless_in", "", 1.0),
            In::Depth => ("depth", "DEPTH", 0.0),
        };
        let (rate, scope, unit) = (Rate::Control, Scope::Global, Unit::Normalized);
        Share::Shared(DestInfo { id: PortId(id), group: "IN", name, rate, scope, unit, max_depth })
    }

    fn inventory(&self) -> Vec<String> {
        Vec::new()
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, _: [&mut [f32]; 2]) {
        block.hold(Out::Glide, None, f32::NAN);
    }
}

#[test]
fn every_wrong_declaration_is_found() {
    let check = Conformance::new(|| Muddled, |_, _, _| ()).length(480, 64);
    let problems = check.exempt("nowhere", "a typo").exempt("depth", "").check().unwrap_err().to_string();
    for expected in [
        r#""LFO 1": an id is made of a-z, 0-9, '.', '_' and '-'"#,
        "xmod.lfo: ids that start with",
        "secret: is not shared, and there is no reason",
        "nameless_out: needs a name and a group",
        "nameless_in: needs a name and a group",
        "glide: glide_ms is NaN",
        "twice: two ports have this id",
        "depth: max_depth is 0",
        "nowhere: an exemption needs a port and a reason",
        "depth: an exemption needs a port and a reason",
        "the synth is silent while keys 48, 55 and 64 are held",
        "glide: publishes values that are not numbers",
        "an_id_that_is_so_long_that_a_route_with_two_of_them_leaves_no_room_for_more: an id has at most 64 letters",
        "wordy: others see its name or group cut to 40 plain letters",
    ] {
        assert!(problems.contains(&format!("- {expected}")), "no {expected:?} in\n{problems}");
    }
}

#[test]
fn an_exemption_with_a_reason_is_accepted() {
    let play = |toy: &mut Toy<DEAD_DEST>, _, on| toy.on += if on { 1 } else { -1 };
    let check = Conformance::new(Toy::<DEAD_DEST>::default, play).length(4800, 64);
    assert_eq!(check.exempt("level", "works only with an input").check(), Ok(()));
}

#[test]
fn a_port_may_work_in_another_patch() {
    let toy = |mute| move || Toy::<ONE_PATCH> { mute, ..Toy::default() };
    let play = |toy: &mut Toy<ONE_PATCH>, _, on| toy.on += if on { 1 } else { -1 };
    let check = |other| Conformance::new(toy(true), play).also(toy(other)).ids(IDS).length(4800, 64).check();
    assert_eq!(check(false), Ok(()));
    finds(&check(true).unwrap_err().0, "level: is declared as a destination, but moving it changes nothing");

    let bad = Conformance::new(Toy::<HOWLS>::default, |toy, _, on| toy.on += if on { 1 } else { -1 });
    let problems = bad.also(Toy::default).length(4800, 64).check().unwrap_err().0;
    assert!(problems.len() == 2 && problems[1].starts_with("in patch 2, a feedback loop"), "{problems:?}");
}

#[test]
fn the_shares_of_several_tests_find_everything_together() {
    let play = |toy: &mut Toy<DEAD_DEST>, _, on| toy.on += if on { 1 } else { -1 };
    let new = Toy::<DEAD_DEST>::default;
    let check = |which| Conformance::new(new, play).length(4800, 64).share(which, 2).check();
    // The level is the first destination.
    assert!(check(0).unwrap_err().to_string().contains("level: is declared as a destination"));
    assert_eq!(check(1), Ok(()));
}

/// More ports than fit on a card.
struct Crowd;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Many(usize);

impl Ports for Many {
    #[allow(clippy::large_stack_arrays)]
    const ALL: &'static [Self] = &{
        let mut all = [Self(0); 4000];
        let mut i = 0;
        while i < all.len() {
            all[i] = Self(i);
            i += 1;
        }
        all
    };

    fn index(self) -> usize {
        self.0
    }
}

ports! { enum Nothing {} }

impl Modulate for Crowd {
    type Source = Many;
    type Dest = Nothing;

    fn source(source: Many) -> Share<SourceInfo> {
        static IDS: std::sync::LazyLock<Vec<String>> =
            std::sync::LazyLock::new(|| (0..4000).map(|i| format!("a_source_with_a_long_id_{i}")).collect());
        Share::Shared(SourceInfo {
            id: PortId(&IDS[source.0]),
            group: "OUT",
            name: "OUT",
            rate: Rate::Control,
            scope: Scope::Global,
            fold: Fold::Newest,
            glide_ms: 0.0,
            bipolar: true,
        })
    }

    fn dest(dest: Nothing) -> Share<DestInfo> {
        match dest {}
    }

    fn inventory(&self) -> Vec<String> {
        Vec::new()
    }

    fn render(&mut self, _: &mut ModBlock<'_, Self>, _: [&mut [f32]; 2]) {}
}

#[test]
fn too_many_ports_are_found() {
    let check = Conformance::new(|| Crowd, |_, _, _| ()).length(64, 64).share(1, 2);
    let problems = check.check().unwrap_err().0;
    assert!(problems.iter().any(|p| p.starts_with("the ports and 256 routes take ")), "{:?}", &problems[..3]);
}

/// Sends what is played on it to others. `BAD`: with a velocity that there is not.
struct Echo<const BAD: bool>(Vec<Note>, bool);

ports! { enum Played { Notes } }
ports! { enum Wrong { Notes } }

impl<const BAD: bool> Modulate for Echo<BAD> {
    type Source = Played;
    type Dest = Wrong;

    fn source(_: Played) -> Share<SourceInfo> {
        let (id, group, name, rate) = (PortId("seq"), "SEQ", "NOTES", Rate::Notes);
        let (scope, fold) = (Scope::Global, Fold::Sum);
        Share::Shared(SourceInfo { id, group, name, rate, scope, fold, glide_ms: 0.0, bipolar: false })
    }

    fn dest(_: Wrong) -> Share<DestInfo> {
        if !BAD {
            return Share::NotShared { id: PortId("in"), why: "it is the one that the SDK adds" };
        }
        let (id, group, name, rate) = (PortId("in"), "SEQ", "IN", Rate::Notes);
        Share::Shared(DestInfo { id, group, name, rate, scope: Scope::Global, unit: Unit::Normalized, max_depth: 1.0 })
    }

    fn inventory(&self) -> Vec<String> {
        Vec::new()
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, [left, right]: [&mut [f32]; 2]) {
        if block.frames() > 0 {
            self.0.drain(..).for_each(|note| block.note(Played::Notes, note));
        }
        left.fill(f32::from(u8::from(self.1)));
        right.fill(f32::from(u8::from(self.1)));
    }
}

#[test]
fn sources_of_notes_are_checked() {
    fn check<const BAD: bool>() -> Result<(), String> {
        let play = |synth: &mut Echo<BAD>, key: u8, on: bool| {
            let velocity = if BAD { 64.0 } else { 0.5 };
            synth.1 = on;
            synth.0.push(if on {
                Note::On { frame: 0, key, channel: 0, velocity }
            } else {
                Note::Off { frame: 0, key, channel: 0 }
            });
        };
        let check = Conformance::new(|| Echo::<BAD>(Vec::new(), false), play).length(4800, 64).check();
        check.map_err(|p| p.to_string())
    }
    assert_eq!(check::<false>(), Ok(()));
    let problems = check::<true>().unwrap_err();
    assert!(problems.contains("seq: sends notes that do not exist"), "{problems}");
    assert!(problems.contains("in: notes only go to the input"), "{problems}");
}
