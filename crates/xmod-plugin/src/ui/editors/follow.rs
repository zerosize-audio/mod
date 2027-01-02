//! FOLLOW: what it hears, when that is loud enough, and which part of it counts.

use egui::{Rect, Stroke, Ui, pos2, vec2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{BANDS, Slot, band_hertz};

use super::{Cx, L, Learn, State, Values, dashes, draw, height, history, pull, tool};

/// The knobs that the display turns.
const LOW: usize = 3;
const HIGH: usize = 4;
const THRESHOLD: usize = 5;

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin, beats) = (st.slot, cx.skin, cx.now.bar.max(0.25));
    let values = Values(module);
    let at = draw::rect(L, 196.0, 860.0, 176.0);
    draw::well(ui, at, 32, 6);
    let inner = at.shrink2(vec2(0.0, 10.0));
    for (x, moment) in st.past.last(beats) {
        let x = at.left() + x * at.width();
        let y = height(inner, moment.loud[slot]);
        ui.painter().vline(x, y..=at.bottom(), Stroke::new(2.0_f32, skin.ink_off()));
    }
    history(ui, st, inner, beats, |m| m.outputs[slot][0], 2.2, skin.ink);
    draw::left(ui, at.min + vec2(10.0, 14.0), "INPUT AND LEVEL", Type::SUBLABEL, skin.ink_2());
    draw::right(ui, pos2(at.right() - 10.0, at.top() + 14.0), "LAST BAR", Type::SUBLABEL, skin.ink_3());
    let y = height(inner, module.values[THRESHOLD]);
    dashes(ui, at, y, skin.ink_2());
    let text = format!("THRESHOLD {}", values.text("k6"));
    draw::left(
        ui,
        pos2(at.left() + 10.0, if y < at.top() + 40.0 { y + 12.0 } else { y - 12.0 }),
        &text,
        Type::SUBLABEL,
        skin.ink_2(),
    );
    let response = draw::node(ui, pos2(at.right() - 10.0, y), ("threshold", slot));
    if let Some(p) = response.interact_pointer_pos() {
        pull(cx, &response, THRESHOLD, (inner.bottom() - p.y) / inner.height(), slot);
    } else {
        pull(cx, &response, THRESHOLD, module.values[THRESHOLD], slot);
    }
    if cx.now.sounds[slot].is_none_or(|sound| sound.level < -90.0) {
        let text = if values.at("from") < 0.5 { "NOTHING AT THE SIDECHAIN INPUT" } else { "NOTHING FROM XMOD" };
        draw::middle(ui, at.center(), text, Type::SUBLABEL, skin.ink_3());
    }

    for (row, name) in ["GATE", "ONSET"].into_iter().enumerate() {
        let lane = draw::rect(L, 380.0 + 24.0 * row as f32, 860.0, 20.0);
        ui.painter().rect_filled(lane, 2, skin.well());
        let mut last: Option<(f32, u32)> = None;
        for (x, moment) in st.past.last(beats) {
            let x = lane.left() + x * lane.width();
            let (from, count) = last.unwrap_or((x, moment.onsets[slot]));
            if row == 0 && moment.outputs[slot][1] > 0.5 {
                let bar = Rect::from_min_max(pos2(from, lane.top() + 5.0), pos2(x + 0.5, lane.bottom() - 5.0));
                ui.painter().rect_filled(bar, 0, skin.ink);
            } else if row == 1 && moment.onsets[slot] != count {
                ui.painter().rect_filled(draw::rect(x, lane.top() + 3.0, 3.0, 14.0), 0, skin.ink);
            }
            last = Some((x, moment.onsets[slot]));
        }
        let back = draw::rect(lane.left(), lane.top(), if row == 0 { 54.0 } else { 62.0 }, lane.height());
        ui.painter().rect_filled(back, 2, skin.well());
        draw::left(ui, pos2(lane.left() + 10.0, lane.center().y), name, Type::SUBLABEL, skin.ink_2());
    }

    let at = draw::rect(L, 436.0, 860.0, 108.0);
    draw::well(ui, at, 32, 4);
    let [low, high] = [LOW, HIGH].map(|knob| module.values[knob]);
    let x = |part: f32| at.left() + part * at.width();
    ui.painter().rect_filled(Rect::from_x_y_ranges(x(low)..=x(high.max(low)), at.y_range()), 0, skin.press());
    let bands = cx.now.sounds[slot].map_or([0.0; BANDS], |sound| sound.bands);
    for (i, strong) in bands.into_iter().enumerate() {
        let inside = (low..=high).contains(&((i as f32 + 0.5) / BANDS as f32));
        let tall = strong * (at.height() - 12.0);
        let bar =
            draw::rect(x(i as f32 / BANDS as f32) + 2.0, at.bottom() - tall, at.width() / BANDS as f32 - 4.0, tall);
        ui.painter().rect_filled(bar, 0, if inside { skin.ink } else { skin.ink_off() });
    }
    let loudest = (0..BANDS).max_by(|a, b| bands[*a].total_cmp(&bands[*b])).filter(|i| bands[*i] > 0.1);
    let strongest = loudest.map_or_else(String::new, |i| format!(" · MOST AT {:.0} HZ", band_hertz(i)));
    let text = format!("BAND THAT IS LISTENED TO{strongest}");
    draw::middle(ui, pos2(at.center().x, at.top() + 16.0), &text, Type::SUBLABEL, skin.ink_2());
    for (knob, part, id) in [(LOW, low, "k4"), (HIGH, high, "k5")] {
        ui.painter().vline(x(part), at.y_range(), Stroke::new(1.2_f32, skin.ink_2()));
        let place =
            pos2(x(part).clamp(at.left() + 6.0, at.right() - 6.0), at.top() + if knob == LOW { 16.0 } else { 38.0 });
        let response = draw::node(ui, place, ("cut", knob));
        let to = response.interact_pointer_pos().map_or(part, |p| (p.x - at.left()) / at.width());
        pull(cx, &response, knob, to, slot);
        let text = values.text(id);
        if part < 0.8 {
            draw::left(ui, place + vec2(14.0, 0.0), &text, Type::SUBLABEL, skin.ink);
        } else {
            draw::right(ui, place - vec2(14.0, 0.0), &text, Type::SUBLABEL, skin.ink);
        }
    }
}

pub fn tools(ui: &mut Ui, _: &Cx, st: &mut State, _: &Slot) {
    let on = matches!(st.look.learn, Some(Learn::Level { .. }));
    if tool(ui, "LEARN LEVEL", on) {
        st.look.learn = (!on).then(|| Learn::level(ui, st.slot));
        if !on {
            st.say(ui, "LISTENING FOR FOUR SECONDS");
        }
    }
}
