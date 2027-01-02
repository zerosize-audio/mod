//! CELLS: rows that grow out of each other by a rule.

use egui::{Sense, Stroke, StrokeKind, Ui, pos2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{Slot, rows};

use super::{
    super::past::keys_of, Cx, L, State, Values, draw, has_clock, heard, heard_patch, key_text, since, tool, write,
};

/// Rows in view.
const ROWS: usize = 16;
/// Without a phrase, the first row comes again after that many.
const ALL: usize = 1024;
/// The states of a cell in the first row.
const OFF: f32 = 1.0;
const ON: f32 = 2.0;

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin, values) = (st.slot, cx.skin, Values(module));
    let bar = cx.now.bar.max(0.25);
    let step = values.beats("step", bar);
    let known = !has_clock(cx, slot);
    let here = if known { (since(cx, module) / step + 1e-6) as usize % ALL } else { 0 };
    let first = here / ROWS * ROWS;
    let all = rows(&heard_patch(cx, module, slot), slot, cx.now.section, first + ROWS);
    let moved = heard(cx, module, slot);
    let count = Values(&moved).at("k2") as usize;
    let voices = Values(&moved).at("k5") as u32;
    let alive = |row: u32, i: usize| row >> i & 1 == 1;
    // Only the lowest ones sound.
    let sounds = |row: u32, i: usize| (row & ((1_u64 << i) - 1) as u32).count_ones() < voices;

    let at = draw::rect(L + 60.0, 196.0, 500.0, 348.0);
    draw::well(ui, at, 1, 1);
    let (width, height) = (at.width() / count as f32, at.height() / ROWS as f32);
    for (i, row) in all.iter().skip(first).enumerate() {
        let (number, y) = (first + i, at.top() + height * i as f32);
        let current = known && number == here;
        if current {
            ui.painter().rect_filled(draw::rect(at.left(), y, at.width(), height), 0, skin.band());
        }
        if i % 4 == 0 {
            let beat = cx.now.beat - since(cx, module) + number as f64 * step + 1e-6;
            let text = format!("{:.0}.{:.0}", (beat / bar).floor() + 1.0, beat.rem_euclid(bar).floor() + 1.0);
            let text = if known { text } else { (number + 1).to_string() };
            draw::right(ui, pos2(at.left() - 10.0, y + height / 2.0), &text, Type::SUBLABEL, skin.ink_2());
        }
        for cell in (0..count).filter(|cell| alive(*row, *cell)) {
            let place = draw::rect(at.left() + width * cell as f32 + 1.5, y + 1.5, width - 3.0, height - 3.0);
            let ink = match (number.cmp(&here), sounds(*row, cell)) {
                (std::cmp::Ordering::Equal, true) if known => skin.accent,
                (std::cmp::Ordering::Greater, false) => skin.ink_off().gamma_multiply(0.6),
                (std::cmp::Ordering::Greater, true) => skin.ink_3(),
                (_, true) => skin.ink,
                _ => skin.ink_off(),
            };
            ui.painter().rect_filled(place, 2, ink);
        }
    }
    if first == 0
        && let Some(row) = all.first()
    {
        // The first row is drawn by hand: a stroke goes on with what its first cell did.
        let place = at.with_max_y(at.top() + height);
        let response = ui.interact(place, ui.scope_id().with("row"), Sense::click_and_drag());
        let cell = |p: egui::Pos2| (((p.x - at.left()) / width).max(0.0) as usize).min(count - 1);
        if response.hovered() {
            draw::outline(ui, place, skin.accent);
        }
        if response.is_pointer_button_down_on()
            && let (Some(start), Some(p)) = (ui.input(|i| i.pointer.press_origin()), response.interact_pointer_pos())
        {
            let id = ui.scope_id().with("brush");
            if ui.input(|i| i.pointer.primary_pressed()) {
                ui.data_mut(|data| data.insert_temp(id, !alive(*row, cell(start))));
            }
            let wanted = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(true);
            if alive(*row, cell(p)) != wanted {
                write(cx, slot, [values.with_each("c", cell(p), if wanted { ON } else { OFF })]);
            }
        }
        draw::left(ui, pos2(624.0, 204.0), "FIRST ROW: DRAW IT", Type::SUBLABEL, skin.ink_3());
        draw::rule(ui, [606.0, 618.0], 204.0, skin.ink_3());
    }

    let rule = values.at("k1") as u32;
    draw::left(ui, pos2(624.0, 244.0), &format!("RULE {rule}"), Type::SUBLABEL, skin.ink);
    draw::rule(ui, [624.0, 900.0], 258.0, skin.line());
    let boxed = |ui: &Ui, at, on: bool, ink, edge| {
        if on {
            ui.painter().rect_filled(at, 2, ink);
        } else {
            ui.painter().rect_stroke(at, 2, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
        }
    };
    for n in 0..8 {
        let (x, y) = (624.0 + 70.0 * (n % 4) as f32, 270.0 + 52.0 * (n / 4) as f32);
        let pattern = 7 - n;
        for cell in 0..3 {
            // The lowest note is at the left, in the picture as in the rows.
            let on = pattern >> (2 - cell) & 1 == 1;
            boxed(ui, draw::rect(x + 17.0 * cell as f32, y, 15.0, 15.0), on, skin.ink_2(), skin.line_hi());
        }
        let result = draw::rect(x + 17.0, y + 19.0, 15.0, 15.0);
        let response = ui.interact(result.expand(4.0), ui.scope_id().with(("rule", n)), Sense::click());
        let edge = if response.hovered() { skin.accent } else { skin.ink_2() };
        boxed(ui, result, rule >> pattern & 1 == 1, skin.ink, edge);
        if response.clicked() {
            write(cx, slot, [values.with("k1", (rule ^ 1 << pattern) as f32)]);
        }
    }
    draw::left(ui, pos2(624.0, 384.0), "CLICK A RESULT TO CHANGE IT", Type::SUBLABEL, skin.ink_3());

    draw::left(ui, pos2(624.0, 420.0), "SOUNDS NOW", Type::SUBLABEL, skin.ink_2());
    draw::rule(ui, [624.0, 900.0], 434.0, skin.line());
    for (i, key) in keys_of(cx.now.held[slot]).take(8).enumerate() {
        let place = draw::rect(624.0 + 70.0 * (i % 4) as f32, 442.0 + 26.0 * (i / 4) as f32, 62.0, 22.0);
        draw::outline(ui, place, skin.accent);
        draw::middle(ui, place.center(), &key_text(key.into()), Type::SUBLABEL, skin.ink);
    }
    let living = all.get(here).map_or(0, |row| row.count_ones());
    let text = format!("{living} ALIVE, THE LOWEST {voices} SOUND");
    draw::left(ui, pos2(624.0, 508.0), &text, Type::SUBLABEL, skin.ink_3());
    draw::left(ui, pos2(624.0, 530.0), "A ROW IS A STEP, A COLUMN A NOTE", Type::SUBLABEL, skin.ink_3());
}

pub fn tools(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let values = Values(module);
    for (name, state) in [("CLEAR ROW", OFF), ("SEED ROW", 0.0)] {
        if tool(ui, name, false) {
            write(cx, st.slot, (0..32).map(|i| values.with_each("c", i, state)));
        }
    }
}
