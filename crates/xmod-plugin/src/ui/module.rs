//! MODULE: everything about one slot. The frame is the same for all; the display is what differs.

use egui::{Rect, Sense, Stroke, Ui, pos2, vec2};
use zerosize_ui::{Button, Label, Type, tracked_width};
use zerosize_xmod_modules::{Input, KNOBS, Kind, NotesFrom, OUTPUTS, Route, RouteFrom, RouteTo, SLOTS, Slot, Span};

use crate::seat::{input_name, knob_name};

use super::{
    Cx, L, MATRIX, MODULE, Named, R, State, base, draw,
    editors::{self, DISPLAY, now},
    home, matrix, names,
    scopes::{self, Envelope},
};

/// The column with the inputs and outputs.
const SIDE: f32 = 940.0;

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State) {
    strip(ui, cx, st);
    let slot = st.slot;
    let Some(module) = cx.slot(slot) else {
        let at = Rect::from_center_size(pos2(f32::midpoint(L, R), 440.0), vec2(200.0, 44.0));
        draw::middle(
            ui,
            at.center() - vec2(0.0, 50.0),
            &format!("SLOT {} IS EMPTY", slot + 1),
            Type::CAPTION,
            cx.skin.ink_2(),
        );
        if draw::place(ui, at, |ui| ui.add(Button::new("+ MODULE").width(200.0))).clicked() {
            home::add(st, slot, at);
        }
        return;
    };
    title(ui, cx, st, module);
    match module.kind {
        Kind::Lfo => lfo(ui, cx, st, module),
        Kind::Env => env(ui, cx, st, module),
        Kind::Hold => hold(ui, cx, st, module),
        _ => editors::show(ui, cx, st, module),
    }
    inputs(ui, cx, st, module);
    outputs(ui, cx, st, module);
    draw::rule(ui, [L, R], 570.0, cx.skin.line());
    knobs(ui, cx, st, module);
    buttons(ui, cx, st, module);
}

/// All slots in a row.
fn strip(ui: &mut Ui, cx: &Cx, st: &mut State) {
    for slot in 0..SLOTS {
        let at = draw::rect(L + slot as f32 * 75.4, 76.0, 69.0, 34.0);
        let response = ui.interact(at, ui.scope_id().with(("strip", slot)), Sense::click());
        // An output can be carried over to another module.
        let carried = st.carry.is_some() && ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| at.contains(p));
        if response.clicked() || carried && cx.slot(slot).is_some() {
            st.slot = slot;
        }
        let skin = cx.skin;
        let (selected, filled) = (st.slot == slot, cx.slot(slot).is_some());
        let edge = if response.hovered() { skin.line_hi() } else { skin.line() };
        draw::outline(ui, at, if selected { skin.accent } else { edge });
        let ink = match (selected, filled) {
            (true, _) => skin.ink,
            (_, true) => skin.ink_2(),
            _ => skin.ink_off(),
        };
        draw::left(ui, at.left_center() + vec2(8.0, 0.0), &(slot + 1).to_string(), Type::SUBLABEL, ink);
        let display = Rect::from_min_max(at.min + vec2(28.0, 9.0), at.max - vec2(7.0, 9.0));
        scopes::mini(ui, cx, &mut st.scopes, slot, display);
    }
}

/// The names of all modules.
const KINDS: [&str; Kind::ALL.len()] = {
    let mut names = [""; Kind::ALL.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = Kind::ALL[i].name();
        i += 1;
    }
    names
};

/// Settings that say what the module listens to, which have their places among the inputs.
const BESIDE: [&str; 2] = ["from", "starts"];

/// Settings that have their places among the buttons, or in the display.
const HIDDEN: [&str; 21] = [
    "phrase",
    "seed",
    "retrigger",
    "keep",
    "order",
    "sustain",
    "l1",
    "l2",
    "l3",
    "l4",
    "l5",
    "l6",
    "r1",
    "r2",
    "r3",
    "r4",
    "r5",
    "r6",
    "r7",
    "r8",
    "input",
];

