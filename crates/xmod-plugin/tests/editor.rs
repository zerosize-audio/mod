//! The editor's gestures, driven by the events a window would send.

#[path = "../examples/support/demo.rs"]
mod demo;
#[path = "support/desk.rs"]
mod desk;
#[path = "../examples/support/headless.rs"]
mod headless;

use desk::Desk;
use egui::{Event, Key, Modifiers, Pos2, Shape, epaint::ColorMode, pos2, vec2};
use xmod::ui::{SKIN, TABS};
use zerosize_xmod_modules::{Controller, Kind, NotesFrom, Patch, RouteFrom, RouteTo};

const HOME: usize = 0;
const MODULE: usize = 1;
const MATRIX: usize = 2;
const MIDI: usize = 3;

/// The middle of a knob on MODULE.
fn knob(k: usize) -> Pos2 {
    pos2(40.0 + 150.0 * (k as f32 + 0.5), 656.0)
}

fn from(text: &str) -> RouteFrom {
    text.parse().expect("a source")
}

fn to(text: &str) -> RouteTo {
    text.parse().expect("a destination")
}

#[test]
fn modules_are_added_named_copied_and_removed() {
    let mut desk = Desk::new(&Patch::default(), HOME, 0);
    desk.click(pos2(490.0, 278.0));
    desk.click(desk.find("STEPS"));
    assert_eq!(desk.view.place(), (MODULE, 5), "the new one is open");
    assert_eq!(desk.patch().slots[5].as_ref().expect("a module").kind, Kind::Steps);
    // A click on the title, and a new name.
    desk.click(pos2(70.0, 150.0));
    desk.modifiers = Modifiers::COMMAND;
    desk.key(Key::A);
    desk.modifiers = Modifiers::NONE;
    desk.frame(vec![Event::Text("Bells".to_owned())]);
    desk.key(Key::Enter);
    desk.wait();
    assert_eq!(desk.patch().slots[5].as_ref().expect("a module").name, "Bells");

    desk.click(desk.find("COPY"));
    desk.click(pos2(40.0 + 75.4 * 9.5, 92.0));
    assert_eq!(desk.view.place(), (MODULE, 9));
    desk.click(desk.find("+ MODULE"));
    desk.click(desk.find("LFO"));
    desk.wait();
    desk.click(desk.find("PASTE"));
    assert_eq!(desk.patch().slots[9], desk.patch().slots[5]);
    desk.wait();
    desk.click(desk.find("REMOVE"));
    assert_eq!(desk.patch().slots[9], None);
    desk.undo();
    assert!(desk.patch().slots[9].is_some(), "and back");
}

#[test]
fn removing_a_module_takes_its_routes_along() {
    let mut desk = Desk::new(&demo::patch(), MODULE, 2);
    assert!(desk.patch().slots[5].as_ref().is_some_and(|m| m.notes == NotesFrom::Slot(2)));
    desk.click(desk.find("REMOVE"));
    let patch = desk.patch();
    let is_third = |r: &zerosize_xmod_modules::Route| {
        matches!(r.from, RouteFrom::Slot(2, _)) || matches!(r.to, RouteTo::Slot(2, _))
    };
    assert!(!patch.routes.is_empty() && !patch.routes.iter().any(is_third));
    assert!(patch.slots[5].as_ref().is_some_and(|m| m.notes == NotesFrom::Off));
    desk.undo();
    assert_eq!(desk.patch(), demo::patch());
}

#[test]
fn a_knob_turns_and_undo_turns_it_back() {
    let mut desk = Desk::new(&demo::patch(), MODULE, 0);
    let value = |desk: &Desk| desk.patch().slots[0].as_ref().expect("a module").values[5];
    let before = value(&desk);
    desk.drag(knob(5), knob(5) - vec2(0.0, 60.0));
    let after = value(&desk);
    assert!(after > before + 0.1, "{before} {after}");
    desk.undo();
    assert_eq!(value(&desk), before);
    desk.modifiers = Modifiers::COMMAND | Modifiers::SHIFT;
    desk.key(Key::Z);
    desk.modifiers = Modifiers::NONE;
    assert_eq!(value(&desk), after);
}

