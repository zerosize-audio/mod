//! MATRIX: what moves what. A cell for each pair of modules, and below it all routes of one cell.

use egui::{Rect, Sense, Stroke, Ui, pos2, vec2};
use zerosize_ui::{Button, Slider, Type};
use zerosize_xmod::Shape;
use zerosize_xmod_modules::{ALL, INS, Idle, MACROS, MIDI_INS, OUTPUTS, Program, Route, RouteFrom, RouteTo, SLOTS};

use super::{Cx, L, R, State, connect, draw, names};

/// What comes after the slots: as sources the macros, the inputs and the controllers, as destinations the macros and
/// [`ALL`].
const MACRO: usize = SLOTS;
const LAST: usize = SLOTS + 1;
const MIDI: usize = SLOTS + 2;

/// A cell.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Spot {
    pub row: usize,
    pub column: usize,
}

impl Spot {
    /// Where a route is.
    pub fn of(from: RouteFrom, to: &RouteTo) -> Self {
        let row = match from {
            RouteFrom::Slot(slot, _) => slot.into(),
            RouteFrom::Macro(_) => MACRO,
            RouteFrom::In(_) => LAST,
            RouteFrom::Midi(_) => MIDI,
        };
        let column = match to {
            RouteTo::Slot(slot, _) => usize::from(*slot),
            RouteTo::Macro(_) => MACRO,
            RouteTo::All(_) => LAST,
        };
        Self { row, column }
    }
}

/// What a route can start at in a row.
fn froms(cx: &Cx, row: usize) -> Vec<RouteFrom> {
    match row {
        MACRO => (0..MACROS).map(|i| RouteFrom::Macro(i as u8)).collect(),
        LAST => (0..INS).map(|i| RouteFrom::In(i as u8)).collect(),
        MIDI => (0..MIDI_INS).filter(|i| cx.patch.midi[*i].is_some()).map(|i| RouteFrom::Midi(i as u8)).collect(),
        slot => (0..OUTPUTS).map(|i| RouteFrom::Slot(slot as u8, i as u8)).collect(),
    }
}

/// What a route can end at in a column.
fn tos(cx: &Cx, column: usize) -> Vec<RouteTo> {
    match column {
        MACRO => (0..MACROS).map(|i| RouteTo::Macro(i as u8)).collect(),
        LAST => ALL.single.iter().map(|param| RouteTo::All(param.id.to_owned())).collect(),
        slot => cx.slot(slot).map_or_else(Vec::new, |module| {
            let table = module.kind.table();
            let inputs = module.kind.inputs().iter().map(|i| i.id().to_owned());
            let ids = table.single.iter().map(|param| param.id.to_owned()).chain(inputs);
            ids.map(|id| RouteTo::Slot(slot as u8, id)).collect()
        }),
    }
}