fn title(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let slot = st.slot;
    let style = Type::TITLE.sized(38.0);
    // The settings beside it need their room.
    let id = ui.scope_id().with("width of the settings");
    let settings = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(0.0);
    let most = (SIDE - 60.0 - L - settings).clamp(150.0, 300.0);
    let width = tracked_width(ui.painter(), style, &module.name).clamp(120.0, most);
    let at = draw::rect(L, 126.0, width, 52.0);
    let what = Named::Slot(slot);
    if st.rename.as_ref().is_none_or(|(named, _)| *named != what) {
        draw::place(ui, at.with_max_x(R), |ui| {
            ui.add(Label::title(&draw::clip(ui, &module.name, style, width + 1.0)).style(style))
        });
    }
    draw::name(ui, cx, st, at, what, &module.name, style);
    let row = draw::rect((at.right() + 30.0).max(L + 190.0), 142.0, 690.0, 30.0);
    let end = draw::place(ui, row, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 22.0;
            let span = Span::Choice(&KINDS);
            let now = Kind::ALL.iter().position(|kind| *kind == module.kind).unwrap_or(0);
            if let Some(x) = draw::stepper(ui, "TYPE", span, span.from(now as f32), ("type", slot)) {
                let kind = Kind::ALL[span.at(x) as usize];
                cx.edit(|patch| {
                    if let Some(module) = &mut patch.slots[slot] {
                        let named = module.name != module.kind.name();
                        let name = if named { module.name.clone() } else { kind.name().to_owned() };
                        *module = Slot { name, notes: module.notes, ..Slot::new(kind) };
                    }
                });
            }
            let all = module.kind.table().single.iter().enumerate().skip(KNOBS);
            let shown = all.filter(|(_, param)| !HIDDEN.contains(&param.id) && !BESIDE.contains(&param.id));
            let shown: Vec<usize> = shown.map(|(index, _)| index).collect();
            for index in &shown {
                choice(ui, cx, st, module, *index, shown.len() < 3);
            }
            ui.min_rect().right()
        })
        .inner
    });
    ui.data_mut(|data| data.insert_temp(id, end - row.left()));
}

/// A stepper for one of the module's settings.
fn choice(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot, index: usize, lists: bool) {
    let (Some((param, _)), Some(span)) = (module.kind.table().get(index), module.kind.span(index, &module.values))
    else {
        return;
    };
    let slot = st.slot;
    let start = ui.cursor().min;
    if let Some(x) = draw::stepper_with(ui, param.name, span, module.values[index], (slot, param.id), lists) {
        set(cx, slot, index, x);
    }
    let place = Rect::from_min_max(start, pos2(ui.cursor().min.x - 22.0, start.y + 30.0));
    st.targets.push((place, RouteTo::Slot(slot as u8, param.id.to_owned())));
}

/// Changes a setting that is not a knob.
pub fn set(cx: &Cx, slot: usize, index: usize, x: f32) {
    cx.edit(|patch| {
        if let Some(value) = patch.slots[slot].as_mut().and_then(|module| module.values.get_mut(index)) {
            *value = x;
        }
    });
}

/// Turns a knob by the display: the host's parameter, as if it was the knob itself.
pub fn turn(cx: &Cx, response: &egui::Response, moves: &[(usize, f32)], slot: usize) {
    for (knob, by) in moves {
        let param = &cx.params.slots[slot].knobs[*knob].value;
        if response.drag_started() {
            cx.set.begin_set_parameter(param);
        }
        if *by != 0.0 && response.dragged() {
            cx.set.set_parameter(param, (param.value() + by).clamp(0.0, 1.0));
        }
        if response.drag_stopped() {
            cx.set.end_set_parameter(param);
        }
    }
}

fn section(ui: &Ui, cx: &Cx, y: f32, name: &str) {
    draw::left(ui, pos2(SIDE, y), name, Type::CAPTION, cx.skin.ink);
    draw::rule(ui, [SIDE, R], y + 14.0, cx.skin.line());
}