#[test]
fn a_ring_is_carried_onto_a_control_even_of_another_module() {
    let mut desk = Desk::new(&demo::patch(), MODULE, 0);
    let count = desk.patch().routes.len();
    let ring = pos2(947.0, 304.0);
    desk.drag(ring, knob(3));
    let patch = desk.patch();
    assert_eq!(patch.routes.len(), count + 1);
    let route = patch.routes.last().expect("a route");
    assert_eq!((route.from, &route.to, route.depth), (from("slot1.a"), &to("slot1.k4"), 0.25));
    // Dropped next to everything, nothing happens.
    desk.drag(ring, pos2(1100.0, 860.0));
    assert_eq!(desk.patch().routes.len(), count + 1);
    // Over the strip the other module opens, and its knobs take it.
    desk.frame(vec![Event::PointerMoved(ring)]);
    desk.button(ring, true);
    for at in [pos2(600.0, 200.0), pos2(40.0 + 75.4 * 4.5, 92.0), knob(6), knob(6)] {
        desk.frame(vec![Event::PointerMoved(at)]);
    }
    desk.button(knob(6), false);
    desk.wait();
    assert_eq!(desk.view.place(), (MODULE, 4));
    assert_eq!(desk.patch().routes.last().expect("a route").to, to("slot5.k7"));
}

#[test]
fn inputs_choose_what_they_hear() {
    let mut desk = Desk::new(&demo::patch(), MODULE, 2);
    desk.click(pos2(1140.0, 174.0));
    desk.click(desk.find("7 GLITCH A"));
    let clocks = |desk: &Desk| {
        let routes = desk.patch().routes;
        routes.iter().filter(|r| r.to == to("slot3.clock")).map(|r| r.from).collect::<Vec<_>>()
    };
    assert_eq!(clocks(&desk), [from("slot7.a")]);
    desk.wait();
    desk.click(pos2(1140.0, 174.0));
    desk.click(desk.find("SONG"));
    assert_eq!(clocks(&desk), []);
    desk.wait();
    desk.click(pos2(1140.0, 238.0));
    desk.click(desk.find("KEYS"));
    assert_eq!(desk.patch().slots[2].as_ref().expect("a module").notes, NotesFrom::Keys);
}

#[test]
fn steps_are_written_erased_and_tied() {
    let mut desk = Desk::new(&demo::patch(), MODULE, 2);
    let at = |column: usize, row: f32| pos2(124.0 + 48.5 * (column as f32 + 0.5), 196.0 + 16.0 * (row + 0.5));
    let step = |desk: &Desk, id: &str, n: usize| {
        let patch = desk.patch();
        let module = patch.slots[2].as_ref().expect("a module");
        let index = module.kind.table().find(&format!("{id}{n}")).expect("a step");
        module.kind.span(index, &module.values).expect("a span").at(module.values[index])
    };
    // The lowest row is the root, and the first step is there.
    assert_eq!((step(&desk, "s", 1), step(&desk, "n", 1)), (1.0, 0.0));
    desk.click(at(0, 13.0));
    assert_eq!(step(&desk, "s", 1), 0.0);
    desk.wait();
    desk.click(at(0, 3.0));
    assert_eq!((step(&desk, "s", 1), step(&desk, "n", 1)), (1.0, 10.0));
    // A line over several steps.
    desk.drag(at(3, 9.0), at(7, 9.0));
    assert!((4..=8).all(|n| step(&desk, "n", n) == 4.0 && step(&desk, "s", n) == 1.0));
    desk.undo();
    assert_eq!(step(&desk, "n", 8), 10.0, "one gesture, one step back");
    desk.modifiers = Modifiers::SHIFT;
    desk.click(at(1, 3.0));
    desk.modifiers = Modifiers::NONE;
    assert_eq!(step(&desk, "s", 2), 2.0);
    // Velocity at a quarter of its row.
    desk.wait();
    desk.click(pos2(at(2, 0.0).x, 196.0 + 224.0 + 39.0));
    assert!((step(&desk, "v", 3) - 0.25).abs() < 0.05, "{}", step(&desk, "v", 3));
}

