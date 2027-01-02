//! The editor without a window: it gets the events that one would send, and what it draws can be read.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, vec2};
use xmod::ui::{DESIGN, SKIN, View};
use zerosize_xmod::Studio;
use zerosize_xmod_modules::Patch;

use crate::headless::Rig;

/// A window that is not there, and the hand in front of it.
pub struct Desk {
    pub rig: Rig,
    pub view: View,
    ctx: egui::Context,
    time: f64,
    pub modifiers: Modifiers,
    pub shapes: Vec<Shape>,
}

#[allow(dead_code, reason = "each user takes a part of this module")]
impl Desk {
    pub fn new(patch: &Patch, tab: usize, slot: usize) -> Self {
        Self::among(Studio::loopback, patch, tab, slot)
    }

    /// With the other plugins of a studio.
    pub fn among(studio: fn() -> Studio, patch: &Patch, tab: usize, slot: usize) -> Self {
        let rig = Rig::new(studio);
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

    pub fn patch(&self) -> Patch {
        self.rig.params().patch()
    }

    pub fn frame(&mut self, events: Vec<Event>) {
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

    pub fn button(&mut self, at: Pos2, pressed: bool) {
        self.frame(vec![Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: self.modifiers,
        }]);
    }

    /// What a setting of a module is on the page.
    pub fn value(&self, slot: usize, id: &str) -> f32 {
        let patch = self.patch();
        let module = patch.slots[slot].as_ref().expect("a module");
        let index = module.kind.table().find(id).unwrap_or_else(|| panic!("no {id}"));
        module.kind.span(index, &module.values).expect("a span").at(module.values[index])
    }

    /// Clicks on a button or a field, and waits for what follows.
    pub fn press(&mut self, text: &str) {
        self.click(self.find(text));
        self.wait();
    }

    pub fn says(&self, text: &str) -> bool {
        self.texts().iter().any(|(t, _)| t == text)
    }

    pub fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.button(at, true);
        self.button(at, false);
        self.frame(vec![]);
    }

    /// Clicks far enough apart not to be a double-click.
    pub fn wait(&mut self) {
        self.time += 1.0;
        self.frame(vec![]);
    }

    pub fn drag(&mut self, from: Pos2, to: Pos2) {
        self.wait();
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, true);
        for t in [0.25, 0.5, 0.75, 1.0] {
            self.frame(vec![Event::PointerMoved(from.lerp(to, t))]);
        }
        self.button(to, false);
        self.wait();
    }

    pub fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: self.modifiers }]);
        }
    }

    pub fn undo(&mut self) {
        self.wait();
        self.modifiers = Modifiers::COMMAND;
        self.key(Key::Z);
        self.modifiers = Modifiers::NONE;
        self.wait();
    }

    /// All texts of the last frame, and where they are.
    pub fn texts(&self) -> Vec<(String, Rect)> {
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
    pub fn find(&self, text: &str) -> Pos2 {
        let texts = self.texts();
        let place = texts.iter().rev().find(|(t, _)| t == text).map(|(_, at)| at.center());
        place.unwrap_or_else(|| panic!("no {text:?} in {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()))
    }
}