fn inputs(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let slot = st.slot;
    section(ui, cx, 142.0, "IN");
    let mut y = 142.0;
    for input in module.kind.inputs() {
        y += 32.0;
        let (name, id) = (input_name(module.kind, *input), input.id());
        let to = RouteTo::Slot(slot as u8, id.to_owned());
        draw::left(ui, pos2(SIDE, y), name, Type::SUBLABEL, cx.skin.ink_2());
        let at = draw::rect(SIDE + 100.0, y - 13.0, 200.0, 26.0);
        let movers = names::movers(&cx.patch, &cx.links, &to);
        let phrase = (*input == Input::Reset).then(|| module.kind.table().find("phrase")).flatten();
        let phrase = phrase.and_then(|index| Some((index, module.kind.span(index, &module.values)?)));
        let quiet = match (input, &phrase) {
            (_, Some((index, span))) if span.at(module.values[*index]) < 0.5 => "NEVER".to_owned(),
            (_, Some((index, span))) => format!("EVERY {}", span.text(module.values[*index])),
            (Input::Clock, _) if !matches!(module.kind, Kind::Env | Kind::Math) => "SONG".to_owned(),
            (Input::Sample, _) if module.kind == Kind::Hold => "NOISE".to_owned(),
            _ => "NOT USED".to_owned(),
        };
        let text = match movers.as_slice() {
            [] => quiet.clone(),
            [(name, ..)] => name.clone(),
            [(name, ..), rest @ ..] => format!("{name} +{}", rest.len()),
        };
        if draw::field(ui, at, &text, id) {
            listen(cx, st, at, to.clone(), phrase, if phrase.is_some() { None } else { Some(quiet) });
        }
        st.targets.push((at, to));
    }
    for param in module.kind.table().single.iter().filter(|param| BESIDE.contains(&param.id)) {
        y += 32.0;
        draw::left(ui, pos2(SIDE, y), param.name, Type::SUBLABEL, cx.skin.ink_2());
        editors::pick(ui, st, module, draw::rect(SIDE + 100.0, y - 13.0, 200.0, 26.0), param.id);
    }
    // What plays it.
    y += 32.0;
    draw::left(ui, pos2(SIDE, y), "NOTES", Type::SUBLABEL, cx.skin.ink_2());
    let at = draw::rect(SIDE + 100.0, y - 13.0, 200.0, 26.0);
    let players = (0..SLOTS).filter(|i| *i != slot && cx.slot(*i).is_some_and(|m| m.kind.plays()));
    let choices: Vec<NotesFrom> =
        [NotesFrom::Off, NotesFrom::Keys].into_iter().chain(players.map(|i| NotesFrom::Slot(i as u8))).collect();
    let name = |from: &NotesFrom| match from {
        NotesFrom::Off => "NOT USED".to_owned(),
        NotesFrom::Keys => "KEYS".to_owned(),
        NotesFrom::Slot(i) => {
            format!("{} {}", i + 1, cx.slot(usize::from(*i)).map_or("EMPTY".into(), |m| m.name.to_uppercase()))
        }
    };
    if draw::field(ui, at, &name(&module.notes), "notes") {
        let items = choices.iter().map(name).collect();
        let current = choices.iter().position(|from| *from == module.notes);
        let pick = move |cx: &Cx, _: &mut State, i: usize| {
            cx.edit(|patch| {
                if let Some(module) = &mut patch.slots[slot] {
                    module.notes = choices[i];
                }
            });
        };
        st.open(at, items, current, Box::new(pick));
    }
}

/// Opens the list of what an input can hear: how often it starts again by itself, or `quiet`, and all sources.
pub fn listen(cx: &Cx, st: &mut State, at: Rect, to: RouteTo, phrase: Option<(usize, Span)>, quiet: Option<String>) {
    let slot = st.slot;
    let phrases = phrase.and_then(|(_, span)| span.steps()).unwrap_or(0);
    let last = (phrases.max(2) - 1) as f32;
    let mut items: Vec<String> = quiet.into_iter().collect();
    if let Some((_, span)) = phrase {
        let name = |i| if i == 0 { "NEVER".to_owned() } else { format!("EVERY {}", span.text(i as f32 / last)) };
        items.extend((0..phrases).map(name));
    }
    let own = items.len();
    let sources: Vec<RouteFrom> = names::sources(&cx.patch);
    items.extend(sources.iter().map(|from| names::source(&cx.patch, *from)));
    let heard = cx.patch.routes.iter().find(|r| r.to == to).map(|r| r.from);
    let current = match heard {
        Some(from) => sources.iter().position(|s| *s == from).map(|i| own + i),
        None => Some(
            phrase.map_or(0, |(index, span)| cx.slot(slot).map_or(0, |module| span.at(module.values[index]) as usize)),
        ),
    };
    let pick = move |cx: &Cx, _: &mut State, i: usize| {
        cx.edit(|patch| {
            patch.routes.retain(|r| r.to != to);
            if let Some(from) = i.checked_sub(own) {
                patch.routes.push(Route::new(sources[from], to, 1.0));
            } else if let (Some((index, _)), Some(module)) = (phrase, &mut patch.slots[slot]) {
                module.values[index] = i as f32 / last;
            }
        });
    };
    st.open(at, items, current, Box::new(pick));
}