#[test]
fn the_matrix_adds_changes_and_deletes_routes() {
    let mut desk = Desk::new(&demo::patch(), MATRIX, 0);
    let before = desk.patch().routes;
    // From the first to the second, where there is nothing.
    let cell = pos2(230.0 + 112.0 * 1.5, 143.0);
    desk.click(cell);
    desk.click(desk.find("+ ROUTE"));
    let routes = desk.patch().routes;
    assert_eq!(routes.len(), before.len() + 1);
    assert_eq!(routes.last().map(|r| (r.from, r.to.clone())), Some((from("slot1.a"), to("slot2.k1"))));
    desk.click(desk.find("INV"));
    desk.click(desk.find("MUTE"));
    let route = desk.patch().routes.pop().expect("a route");
    assert!(route.curve.inverted && route.muted);
    assert!(desk.texts().iter().any(|(text, _)| text == "MUTED"));
    desk.click(desk.find("RATE"));
    desk.click(desk.find("SLEW"));
    assert_eq!(desk.patch().routes.pop().expect("a route").to, to("slot2.k5"));
    desk.wait();
    desk.click(desk.find("DEL"));
    assert_eq!(desk.patch().routes, before);
}

/// The slots of the second patch.
const CURVE: usize = 0;
const FOLLOW: usize = 1;
const EUCLID: usize = 3;
const ARP: usize = 4;
const MELODY: usize = 5;
const KEYS: usize = 6;
const MATH: usize = 7;
const CHAOS: usize = 8;
const TURING: usize = 9;
const CELLS: usize = 10;
const CHORDS: usize = 11;
const DIVIDE: usize = 13;
const FORMULA: usize = 14;

fn more(slot: usize) -> Desk {
    Desk::new(&demo::more(), MODULE, slot)
}

/// What is set apart does not run into what stands beside it.
#[test]
fn every_module_has_a_display_that_fits() {
    for (patch, slots) in [(demo::more(), 0..16), (demo::patch(), 0..8)] {
        for slot in slots {
            let Some(module) = patch.slots[slot].clone() else { continue };
            let mut named = patch.clone();
            named.slots[slot].as_mut().expect("a module").name = "Wide Mammoth".to_owned();
            let mut desk = Desk::new(&named, MODULE, slot);
            desk.wait();
            let texts = desk.texts();
            let count = texts.iter().filter(|(_, at)| at.max.y > 190.0 && at.max.y < 560.0 && at.max.x < 930.0).count();
            assert!(count >= 2 || module.kind == Kind::Env, "{}: {count}", module.kind.name());
            for (text, at) in texts.iter().filter(|(text, _)| !text.trim().is_empty()) {
                assert!(at.min.x >= 0.0 && at.max.x <= 1244.0, "{}: {text:?} at {at:?}", module.kind.name());
                let heads = at.min.x < 930.0 && at.min.y > 125.0 && at.max.y < 560.0;
                assert!(!heads || at.max.x < 936.0, "{}: {text:?} at {at:?}", module.kind.name());
            }
        }
    }
}

#[test]
fn a_curve_gets_points_and_is_turned_round() {
    let mut desk = more(CURVE);
    let count = |desk: &Desk| (1..=32).filter(|i| desk.value(CURVE, &format!("s{i}")) > 0.5).count();
    assert_eq!(count(&desk), 5);
    let at = pos2(40.0 + 860.0 * 0.5625, 250.0);
    for _ in 0..2 {
        desk.button(at, true);
        desk.button(at, false);
    }
    desk.wait();
    assert_eq!(count(&desk), 6);
    let y = desk.value(CURVE, "y1");
    desk.press("FLIP");
    assert!((desk.value(CURVE, "y1") - (1.0 - y)).abs() < 0.01);
    desk.undo();
    assert_eq!((count(&desk), desk.value(CURVE, "y1")), (6, y));
}

