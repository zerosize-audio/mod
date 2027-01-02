//! FORMULA: four lines of text that become four outputs.

use egui::{Rect, Sense, Stroke, TextEdit, Ui, pos2, vec2};
use zerosize_ui::{Type, text::mono};
use zerosize_xmod_modules::{FORMULA_WORDS, Formula, OUTPUTS, Slot};

use super::{super::names::LETTERS, Cx, INDENT, L, State, draw, lane, played, tool};

/// Something to begin with.
const EXAMPLES: [&str; 12] = [
    "sin(bar * 2)",
    "tri(bar) * k1",
    "sin(beat * k1 * 8) * k2",
    "steps(a, 6)",
    "slew(x, k1)",
    "fold(x * (1 + k1 * 4))",
    "a > 0.5",
    "if(gate, vel, 0)",
    "hold(noise(1), beat)",
    "delay(a, 0.5)",
    "min(a, b)",
    "every(3)",
];

/// Writes a formula. What ran before goes on while there is a mistake in it.
fn write(cx: &Cx, slot: usize, output: usize, text: &str) {
    cx.edit(|patch| {
        if let Some(module) = &mut patch.slots[slot] {
            module.formulas[output].write(text);
        }
    });
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin) = (st.slot, cx.skin);
    let seen = played(cx, st, module);
    for output in 0..OUTPUTS {
        let y = 196.0 + 70.0 * output as f32;
        let formula = &module.formulas[output];
        let mistake = formula.mistake();
        draw::left(ui, pos2(L, y + 31.0), LETTERS[output], Type::CAPTION, skin.ink);
        let at = draw::rect(70.0, y, 480.0, 62.0);
        ui.painter().rect_filled(at, 3, skin.field());
        let mut text = formula.text.clone();
        let middle = if mistake.is_some() { y + 20.0 } else { y + 31.0 };
        let field = Rect::from_center_size(pos2(at.center().x, middle), vec2(at.width() - 28.0, 22.0));
        let id = ui.scope_id().with(("formula", slot, output));
        let edit = TextEdit::singleline(&mut text).id(id).font(mono(15.0)).frame(egui::Frame::NONE);
        let edit = edit.desired_width(field.width()).margin(egui::Margin::ZERO).char_limit(Formula::LONGEST);
        let shown = draw::place(ui, field, |ui| edit.show(ui));
        let active = shown.response.response.has_focus();
        if active {
            st.look.formula = output;
        }
        if text != formula.text {
            write(cx, slot, output, &text);
        }
        let edge = match (&mistake, active) {
            (Some(_), _) => skin.danger,
            (_, true) => skin.ink_2(),
            _ => skin.line_hi(),
        };
        draw::outline(ui, at, edge);
        if let Some(mistake) = &mistake {
            // Under the letters that are wrong.
            let letters = |bytes: usize| formula.text.get(..bytes).map_or(0, |t| t.chars().count());
            let place = |letter: usize| {
                let cursor = shown.galley.pos_from_cursor(egui::text::CCursor::new(letter));
                shown.galley_pos.x + cursor.min.x
            };
            let (from, to) = (place(letters(mistake.at.start)), place(letters(mistake.at.end)));
            let x = from.clamp(field.left(), field.right() - 8.0)
                ..=to.max(from + 8.0).clamp(field.left() + 8.0, field.right());
            ui.painter().hline(x, field.bottom(), Stroke::new(1.5_f32, skin.danger));
            let more =
                if formula.runs.is_some() { format!(". {} GOES ON AS IT WAS", LETTERS[output]) } else { String::new() };
            let text = draw::clip(ui, &format!("{}{more}", mistake.what.to_uppercase()), Type::SUBLABEL, 450.0);
            draw::left(ui, pos2(at.left() + 14.0, y + 48.0), &text, Type::SUBLABEL, skin.danger);
        }
        lane(ui, cx, draw::rect(562.0, y, 338.0, 62.0), &seen.lanes[output], seen.here);
    }

    for (row, (name, words)) in FORMULA_WORDS.into_iter().enumerate() {
        let y = 490.0 + 25.0 * row as f32;
        draw::left(ui, pos2(L, y), name, Type::SUBLABEL, skin.ink_2());
        let mut x = INDENT;
        for word in words {
            let galley = ui.painter().layout_no_wrap((*word).to_owned(), mono(13.0), egui::Color32::PLACEHOLDER);
            let size = galley.size();
            let place = Rect::from_center_size(pos2(x + size.x / 2.0, y), size + vec2(6.0, 6.0));
            let response = ui.interact(place, ui.scope_id().with(("word", *word)), Sense::click());
            let ink = if response.hovered() { skin.accent } else { skin.ink };
            ui.painter().galley(place.min + vec2(3.0, 3.0), galley, ink);
            if response.clicked() {
                let output = st.look.formula;
                let before = &module.formulas[output].text;
                let open = if row == 0 { "" } else { "(" };
                let gap = if before.is_empty() || before.ends_with([' ', '(']) { "" } else { " " };
                write(cx, slot, output, &format!("{before}{gap}{word}{open}"));
                ui.memory_mut(|memory| memory.request_focus(ui.scope_id().with(("formula", slot, output))));
            }
            x += size.x + 18.0;
        }
    }
}

pub fn tools(ui: &mut Ui, _: &Cx, st: &mut State) {
    let response = ui.add(zerosize_ui::Button::new("EXAMPLES"));
    if response.clicked() {
        let (slot, output) = (st.slot, st.look.formula);
        let pick = move |cx: &Cx, _: &mut State, i: usize| write(cx, slot, output, EXAMPLES[i]);
        let at = response.rect.with_max_x(response.rect.left() + 260.0);
        st.open(at, EXAMPLES.map(str::to_owned).to_vec(), None, Box::new(pick));
    }
    if tool(ui, "RENAME KNOBS", st.naming) {
        st.naming = !st.naming;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_examples_are_formulas() {
        for text in EXAMPLES {
            assert_eq!(Formula::new(text).mistake(), None, "{text}");
        }
    }
}