/// Who takes the notes of a slot.
pub fn listeners(cx: &Cx, slot: usize) -> Vec<String> {
    let port = format!("slot{}.notes", slot + 1);
    let there = cx.links.iter().filter(|l| l.out && l.port == port).map(|l| l.other.clone());
    let here = (0..SLOTS).filter(|i| cx.slot(*i).is_some_and(|m| m.notes == NotesFrom::Slot(slot as u8)));
    there.chain(here.map(|i| format!("{} · NOTES", i + 1))).collect()
}

fn outputs(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin) = (st.slot, cx.skin);
    let beside = module.kind.table().single.iter().filter(|param| BESIDE.contains(&param.id)).count();
    let top = 142.0 + 32.0 * (module.kind.inputs().len() + beside + 1) as f32 + 36.0;
    section(ui, cx, top, "OUT");
    let rows = OUTPUTS + usize::from(module.kind.plays());
    let height = ((548.0 - top - 14.0) / rows as f32).min(43.0);
    let mut y = top + 30.0;
    for output in 0..rows {
        let is_notes = output == OUTPUTS;
        let ring = pos2(SIDE + 7.0, y);
        let (name, targets) = if is_notes {
            let all = listeners(cx, slot).into_iter().map(|name| (name, String::new()));
            ("NOTES".to_owned(), all.collect())
        } else {
            (names::output(module.kind, output), names::targets(&cx.patch, &cx.links, slot, output))
        };
        let level = match output {
            OUTPUTS => f32::from(u8::from(cx.now.outputs[slot][2] > 0.5)),
            _ if module.kind.is_bipolar(output, &module.values) => f32::midpoint(cx.now.outputs[slot][output], 1.0),
            _ => cx.now.outputs[slot][output],
        };
        let response = ui.interact(
            Rect::from_center_size(ring, vec2(24.0, 24.0)),
            ui.scope_id().with(("ring", slot, output)),
            Sense::click_and_drag(),
        );
        let active = !is_notes && (response.hovered() || response.dragged());
        if response.drag_started() && !is_notes {
            st.carry = Some((RouteFrom::Slot(slot as u8, output as u8), ring));
        }
        let used = !targets.is_empty();
        let edge = if active {
            skin.accent
        } else if used {
            skin.ink_2()
        } else {
            skin.ink_3()
        };
        ui.painter().circle_stroke(ring, 6.0, Stroke::new(1.2_f32, edge));
        ui.painter().circle_filled(ring, 4.2 * level.clamp(0.0, 1.0), if used { skin.accent } else { skin.ink_3() });
        draw::left(ui, pos2(SIDE + 24.0, y), &name, Type::SUBLABEL, if used { skin.ink } else { skin.ink_2() });
        let low = pos2(SIDE + 24.0, y + 15.0);
        if let Some((name, depth)) = targets.first() {
            draw::right(ui, pos2(R, y), depth, Type::SUBLABEL, skin.ink);
            let more = if targets.len() > 1 { format!(", +{} MORE", targets.len() - 1) } else { String::new() };
            let text = draw::clip(ui, &format!("→ {name}{more}"), Type::SUBLABEL, R - SIDE - 24.0);
            draw::left(ui, low, &text, Type::SUBLABEL, skin.ink_2());
        } else {
            draw::left(ui, low, "NOT USED", Type::SUBLABEL, skin.ink_off());
        }
        y += height;
    }
    draw::left(ui, pos2(SIDE, 556.0), "DRAG A RING ONTO ANY CONTROL", Type::SUBLABEL, skin.ink_3());
}

/// What moves something: how far, and where it is now if that is known.
pub fn moved(cx: &Cx, to: &RouteTo, base: f32, heard: Option<f32>) -> draw::Moved {
    let movers = names::movers(&cx.patch, &cx.links, to);
    if movers.is_empty() {
        return draw::Moved::default();
    }
    let (mut low, mut high) = (base, base);
    for (_, depth, bipolar) in movers {
        let (a, b) = if bipolar { (-depth.abs(), depth.abs()) } else { (depth.min(0.0), depth.max(0.0)) };
        (low, high) = (low + a, high + b);
    }
    draw::Moved { reach: Some([low.clamp(0.0, 1.0), high.clamp(0.0, 1.0)]), heard }
}

