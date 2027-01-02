//! CHAOS: three bodies on their way, and the values that they make.

use egui::{Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{BODIES, OUTPUTS, Slot, orbits};

use super::{
    super::{module::ruler, names},
    Cx, L, State, Values, draw, has_clock, heard, heard_patch, lane, played, since, write,
};

/// Points of the way that lies behind, and of the one ahead.
const BACK: usize = 150;
const AHEAD: usize = 90;
/// Without a phrase, everything begins anew after so many lengths of RATE.
const LONGEST: f64 = 64.0;

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin, values) = (st.slot, cx.skin, Values(module));
    let bar = cx.now.bar.max(0.25);
    let moved = heard(cx, module, slot);
    let length = Values(&moved).beats("k1", bar);
    let whole = values.phrase(bar).unwrap_or(f64::INFINITY).min(LONGEST * length);
    let beat = if has_clock(cx, slot) { 0.0 } else { since(cx, module).rem_euclid(whole) };
    let by = length / 100.0;
    let back = ((beat / by) as usize).min(BACK);
    let beats = (0..=back + AHEAD).map(|i| (beat + (i as f64 - back as f64) * by).max(0.0));
    let way = orbits(&heard_patch(cx, module, slot), slot, bar, cx.now.section, beats);

    let at = draw::rect(L, 196.0, 348.0, 348.0);
    draw::well(ui, at, 8, 8);
    let center = at.center();
    let place = |p: [f32; 2]| center + vec2(p[0], -p[1]).clamp(vec2(-1.0, -1.0), vec2(1.0, 1.0)) * 158.0;
    for (from, to) in [(vec2(-5.0, 0.0), vec2(5.0, 0.0)), (vec2(0.0, -5.0), vec2(0.0, 5.0))] {
        ui.painter().line_segment([center + from, center + to], Stroke::new(1.0_f32, skin.ink_3()));
    }
    if way.len() > back {
        for body in 0..BODIES {
            let ahead: Vec<_> = way[back..].iter().map(|p| place(p[body])).collect();
            ui.painter().extend(Shape::dashed_line(&ahead, Stroke::new(1.2_f32, skin.ink_3()), 5.0, 5.0));
            for (i, pair) in way[..=back].windows(2).enumerate() {
                let part = (i + BACK - back) as f32 / BACK as f32;
                let stroke = Stroke::new(1.0 + 1.2 * part, skin.mix(0.12 + 0.75 * part));
                ui.painter().line_segment([place(pair[0][body]), place(pair[1][body])], stroke);
            }
        }
        for (body, name) in ["A", "B", "C"].into_iter().enumerate() {
            let p = place(way[back][body]);
            let radius = [10.0, 8.0, 6.5][body];
            let id = ui.scope_id().with(("body", body));
            let response = ui.interact(Rect::from_center_size(p, vec2(26.0, 26.0)), id, Sense::click_and_drag());
            ui.painter().circle_filled(p, radius, skin.accent);
            if response.hovered() || response.dragged() {
                ui.painter().circle_stroke(p, radius + 4.0, Stroke::new(1.0_f32, skin.accent));
            }
            draw::left(ui, p + vec2(15.0, -11.0), name, Type::SUBLABEL, skin.ink);
            // Another start leads to another way.
            let by = response.drag_delta() / 158.0;
            if response.double_clicked() {
                write(cx, slot, [values.with_each("x", body, 0.0), values.with_each("y", body, 0.0)]);
            } else if response.dragged() && by != vec2(0.0, 0.0) {
                let to = |id, by: f32| values.with_each(id, body, (values.each(id, body) + by).clamp(-1.0, 1.0));
                write(cx, slot, [to("x", by.x), to("y", -by.y)]);
            }
        }
    }
    let hint = pos2(at.left() + 10.0, at.bottom() - 14.0);
    draw::left(ui, hint, "DASHED: NEXT · DRAG A BODY: NEW START", Type::SUBLABEL, skin.ink_3());

    let seen = played(cx, st, module);
    for output in 0..OUTPUTS {
        let at = draw::rect(440.0, 196.0 + 78.0 * output as f32, 460.0, 72.0);
        lane(ui, cx, at, &seen.lanes[output], seen.here);
        super::columns(ui, cx, at, 4, 4);
        draw::left(ui, pos2(408.0, at.center().y), names::LETTERS[output], Type::CAPTION, skin.ink);
        if output == OUTPUTS - 1 {
            ruler(ui, cx, at.translate(vec2(-4.0, 22.0)), seen.stretch);
        }
    }
    let text =
        if values.phrase(bar).is_some() { "THE ORBITS START ANEW WITH EACH PHRASE" } else { "D: HOW CLOSE THEY ARE" };
    draw::left(ui, pos2(440.0, 538.0), text, Type::SUBLABEL, skin.ink_2());
}
