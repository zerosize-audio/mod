//! CHORDS: a row of chords, and the voices that go from one to the next.

use egui::{Rect, Sense, Stroke, Ui, pos2, vec2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{Chord, Slot, TraceNote};

use super::{
    Cx, INDENT, L, Learn, Roll, State, Values, draw, has_clock, learn::chord_text, now, pick, played, tool, write,
};

/// The most that there can be.
const MOST: usize = 16;
const DEGREES: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
/// What a chord has.
const PARTS: [&str; 4] = ["l", "d", "q", "t"];

fn chord(values: Values, i: usize) -> Chord {
    Chord {
        degree: values.each("d", i) as i32,
        quality: values.each("q", i) as usize,
        shift: values.each("t", i) as i32,
    }
}

/// The chords in use, each with its number and its length in steps.
fn used(values: Values) -> Vec<(usize, usize)> {
    (0..MOST).map(|i| (i, values.each("l", i) as usize)).filter(|(_, length)| *length > 0).collect()
}

/// Takes a chord out. Those after it move up.
fn without(values: Values, gone: usize) -> Vec<(usize, f32)> {
    let moved = (gone..MOST - 1).flat_map(|i| PARTS.map(|id| values.with_each(id, i, values.each(id, i + 1))));
    moved.chain([values.with_each("l", MOST - 1, 0.0)]).collect()
}

/// What can be put in, and the settings of the open chord.
fn put_in(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot, selected: bool) {
    let (slot, skin, values) = (st.slot, cx.skin, Values(module));
    let all = used(values);
    draw::left(ui, pos2(L, 484.0), "PUT IN", Type::SUBLABEL, skin.ink_2());
    let free = (0..MOST).find(|i| values.each("l", *i) < 0.5);
    let tile = |ui: &mut Ui, i: usize, title: &str, text: &str| {
        let at = draw::rect(INDENT + 86.4 * i as f32, 462.0, 78.0, 48.0);
        let response = ui.interact(at, ui.scope_id().with(("put", i)), Sense::click());
        draw::outline(ui, at, if response.hovered() { skin.ink_2() } else { skin.line_hi() });
        draw::left(ui, at.min + vec2(10.0, 16.0), title, Type::CAPTION, skin.ink);
        draw::left(
            ui,
            at.min + vec2(10.0, 34.0),
            &draw::clip(ui, text, Type::SUBLABEL, 66.0),
            Type::SUBLABEL,
            skin.ink_2(),
        );
        response.clicked()
    };
    for (degree, name) in DEGREES.into_iter().enumerate().take(cx.now.scale.len()) {
        let like = Chord { degree: degree as i32, quality: 0, shift: 0 };
        if tile(ui, degree, name, &chord_text(cx.now.scale, like)) && selected {
            let i = st.look.chord;
            let parts = [("d", degree as f32), ("q", 0.0), ("t", 0.0)];
            write(cx, slot, parts.map(|(id, x)| values.with_each(id, i, x)));
        }
    }
    if tile(ui, 7, "+", "ADD") {
        match free {
            Some(i) => {
                let like = all.last().map_or(2.0, |(_, length)| *length as f32);
                let parts = [("l", like), ("d", 0.0), ("q", 0.0), ("t", 0.0)];
                write(cx, slot, parts.map(|(id, x)| values.with_each(id, i, x)));
                st.look.chord = i;
            }
            None => st.say(ui, "THERE ARE SIXTEEN CHORDS"),
        }
    }
    if tile(ui, 8, "−", "REMOVE") && selected {
        write(cx, slot, without(values, st.look.chord));
        st.look.chord = st.look.chord.saturating_sub(1);
    }
    if selected {
        let number = st.look.chord + 1;
        draw::left(ui, pos2(L, 531.0), &format!("CHORD {number}"), Type::SUBLABEL, skin.ink);
        for (i, (name, id)) in [("KIND", "q"), ("SHIFT", "t"), ("LENGTH", "l")].into_iter().enumerate() {
            let x = INDENT + 172.8 * i as f32;
            draw::left(ui, pos2(x + if id == "l" { -8.0 } else { 0.0 }, 531.0), name, Type::SUBLABEL, skin.ink_2());
            pick(ui, st, module, draw::rect(x + 54.0, 518.0, 102.0, 26.0), &format!("{id}{number}"));
        }
        draw::right(ui, pos2(900.0, 531.0), "DRAG AN EDGE FOR ITS LENGTH", Type::SUBLABEL, skin.ink_3());
    }
}

/// The right edge of a chord, which can be pulled to make it longer.
fn edge(ui: &mut Ui, cx: &Cx, slot: usize, values: Values, (i, length): (usize, usize), at: egui::Pos2) {
    let edge = Rect::from_center_size(at - vec2(4.0, 0.0), vec2(12.0, 56.0));
    let response = ui.interact(edge, ui.scope_id().with(("edge", i)), Sense::drag());
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        ui.painter().vline(at.x - 3.0, edge.y_range(), Stroke::new(2.0_f32, cx.skin.accent));
    }
    if let Some(p) = response.interact_pointer_pos().filter(|_| response.dragged()) {
        // The row grows with it, so it goes by how far it was pulled, not by where it is.
        let by = ui.input(|input| input.pointer.press_origin()).map_or(0.0, |from| p.x - from.x);
        let id = ui.scope_id().with("length");
        if response.drag_started() {
            ui.data_mut(|data| data.insert_temp(id, length));
        }
        let from = ui.data(|data| data.get_temp::<usize>(id)).unwrap_or(length);
        let to = (from as f32 + (by / 40.0).round()).clamp(1.0, 16.0);
        if to as usize != length {
            write(cx, slot, [values.with_each("l", i, to)]);
        }
    }
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin, values) = (st.slot, cx.skin, Values(module));
    let all = used(values);
    let steps: usize = all.iter().map(|(_, length)| length).sum::<usize>().max(1);
    let by_notes = values.at("play") > 0.5;
    let known = !has_clock(cx, slot) && !by_notes;
    let seen = played(cx, st, module);
    let here = seen.here.filter(|_| known);
    let at = draw::rect(INDENT, 262.0, 776.0, 190.0);
    draw::left(ui, pos2(L, 222.0), "CHORD", Type::SUBLABEL, skin.ink_2());
    draw::left(ui, pos2(L, 272.0), "NOTES", Type::SUBLABEL, skin.ink_2());
    let notes = if by_notes {
        // It waits for notes, so there is only what has been.
        let beats = seen.stretch.beats;
        let start = cx.now.beat - beats;
        let part = |beat: f64| ((beat - start) / beats) as f32;
        let held = st.past.notes(beats, |m| m.held[slot]);
        held.iter().map(|n| TraceNote { slot, key: n.key, at: n.at.map(part) }).collect()
    } else {
        seen.notes
    };
    let roll = Roll::new(at, None, notes.iter().map(|n| n.key), 24);
    roll.ground(ui, cx);

    let width = at.width() / steps as f32;
    let (mut start, mut voices): (usize, Vec<&TraceNote>) = (0, Vec::new());
    let mut selected = false;
    for (i, length) in &all {
        let x = [start, start + length].map(|step| at.left() + width * step as f32);
        let part = |x: f32| (x - at.left()) / at.width();
        let current = here.is_some_and(|here| (part(x[0])..part(x[1])).contains(&here));
        let block = Rect::from_min_max(pos2(x[0], 196.0), pos2(x[1] - 6.0, 252.0));
        let response = ui.interact(block, ui.scope_id().with(("chord", i)), Sense::click());
        if response.clicked() {
            st.look.chord = *i;
        }
        let open = st.look.chord == *i;
        selected |= open;
        if open {
            ui.painter().rect_filled(block, 3, skin.press());
        }
        draw::outline(
            ui,
            block,
            if current {
                skin.accent
            } else if open {
                skin.ink_2()
            } else {
                skin.line_hi()
            },
        );
        let chord = chord(values, *i);
        let degree = DEGREES[chord.degree.clamp(0, 6) as usize];
        draw::left(ui, block.min + vec2(10.0, 18.0), degree, Type::CAPTION, skin.ink);
        let name = draw::clip(ui, &chord_text(cx.now.scale, chord), Type::SUBLABEL, block.width() - 14.0);
        draw::left(ui, block.min + vec2(10.0, 39.0), &name, Type::SUBLABEL, skin.ink_2());

        edge(ui, cx, slot, values, (*i, *length), pos2(x[1], block.center().y));

        if !by_notes {
            let inside = (part(x[0]) - 0.002)..(part(x[1]) - 0.002);
            let mut sounding: Vec<_> = notes.iter().filter(|n| inside.contains(&n.at[0])).collect();
            sounding.sort_by_key(|n| n.key);
            if voices.len() == sounding.len() {
                for (a, b) in voices.iter().zip(&sounding) {
                    let ends = [roll.bar(a.at, a.key).right_center(), roll.bar(b.at, b.key).left_center()];
                    ui.painter().line_segment(ends, Stroke::new(1.0_f32, skin.ink_3()));
                }
            }
            voices = sounding;
        }
        start += length;
    }
    roll.notes(ui, cx, &notes, if by_notes { Some(1.0) } else { here });
    if let Some(x) = here {
        now(ui, cx, at, x);
    }
    if all.is_empty() {
        draw::middle(ui, at.center(), "ADD A CHORD BELOW, OR RECORD SOME", Type::SUBLABEL, skin.ink_2());
    }

    put_in(ui, cx, st, module, selected);
}

pub fn tools(ui: &mut Ui, _: &Cx, st: &mut State, _: &Slot) {
    let on = matches!(st.look.learn, Some(Learn::Chords { .. }));
    if tool(ui, "RECORD", on) {
        st.look.learn = (!on).then_some(Learn::Chords { slot: st.slot, chord: st.look.chord, keys: 0 });
        if !on {
            st.say(ui, "PLAY CHORDS, ONE AFTER THE OTHER");
        }
    }
}

#[cfg(test)]
mod tests {
    use zerosize_xmod_modules::Kind;

    use super::*;

    #[test]
    fn a_chord_is_taken_out() {
        let mut module = Slot::new(Kind::Chords);
        let before: Vec<_> = used(Values(&module)).iter().map(|(i, _)| chord(Values(&module), *i)).collect();
        for (index, x) in without(Values(&module), 1) {
            module.values[index] = x;
        }
        let after: Vec<_> = used(Values(&module)).iter().map(|(i, _)| chord(Values(&module), *i)).collect();
        assert_eq!(after, [&before[..1], &before[2..]].concat());
    }
}