/// Who moves a control, under its name. Dragging sideways changes how far, a click opens the matrix there.
pub fn mover(ui: &mut Ui, cx: &Cx, st: &mut State, at: egui::Pos2, to: &RouteTo) {
    let movers = names::movers(&cx.patch, &cx.links, to);
    let Some((name, depth, _)) = movers.first() else { return };
    let more = if movers.len() > 1 { format!(" +{}", movers.len() - 1) } else { String::new() };
    let text = draw::clip(ui, &format!("{name}{more}"), Type::SUBLABEL, 142.0);
    let route = cx.patch.routes.iter().position(|r| r.to == *to && !r.muted);
    let place = Rect::from_center_size(at + vec2(0.0, 9.0), vec2(142.0, 36.0));
    let id = ui.scope_id().with(("mover", to.to_string()));
    let response = ui.interact(place, id, if route.is_some() { Sense::click_and_drag() } else { Sense::hover() });
    let lit = response.hovered() || response.dragged();
    draw::middle(ui, at, &text, Type::SUBLABEL, if lit { cx.skin.ink } else { cx.skin.ink_2() });
    let ink = if lit { cx.skin.accent } else { cx.skin.ink };
    draw::middle(ui, at + vec2(0.0, 18.0), &names::depth(*depth), Type::SUBLABEL, ink);
    let Some(route) = route else { return };
    if lit {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if response.dragged() && response.drag_delta().x != 0.0 {
        let by = response.drag_delta().x / 200.0;
        cx.edit(|patch| {
            let depth = &mut patch.routes[route].depth;
            *depth = (*depth + by).clamp(-1.0, 1.0);
        });
    }
    if response.clicked() {
        st.cell = matrix::Spot::of(cx.patch.routes[route].from, to);
        st.tab = MATRIX;
    }
}

fn knobs(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let slot = st.slot;
    for knob in 0..KNOBS {
        let Some((param, _)) = module.kind.table().get(knob) else { continue };
        let Some(span) = module.kind.span(knob, &module.values) else { continue };
        let to = RouteTo::Slot(slot as u8, param.id.to_owned());
        let moved = moved(cx, &to, base(cx, slot, knob), Some(cx.now.heard[slot][knob]));
        let top = pos2(L + 150.0 * (knob as f32 + 0.5), 584.0);
        let number = (knob + 1).to_string();
        let label = knob_name(module, knob);
        let value = &cx.params.slots[slot].knobs[knob].value;
        let start = param.span.from(param.start);
        let dial = draw::Dial { number: &number, label: &label, span, start, moved, target: to.clone() };
        draw::knob(ui, cx, st, top, value, dial);
        mover(ui, cx, st, pos2(top.x, 744.0), &to);
        if st.naming && module.kind == Kind::Formula {
            let place = Rect::from_center_size(pos2(top.x, top.y + 124.0), vec2(130.0, 30.0));
            editors::pick(ui, st, module, draw::rect(top.x + 38.0, 582.0, 78.0, 22.0), &format!("r{}", knob + 1));
            draw::outline(ui, place, cx.skin.accent);
            draw::name(ui, cx, st, place, Named::Knob(slot, knob), &label, Type::SUBLABEL);
        }
    }
}

fn buttons(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let slot = st.slot;
    draw::place(ui, draw::rect(L, 806.0, R - L, 40.0), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            if let Some(index) = module.kind.table().find("seed")
                && ui.add(Button::new("NEW SEED")).clicked()
            {
                set(cx, slot, index, Span::Whole(0, 9999).from((editors::chance() % 9999 + 1) as f32));
            }
            for index in ["seed", "retrigger"].into_iter().filter_map(|id| module.kind.table().find(id)) {
                choice(ui, cx, st, module, index, true);
            }
            editors::tools(ui, cx, st, module);
            if ui.add(Button::new("MONITOR").active(module.monitor)).clicked() {
                cx.edit(|patch| patch.slots[slot].iter_mut().for_each(|m| m.monitor = !m.monitor));
            }
            if ui.add(Button::new("COPY")).clicked() {
                st.copied = Some(module.clone());
                st.say(ui, "COPIED");
            }
            if ui.add_enabled(st.copied.is_some(), Button::new("PASTE")).clicked() {
                let copied = st.copied.clone();
                cx.edit(|patch| patch.slots[slot] = copied);
            }
            if ui.add(Button::new("INIT")).clicked() {
                let new = Slot { name: module.name.clone(), notes: module.notes, ..Slot::new(module.kind) };
                cx.edit(|patch| patch.slots[slot] = Some(new));
            }
            if ui.add(Button::new("REMOVE")).clicked() {
                cx.edit(|patch| {
                    patch.slots[slot] = None;
                    let is_here = |from: RouteFrom| matches!(from, RouteFrom::Slot(s, _) if usize::from(s) == slot);
                    patch.routes.retain(|r| {
                        !is_here(r.from) && !matches!(&r.to, RouteTo::Slot(s, _) if usize::from(*s) == slot)
                    });
                    for route in &mut patch.routes {
                        route.by.take_if(|by| is_here(*by));
                    }
                    for other in patch.slots.iter_mut().flatten() {
                        if other.notes == NotesFrom::Slot(slot as u8) {
                            other.notes = NotesFrom::Off;
                        }
                    }
                });
            }
        });
    });
    if module.kind == Kind::Steps {
        editors::pages(ui, &mut st.look.steps, draw::rect(880.0, 808.0, R - 880.0, 40.0));
    }
}

