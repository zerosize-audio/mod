//! KEYS: what comes from the keyboard.

use egui::{Rect, Stroke, Ui, pos2, vec2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{Controller, Slot, bend};

use super::{Cx, L, Learn, State, Values, dashes, draw, height, key_text, piano, pick, pull, tool};

/// The first key in view, and how many octaves there are.
const FIRST: u8 = 36;
const OCTAVES: u8 = 5;

/// The middle of a key, from 0 to 1 over the keyboard.
fn place(key: u8) -> f32 {
    const IN_OCTAVE: [f32; 12] = [0.5, 1.0, 1.5, 2.0, 2.5, 3.5, 4.0, 4.5, 5.0, 5.5, 6.0, 6.5];
    let (octave, key) = ((i32::from(key) - i32::from(FIRST)).div_euclid(12), usize::from(key % 12));
    (octave as f32 * 7.0 + IN_OCTAVE[key]) / (f32::from(OCTAVES) * 7.0)
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    const BEATS: f64 = 4.0;
    let (slot, skin, values) = (st.slot, cx.skin, Values(module));
    let (low, high) = (values.at("k1") as u8, values.at("k2") as u8);
    let inside = |key: u8| (low..=high).contains(&key);

    // What was played, above the keys it was played on. Time runs up.
    let at = draw::rect(L, 196.0, 560.0, 190.0);
    draw::well(ui, at, 1, 1);
    let width = at.width() / (f32::from(OCTAVES) * 7.0);
    for octave in 1..OCTAVES {
        let x = at.left() + width * 7.0 * f32::from(octave);
        ui.painter().vline(x, at.top() + 26.0..=at.bottom(), Stroke::new(1.0_f32, skin.line()));
    }
    for beat in 1..4 {
        dashes(ui, at, at.bottom() - at.height() * beat as f32 / 4.0, skin.line());
    }
    for note in st.past.notes(BEATS, |m| m.keys) {
        let y = note.at.map(|beat| at.bottom() - ((cx.now.beat - beat) / BEATS).clamp(0.0, 1.0) as f32 * at.height());
        let x = at.left() + place(note.key) * at.width();
        if !at.x_range().contains(x) {
            continue;
        }
        let bar = Rect::from_min_max(pos2(x - width * 0.32, y[0]), pos2(x + width * 0.32, y[1].max(y[0] + 2.0)));
        let ink = match (inside(note.key), note.still) {
            (false, _) => skin.ink_off(),
            (_, true) => skin.accent,
            _ => skin.ink_2(),
        };
        ui.painter().rect_filled(bar, 1, ink);
    }
    draw::left(ui, at.min + vec2(10.0, 14.0), "LAST 4 BEATS", Type::SUBLABEL, skin.ink_2());
    piano(ui, cx, draw::rect(L, 390.0, 560.0, 96.0), FIRST, OCTAVES, cx.now.keys, inside);

    let y = 502.0;
    let x = |key: u8| at.left() + place(key).clamp(0.0, 1.0) * at.width();
    draw::rule(ui, [at.left(), at.right()], y, skin.line());
    ui.painter().hline(x(low)..=x(high).max(x(low)), y, Stroke::new(3.0_f32, skin.ink));
    for (knob, key) in [(0, low), (1, high)] {
        let response = draw::node(ui, pos2(x(key), y), ("range", knob));
        let to = response.interact_pointer_pos().map_or(key, |p| match (p.x - at.left()) / at.width() {
            ..0.0 => 0,
            1.0.. => 127,
            x => (0..128).min_by(|a, b| (place(*a) - x).abs().total_cmp(&(place(*b) - x).abs())).unwrap_or(key),
        });
        pull(cx, &response, knob, f32::from(to) / 127.0, slot);
        draw::middle(ui, pos2(x(key).clamp(54.0, 586.0), y + 20.0), &key_text(key.into()), Type::SUBLABEL, skin.ink);
    }
    let middle = pos2(at.center().x, y + 20.0);
    draw::middle(ui, middle, "OTHER KEYS ARE NOT HEARD HERE", Type::SUBLABEL, skin.ink_3());

    let at = draw::rect(624.0, 196.0, 276.0, 190.0);
    draw::well(ui, at, 8, 6);
    let inner = at.shrink(14.0);
    let curve = |curve: f64| (0..61_u8).map(move |i| bend(f64::from(i) / 60.0, curve) as f32);
    draw::curve(ui, inner, curve(0.0), 1.0, skin.ink_off());
    draw::curve(ui, inner, curve(values.at("k4").into()), 2.2, skin.ink);
    let loud = cx.now.outputs[slot][1].clamp(0.0, 1.0);
    if loud > 0.0 {
        // The velocity that has led to this.
        let of = |x: f32| bend(x.into(), values.at("k4").into()) as f32;
        let x = (0..=100).map(|i| i as f32 / 100.0).find(|x| of(*x) >= loud).unwrap_or(1.0);
        ui.painter().circle_filled(pos2(inner.left() + x * inner.width(), height(inner, loud)), 5.0, skin.accent);
    }
    draw::left(ui, at.min + vec2(10.0, 14.0), "VELOCITY", Type::SUBLABEL, skin.ink_2());
    draw::right(ui, at.max - vec2(10.0, 12.0), "PLAYED →", Type::SUBLABEL, skin.ink_3());

    let range = values.at("k3");
    let rows = [("BEND", Controller::Bend), ("PRESSURE", Controller::Pressure), ("MOD WHEEL", Controller::Cc(1))];
    for (i, (name, controller)) in rows.into_iter().enumerate() {
        let (y, value) = (408.0 + 32.0 * i as f32, cx.now.controller(controller));
        draw::left(ui, pos2(624.0, y), name, Type::SUBLABEL, skin.ink_2());
        let (x0, x1) = (724.0, 836.0);
        draw::rule(ui, [x0, x1], y, skin.line_hi());
        let bends = controller == Controller::Bend;
        let (zero, part) = if bends { (0.5, f32::midpoint(value, 1.0)) } else { (0.0, value) };
        let [from, to] = [zero, part].map(|x| pos2(x0 + x.clamp(0.0, 1.0) * (x1 - x0), y));
        ui.painter().line_segment([from, to], Stroke::new(3.0_f32, skin.ink));
        ui.painter().circle_filled(to, 4.5, skin.ink);
        let text = if bends { format!("{:+.1} ST", value * range) } else { format!("{:.0} %", value * 100.0) };
        draw::right(ui, pos2(900.0, y), &text, Type::SUBLABEL, skin.ink);
    }
    draw::left(ui, pos2(624.0, 510.0), "SUSTAIN", Type::SUBLABEL, skin.ink_2());
    pick(ui, st, module, draw::rect(724.0, 497.0, 112.0, 26.0), "sustain");
    let down = values.at("sustain") > 0.5 && cx.now.controllers[64] > 0.5;
    draw::right(ui, pos2(900.0, 510.0), if down { "DOWN" } else { "UP" }, Type::SUBLABEL, skin.ink);
}

pub fn tools(ui: &mut Ui, cx: &Cx, st: &mut State) {
    let on = matches!(st.look.learn, Some(Learn::Range { .. }));
    if tool(ui, "LEARN RANGE", on) {
        st.look.learn = (!on).then_some(Learn::Range { slot: st.slot, low: None, before: cx.now.keys });
        if !on {
            st.say(ui, "PRESS THE LOWEST KEY");
        }
    }
    if tool(ui, "RELEASE ALL", false) {
        cx.params.shared.restart(st.slot);
    }
}