fn title(cx: &Cx, line: usize, is_row: bool) -> (String, String) {
    match line {
        MACRO => ("M".to_owned(), "MACROS".to_owned()),
        LAST if is_row => ("X".to_owned(), "FROM XMOD".to_owned()),
        MIDI => ("K".to_owned(), "MIDI".to_owned()),
        LAST => ("ALL".to_owned(), "GLOBAL".to_owned()),
        slot => {
            let name = cx.slot(slot).map_or("", |m| if is_row { m.name.as_str() } else { m.kind.name() });
            ((slot + 1).to_string(), name.to_uppercase())
        }
    }
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State) {
    let skin = cx.skin;
    let lines: Vec<usize> = (0..=LAST).filter(|i| *i >= SLOTS || cx.slot(*i).is_some()).collect();
    let rows: Vec<usize> = lines.iter().copied().chain([MIDI]).collect();
    if !rows.contains(&st.cell.row) || !lines.contains(&st.cell.column) {
        st.cell = Spot { row: lines[0], column: lines[0] };
    }
    let (left, top) = (230.0, 128.0);
    let height = (396.0 / rows.len() as f32).min(30.0);
    let width = (R - left) / lines.len() as f32;
    draw::left(ui, pos2(L, 86.0), "SOURCES ↓", Type::SUBLABEL, skin.ink_2());
    draw::left(ui, pos2(left, 86.0), "DESTINATIONS →", Type::SUBLABEL, skin.ink_2());
    let bottom = top + height * rows.len() as f32;
    for i in 0..=rows.len() {
        draw::rule(ui, [L, R], top + height * i as f32, skin.line());
    }
    for i in 0..=lines.len() {
        let x = left + width * i as f32;
        ui.painter().vline(x, top..=bottom, Stroke::new(1.0_f32, skin.line()));
    }
    for (i, line) in lines.iter().enumerate() {
        let (number, name) = title(cx, *line, false);
        let x = left + width * (i as f32 + 0.5);
        draw::middle(ui, pos2(x, 104.0), &number, Type::SUBLABEL, skin.ink);
        let style = Type::SUBLABEL.sized(9.0);
        draw::middle(ui, pos2(x, 119.0), &draw::clip(ui, &name, style, width - 2.0), style, skin.ink_2());
    }
    for (i, line) in rows.iter().enumerate() {
        let (number, name) = title(cx, *line, true);
        let y = top + height * (i as f32 + 0.5);
        draw::left(ui, pos2(L, y), &number, Type::SUBLABEL, skin.ink_2());
        let name = draw::clip(ui, &name, Type::SUBLABEL, left - L - 40.0);
        draw::left(ui, pos2(L + 30.0, y), &name, Type::SUBLABEL, skin.ink);
    }
    for (i, row) in rows.iter().enumerate() {
        for (j, column) in lines.iter().enumerate() {
            let at = draw::rect(left + width * j as f32, top + height * i as f32, width, height);
            cell(ui, cx, st, Spot { row: *row, column: *column }, at);
        }
    }
    table(ui, cx, st, bottom);
}

fn cell(ui: &mut Ui, cx: &Cx, st: &mut State, spot: Spot, at: Rect) {
    let skin = cx.skin;
    let response = ui.interact(at, ui.scope_id().with(("cell", spot.row, spot.column)), Sense::click());
    if response.clicked() {
        st.cell = spot;
    }
    if response.double_clicked() {
        add(ui, cx, st);
    }
    let selected = st.cell == spot;
    if selected || response.hovered() {
        ui.painter().rect_filled(at, 3, skin.press());
    }
    if selected {
        draw::outline(ui, at, skin.accent);
    }
    let routes = cx.patch.routes.iter().filter(|r| Spot::of(r.from, &r.to) == spot);
    let (mut count, mut most, mut live) = (0, 0.0_f32, false);
    for route in routes {
        (count, most, live) = (count + 1, most.max(route.depth.abs()), live || !route.muted);
    }
    if count == 0 {
        ui.painter().circle_filled(at.center(), 1.2, skin.grid());
        return;
    }
    let ink = match (selected, live) {
        (true, _) => skin.accent,
        (_, true) => skin.ink,
        _ => skin.ink_3(),
    };
    let (x, y) = ([at.left() + 9.0, at.right() - 9.0], at.bottom() - 6.0);
    ui.painter().hline(x[0]..=x[1], y, Stroke::new(2.0_f32, skin.line()));
    ui.painter().hline(x[0]..=x[0] + most * (x[1] - x[0]), y, Stroke::new(2.0_f32, ink));
    draw::left(ui, pos2(x[0], at.top() + at.height() * 0.4), &count.to_string(), Type::SUBLABEL, ink);
}

/// Adds the first route of this cell that there is not yet.
fn add(ui: &Ui, cx: &Cx, st: &mut State) {
    let Spot { row, column } = st.cell;
    let is_free = |from: RouteFrom, to: &RouteTo| !cx.patch.routes.iter().any(|r| r.from == from && r.to == *to);
    let all = tos(cx, column);
    let free =
        froms(cx, row).into_iter().find_map(|from| Some((from, all.iter().find(|to| is_free(from, to))?.clone())));
    if let Some((from, to)) = free {
        connect(ui, cx, st, from, to);
    }
}

/// What picking an item of a list does to a route.
type Change = Box<dyn Fn(&mut Route, usize) + Send>;

