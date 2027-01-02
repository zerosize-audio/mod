//! ARP: the keys of a chord, one after the other.

use egui::{Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use zerosize_ui::{Segment, Type};
use zerosize_xmod_modules::{NotesFrom, Slot, Stretch, TraceNote};

use super::{
    super::past::keys_of, Cx, INDENT, L, State, Values, draw, has_clock, heard, key_text, learn::keys_text, piano,
    since, tool, trial, write,
};

/// Steps in view.
const STEPS: usize = 16;
/// How many keys the module saves.
const SAVED: usize = 8;

fn saved(module: &Slot) -> u128 {
    let values = Values(module);
    let on = (0..SAVED).filter(|i| values.each("s", *i) > 0.5);
    on.fold(0, |keys, i| keys | 1 << (values.each("n", i) as u32).min(127))
}

fn save(cx: &Cx, slot: usize, module: &Slot, keys: u128) {
    let values = Values(module);
    let mut keys = keys_of(keys);
    let mut changes = Vec::new();
    for i in 0..SAVED {
        let key = keys.next();
        changes.push(values.with_each("s", i, if key.is_some() { 1.0 } else { 0.0 }));
        changes.extend(key.map(|key| values.with_each("n", i, key.into())));
    }
    write(cx, slot, changes);
}

/// The keys that come in now. With LATCH, the last ones that did.
fn coming(cx: &Cx, st: &State, module: &Slot) -> u128 {
    let keys = |moment: &super::super::past::Moment| match module.notes {
        NotesFrom::Off => 0,
        NotesFrom::Keys => moment.keys,
        NotesFrom::Slot(i) => moment.held[usize::from(i)],
    };
    let now = match module.notes {
        NotesFrom::Off => 0,
        NotesFrom::Keys => cx.now.keys,
        NotesFrom::Slot(i) => cx.now.held[usize::from(i)],
    };
    if now != 0 || Values(module).at("latch") < 0.5 {
        return now;
    }
    st.past.last(1e6).map(|(_, moment)| keys(moment)).filter(|keys| *keys != 0).last().unwrap_or(0)
}

/// The module with these keys saved, without anything that plays it.
fn alone(mut module: Slot, keys: u128) -> Slot {
    (module.notes, module.monitor) = (NotesFrom::Off, false);
    let mut keys = keys_of(keys);
    for i in 1..=SAVED {
        let key = keys.next();
        module.set(&format!("s{i}"), if key.is_some() { 1.0 } else { 0.0 });
        if let Some(key) = key {
            module.set(&format!("n{i}"), key.into());
        }
    }
    module
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin) = (st.slot, cx.skin);
    let (own, live) = (saved(module), coming(cx, st, module));
    let keys = if live == 0 { own } else { live };
    let at = draw::rect(INDENT, 196.0, 776.0, 232.0);
    draw::well(ui, at, 1, 1);
    draw::left(ui, pos2(L, 205.0), "NOTE", Type::SUBLABEL, skin.ink_2());

    // What the module itself would make of these keys.
    let (bar, tempo) = (cx.now.bar.max(0.25), cx.now.tempo.max(1.0));
    let step = Values(module).beats("step", bar);
    let mut alone = alone(heard(cx, module, slot), keys);
    let fixed = live == 0 && !has_clock(cx, slot);
    let beats = step * STEPS as f64;
    let round = (since(cx, module) / beats).floor() * beats;
    let from = if fixed { cx.now.beat - since(cx, module) + round } else { 0.0 };
    let from = (from / step).round() * step;
    let stretch = Stretch { from, beats, tempo, bar };
    let (notes, all) = if keys == 0 {
        Default::default()
    } else {
        let notes = trial(cx, st, alone.clone(), stretch);
        alone.set("k4", 1.0);
        alone.set("k7", 0.0);
        (notes, trial(cx, st, alone, stretch))
    };
    let mut pool: Vec<u8> = all.iter().chain(&notes).map(|n| n.key).collect();
    pool.sort_unstable();
    pool.dedup();

    let height = at.height() / pool.len().max(1) as f32;
    let y = |key: u8| at.bottom() - height * (pool.iter().position(|k| *k == key).unwrap_or(0) as f32 + 0.5);
    for (i, key) in pool.iter().enumerate() {
        let root = pool.first().is_some_and(|low| (key - low) % 12 == 0);
        if i > 0 {
            let ink = if root { skin.line_hi() } else { skin.line() };
            draw::rule(ui, [at.left(), at.right()], y(*key) + height / 2.0, ink);
        }
        if height > 9.0 || root {
            let lit = cx.now.held[slot] >> key & 1 == 1;
            let ink = if lit { skin.accent } else { skin.ink };
            draw::right(ui, pos2(at.left() - 8.0, y(*key)), &key_text((*key).into()), Type::SUBLABEL, ink);
        }
    }
    super::columns(ui, cx, at, STEPS, 4);
    let here = fixed.then(|| ((cx.now.beat - from) / beats) as f32).filter(|x| (0.0..1.0).contains(x));
    let width = at.width() / STEPS as f32;
    if let Some(x) = here {
        let column = (x * STEPS as f32).floor();
        ui.painter().rect_filled(draw::rect(at.left() + width * column, at.top(), width, at.height()), 0, skin.band());
    }
    let place = |note: &TraceNote| {
        let half = (height / 2.0 - 1.0).clamp(1.5, 6.0);
        let x = note.at.map(|x| at.left() + x * at.width());
        Rect::from_min_max(pos2(x[0] + 2.0, y(note.key) - half), pos2(x[1].max(x[0] + 5.0), y(note.key) + half))
    };
    let sounds = |note: &&TraceNote| notes.iter().any(|n| n.key == note.key && (n.at[0] - note.at[0]).abs() < 0.01);
    for note in all.iter().filter(|note| !sounds(note)) {
        ui.painter().rect_stroke(place(note), 1, Stroke::new(1.0_f32, skin.ink_3()), StrokeKind::Inside);
    }
    for note in &notes {
        let current = here.is_some_and(|x| (note.at[0]..note.at[1]).contains(&x));
        ui.painter().rect_filled(place(note), 1, if current { skin.accent } else { skin.ink });
    }
    let hint = if keys == 0 { "PLAY SOME KEYS, OR CLICK THEM BELOW" } else { "OUTLINE: LEFT OUT" };
    if keys == 0 {
        draw::middle(ui, at.center(), hint, Type::SUBLABEL, skin.ink_2());
    } else if all.len() > notes.len() {
        draw::right(ui, pos2(at.right() - 8.0, at.top() + 15.0), hint, Type::SUBLABEL, skin.ink_3());
    }

    draw::left(ui, pos2(L, 456.0), if live == 0 { "SAVED" } else { "HELD" }, Type::SUBLABEL, skin.ink_2());
    let name = draw::clip(ui, &keys_text(cx.now.scale, keys), Type::SUBLABEL, 78.0);
    draw::left(ui, pos2(L, 474.0), &name, Type::SUBLABEL, skin.ink);
    if let Some(key) = piano(ui, cx, draw::rect(INDENT, 440.0, 776.0, 72.0), 36, 5, keys, |_| true) {
        let wanted = own ^ 1 << key;
        if wanted.count_ones() as usize > SAVED {
            st.say(ui, "A CHORD CAN HAVE EIGHT KEYS");
        } else {
            save(cx, slot, module, wanted);
        }
    }

    let values = Values(module);
    let before = values.at("order") as usize;
    let mut order = before;
    let names = ["UP", "DOWN", "UP DOWN", "AS PLAYED", "RANDOM", "CHORD"];
    draw::place(ui, Rect::from_min_size(pos2(INDENT, 514.0), vec2(776.0, 36.0)), |ui| {
        ui.horizontal(|ui| ui.add(Segment::new(&mut order, &names).gap(26.0)));
    });
    if order != before {
        write(cx, slot, [values.with("order", order as f32)]);
    }
}

pub fn tools(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (own, live) = (saved(module), coming(cx, st, module));
    if tool(ui, "HOLD CHORD", own != 0) {
        if live == 0 && own == 0 {
            st.say(ui, "PLAY A CHORD FIRST");
        } else {
            save(cx, st.slot, module, if live == own { 0 } else { live });
        }
    }
}