#[test]
fn follow_learns_how_loud_it_is() {
    let mut desk = more(FOLLOW);
    desk.press("LEARN LEVEL");
    for _ in 0..8 {
        desk.wait();
    }
    // 9 dB below the loudest.
    let level = desk.value(FOLLOW, "k6");
    assert!((-20.0..-12.0).contains(&level), "{level}");
    desk.press("SIDECHAIN");
    desk.click(desk.find("XMOD"));
    assert_eq!(desk.value(FOLLOW, "from"), 1.0);
}

#[test]
fn rings_have_lengths_of_their_own() {
    let mut desk = more(EUCLID);
    desk.click(pos2(412.0 + 290.0, 224.0 + 14.0));
    desk.click(desk.find("13"));
    assert_eq!(desk.value(EUCLID, "l1"), 13.0);
}

#[test]
fn an_arpeggio_saves_a_chord() {
    let mut patch = demo::more();
    patch.slots[ARP].as_mut().expect("ARP").notes = NotesFrom::Keys;
    let mut desk = Desk::new(&patch, MODULE, ARP);
    let saved = |desk: &Desk| (1..=8).filter(|i| desk.value(ARP, &format!("s{i}")) > 0.5).count();
    assert_eq!(saved(&desk), 0);
    // The lowest white key of the picture, and the one beside it.
    for x in [132.0, 156.0] {
        desk.click(pos2(x, 505.0));
        desk.wait();
    }
    assert_eq!(saved(&desk), 2);
    assert_eq!([desk.value(ARP, "n1"), desk.value(ARP, "n2")], [36.0, 38.0]);
    desk.rig.keys(&[60, 64, 67], true);
    desk.wait();
    desk.press("HOLD CHORD");
    assert_eq!(saved(&desk), 3);
    desk.press("RANDOM");
    assert_eq!(desk.value(ARP, "order"), 4.0);
}

#[test]
fn a_melody_can_be_kept_and_prefers_notes() {
    let mut desk = more(MELODY);
    desk.press("KEEP");
    assert!(desk.value(MELODY, "keep") > 0.0);
    desk.click(pos2(148.0, 520.0));
    let low = desk.value(MELODY, "p1");
    desk.click(pos2(148.0, 460.0));
    assert!(low < 0.1 && desk.value(MELODY, "p1") > 0.8, "{low}");
}

#[test]
fn keys_learn_their_range() {
    let mut desk = more(KEYS);
    desk.press("LEARN RANGE");
    for key in [72, 48] {
        desk.rig.keys(&[key], true);
        desk.wait();
        desk.rig.keys(&[key], false);
        desk.wait();
    }
    assert_eq!([desk.value(KEYS, "k1"), desk.value(KEYS, "k2")], [48.0, 72.0]);
}

#[test]
fn math_swaps_what_goes_in() {
    let mut desk = more(MATH);
    let into = |desk: &Desk, id: &str| {
        let routes = desk.patch().routes;
        routes.iter().find(|r| r.to == to(id)).map(|r| r.from)
    };
    let before = [into(&desk, "slot8.sample"), into(&desk, "slot8.sample2")];
    desk.press("SWAP 1 2");
    assert_eq!([into(&desk, "slot8.sample2"), into(&desk, "slot8.sample")], before);
    assert_eq!([desk.value(MATH, "k1"), desk.value(MATH, "k2")], [0.6, 1.0]);
}