/// Writes the bars and beats under a display.
pub fn ruler(ui: &Ui, cx: &Cx, at: Rect, stretch: zerosize_xmod_modules::Stretch) {
    for i in 0..4 {
        let beat = stretch.from + stretch.beats * f64::from(i) / 4.0;
        // A cent of a beat is as good as on it.
        let bar = ((beat + 0.01) / stretch.bar).floor();
        let rest = beat - bar * stretch.bar + 1.0;
        let round = (rest - rest.round()).abs() < 0.02;
        let rest = if round { format!("{rest:.0}") } else { format!("{rest:.2}") };
        let x = at.left() + at.width() * i as f32 / 4.0 + 8.0;
        let text = format!("{}.{rest}", bar + 1.0);
        draw::left(ui, pos2(x, at.bottom() - 12.0), &text, Type::SUBLABEL, cx.skin.ink_3());
    }
}

fn lfo(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin, beat) = (st.slot, cx.skin, cx.now.beat);
    let at = draw::rect(DISPLAY.left(), DISPLAY.top(), DISPLAY.width(), 252.0);
    draw::well(ui, at, 32, 8);
    let Some(scope) = st.scopes.get(cx, slot, MODULE) else { return };
    let inner = at.shrink2(vec2(0.0, 18.0));
    let bipolar = module.kind.is_bipolar(0, &module.values);
    if bipolar {
        draw::rule(ui, [at.left(), at.right()], at.center().y, skin.line());
    }
    for output in (0..OUTPUTS).rev() {
        let (width, color) = if output == 0 { (2.2, skin.ink) } else { (1.2, skin.ink_off()) };
        draw::curve(ui, inner, scopes::upright(module, &scope.trace, slot, output), width, color);
    }
    if let Some(x) = scope.now(beat) {
        now(ui, cx, at, x);
        for output in 0..OUTPUTS {
            let values: Vec<f32> = scopes::upright(module, &scope.trace, slot, output).collect();
            let y = values.get((x * values.len() as f32) as usize).copied().unwrap_or(0.0);
            let p = inner.lerp_inside(vec2(x, 1.0 - y));
            let ink = if output == 0 { skin.ink } else { skin.ink_2() };
            ui.painter().circle_filled(p, 4.5, if output == 0 { skin.accent } else { skin.ink_2() });
            draw::left(ui, p + vec2(10.0, -10.0), names::LETTERS[output], Type::SUBLABEL, ink);
        }
    }
    ruler(ui, cx, at, scope.stretch);
    let marks = if bipolar { ["+1", "0", "−1"] } else { ["1", "", "0"] };
    for (text, y) in marks.into_iter().zip([at.top() + 14.0, at.center().y - 9.0, at.bottom() - 12.0]) {
        draw::right(ui, pos2(at.right() - 8.0, y), text, Type::SUBLABEL, skin.ink_2());
    }
    // The top of the first wave: sideways it leans, up and down it grows.
    let values: Vec<f32> = scopes::upright(module, &scope.trace, slot, 0).collect();
    let first = &values[..values.len() / 2];
    if let Some((i, y)) = first.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)) {
        let p = inner.lerp_inside(vec2(i as f32 / values.len() as f32, 1.0 - y));
        let response = draw::node(ui, p, ("top", slot));
        let by = response.drag_delta();
        let moves = [(2, by.x / at.width() * 2.0), (6, -by.y / inner.height() * 2.0)];
        turn(cx, &response, &moves, slot);
        if response.hovered() {
            draw::left(ui, p + vec2(14.0, -12.0), "SKEW · DEPTH", Type::SUBLABEL, skin.ink_2());
        }
    }

    // SHAPE goes through them.
    let names = ["SINE", "TRIANGLE", "RAMP", "SQUARE", "STAIRS"];
    let (left, width) = (at.left(), 162.0);
    for (i, name) in names.into_iter().enumerate() {
        let place = draw::rect(left + 174.5 * i as f32, 462.0, width, 54.0);
        let response = ui.interact(place, ui.scope_id().with(("shape", i)), Sense::click());
        draw::outline(ui, place, if response.hovered() { skin.line_hi() } else { skin.line() });
        draw::left(ui, place.left_center() + vec2(10.0, 0.0), name, Type::SUBLABEL, skin.ink_2());
        let wave = draw::rect(place.left() + 92.0, place.top() + 14.0, 58.0, 26.0);
        draw::curve(ui, wave, SHAPES[i].iter().copied(), 1.5, skin.ink);
        if response.clicked() {
            let param = &cx.params.slots[slot].knobs[1].value;
            cx.set.begin_set_parameter(param);
            cx.set.set_parameter(param, i as f32 / 4.0);
            cx.set.end_set_parameter(param);
        }
    }
    let (from, to) = (left + width / 2.0, left + width / 2.0 + 4.0 * 174.5);
    draw::rule(ui, [from, to], 532.0, skin.line_hi());
    let x = from + base(cx, slot, 1) * (to - from);
    let response = draw::node(ui, pos2(x, 532.0), ("shape", slot));
    turn(cx, &response, &[(1, response.drag_delta().x / (to - from))], slot);
}