/// The routes of the open cell.
fn table(ui: &mut Ui, cx: &Cx, st: &mut State, top: f32) {
    const X: [f32; 9] = [60.0, 232.0, 404.0, 650.0, 772.0, 944.0, 1016.0, 1082.0, 1160.0];
    let skin = cx.skin;
    let spot = st.cell;
    let routes: Vec<usize> = (0..cx.patch.routes.len())
        .filter(|i| {
            let route = &cx.patch.routes[*i];
            Spot::of(route.from, &route.to) == spot
        })
        .collect();
    let y = top + 30.0;
    let ((number, name), (to_number, to_name)) = (title(cx, spot.row, true), title(cx, spot.column, true));
    let x = draw::left(ui, pos2(L, y), &format!("{number} {name}"), Type::TAB, skin.ink);
    let x = draw::left(ui, pos2(x + 14.0, y), "→", Type::TAB, skin.ink_2());
    let to_name = if spot.column == LAST { String::new() } else { to_name };
    let x = draw::left(ui, pos2(x + 14.0, y), format!("{to_number} {to_name}").trim(), Type::TAB, skin.accent);
    let count = if routes.len() == 1 { "1 ROUTE".to_owned() } else { format!("{} ROUTES", routes.len()) };
    draw::left(ui, pos2(x + 16.0, y), &count, Type::SUBLABEL, skin.ink_2());
    let button = draw::rect(R - 120.0, y - 18.0, 120.0, 36.0);
    if draw::place(ui, button, |ui| ui.add(Button::new("+ ROUTE").width(120.0))).clicked() {
        add(ui, cx, st);
    }
    let frame = Rect::from_min_max(pos2(L, y + 26.0), pos2(R, 836.0));
    draw::outline(ui, frame, skin.line());
    for (x, name) in X.into_iter().zip(["SOURCE", "DESTINATION", "DEPTH", "CURVE", "DEPTH BY", "STATE"]) {
        draw::left(ui, pos2(x, frame.top() + 18.0), name, Type::SUBLABEL, skin.ink_2());
    }
    if routes.is_empty() {
        let at = frame.center() + vec2(0.0, 10.0);
        draw::middle(ui, at, "NOTHING HERE YET: CLICK A CELL TWICE, OR + ROUTE", Type::SUBLABEL, skin.ink_3());
    }
    let inside = Rect::from_min_max(frame.min + vec2(0.0, 32.0), frame.max - vec2(0.0, 4.0));
    draw::place(ui, inside, |ui| {
        egui::ScrollArea::vertical().id_salt("routes").max_height(inside.height()).show(ui, |ui| {
            for i in routes {
                let (at, _) = ui.allocate_exact_size(vec2(frame.width(), 40.0), Sense::hover());
                row(ui, cx, st, i, &X, at.center().y);
            }
        });
    });
    let mut text = format!("{} ROUTES", cx.patch.routes.len());
    for circle in &st.scopes.loops {
        let name = |node: &usize| match *node {
            slot if slot < SLOTS => (slot + 1).to_string(),
            SLOTS => "ALL".to_owned(),
            node => format!("M{}", node - SLOTS),
        };
        let path: Vec<String> = circle.iter().chain(circle.first()).map(name).collect();
        text.extend([" · LOOP ", &path.join(" → "), ", ONE TICK LATE"]);
    }
    let text = draw::clip(ui, &text, Type::SUBLABEL, R - L);
    draw::left(ui, pos2(L, 854.0), &text, Type::SUBLABEL, skin.ink_3());
}

