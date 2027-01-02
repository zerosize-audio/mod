//! EUCLID: four rings with their hits as even as they can be.

use std::f32::consts::{PI, TAU};

use egui::{Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{OUTPUTS, Slot};

use super::{Cx, L, State, Values, draw, has_clock, heard, pick, since};

/// A ring as it sounds now.
struct Ring {
    hits: i64,
    length: i64,
    rotate: i64,
}

impl Ring {
    fn new(module: &Slot, ring: usize) -> Self {
        let values = Values(module);
        let length = values.each("l", ring) as i64;
        let [hits, rotate] = [1, 5].map(|k| values.at(&format!("k{}", k + ring)) as i64);
        Self { hits: hits.min(length), length, rotate }
    }

    fn is_hit(&self, step: i64) -> bool {
        self.hits > 0 && ((step - self.rotate) * self.hits).rem_euclid(self.length) < self.hits
    }

    /// The place that is played in a step of the song, if that is known.
    fn place(&self, direction: usize, step: i64) -> Option<i64> {
        let length = self.length;
        match direction {
            0 => Some(step.rem_euclid(length)),
            1 => Some(length - 1 - step.rem_euclid(length)),
            2 => {
                let i = step.rem_euclid((2 * length - 2).max(1));
                Some(if i < length { i } else { 2 * length - 2 - i })
            }
            _ => None,
        }
    }
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin) = (st.slot, cx.skin);
    let now = heard(cx, module, slot);
    let rings: [Ring; OUTPUTS] = std::array::from_fn(|ring| Ring::new(&now, ring));
    let step = (since(cx, module) / Values(module).beats("step", cx.now.bar.max(0.25)) + 1e-6).floor() as i64;
    let direction = Values(module).at("direction") as usize;
    let known = !has_clock(cx, slot);
    let here = |ring: &Ring| ring.place(direction, step).filter(|_| known);

    let at = draw::rect(L, 196.0, 348.0, 348.0);
    draw::well(ui, at, 1, 1);
    let center = at.center();
    for (i, ring) in rings.iter().enumerate() {
        let radius = 154.0 - 34.0 * i as f32;
        ui.painter().circle_stroke(center, radius, Stroke::new(1.0_f32, skin.line()));
        let place = |step: i64| {
            let angle = TAU * step as f32 / ring.length as f32 - PI / 2.0;
            center + vec2(angle.cos(), angle.sin()) * radius
        };
        let hits: Vec<Pos2> = (0..ring.length).filter(|j| ring.is_hit(*j)).map(place).collect();
        ui.painter().add(Shape::closed_line(hits, Stroke::new(1.0_f32, skin.ink_off())));
        let here = here(ring);
        for j in 0..ring.length {
            let current = here == Some(j);
            let ink = if current { skin.accent } else { skin.ink };
            if ring.is_hit(j) {
                ui.painter().circle_filled(place(j), if current { 8.0 } else { 6.0 }, ink);
            } else if current {
                ui.painter().circle_stroke(place(j), 6.0, Stroke::new(1.4_f32, ink));
            } else {
                ui.painter().circle_filled(place(j), 2.0, skin.ink_3());
            }
        }
    }
    let beat = (cx.now.beat.rem_euclid(cx.now.bar.max(0.25))).floor() + 1.0;
    draw::middle(ui, center, &format!("BEAT {beat:.0}"), Type::SUBLABEL, skin.ink_2());

    let left = 412.0;
    for (text, x) in [("RING", 0.0), ("STEPS", 256.0), ("NOTE", 338.0), ("VELOCITY", 420.0)] {
        draw::left(ui, pos2(left + x, 204.0), text, Type::SUBLABEL, skin.ink_2());
    }
    for (i, ring) in rings.iter().enumerate() {
        let y = 224.0 + 82.0 * i as f32;
        draw::rule(ui, [left, 900.0], y - 6.0, skin.line());
        draw::left(ui, pos2(left, y + 14.0), &(i + 1).to_string(), Type::CAPTION, skin.ink);
        let text = format!("{} OF {}", ring.hits, ring.length);
        draw::left(ui, pos2(left + 24.0, y + 14.0), &text, Type::SUBLABEL, skin.ink_2());
        for (x, id) in [(252.0, "l"), (334.0, "n"), (416.0, "v")] {
            pick(ui, st, module, draw::rect(left + x, y, 72.0, 28.0), &format!("{id}{}", i + 1));
        }
        let width = (488.0 / ring.length as f32).min(30.5);
        let here = here(ring);
        for j in 0..ring.length {
            let cell = Rect::from_min_size(pos2(left + width * j as f32, y + 40.0), vec2(width - 3.5, 24.0));
            let current = here == Some(j);
            if ring.is_hit(j) {
                ui.painter().rect_filled(cell, 2, if current { skin.accent } else { skin.ink });
            } else {
                let ink = if current { skin.accent } else { skin.line() };
                ui.painter().rect_stroke(cell, 2, Stroke::new(1.0_f32, ink), StrokeKind::Inside);
            }
        }
    }
}
