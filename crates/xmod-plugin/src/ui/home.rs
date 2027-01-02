//! HOME: all modules at a glance, the macros, and what concerns everything.

use egui::{Rect, Sense, Ui, pos2, vec2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{ALL, Kind, MACROS, OUTPUTS, RouteTo, SLOTS, Slot, Span};

use super::{Cx, L, MODULE, Named, R, State, draw, module, names, scopes};

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State) {
    for slot in 0..SLOTS {
        let (w, h, gap) = (291.0, 122.0, 12.0);
        let (column, row) = ((slot % 4) as f32, (slot / 4) as f32);
        card(ui, cx, st, slot, draw::rect(L + column * (w + gap), 84.0 + row * (h + gap), w, h));
    }
    draw::rule(ui, [L, R], 632.0, cx.skin.line());
    for i in 0..MACROS {
        let top = pos2(L + 60.0 + 132.0 * i as f32, 656.0);
        let to = RouteTo::Macro(i as u8);
        let base = cx.patch.macros[i];
        let moved = module::moved(cx, &to, base, None);
        let (number, name) = (format!("MACRO {}", i + 1), cx.patch.macro_names[i].clone());
        let place = Rect::from_center_size(top + vec2(0.0, 28.0 + 88.0 + 20.0), vec2(124.0, 26.0));
        let renamed = st.rename.as_ref().is_some_and(|(named, _)| *named == Named::Macro(i));
        let label = if renamed { "" } else { &name };
        let param = &cx.params.macros[i].value;
        let span = Span::Percent(100.0);
        draw::knob(
            ui,
            cx,
            st,
            top,
            param,
            draw::Dial { number: &number, label, span, start: 0.0, moved, target: to.clone() },
        );
        draw::name(ui, cx, st, place, Named::Macro(i), &name, Type::CAPTION);
        module::mover(ui, cx, st, pos2(top.x, 814.0), &to);
    }
    let rows: [&[&str]; 2] = [&["key", "scale", "swing"], &["seed", "new_seed"]];
    for (row, ids) in rows.into_iter().enumerate() {
        draw::place(ui, draw::rect(640.0, 690.0 + 60.0 * row as f32, R - 640.0, 30.0), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 30.0;
                for id in ids {
                    let Some(index) = ALL.find(id) else { continue };
                    let Some((param, _)) = ALL.get(index) else { continue };
                    let before = ui.cursor().min;
                    if let Some(x) = draw::stepper(ui, param.name, param.span, cx.patch.all[index], *id) {
                        cx.edit(|patch| patch.all[index] = x);
                    }
                    let place = Rect::from_min_max(before, pos2(ui.cursor().min.x - 30.0, before.y + 30.0));
                    st.targets.push((place, RouteTo::All((*id).to_owned())));
                }
            });
        });
    }
}

fn card(ui: &mut Ui, cx: &Cx, st: &mut State, slot: usize, at: Rect) {
    let response = ui.interact(at, ui.scope_id().with(("card", slot)), Sense::click());
    let skin = cx.skin;
    let number = (slot + 1).to_string();
    let Some(module) = cx.slot(slot) else {
        let ink = if response.hovered() { skin.ink } else { skin.ink_3() };
        draw::outline(ui, at, if response.hovered() { skin.line_hi() } else { skin.line() });
        draw::left(ui, at.min + vec2(14.0, 18.0), &number, Type::SUBLABEL, skin.ink_3());
        draw::middle(ui, at.center(), "+ MODULE", Type::CAPTION, ink);
        if response.clicked() {
            add(st, slot, Rect::from_center_size(at.center(), vec2(90.0, 20.0)));
        }
        return;
    };
    if response.clicked() {
        st.slot = slot;
    }
    if response.double_clicked() {
        (st.slot, st.tab) = (slot, MODULE);
    }
    let edge = if st.slot == slot {
        skin.accent
    } else if response.hovered() {
        skin.ink_3()
    } else {
        skin.line_hi()
    };
    draw::outline(ui, at, edge);
    let x = draw::left(ui, at.min + vec2(14.0, 18.0), &number, Type::SUBLABEL, skin.ink_2());
    draw::left(ui, pos2(x + 10.0, at.top() + 18.0), &module.name.to_uppercase(), Type::CAPTION, skin.ink);
    draw::right(ui, pos2(at.right() - 12.0, at.top() + 18.0), module.kind.name(), Type::SUBLABEL, skin.ink_2());
    let display = Rect::from_min_max(at.min + vec2(14.0, 36.0), at.max - vec2(14.0, 34.0));
    scopes::mini(ui, cx, &mut st.scopes, slot, display);

    let mut targets: Vec<String> = (0..OUTPUTS)
        .flat_map(|output| names::targets(&cx.patch, &cx.links, slot, output))
        .map(|(name, _)| name)
        .collect();
    targets.extend(module::listeners(cx, slot));
    let low = at.bottom() - 16.0;
    if let Some(first) = targets.first() {
        let text = draw::clip(ui, &format!("→ {first}"), Type::SUBLABEL, at.width() - 60.0);
        draw::left(ui, pos2(at.left() + 14.0, low), &text, Type::SUBLABEL, skin.ink_2());
        if targets.len() > 1 {
            let more = format!("+{}", targets.len() - 1);
            draw::right(ui, pos2(at.right() - 12.0, low), &more, Type::SUBLABEL, skin.ink_2());
        }
    } else {
        draw::left(ui, pos2(at.left() + 14.0, low), "NOT USED", Type::SUBLABEL, skin.ink_off());
    }
}

/// Opens the list of modules for an empty slot.
pub fn add(st: &mut State, slot: usize, at: Rect) {
    let items = Kind::ALL.iter().map(|kind| kind.name().to_owned()).collect();
    st.open(
        at,
        items,
        None,
        Box::new(move |cx, st, i| {
            cx.edit(|patch| patch.slots[slot] = Some(Slot::new(Kind::ALL[i])));
            (st.slot, st.tab) = (slot, MODULE);
        }),
    );
}