#[test]
fn a_body_is_dragged_to_another_start() {
    let mut desk = more(CHAOS);
    let texts = desk.texts();
    let letter = texts.iter().find(|(t, at)| t == "B" && at.max.x < 388.0 && at.min.y > 196.0).expect("a body").1;
    let body = letter.left_center() + vec2(-15.0, 11.0);
    desk.drag(body, body + vec2(30.0, 0.0));
    assert!(desk.value(CHAOS, "x2") > 0.05, "{}", desk.value(CHAOS, "x2"));
    assert_eq!(desk.value(CHAOS, "x1"), 0.0);
}

#[test]
fn a_tape_is_held_and_its_bits_are_turned() {
    let mut desk = more(TURING);
    let bit = |desk: &Desk| {
        let texts = desk.texts();
        texts.into_iter().find(|(_, at)| at.center().distance(pos2(64.0, 246.0)) < 8.0).expect("a bit").0
    };
    let before = bit(&desk);
    desk.click(pos2(64.0, 246.0));
    desk.wait();
    assert_ne!(bit(&desk), before);
    desk.press("HOLD");
    assert!(desk.value(TURING, "keep") > 0.0);
    desk.press("HOLD");
    assert_eq!(desk.value(TURING, "keep"), 0.0);
}

#[test]
fn cells_have_a_rule_and_a_first_row() {
    let mut desk = more(CELLS);
    // What becomes of three that live.
    desk.click(pos2(624.0 + 24.5, 270.0 + 26.5));
    assert_eq!(desk.value(CELLS, "k1"), 158.0);
    desk.press("CLEAR ROW");
    // A line over the first cells.
    desk.drag(pos2(110.0, 206.0), pos2(190.0, 206.0));
    let row: Vec<f32> = (1..=6).map(|i| desk.value(CELLS, &format!("c{i}"))).collect();
    assert_eq!(row[..4], [2.0; 4]);
    assert_eq!(row[5], 1.0);
}

#[test]
fn chords_are_added_pulled_recorded_and_removed() {
    let mut desk = more(CHORDS);
    let lengths = |desk: &Desk| (1..=6).map(|i| desk.value(CHORDS, &format!("l{i}"))).collect::<Vec<_>>();
    assert_eq!(lengths(&desk), [2.0, 2.0, 2.0, 2.0, 0.0, 0.0]);
    desk.press("ADD");
    assert_eq!(lengths(&desk)[4], 2.0);
    // The new one is open, and becomes the fourth of the scale.
    desk.click(pos2(124.0 + 86.4 * 3.5, 486.0));
    assert_eq!(desk.value(CHORDS, "d5"), 3.0);
    let edge = pos2(124.0 + 776.0 / 5.0 - 4.0, 224.0);
    desk.drag(edge, edge + vec2(40.0, 0.0));
    assert_eq!(lengths(&desk)[0], 3.0);
    desk.click(pos2(134.0, 240.0));
    desk.wait();
    desk.click(pos2(124.0 + 86.4 * 8.0 + 39.0, 486.0));
    assert_eq!(lengths(&desk), [2.0, 2.0, 2.0, 2.0, 0.0, 0.0]);
    desk.wait();
    desk.press("RECORD");
    for keys in [[53, 57, 60], [55, 59, 62]] {
        desk.rig.keys(&keys, true);
        desk.wait();
        desk.rig.keys(&keys, false);
        desk.wait();
    }
    // F and G in D dorian.
    assert_eq!([desk.value(CHORDS, "d1"), desk.value(CHORDS, "d2")], [2.0, 3.0]);
}

#[test]
fn gates_have_widths() {
    let mut desk = more(DIVIDE);
    desk.click(pos2(160.0, 282.0));
    desk.click(desk.find("25"));
    assert_eq!(desk.value(DIVIDE, "w1"), 0.25);
    desk.wait();
    desk.click(pos2(250.0, 353.0));
    desk.click(desk.find("AND 1"));
    assert_eq!(desk.value(DIVIDE, "j2"), 1.0);
}

