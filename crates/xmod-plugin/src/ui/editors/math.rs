//! MATH: what goes in, and what becomes of it.

use egui::{Stroke, Ui, pos2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{OUTPUTS, RouteTo, Slot};

use super::{
    super::{module::listen, names},
    Cx, L, State, Values, draw, incoming, lane, line, now, played, tool,
};

const SOURCES: [&str; 4] = ["sample", "sample2", "sample3", "sample4"];

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin, values) = (st.slot, cx.skin, Values(module));
    let seen = played(cx, st, module);
    let inputs = SOURCES.map(|id| RouteTo::Slot(slot as u8, id.to_owned()));
    // What each input hears, if that is known ahead.
    let heard: [Option<Vec<f32>>; 4] = std::array::from_fn(|i| {
        let level = cx.now.heard[slot][i];
        incoming(cx, st, &inputs[i]).map(|lane| lane.into_iter().map(|y| level * y).collect())
    });
    draw::left(ui, pos2(L, 204.0), "GOES IN", Type::SUBLABEL, skin.ink_2());
    draw::left(ui, pos2(510.0, 204.0), "COMES OUT", Type::SUBLABEL, skin.ink_2());
    let upright = |lane: &[f32]| lane.iter().map(|y| f32::midpoint(*y, 1.0)).collect::<Vec<_>>();
    let bus = L + 434.0;
    for (i, to) in inputs.iter().enumerate() {
        let y = 220.0 + 82.0 * i as f32;
        draw::left(ui, pos2(L, y + 15.0), &(i + 1).to_string(), Type::CAPTION, skin.ink);
        let movers = names::movers(&cx.patch, &cx.links, to);
        let text = match movers.as_slice() {
            [] => "NOTHING".to_owned(),
            [(name, ..)] => name.clone(),
            [(name, ..), rest @ ..] => format!("{name} +{}", rest.len()),
        };
        let field = draw::rect(L + 24.0, y, 142.0, 28.0);
        if draw::field(ui, field, &text, ("source", i)) {
            listen(cx, st, field, to.clone(), None, Some("NOTHING".to_owned()));
        }
        st.targets.push((field, to.clone()));
        let level = format!("× {:.2}", values.at(&format!("k{}", i + 1)));
        draw::left(ui, pos2(L + 24.0, y + 46.0), &level, Type::SUBLABEL, skin.ink_2());
        let at = draw::rect(L + 180.0, y, 230.0, 72.0);
        match &heard[i] {
            Some(heard) => lane(ui, cx, at, &upright(heard), seen.here),
            None => draw::well(ui, at, 16, 2),
        }
        let ink = if movers.is_empty() { skin.line() } else { skin.ink_2() };
        ui.painter().hline(at.right() + 4.0..=bus, at.center().y, Stroke::new(1.2_f32, ink));
    }
    ui.painter().vline(bus, 256.0..=502.0, Stroke::new(1.2_f32, skin.ink_2()));

    let used: Vec<String> = (0..4)
        .filter(|i| !names::movers(&cx.patch, &cx.links, &inputs[*i]).is_empty())
        .map(|i| (i + 1).to_string())
        .collect();
    let joined = |sign: &str| if used.is_empty() { "NOTHING".to_owned() } else { used.join(sign) };
    let words = [joined(" + "), joined(" × "), values.text("choice"), values.text("compare")];
    for output in 0..OUTPUTS {
        let y = 220.0 + 82.0 * output as f32;
        let at = draw::rect(598.0, y, 302.0, 72.0);
        ui.painter().hline(bus..=bus + 20.0, at.center().y, Stroke::new(1.2_f32, skin.ink_2()));
        draw::left(ui, pos2(510.0, y + 15.0), names::LETTERS[output], Type::CAPTION, skin.ink);
        let text = draw::clip(ui, &words[output], Type::SUBLABEL, 86.0);
        draw::left(ui, pos2(510.0, y + 46.0), &text, Type::SUBLABEL, skin.ink_2());
        draw::well(ui, at, 16, 2);
        let inner = at.shrink2(egui::vec2(0.0, 7.0));
        if output == 2 {
            for heard in heard.iter().flatten() {
                draw::curve(ui, inner, upright(heard).into_iter(), 1.0, skin.ink_off());
            }
        }
        if let Some(x) = seen.here {
            now(ui, cx, at, x);
        }
        line(ui, cx, inner, &seen.lanes[output], seen.here, 1.8);
    }
}

pub fn tools(ui: &mut Ui, cx: &Cx, st: &mut State) {
    if !tool(ui, "SWAP 1 2", false) {
        return;
    }
    let slot = st.slot;
    let [one, two] = [0, 1].map(|i| RouteTo::Slot(slot as u8, SOURCES[i].to_owned()));
    cx.edit(|patch| {
        for route in &mut patch.routes {
            if route.to == one {
                route.to = two.clone();
            } else if route.to == two {
                route.to = one.clone();
            }
        }
        if let Some(module) = &mut patch.slots[slot] {
            module.values.swap(0, 1);
        }
    });
}
