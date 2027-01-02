//! MELODY: four phrases at a time, and what it likes.

use egui::{Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{DIVISIONS, KEYS, LENGTHS, Slot, phrases};

use super::{Cx, INDENT, L, Roll, State, Values, bars, columns, draw, has_clock, now, since, tool, write};

/// The number of the phrase that is played now, and how long one is.
fn number(cx: &Cx, module: &Slot) -> (i64, f64) {
    let bar = cx.now.bar.max(0.25);
    let length = f64::from(1 << Values(module).at("length") as u32) * bar;
    ((since(cx, module) / length + 1e-6).floor() as i64, length)
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin, bar) = (st.slot, cx.skin, cx.now.bar.max(0.25));
    let (number, length) = number(cx, module);
    let first = number.div_euclid(4) * 4;
    let four = phrases(&cx.patch, slot, bar, cx.now.section, first..first + 4);
    let known = !has_clock(cx, slot);
    let here = known.then(|| ((since(cx, module) / length - first as f64) / 4.0) as f32);

    draw::left(ui, pos2(L, 209.0), "FORM", Type::SUBLABEL, skin.ink_2());
    for (i, (name, phrase)) in ["A", "A′", "B", "A″"].into_iter().zip(&four).enumerate() {
        let tile = draw::rect(INDENT + 195.4 * i as f32, 196.0, 190.0, 26.0);
        let current = known && number.rem_euclid(4) == i as i64;
        draw::outline(ui, tile, if current { skin.accent } else { skin.line_hi() });
        draw::left(ui, pos2(tile.left() + 12.0, tile.center().y), name, Type::SUBLABEL, skin.ink);
        let new = phrase.notes.iter().filter(|n| n.3).count();
        let text = match (i, new) {
            (_, 1..) => format!("{new} NEW"),
            (0, _) => {
                let start = cx.now.beat - since(cx, module) + first as f64 * length;
                format!("BAR {:.0}", (start / bar).round() + 1.0)
            }
            (2, _) => "OTHER".to_owned(),
            _ => "AS BEFORE".to_owned(),
        };
        draw::right(ui, pos2(tile.right() - 12.0, tile.center().y), &text, Type::SUBLABEL, skin.ink_2());
    }

    let at = draw::rect(INDENT, 230.0, 776.0, 212.0);
    draw::left(ui, pos2(L, 239.0), "NOTE", Type::SUBLABEL, skin.ink_2());
    let keys = four.iter().flat_map(|phrase| phrase.notes.iter().map(|n| n.2));
    let roll = Roll::new(at, Some(cx.now.scale), keys, 11);
    roll.ground(ui, cx);
    columns(ui, cx, at, 16, 4);
    let mut framed = false;
    for (i, phrase) in four.iter().enumerate() {
        for (from, steps, key, new) in &phrase.notes {
            let place = |step: u16| (i as f32 + f32::from(step) / f32::from(phrase.steps)) / 4.0;
            let x = [place(*from), place(from + steps)];
            let bar = roll.bar(x, *key);
            let ink = match here {
                Some(here) if (x[0]..x[1]).contains(&here) => skin.accent,
                Some(here) if x[0] > here => skin.ink_2(),
                _ => skin.ink,
            };
            ui.painter().rect_filled(bar, 1, ink);
            if *new {
                framed = true;
                ui.painter().rect_stroke(bar.expand(3.0), 3, Stroke::new(1.2_f32, skin.ink), StrokeKind::Inside);
            }
        }
    }
    if let Some(x) = here {
        now(ui, cx, at, x);
    }
    if framed {
        let hint = pos2(at.right() - 8.0, at.top() + 11.0);
        draw::right(ui, hint, "FRAMED: NEW THIS TIME", Type::SUBLABEL, skin.ink_3());
    }

    draw::left(ui, pos2(L, 466.0), "PREFERS", Type::SUBLABEL, skin.ink_2());
    let scale = cx.now.scale;
    let count = scale.len().min(12);
    let notes: Vec<_> = (0..count)
        .map(|i| (format!("p{}", i + 1), KEYS[scale.key(i as i32).rem_euclid(12) as usize].to_owned()))
        .collect();
    let lit = super::super::past::keys_of(cx.now.held[slot]).next();
    let lit = lit.map(|key| scale.degree(key.into()).rem_euclid(scale.len() as i32) as usize);
    let width = (56.0 * count as f32).min(424.0);
    bars(ui, cx, slot, module, Rect::from_min_size(pos2(INDENT, 452.0), vec2(width, 72.0)), &notes, lit);
    let step = Values(module).beats("step", bar);
    let lengths: Vec<_> = (1..)
        .zip(LENGTHS)
        .map(|(i, steps)| {
            let beats = f64::from(steps) * step;
            let name = DIVISIONS.iter().find(|d| (d.beats(bar) - beats).abs() < 1e-6);
            let bars = beats / bar;
            let name = match name {
                Some(d) if !d.name.contains("BAR") => d.name.to_owned(),
                _ if (bars - bars.round()).abs() < 1e-6 => format!("{bars:.0} BAR"),
                _ => format!("{steps} ST"),
            };
            (format!("l{i}"), name)
        })
        .collect();
    bars(ui, cx, slot, module, draw::rect(INDENT + 440.0, 452.0, 336.0, 72.0), &lengths, None);
}

pub fn tools(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let values = Values(module);
    let kept = values.at("keep") > 0.5;
    if tool(ui, "KEEP", kept) {
        let number = if kept { 0 } else { number(cx, module).0 + 1 };
        write(cx, st.slot, [values.with("keep", number as f32)]);
        st.say(ui, if kept { "IT GOES ON" } else { "THIS PHRASE IS REPEATED" });
    }
}