fn row(ui: &mut Ui, cx: &Cx, st: &mut State, index: usize, x: &[f32; 9], y: f32) {
    let route = &cx.patch.routes[index];
    let edit = |change: &dyn Fn(&mut Route)| {
        cx.edit(|patch| {
            if let Some(route) = patch.routes.get_mut(index) {
                change(route);
            }
        });
    };
    let place = |i: usize, w: f32| draw::rect(x[i], y - 16.0, w, 32.0);
    let change = move |change: Change| -> super::Pick {
        Box::new(move |cx, _, i| {
            cx.edit(|patch| {
                if let Some(route) = patch.routes.get_mut(index) {
                    change(route, i);
                }
            });
        })
    };

    let at = place(0, 160.0);
    let name = |from: RouteFrom| match from {
        RouteFrom::Slot(slot, output) => {
            cx.slot(slot.into()).map_or_else(|| "EMPTY".to_owned(), |m| names::output(m.kind, output.into()))
        }
        other => names::source(&cx.patch, other),
    };
    if draw::field(ui, at, &name(route.from), ("from", index)) {
        let all = froms(cx, st.cell.row);
        let (items, current) = (all.iter().map(|f| name(*f)).collect(), all.iter().position(|f| *f == route.from));
        st.open(at, items, current, change(Box::new(move |route, i| route.from = all[i])));
    }
    let at = place(1, 160.0);
    if draw::field(ui, at, &names::setting(&cx.patch, &route.to), ("to", index)) {
        let mut all = tos(cx, st.cell.column);
        // A step's own setting has its place here, but not in the list.
        if !all.contains(&route.to) {
            all.push(route.to.clone());
        }
        let items = all.iter().map(|to| names::setting(&cx.patch, to)).collect();
        let current = all.iter().position(|to| *to == route.to);
        st.open(at, items, current, change(Box::new(move |route, i| route.to = all[i].clone())));
    }

    let mut depth = (route.depth * 1000.0).round() as i32;
    let before = depth;
    draw::place(ui, place(2, 236.0), |ui| {
        let text = |v: i32| names::depth(v as f32 / 1000.0);
        let read = |text: &str| {
            let number: f32 = text.trim().trim_end_matches('%').trim().parse().ok()?;
            number.is_finite().then(|| (number * 10.0).round() as i32)
        };
        let slider = Slider::new(&mut depth, -1000..=1000).origin(0).default(0).track(140.0).readout(84.0);
        ui.add(slider.format(&text).parse(&read).id_salt(("depth", index)));
    });
    if depth != before {
        edit(&|route| route.depth = depth as f32 / 1000.0);
    }

    let shapes = [("LINEAR", Shape::Linear), ("SQUARED", Shape::Squared), ("S", Shape::S)];
    let current = shapes.iter().position(|(_, shape)| *shape == route.curve.shape);
    let at = place(3, 110.0);
    if draw::field(ui, at, shapes[current.unwrap_or(0)].0, ("curve", index)) {
        let items = shapes.iter().map(|(name, _)| (*name).to_owned()).collect();
        st.open(at, items, current, change(Box::new(move |route, i| route.curve.shape = shapes[i].1)));
    }
    let at = place(4, 160.0);
    let by = route.by.map_or_else(|| "—".to_owned(), |by| names::source(&cx.patch, by));
    if draw::field(ui, at, &by, ("by", index)) {
        let all = names::sources(&cx.patch);
        let items = std::iter::once("—".to_owned()).chain(all.iter().map(|f| names::source(&cx.patch, *f))).collect();
        let current = route.by.map_or(Some(0), |by| all.iter().position(|f| *f == by).map(|i| i + 1));
        let pick = move |route: &mut Route, i: usize| route.by = i.checked_sub(1).map(|i| all[i]);
        st.open(at, items, current, change(Box::new(pick)));
    }

    let (state, ink) = match Program::idle(&cx.patch, index) {
        None => ("LIVE", cx.skin.ink),
        Some(Idle::Muted) => ("MUTED", cx.skin.ink_3()),
        Some(Idle::Empty) => ("EMPTY", cx.skin.danger),
        Some(Idle::NoSuch) => ("UNKNOWN", cx.skin.danger),
        Some(Idle::TooMany) => ("TOO MANY", cx.skin.danger),
    };
    draw::left(ui, pos2(x[5], y), state, Type::SUBLABEL, ink);
    let button = |ui: &mut Ui, i: usize, text: &str, w: f32, active: bool| {
        draw::place(ui, place(i, w), |ui| ui.add(Button::new(text).height(32.0).width(w).active(active))).clicked()
    };
    if button(ui, 6, "INV", 58.0, route.curve.inverted) {
        edit(&|route| route.curve.inverted = !route.curve.inverted);
    }
    if button(ui, 7, "MUTE", 70.0, route.muted) {
        edit(&|route| route.muted = !route.muted);
    }
    if button(ui, 8, "DEL", 58.0, false) {
        cx.edit(|patch| {
            if index < patch.routes.len() {
                patch.routes.remove(index);
            }
        });
    }
}
