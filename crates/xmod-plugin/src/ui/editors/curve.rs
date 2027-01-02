//! CURVE: points that are set, drawn and bent.

use egui::{PointerButton, Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use zerosize_ui::{Segment, Type};
use zerosize_xmod_modules::{DIVISIONS, KNOBS, POINTS, Slot, bend, curve};

use super::{Cx, L, State, Values, columns, draw, has_clock, heard, height, now, since, tool, write};

/// What the pointer does.
const TOOLS: [&str; 4] = ["POINTS", "DRAW", "STEPS", "LINE"];
const DRAW: usize = 1;
const STEPS: usize = 2;
const LINE: usize = 3;

#[derive(Default)]
pub struct Look {
    tool: usize,
    /// The point that was touched last.
    point: Option<usize>,
    /// Where a line begins.
    from: Option<Pos2>,
}

/// A point: its time, its level, and the bend after it.
type Point = [f32; 3];

/// The points in the order of their times, each with its number.
fn points(module: &Slot) -> Vec<(usize, Point)> {
    let values = Values(module);
    let on = (0..POINTS).filter(|i| values.each("s", *i) > 0.5);
    let mut all: Vec<_> = on.map(|i| (i, ["x", "y", "b"].map(|id| values.each(id, i)))).collect();
    all.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    all
}

/// Everything that it takes to have just these points.
fn all_points(module: &Slot, points: &[Point]) -> Vec<(usize, f32)> {
    let values = Values(module);
    let mut changes = Vec::with_capacity(4 * POINTS);
    for i in 0..POINTS {
        changes.push(values.with_each("s", i, if i < points.len() { 1.0 } else { 0.0 }));
        if let Some(point) = points.get(i) {
            changes.extend(["x", "y", "b"].into_iter().zip(point).map(|(id, x)| values.with_each(id, i, *x)));
        }
    }
    changes
}

/// The level between points, without what the knobs do.
fn level(points: &[Point], x: f32) -> f32 {
    let after = points.partition_point(|p| p[0] <= x);
    match (after.checked_sub(1).and_then(|i| points.get(i)), points.get(after)) {
        (Some([x0, y0, b]), Some([x1, y1, _])) => {
            y0 + (y1 - y0) * bend(f64::from((x - x0) / (x1 - x0)), (*b).into()) as f32
        }
        (Some(p), None) | (None, Some(p)) => p[1],
        (None, None) => 0.0,
    }
}

/// Sets the level near a time, with one point for each column.
fn drawn(points: &[Point], column: usize, count: usize, y: f32) -> Vec<Point> {
    let x = column as f32 / count as f32;
    let half = 0.5 / count as f32;
    let mut all: Vec<Point> = points.iter().copied().filter(|p| (p[0] - x).abs() >= half).collect();
    let at = all.partition_point(|p| p[0] < x);
    all.insert(at, [x, y, 0.0]);
    all
}

/// Makes steps of it, and sets the level of one.
fn stepped(points: &[Point], step: usize, count: usize, y: f32) -> Vec<Point> {
    let edge = |i: usize| i as f32 / count as f32;
    let levels = (0..count).map(|i| if i == step { y } else { level(points, edge(i) + 0.5 / count as f32) });
    levels.enumerate().flat_map(|(i, y)| [[edge(i), y, 0.0], [edge(i + 1), y, 0.0]]).collect()
}

/// A straight line in place of all that lies between its ends.
fn lined(points: &[Point], a: [f32; 2], b: [f32; 2]) -> Vec<Point> {
    let [a, b] = if a[0] <= b[0] { [a, b] } else { [b, a] };
    let before = points.iter().copied().filter(|p| p[0] < a[0]);
    let after = points.iter().copied().filter(|p| p[0] > b[0]);
    before.chain([[a[0], a[1], 0.0], [b[0], b[1], 0.0]]).chain(after).collect()
}

fn reversed(points: &[Point]) -> Vec<Point> {
    let bends = points.iter().rev().skip(1).map(|p| -p[2]).chain([0.0]);
    points.iter().rev().zip(bends).map(|(p, bend)| [1.0 - p[0], p[1], bend]).collect()
}

fn doubled(points: &[Point]) -> Vec<Point> {
    [0.0, 0.5].into_iter().flat_map(|from| points.iter().map(move |p| [from + p[0] / 2.0, p[1], p[2]])).collect()
}

/// How many columns GRID makes.
fn grid(cx: &Cx, module: &Slot) -> usize {
    let (values, bar) = (Values(module), cx.now.bar.max(0.25));
    ((values.beats("length", bar) / values.beats("grid", bar)).round() as usize).clamp(1, 64)
}

/// The words of RATE as a number.
pub fn speed(module: &Slot) -> f64 {
    let text = Values(module).text("k1");
    match text.strip_prefix('/') {
        Some(parts) => parts.parse().map_or(1.0, f64::recip),
        None => text.trim_start_matches('x').parse().unwrap_or(1.0),
    }
}

/// Where in the curve the song is.
fn place(cx: &Cx, module: &Slot, slot: usize) -> Option<f32> {
    let module = heard(cx, module, slot);
    let values = Values(&module);
    let play = values.at("play") as usize;
    if play == 3 || has_clock(cx, slot) {
        return None;
    }
    let turns =
        since(cx, &module) / values.beats("length", cx.now.bar.max(0.25)) * speed(&module) + f64::from(values.at("k2"));
    Some(match play {
        0 => turns.rem_euclid(1.0),
        1 => 1.0 - (2.0 * turns.rem_euclid(1.0) - 1.0).abs(),
        _ => turns.clamp(0.0, 1.0),
    } as f32)
}

fn grip(ui: &mut Ui, cx: &Cx, at: Pos2, id: (&str, usize), ring: bool, lit: bool) -> Response {
    let id = ui.scope_id().with(id);
    let size = if ring { 16.0 } else { 20.0 };
    let response = ui.interact(Rect::from_center_size(at, vec2(size, size)), id, Sense::click_and_drag());
    let active = response.hovered() || response.dragged();
    if ring {
        let ink = if active { cx.skin.accent } else { cx.skin.ink_2() };
        ui.painter().circle_filled(at, 4.0, cx.skin.well());
        ui.painter().circle_stroke(at, 4.0, Stroke::new(1.4_f32, ink));
    } else {
        ui.painter().circle_filled(at, 5.0, if active || lit { cx.skin.accent } else { cx.skin.ink });
    }
    response
}

/// The points and the bends between them. `pointer` is where the pointer is, on the grid.
fn nodes(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot, inner: Rect, [x, y]: [f32; 2]) {
    let (slot, skin) = (st.slot, cx.skin);
    let all = points(module);
    let plain: Vec<Point> = all.iter().map(|(_, p)| *p).collect();
    let to = |x: f32, y: f32| pos2(inner.left() + x * inner.width(), height(inner, y));
    for pair in all.windows(2) {
        let [(i, [x0, y0, b]), (_, [x1, y1, _])] = pair else { continue };
        if x1 - x0 < 0.02 || (y1 - y0).abs() < 0.01 {
            continue;
        }
        let middle = f32::midpoint(*x0, *x1);
        let response = grip(ui, cx, to(middle, level(&plain, middle)), ("bend", *i), true, false);
        let by = response.drag_delta().y;
        if response.double_clicked() {
            write(cx, slot, [Values(module).with_each("b", *i, 0.0)]);
        } else if response.dragged() && by != 0.0 {
            let bend = (b + by / 120.0 * (y1 - y0).signum()).clamp(-1.0, 1.0);
            write(cx, slot, [Values(module).with_each("b", *i, bend)]);
        }
    }
    for (i, [px, py, _]) in &all {
        let lit = st.look.curve.point == Some(*i);
        let mut place = to(*px, *py);
        place.x = place.x.clamp(inner.left() + 6.0, inner.right() - 6.0);
        let response = grip(ui, cx, place, ("point", *i), false, lit);
        if response.drag_started() || response.clicked() {
            st.look.curve.point = Some(*i);
        }
        if response.double_clicked() && all.len() > 1 {
            write(cx, slot, [Values(module).with_each("s", *i, 0.0)]);
        } else if response.dragged() && response.drag_delta() != vec2(0.0, 0.0) {
            write(cx, slot, [Values(module).with_each("x", *i, x), Values(module).with_each("y", *i, y)]);
        }
        if lit {
            let beats = f64::from(*px) * Values(module).beats("length", cx.now.bar.max(0.25));
            let text = format!("BEAT {} · {:.0} %", trimmed(beats + 1.0), py * 100.0);
            let right = *px > 0.75;
            let label = place + vec2(if right { -14.0 } else { 14.0 }, if *py > 0.9 { 14.0 } else { -12.0 });
            if right {
                draw::right(ui, label, &text, Type::SUBLABEL, skin.ink);
            } else {
                draw::left(ui, label, &text, Type::SUBLABEL, skin.ink);
            }
        }
    }
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin) = (st.slot, cx.skin);
    let at = draw::rect(L, 196.0, 860.0, 292.0);
    let inner = at.shrink2(vec2(0.0, 16.0));
    draw::well(ui, at, 16, 8);
    let count = grid(cx, module);
    columns(ui, cx, at, count, 4);

    let all = points(module);
    let plain: Vec<Point> = all.iter().map(|(_, p)| *p).collect();
    let to = |x: f32, y: f32| pos2(inner.left() + x * inner.width(), height(inner, y));
    let parts = || (0..=430).map(|i| f64::from(i) / 430.0);
    let live = curve(&heard(cx, module, slot).values, parts());
    draw::curve(ui, inner, live.iter().map(|y| 1.0 - y), 1.2, skin.ink_off());
    let (own, knobs) = (curve(&untouched(module).values, parts()), &live);
    if own.iter().zip(knobs).any(|(a, b)| (a - b).abs() > 0.01) {
        draw::curve(ui, inner, own.into_iter(), 1.0, skin.ink_3());
    }
    draw::curve(ui, inner, live.iter().copied(), 2.4, skin.ink);

    let ground = ui.interact(at, ui.scope_id().with(("curve", slot)), Sense::click_and_drag());
    let pointer = ui.input(|i| i.pointer.latest_pos()).unwrap_or(at.min);
    let snaps = !ui.input(|i| i.modifiers.shift);
    let part = |p: Pos2| {
        let x = ((p.x - inner.left()) / inner.width()).clamp(0.0, 1.0);
        let x = if snaps { (x * count as f32).round() / count as f32 } else { x };
        [x, ((inner.bottom() - p.y) / inner.height()).clamp(0.0, 1.0)]
    };
    let [x, y] = part(pointer);
    let column = ((pointer.x - inner.left()) / inner.width()).clamp(0.0, 1.0);
    let down = ground.is_pointer_button_down_on() && ui.input(|i| i.pointer.button_down(PointerButton::Primary));
    let mut made: Option<Vec<Point>> = None;
    let look = &mut st.look.curve;
    match look.tool {
        DRAW if down => {
            let count = count.min(POINTS - 1);
            made = Some(drawn(&plain, (column * count as f32).round() as usize, count, y));
        }
        STEPS if down => {
            let count = count.min(POINTS / 2);
            made = Some(stepped(&plain, ((column * count as f32) as usize).min(count - 1), count, y));
        }
        LINE => {
            if ground.drag_started() {
                look.from = ui.input(|i| i.pointer.press_origin());
            }
            if let Some(from) = look.from {
                let from = part(from);
                ui.painter().line_segment([to(from[0], from[1]), to(x, y)], Stroke::new(1.5_f32, skin.accent));
                if !down {
                    look.from = None;
                    if (from[0] - x).abs() > 1e-4 {
                        made = Some(lined(&plain, from, [x, y]));
                    }
                }
            }
        }
        0 if ground.double_clicked() => {
            let after = plain.partition_point(|p| p[0] <= x);
            let mut more = plain.clone();
            more.insert(after, [x, y, 0.0]);
            made = Some(more);
        }
        _ => {}
    }
    if let Some(made) = made.filter(|made| *made != plain) {
        if made.len() <= POINTS {
            write(cx, slot, all_points(module, &made));
        } else {
            st.say(ui, "A CURVE CAN HAVE 32 POINTS");
        }
    }

    if st.look.curve.tool == 0 {
        nodes(ui, cx, st, module, inner, [x, y]);
    }
    let level = cx.now.outputs[slot][0];
    if let Some(x) = place(cx, module, slot) {
        now(ui, cx, at, x);
        ui.painter().circle_filled(to(x, live[(x * 430.0) as usize]), 5.0, skin.accent);
    } else {
        ui.painter().circle_filled(pos2(at.right() - 4.0, height(inner, level)), 4.0, skin.accent);
    }

    draw::place(ui, draw::rect(L, 500.0, 620.0, 40.0), |ui| {
        ui.horizontal(|ui| ui.add(Segment::new(&mut st.look.curve.tool, &TOOLS).caption("TOOL")));
    });
    let hint = match st.look.curve.tool {
        0 => "DOUBLE-CLICK: POINT · RING: BEND",
        _ => "GRID SETS HOW FINE",
    };
    draw::right(ui, pos2(at.right(), 520.0), hint, Type::SUBLABEL, skin.ink_3());
}