/// One turn of each shape, for the buttons.
static SHAPES: [[f32; 9]; 5] = [
    [0.5, 0.85, 1.0, 0.85, 0.5, 0.15, 0.0, 0.15, 0.5],
    [0.5, 0.75, 1.0, 0.75, 0.5, 0.25, 0.0, 0.25, 0.5],
    [0.0, 0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875, 1.0],
    [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [0.0, 0.0, 0.33, 0.33, 0.66, 0.66, 1.0, 1.0, 1.0],
];

fn env(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin) = (st.slot, cx.skin);
    let at = draw::rect(DISPLAY.left(), DISPLAY.top(), DISPLAY.width(), 300.0);
    draw::well(ui, at, 32, 8);
    let inner = Rect::from_min_max(at.min + vec2(20.0, 30.0), at.max - vec2(20.0, 24.0));
    let shape = Envelope::new(module);
    let points = |loud: f32| (0..=600).map(|i| loud * shape.at(i as f32 / 600.0)).collect::<Vec<_>>().into_iter();
    // Soft notes, if VELOCITY counts.
    for velocity in [0.5, 0.75] {
        draw::curve(ui, inner, points(1.0 - module.values[7] * (1.0 - velocity)), 1.0, skin.ink_off());
    }
    for end in &shape.ends {
        let x = inner.left() + end * inner.width();
        ui.painter().vline(x, at.top() + 24.0..=at.bottom() - 2.0, Stroke::new(1.0_f32, skin.line()));
    }
    draw::curve(ui, inner, points(1.0), 2.4, skin.ink);
    // How far it is open now.
    let level = cx.now.outputs[slot][0].clamp(0.0, 1.0);
    let y = inner.bottom() - level * inner.height();
    if level > 0.001 {
        ui.painter().hline(at.x_range(), y, Stroke::new(1.0_f32, skin.accent));
        ui.painter().circle_filled(pos2(at.left() + 6.0, y), 4.0, skin.accent);
    }

    // Each node turns the knob of the stage that ends there. Decay's also sets the sustain.
    let stages = [(1, 1), (2, 2), (3, 3), (5, 5)];
    for (end, knob) in stages {
        let x = shape.ends[end];
        let level = match end {
            1 | 2 => 1.0,
            3 => shape.sustain,
            _ => 0.0,
        };
        let p = inner.lerp_inside(vec2(x, 1.0 - level));
        let response = draw::node(ui, p, ("stage", slot, end));
        let by = response.drag_delta();
        let time = (knob, by.x / inner.width() / shape.scale);
        if end == 3 {
            turn(cx, &response, &[time, (4, -by.y / inner.height())], slot);
        } else {
            turn(cx, &response, &[time], slot);
        }
    }
    let middle = f32::midpoint(shape.ends[2], shape.ends[3]);
    let p = inner.lerp_inside(vec2(middle, 1.0 - shape.at(middle)));
    let response =
        ui.interact(Rect::from_center_size(p, vec2(20.0, 20.0)), ui.scope_id().with(("curve", slot)), Sense::drag());
    let lit = response.hovered() || response.dragged();
    ui.painter().circle_stroke(p, 4.5, Stroke::new(1.5_f32, if lit { skin.accent } else { skin.ink }));
    if lit {
        draw::left(ui, p + vec2(12.0, -14.0), "CURVE", Type::SUBLABEL, skin.ink_2());
    }
    turn(cx, &response, &[(6, -response.drag_delta().y / inner.height())], slot);

    let text =
        |knob: usize| module.kind.span(knob, &module.values).map_or_else(String::new, |s| s.text(module.values[knob]));
    let names = [("D", 0), ("A", 1), ("H", 2), ("DECAY", 3), ("SUSTAIN", 4), ("RELEASE", 5)];
    let mut start = 0.0;
    for ((name, knob), end) in names.into_iter().zip(shape.ends) {
        let (x, width) = (inner.left() + f32::midpoint(start, end) * inner.width(), (end - start) * inner.width());
        start = end;
        let value = text(knob);
        let fits = |text: &str| tracked_width(ui.painter(), Type::SUBLABEL, text) + 6.0 < width;
        if fits(name) {
            draw::middle(ui, pos2(x, 514.0), name, Type::SUBLABEL, skin.ink_2());
        }
        if fits(&value) {
            draw::middle(ui, pos2(x, 532.0), &value, Type::SUBLABEL, skin.ink);
        }
    }
}

