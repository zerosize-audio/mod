//! DIVIDE: gates that come every so many steps of a clock.

use egui::{Rect, Stroke, Ui, pos2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{OUTPUTS, Slot};

use super::{Cx, L, State, Values, draw, pick, played};

/// `/3` as it is said.
fn said(ratio: &str) -> String {
    let ending = |n: u32| match (n % 10, n % 100) {
        (_, 11..=13) => "TH",
        (1, _) => "ST",
        (2, _) => "ND",
        (3, _) => "RD",
        _ => "TH",
    };
    match (ratio.strip_prefix('/').map(str::parse::<u32>), ratio) {
        (Some(Ok(1)), _) => "EVERY ONE".to_owned(),
        (Some(Ok(2)), _) => "EVERY OTHER".to_owned(),
        (Some(Ok(n)), _) => format!("EVERY {n}{}", ending(n)),
        (_, "x2") => "TWICE".to_owned(),
        (_, other) => format!("{} TIMES", other.trim_start_matches('x')),
    }
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (skin, values) = (cx.skin, Values(module));
    let seen = played(cx, st, module);
    let (left, width) = (300.0, 600.0);
    let step = values.beats("step", cx.now.bar.max(0.25));
    let count = (seen.stretch.beats / step).round().max(1.0) as usize;
    let small = width / count as f32;
    let here = seen.here.map(|x| x * count as f32);

    let clock = draw::rect(left, 196.0, width, 36.0);
    ui.painter().rect_filled(clock, 3, skin.well());
    let text = format!("CLOCK {}", values.text("step"));
    draw::left(ui, pos2(L, 214.0), &text, Type::SUBLABEL, skin.ink_2());
    for i in 0..count {
        let pulse = draw::rect(clock.left() + small * i as f32 + 1.0, clock.top() + 10.0, small * 0.45, 16.0);
        let ink = match here {
            Some(here) if here as usize == i => skin.accent,
            Some(here) if here < i as f32 => skin.ink_off(),
            _ => skin.ink_2(),
        };
        ui.painter().rect_filled(pulse, 0, ink);
    }
    for (name, x) in [("WIDTH", 128.0), ("JOINED WITH", 203.0)] {
        draw::left(ui, pos2(x, 248.0), name, Type::SUBLABEL, skin.ink_2());
    }
    for output in 0..OUTPUTS {
        let y = 262.0 + 71.0 * output as f32;
        let at = draw::rect(left, y, width, 64.0);
        ui.painter().rect_filled(at, 3, skin.well());
        draw::left(ui, pos2(L, y + 20.0), &(output + 1).to_string(), Type::CAPTION, skin.ink);
        let text = said(&values.text(&format!("k{}", output + 1)));
        draw::left(ui, pos2(L, y + 50.0), &text, Type::SUBLABEL, skin.ink_2());
        pick(ui, st, module, draw::rect(128.0, y + 6.0, 72.0, 28.0), &format!("w{}", output + 1));
        pick(ui, st, module, draw::rect(208.0, y + 6.0, 84.0, 28.0), &format!("j{}", output + 1));
        for i in (4..count).step_by(4) {
            let x = at.left() + small * i as f32;
            let ink = if i % 16 == 0 { skin.line_hi() } else { skin.line() };
            ui.painter().vline(x, at.y_range(), Stroke::new(1.0_f32, ink));
        }
        // Each stretch in which the gate is high.
        let lane = &seen.lanes[output];
        let mut from = None;
        for i in 0..=lane.len() {
            match (from, lane.get(i).is_some_and(|y| *y > 0.5)) {
                (None, true) => from = Some(i),
                (Some(start), false) => {
                    let x = [start, i].map(|i| at.left() + width * i as f32 / lane.len() as f32);
                    let ink = match seen.here.map(|here| at.left() + here * width) {
                        Some(here) if (x[0]..x[1]).contains(&here) => skin.accent,
                        Some(here) if x[0] > here => skin.ink_3(),
                        _ => skin.ink,
                    };
                    let bar = Rect::from_min_max(pos2(x[0], y + 14.0), pos2((x[1] - 1.0).max(x[0] + 1.5), y + 50.0));
                    ui.painter().rect_filled(bar, 1, ink);
                    from = None;
                }
                _ => {}
            }
        }
    }
    if let Some(x) = seen.here {
        ui.painter().vline(left + x * width, 196.0..=539.0, Stroke::new(1.5_f32, skin.accent));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ratios_are_said() {
        let said = ["/1", "/2", "/3", "/12", "/32", "x2", "x3"].map(super::said);
        assert_eq!(said, ["EVERY ONE", "EVERY OTHER", "EVERY 3RD", "EVERY 12TH", "EVERY 32ND", "TWICE", "3 TIMES"]);
    }
}