/// The module with all knobs where a new one has them.
fn untouched(module: &Slot) -> Slot {
    let mut module = module.clone();
    let start = module.kind.table().start();
    module.values[..KNOBS].copy_from_slice(&start[..KNOBS]);
    module
}

/// A number without zeros at its end.
fn trimmed(x: f64) -> String {
    let text = format!("{x:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub fn tools(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let slot = st.slot;
    let plain: Vec<Point> = points(module).iter().map(|(_, p)| *p).collect();
    if tool(ui, "FLIP", false) {
        let flipped: Vec<Point> = plain.iter().map(|p| [p[0], 1.0 - p[1], p[2]]).collect();
        write(cx, slot, all_points(module, &flipped));
    }
    if tool(ui, "REVERSE", false) {
        write(cx, slot, all_points(module, &reversed(&plain)));
    }
    if tool(ui, "DOUBLE", false) {
        if 2 * plain.len() > POINTS {
            st.say(ui, "A CURVE CAN HAVE 32 POINTS");
            return;
        }
        // Twice as long, if there is such a length, so that it goes on as before.
        let (values, bar) = (Values(module), cx.now.bar.max(0.25));
        let twice = 2.0 * values.beats("length", bar);
        let length = DIVISIONS.iter().position(|d| (d.beats(bar) - twice).abs() < 1e-6);
        let mut changes = all_points(module, &doubled(&plain));
        changes.extend(length.map(|i| values.with("length", i as f32)));
        write(cx, slot, changes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HILL: [Point; 3] = [[0.0, 0.0, 0.5], [0.25, 1.0, 0.0], [1.0, 0.0, 0.0]];

    #[test]
    fn backwards_it_is_the_same_curve() {
        let back = reversed(&HILL);
        for i in 1..40 {
            let x = i as f32 / 40.0;
            assert!((level(&HILL, x) - level(&back, 1.0 - x)).abs() < 1e-3, "{x}");
        }
        assert_eq!(reversed(&back), HILL);
        let twice = doubled(&HILL);
        assert!((level(&twice, 0.6) - level(&HILL, 0.2)).abs() < 1e-5);
    }

    #[test]
    fn strokes_write_points() {
        assert_eq!(drawn(&HILL, 1, 4, 0.3)[1], [0.25, 0.3, 0.0]);
        let steps = stepped(&HILL, 2, 4, 0.8);
        assert_eq!(steps.len(), 8);
        assert_eq!((level(&steps, 0.6), level(&steps, 0.99)), (0.8, steps[6][1]));
        let line = lined(&HILL, [0.5, 1.0], [0.1, 0.5]);
        assert_eq!(line, [HILL[0], [0.1, 0.5, 0.0], [0.5, 1.0, 0.0], HILL[2]]);
    }
}