fn hold(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    const BINS: usize = 15;
    let (slot, skin, beat) = (st.slot, cx.skin, cx.now.beat);
    let Some(scope) = st.scopes.get(cx, slot, MODULE) else { return };
    let here = scope.now(beat);
    for output in 0..OUTPUTS {
        let at = draw::rect(L + 30.0, DISPLAY.top() + 84.0 * output as f32, 700.0, 78.0);
        draw::well(ui, at, 16, 1);
        draw::left(ui, pos2(L, at.center().y), names::LETTERS[output], Type::SUBLABEL, skin.ink);
        let inner = at.shrink2(vec2(0.0, 9.0));
        draw::rule(ui, [at.left(), at.right()], at.center().y, skin.line());
        let values: Vec<f32> = scopes::upright(module, &scope.trace, slot, output).collect();
        // What has been is bright, what comes is dim.
        let split = (here.unwrap_or(1.0) * values.len() as f32) as usize;
        draw::curve(ui, inner, values.iter().copied(), 1.4, skin.ink_3());
        if split > 1 {
            let width = inner.width() * (split - 1) as f32 / (values.len() - 1) as f32;
            let past = Rect::from_min_size(inner.min, vec2(width, inner.height()));
            draw::curve(ui, past, values[..split].iter().copied(), 2.4, skin.ink);
        }
        if let Some(x) = here {
            let y = values.get(split).copied().unwrap_or(0.5);
            ui.painter().circle_filled(inner.lerp_inside(vec2(x, 1.0 - y)), 4.5, skin.accent);
        }
        // How often each value comes in this stretch.
        let side = draw::rect(L + 742.0, at.top(), 118.0, 78.0);
        draw::well(ui, side, 1, 1);
        let mut bins = [0_u32; BINS];
        let bin = |y: f32| ((y.clamp(0.0, 1.0) * (BINS - 1) as f32).round() as usize).min(BINS - 1);
        for y in &values {
            bins[bin(*y)] += 1;
        }
        let most = bins.iter().copied().max().unwrap_or(1).max(1);
        let current = here.and_then(|_| values.get(split)).map(|y| bin(*y));
        for (i, count) in bins.iter().enumerate().filter(|(_, count)| **count > 0) {
            let y = inner.bottom() - inner.height() * i as f32 / (BINS - 1) as f32;
            let bar = draw::rect(side.left() + 8.0, y - 1.6, 102.0 * *count as f32 / most as f32, 3.2);
            ui.painter().rect_filled(bar, 1, if current == Some(i) { skin.accent } else { skin.ink_2() });
        }
    }
    let low = 552.0 - 8.0;
    draw::left(ui, pos2(L + 30.0, low), "WHAT COMES NEXT IS KNOWN", Type::SUBLABEL, skin.ink_3());
    draw::right(ui, pos2(DISPLAY.right(), low), "HOW OFTEN", Type::SUBLABEL, skin.ink_3());
}
