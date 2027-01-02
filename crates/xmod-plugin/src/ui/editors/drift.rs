//! DRIFT: four lines that wander, as far as they have come and as they will go on.

use egui::{Stroke, Ui, pos2, vec2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{OUTPUTS, Slot};

use super::{
    super::{module::ruler, names::LETTERS},
    Cx, L, State, columns, dashes, draw, height, now, played,
};

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let skin = cx.skin;
    let seen = played(cx, st, module);
    let here = seen.here.unwrap_or(1.0);
    let at = draw::rect(L, 196.0, 482.0, 324.0);
    draw::well(ui, at, 8, 8);
    columns(ui, cx, at, 8, 4);
    dashes(ui, at, at.center().y, skin.line_hi());
    let inner = at.shrink2(vec2(0.0, 14.0));
    for output in (0..OUTPUTS).rev() {
        let lane = &seen.lanes[output];
        if output == 0 {
            super::line(ui, cx, inner, lane, seen.here, 2.2);
        } else {
            let split = ((here * lane.len() as f32) as usize).clamp(1, lane.len());
            draw::curve(ui, inner, lane.iter().copied(), 1.0, skin.ink_off());
            let past = inner.with_max_x(inner.left() + inner.width() * split as f32 / lane.len() as f32);
            draw::curve(ui, past, lane[..split].iter().copied(), 1.2, skin.ink_3());
        }
    }
    let value = |output: usize, x: f32| {
        let lane = &seen.lanes[output];
        lane.get(((x * lane.len() as f32) as usize).min(lane.len().saturating_sub(1))).copied().unwrap_or(0.5)
    };
    if let Some(x) = seen.here {
        now(ui, cx, at, x);
        for output in (0..OUTPUTS).rev() {
            let ink = if output == 0 { skin.accent } else { skin.ink_2() };
            ui.painter().circle_filled(pos2(at.left() + x * at.width(), height(inner, value(output, x))), 4.5, ink);
        }
    }
    ruler(ui, cx, at, seen.stretch);
    // The names at the right end, kept apart.
    let mut ends: Vec<(f32, usize)> = (0..OUTPUTS).map(|i| (height(inner, value(i, 1.0)), i)).collect();
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut last = f32::MIN;
    for (y, output) in ends {
        last = y.max(last + 14.0);
        let ink = if output == 0 { skin.ink } else { skin.ink_2() };
        draw::left(ui, pos2(at.right() + 8.0, last), LETTERS[output], Type::SUBLABEL, ink);
    }

    // Each pair as a place in a field.
    for (i, (across, up, name)) in [(0, 1, "A × B"), (2, 3, "C × D")].into_iter().enumerate() {
        let field = draw::rect(560.0 + 176.0 * i as f32, 196.0, 164.0, 164.0);
        draw::well(ui, field, 8, 8);
        ui.painter().vline(field.center().x, field.y_range(), Stroke::new(1.0_f32, skin.line()));
        draw::rule(ui, [field.left(), field.right()], field.center().y, skin.line());
        let inner = field.shrink(10.0);
        let place = |x: f32| pos2(inner.left() + value(across, x) * inner.width(), height(inner, value(up, x)));
        for j in 0..90 {
            let x = here * j as f32 / 90.0;
            let ink = skin.mix(0.12 + 0.75 * j as f32 / 90.0);
            ui.painter().line_segment([place(x), place(x + here / 90.0)], Stroke::new(1.6_f32, ink));
        }
        ui.painter().circle_filled(place(here), 5.0, skin.accent);
        draw::left(ui, field.min + vec2(8.0, 13.0), name, Type::SUBLABEL, skin.ink_2());
    }

    let (x0, x1) = (590.0, 840.0);
    for (output, letter) in LETTERS.into_iter().enumerate() {
        let y = 390.0 + 34.0 * output as f32;
        draw::left(ui, pos2(560.0, y), letter, Type::SUBLABEL, skin.ink);
        draw::rule(ui, [x0, x1], y, skin.line_hi());
        let value = cx.now.outputs[st.slot][output];
        let bipolar = module.kind.is_bipolar(output, &module.values);
        let part = if bipolar { f32::midpoint(value, 1.0) } else { value };
        let zero = if bipolar { f32::midpoint(x0, x1) } else { x0 };
        let x = x0 + part.clamp(0.0, 1.0) * (x1 - x0);
        ui.painter().line_segment([pos2(zero, y), pos2(x, y)], Stroke::new(3.0_f32, skin.ink));
        ui.painter().circle_filled(pos2(x, y), 4.5, if output == 0 { skin.accent } else { skin.ink });
        let text = if bipolar { format!("{:+.0}", value * 100.0) } else { format!("{:.0}", value * 100.0) };
        draw::right(ui, pos2(900.0, y), &text, Type::SUBLABEL, skin.ink);
    }
    draw::left(ui, pos2(560.0, 532.0), "PULL DRAWS THEM TO THE MIDDLE", Type::SUBLABEL, skin.ink_3());
}
