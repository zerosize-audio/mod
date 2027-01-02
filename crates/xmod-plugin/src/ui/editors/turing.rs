//! TURING: a tape of bits that goes round, and slowly becomes another.

use egui::{Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{Slot, tape};

use super::{
    Cx, INDENT, L, Roll, State, Values, columns, draw, has_clock, heard, heard_patch, now, played, since, tool, write,
};

/// Laps in view.
const LAPS: i64 = 5;

/// The lap that is played now, and the step in it.
fn place(cx: &Cx, module: &Slot) -> (i64, i64) {
    let values = Values(module);
    let step = (since(cx, module) / values.beats("step", cx.now.bar.max(0.25)) + 1e-6).floor() as i64;
    let length = (values.at("k1") as i64).max(1);
    (step.div_euclid(length), step.rem_euclid(length))
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin, values) = (st.slot, cx.skin, Values(module));
    let (lap, here) = place(cx, &heard(cx, module, slot));
    let here = (!has_clock(cx, slot)).then_some(here as usize);
    let patch = heard_patch(cx, module, slot);
    let bits = tape(&patch, slot, cx.now.section, lap);
    let count = bits.len().max(1);
    draw::left(ui, pos2(L, 205.0), "THE TAPE", Type::SUBLABEL, skin.ink_2());
    draw::right(ui, pos2(900.0, 205.0), "CLICK A BIT TO TURN IT", Type::SUBLABEL, skin.ink_3());
    let width = 860.0 / count as f32;
    let gap = (width * 0.12).min(6.0);
    let made_of = values.at("value") as usize + 2;
    for (i, (on, new)) in bits.iter().enumerate() {
        let cell = draw::rect(L + width * i as f32, 220.0, width - gap, 52.0);
        let current = here == Some(i);
        let response = ui.interact(cell, ui.scope_id().with(("bit", i)), Sense::click());
        if *on {
            ui.painter().rect_filled(cell, 3, if current { skin.accent } else { skin.ink });
        } else {
            let edge = if current || response.hovered() { skin.accent } else { skin.line_hi() };
            ui.painter().rect_stroke(cell, 3, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
        }
        let ink = if *on { skin.ground } else { skin.ink_2() };
        draw::middle(ui, cell.center(), if *on { "1" } else { "0" }, Type::CAPTION, ink);
        if *new {
            ui.painter().rect_stroke(cell.expand(2.0), 4, Stroke::new(1.2_f32, skin.ink), StrokeKind::Outside);
        }
        if here.is_some_and(|here| (here + count - i) % count < made_of) {
            ui.painter().hline(cell.x_range(), 282.0, Stroke::new(2.0_f32, skin.ink_2()));
        }
        if response.clicked() {
            write(cx, slot, [values.with_each("b", i, 1.0 - values.each("b", i))]);
        }
    }
    let hint = format!("UNDERLINED: THESE {made_of} MAKE THE VALUE · FRAMED: NEW IN THIS LAP");
    draw::left(ui, pos2(L, 296.0), &hint, Type::SUBLABEL, skin.ink_3());

    draw::left(ui, pos2(L, 318.0), "LAPS", Type::SUBLABEL, skin.ink_2());
    let first = (lap - LAPS + 1).max(0);
    let small = 776.0 / count as f32;
    for row in 0..LAPS {
        let (number, y) = (first + row, 330.0 + 18.0 * row as f32);
        let ink = if number == lap { skin.ink } else { skin.ink_2() };
        draw::right(ui, pos2(INDENT - 8.0, y + 6.0), &format!("LAP {}", number + 1), Type::SUBLABEL, ink);
        for (i, (on, new)) in tape(&patch, slot, cx.now.section, number).into_iter().enumerate() {
            let cell = draw::rect(INDENT + small * i as f32, y, small - 4.0_f32.min(small * 0.2), 12.0);
            let later = number > lap || number == lap && here.is_some_and(|here| i > here);
            let ink = match on {
                _ if number == lap && here == Some(i) => skin.accent,
                true if later => skin.ink_off(),
                true => skin.ink_2(),
                false => skin.well(),
            };
            ui.painter().rect_filled(cell, 1, ink);
            if new {
                ui.painter().rect_stroke(cell.expand(1.5), 2, Stroke::new(1.0_f32, skin.ink), StrokeKind::Outside);
            }
        }
    }

    let seen = played(cx, st, module);
    let at = Rect::from_min_size(pos2(INDENT, 436.0), vec2(776.0, 108.0));
    draw::left(ui, pos2(L, 446.0), "NOTE", Type::SUBLABEL, skin.ink_2());
    let roll = Roll::new(at, Some(cx.now.scale), seen.notes.iter().map(|n| n.key), 9);
    roll.ground(ui, cx);
    columns(ui, cx, at, count, 4);
    roll.notes(ui, cx, &seen.notes, seen.here);
    if let Some(x) = seen.here {
        now(ui, cx, at, x);
    }
}

pub fn tools(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let values = Values(module);
    let kept = values.at("keep") > 0.5;
    if tool(ui, "HOLD", kept) {
        let lap = if kept { 0 } else { (place(cx, &heard(cx, module, st.slot)).0 + 1).min(9999) };
        write(cx, st.slot, [values.with("keep", lap as f32)]);
        st.say(ui, if kept { "IT GOES ON" } else { "THE TAPE STAYS AS IT IS" });
    }
}