#[test]
fn formulas_are_typed_and_mistakes_are_shown() {
    let mut desk = more(FORMULA);
    let formula = |desk: &Desk, i: usize| desk.patch().slots[FORMULA].as_ref().expect("FORMULA").formulas[i].clone();
    desk.click(pos2(300.0, 367.0));
    desk.modifiers = Modifiers::COMMAND;
    desk.key(Key::A);
    desk.modifiers = Modifiers::NONE;
    desk.frame(vec![Event::Text("saw(beat".to_owned())]);
    desk.wait();
    assert_eq!(formula(&desk, 2).text, "saw(beat");
    assert_eq!(formula(&desk, 2).runs.as_deref(), Some("a > 0.5"));
    assert!(desk.texts().iter().any(|(text, _)| text.ends_with("C GOES ON AS IT WAS")));
    desk.frame(vec![Event::Text(")".to_owned())]);
    desk.wait();
    assert_eq!((formula(&desk, 2).text.as_str(), formula(&desk, 2).mistake()), ("saw(beat)", None));
    // A word goes to the line that was written last.
    desk.press("vel");
    assert_eq!(formula(&desk, 2).text, "saw(beat) vel");
    desk.key(Key::Escape);
    desk.press("EXAMPLES");
    desk.press("min(a, b)");
    assert_eq!(formula(&desk, 2).text, "min(a, b)");
    desk.press("RENAME KNOBS");
    desk.click(pos2(knob(2).x, 720.0));
    desk.frame(vec![Event::Text("Wobble".to_owned())]);
    desk.key(Key::Enter);
    desk.wait();
    let name = desk.patch().slots[FORMULA].as_ref().expect("FORMULA").knob_names[2].to_uppercase();
    assert!(name.contains("WOBBLE"), "{name}");
}

/// Whatever plays can be written down, and whatever moves can be drawn.
#[test]
fn modules_become_steps_and_curves() {
    let patch = demo::more();
    for slot in 0..16 {
        let mut free = patch.clone();
        free.slots[CURVE] = None;
        let Some(module) = free.slots[slot].clone() else { continue };
        let mut desk = Desk::new(&free, MODULE, slot);
        for (button, kind) in [("TO STEPS", Kind::Steps), ("TO CURVE", Kind::Curve)] {
            if desk.says(button) {
                desk.press(button);
                let made = desk.patch().slots[CURVE].clone().unwrap_or_else(|| panic!("{}", module.kind.name()));
                assert_eq!(made.kind, kind);
                assert_eq!(desk.view.place(), (MODULE, CURVE));
                let any = (1..=16).filter(|i| desk.value(CURVE, &format!("s{i}")) > 0.5).count();
                assert!(any >= 2, "{}: {any}", module.kind.name());
            }
        }
    }
}

#[test]
fn the_midi_page_sends_learns_and_sets_the_scale() {
    let mut patch = demo::more();
    patch.outs.clear();
    let mut desk = Desk::new(&patch, MIDI, 0);
    desk.press("+ OUTPUT");
    desk.press("10 LOOP");
    desk.press("HOST MIDI");
    let out = desk.patch().outs[0].clone();
    assert_eq!((out.slot, out.channel, out.velocity), (9, 0, 1.0));
    // Channel, octave, mute.
    desk.click(pos2(520.0, 182.0));
    desk.press("7");
    desk.click(pos2(620.0, 182.0));
    desk.press("-1");
    desk.click(pos2(1080.0, 182.0));
    desk.wait();
    let out = desk.patch().outs[0].clone();
    assert_eq!((out.channel, out.octave, out.muted), (6, -1, true));
    desk.press("DEL");
    assert_eq!(desk.patch().outs.len(), 0);

    desk.click(pos2(40.0 + 151.5 * 5.5, 545.0));
    desk.wait();
    assert!(desk.says("MOVE IT NOW"));
    desk.rig.player.control(0, Controller::Cc(21), 0.4);
    desk.wait();
    assert_eq!(desk.patch().midi[5], Some(Controller::Cc(21)));
    desk.wait();
    assert!(desk.says("CC 21"));

    desk.click(pos2(40.0 + 62.0 * 7.0 + 27.0, 676.0));
    desk.wait();
    assert!(desk.says("G DORIAN · EVERY NOTE THAT A MODULE MAKES STAYS IN IT"));
    desk.press("FOLLOW CHORD");
    let patch = desk.patch();
    assert!(patch.all[zerosize_xmod_modules::ALL.find("follow").expect("there is one")] > 0.9);
}

