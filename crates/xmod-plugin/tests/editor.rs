//! The editor's gestures, driven by the events a window would send.

#[path = "../examples/support/demo.rs"]
mod demo;
#[path = "../examples/support/headless.rs"]
mod headless;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, epaint::ColorMode, pos2, vec2};
use headless::Rig;
use xmod::ui::{DESIGN, SKIN, TABS, View};
use zerosize_xmod::Studio;
use zerosize_xmod_modules::{Kind, NotesFrom, Patch, RouteFrom, RouteTo};

const HOME: usize = 0;
const MODULE: usize = 1;
const MATRIX: usize = 2;

struct Desk {
    rig: Rig,
    view: View,
    ctx: egui::Context,
    time: f64,
    modifiers: Modifiers,
    shapes: Vec<Shape>,
}

impl Desk {
    fn new(patch: &Patch, tab: usize, slot: usize) -> Self {
        let rig = Rig::new(Studio::loopback);
        rig.params().edit(&rig.gui.param_setter(), |now| now.clone_from(patch));
        let ctx = egui::Context::default();
        zerosize_ui::install(&ctx, SKIN);
        let mut view = View::new(rig.params().clone());
        view.open(tab, slot);
        let mut desk = Self { view, rig, ctx, time: 1.0, modifiers: Modifiers::NONE, shapes: Vec::new() };
        // egui needs a frame to learn where things are.
        desk.frame(vec![]);
        desk.frame(vec![]);
        desk
    }

    fn patch(&self) -> Patch {
        self.rig.params().patch()
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.016;
        self.rig.run(2);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(DESIGN.0 as f32, DESIGN.1 as f32))),
            time: Some(self.time),
            events: std::iter::once(Event::ModifiersChanged(self.modifiers)).chain(events).collect(),
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.view.draw(ui, &self.rig.gui));
        });
        out.textures_delta.clear();
        self.shapes = out.shapes.into_iter().map(|s| s.shape).collect();
    }

    fn button(&mut self, at: Pos2, pressed: bool) {
        self.frame(vec![Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: self.modifiers,
        }]);
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.button(at, true);
        self.button(at, false);
        self.frame(vec![]);
    }

    /// Clicks far enough apart not to be a double-click.
    fn wait(&mut self) {
        self.time += 1.0;
        self.frame(vec![]);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.wait();
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, true);
        for t in [0.25, 0.5, 0.75, 1.0] {
            self.frame(vec![Event::PointerMoved(from.lerp(to, t))]);
        }
        self.button(to, false);
        self.wait();
    }

    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: self.modifiers }]);
        }
    }

    fn undo(&mut self) {
        self.wait();
        self.modifiers = Modifiers::COMMAND;
        self.key(Key::Z);
        self.modifiers = Modifiers::NONE;
        self.wait();
    }

    /// All texts of the last frame, and where they are.
    fn texts(&self) -> Vec<(String, Rect)> {
        fn walk(shape: &Shape, found: &mut Vec<(String, Rect)>) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, found)),
                Shape::Text(text) => found.push((text.galley.text().to_owned(), text.visual_bounding_rect())),
                _ => {}
            }
        }
        let mut found = Vec::new();
        self.shapes.iter().for_each(|s| walk(s, &mut found));
        found
    }

    /// Where the last text is that says this.
    fn find(&self, text: &str) -> Pos2 {
        let texts = self.texts();
        let place = texts.iter().rev().find(|(t, _)| t == text).map(|(_, at)| at.center());
        place.unwrap_or_else(|| panic!("no {text:?} in {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()))
    }
}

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
    let mut desk = Desk::new(&demo::patch(), HOME, 0);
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