/// Every arc, line and point in the accent colour near a knob lies on the circle of its ring.
#[test]
fn what_moves_a_knob_is_drawn_on_its_ring() {
    let accent = SKIN.accent;
    for slot in [0, 2, 4, 6] {
        let desk = Desk::new(&demo::patch(), MODULE, slot);
        let paths: Vec<&egui::epaint::PathShape> = desk
            .shapes
            .iter()
            .flat_map(flat)
            .filter_map(|s| match s {
                Shape::Path(path) if path.stroke.color == ColorMode::Solid(accent) && path.points.len() > 2 => {
                    Some(path)
                }
                _ => None,
            })
            .filter(|path| path.points[0].y > 590.0 && path.points[0].y < 720.0)
            .collect();
        let circles: Vec<_> = desk
            .shapes
            .iter()
            .flat_map(flat)
            .filter_map(|s| match s {
                Shape::Circle(circle) if circle.radius > 30.0 => Some(circle),
                _ => None,
            })
            .collect();
        assert!(!paths.is_empty() && circles.len() >= 8, "{} arcs, {} rings", paths.len(), circles.len());
        for path in paths {
            let of = |c: &&egui::epaint::CircleShape| (c.center.distance(path.points[0]) - c.radius).abs();
            let ring = circles.iter().copied().min_by(|a, b| of(a).total_cmp(&of(b))).expect("a ring");
            for point in &path.points {
                let off = (point.distance(ring.center) - ring.radius).abs();
                assert!(off < 0.05, "{off} beside the ring at {point:?}");
            }
        }
    }
}

fn flat(shape: &Shape) -> Vec<&Shape> {
    match shape {
        Shape::Vec(shapes) => shapes.iter().flat_map(flat).collect(),
        shape => vec![shape],
    }
}

/// Clicks, drags and keys everywhere: nothing panics, and the patch stays one that can be saved.
#[test]
fn nothing_breaks_under_a_cat() {
    play_about(&demo::patch());
}

#[test]
fn nothing_breaks_under_another_cat() {
    play_about(&demo::more());
}

fn play_about(patch: &Patch) {
    let mut desk = Desk::new(patch, HOME, 0);
    let mut seed = 0x1234_5678_9abc_def1_u64;
    let mut die = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for i in 0..1500 {
        let mut at = || pos2(die(1280) as f32, die(960) as f32);
        let (a, b) = (at(), at());
        match die(8) {
            0 => {
                desk.frame(vec![Event::PointerMoved(a)]);
                desk.button(a, true);
                desk.frame(vec![Event::PointerMoved(b)]);
                desk.button(b, false);
            }
            1 => desk.key([Key::Escape, Key::Enter, Key::Z, Key::ArrowDown, Key::Delete][die(5) as usize]),
            2 => desk.frame(vec![Event::Text("7".to_owned())]),
            3 => {
                desk.modifiers = [Modifiers::NONE, Modifiers::SHIFT, Modifiers::COMMAND][die(3) as usize];
            }
            _ => desk.click(a),
        }
        if i % 40 == 0 {
            desk.view.open(die(TABS.len() as u64) as usize, die(16) as usize);
            let patch = desk.patch();
            let text = serde_json::to_string(&patch).expect("JSON");
            assert_eq!(serde_json::from_str::<Patch>(&text).expect("a patch"), patch);
        }
    }
}
