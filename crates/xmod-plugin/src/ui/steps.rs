//! The editor of STEPS: notes, velocities, chances and ratchets of sixteen steps at a time.

use egui::{Rect, Ui, pos2};
use zerosize_ui::{Cell, GridEvent, Segment, StepGrid, Type};
use zerosize_xmod_modules::{ALL, KEYS, Scale, Slot, Span};

use super::{Cx, L, State, draw};

const COLUMNS: usize = 16;
const ROWS: usize = 14;
const OFF: f32 = 0.0;
const ON: f32 = 1.0;
const TIE: f32 = 2.0;

/// What is in view, and what a stroke does.
#[derive(Default)]
pub struct Look {
    page: usize,
    /// The lowest note in view, in octaves of the scale from the root.
    octave: i32,
    /// What the stroke that is under way writes.
    brush: Brush,
}

#[derive(Clone, Copy, Default)]
enum Brush {
    #[default]
    Note,
    Tie,
    Erase,
}

pub fn pages(ui: &mut Ui, look: &mut Look, at: Rect) {
    draw::place(ui, at, |ui| {
        ui.horizontal(|ui| ui.add(Segment::new(&mut look.page, &["1–16", "17–32", "33–48", "49–64"]).gap(20.0)));
    });
}

/// The settings of the steps.
struct Steps<'a>(&'a Slot);

impl Steps<'_> {
    fn index(&self, id: &str, step: usize) -> usize {
        self.0.kind.table().find(&format!("{id}{}", step + 1)).unwrap_or(0)
    }

    fn span(&self, index: usize) -> Span {
        self.0.kind.span(index, &self.0.values).unwrap_or(Span::Bipolar)
    }

    /// In the numbers that the page shows.
    fn at(&self, id: &str, step: usize) -> f32 {
        let index = self.index(id, step);
        self.span(index).at(self.0.values[index])
    }

    fn with(&self, id: &str, step: usize, value: f32) -> (usize, f32) {
        let index = self.index(id, step);
        (index, self.span(index).from(value))
    }
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot, at: Rect) {
    let (slot, skin, steps) = (st.slot, cx.skin, Steps(module));
    let look = &mut st.steps;
    let first = look.page * COLUMNS;
    let all = |id: &str| {
        let index = ALL.find(id).unwrap_or(0);
        ALL.get(index).map_or(0, |(param, _)| param.span.at(cx.patch.all[index]) as usize)
    };
    let scale = Scale::new(all("key"), all("scale"));
    let degrees = scale.len() as i32;
    let low = look.octave * degrees;
    let grid = at.with_min_x(at.left() + 84.0);
    let length = module.kind.span(0, &module.values).map_or(64, |span| span.at(module.values[0]) as usize);
    let end = (length < first + COLUMNS).then(|| length.saturating_sub(first));
    let marker = cx.now.steps[slot].map(usize::from).and_then(|step| step.checked_sub(first)).filter(|c| *c < COLUMNS);
    let marker = marker.filter(|_| cx.now.playing || cx.params.run.value());
    // The note that a tie makes longer.
    let held = |step: usize| (0..step).rev().find(|s| steps.at("s", *s) != TIE).filter(|s| steps.at("s", *s) == ON);
    let mut changes: Vec<(usize, f32)> = Vec::new();

    let mut y = grid.top();
    for (row, (name, id, height)) in
        [("NOTE", "n", 224.0), ("VELOCITY", "v", 52.0), ("CHANCE", "c", 30.0), ("RATCHET", "r", 42.0)]
            .into_iter()
            .enumerate()
    {
        let place = Rect::from_min_size(pos2(grid.left(), y), egui::vec2(grid.width(), height));
        y += height;
        let label = if row == 0 { place.top() + 9.0 } else { place.center().y };
        draw::left(ui, pos2(L, label), name, Type::SUBLABEL, skin.ink_2());
        let rows = if row == 0 { ROWS } else { 1 };
        let degree = |r: usize| low + (ROWS - 1 - r) as i32;
        let cell = |r: usize, column: usize| {
            let step = first + column;
            let state = steps.at("s", step);
            match row {
                0 => match state {
                    ON if steps.at("n", step) as i32 == degree(r) => Cell::Fill(1.0),
                    TIE if held(step).is_some_and(|s| steps.at("n", s) as i32 == degree(r)) => Cell::Tie,
                    _ => Cell::Empty,
                },
                _ if state != ON => Cell::Empty,
                1 => Cell::Fill(steps.at("v", step)),
                2 => Cell::Bar(steps.at("c", step)),
                _ if steps.at("r", step) > 1.0 => Cell::Fill(steps.at("r", step) / 8.0),
                _ => Cell::Bar(0.125),
            }
        };
        let seen =
            StepGrid::new(rows, COLUMNS, &cell).marker(marker).end(end).id_salt(("steps", row)).show_at(ui, place);
        let pointer = ui.input(|i| i.pointer.latest_pos()).unwrap_or(place.min);
        let level = ((place.bottom() - 2.0 - pointer.y) / (height - 4.0)).clamp(0.0, 1.0);
        for event in seen.events {
            if row == 0 {
                notes(ui, &steps, &mut look.brush, first, &degree, event, &mut changes);
                continue;
            }
            let (GridEvent::Press { col, .. }
            | GridEvent::Paint { col, .. }
            | GridEvent::Scroll { col, .. }
            | GridEvent::Reset { col, .. }
            | GridEvent::Typed { col, .. }) = event;
            let step = first + col;
            let now = steps.at(id, step);
            let value = match (event, row) {
                (GridEvent::Press { .. } | GridEvent::Paint { .. }, 3) => (level * 8.0).ceil().max(1.0),
                (GridEvent::Press { .. } | GridEvent::Paint { .. }, _) => level,
                (GridEvent::Scroll { delta, .. }, 3) => now + delta as f32,
                (GridEvent::Scroll { delta, .. }, _) => now + delta as f32 * 0.05,
                (GridEvent::Typed { value, .. }, 3) => value as f32,
                (GridEvent::Typed { value, .. }, _) => value as f32 / 100.0,
                (GridEvent::Reset { .. }, 1) => 0.8,
                (GridEvent::Reset { .. }, _) => 1.0,
            };
            changes.push(steps.with(id, step, value));
        }
        // Holding still and going up or down within a step.
        if row > 0
            && seen.response.dragged()
            && let Some((_, column)) = seen.hovered
        {
            let value = if row == 3 { (level * 8.0).ceil().max(1.0) } else { level };
            changes.push(steps.with(id, first + column, value));
        }
        if row == 0 {
            keys(ui, cx, &scale, place, &degree);
            octaves(ui, cx, &mut look.octave, place);
        }
    }
    if !changes.is_empty() {
        cx.edit(|patch| {
            if let Some(module) = &mut patch.slots[slot] {
                for (index, x) in changes {
                    module.values[index] = x;
                }
            }
        });
    }
}

/// Writes notes. A press on a note takes it away, and a stroke goes on with what its first press did. With Shift it makes
/// notes longer.
fn notes(
    ui: &Ui,
    steps: &Steps,
    brush: &mut Brush,
    first: usize,
    degree: &impl Fn(usize) -> i32,
    event: GridEvent,
    changes: &mut Vec<(usize, f32)>,
) {
    let (row, step) = match event {
        GridEvent::Press { row, col } => {
            let step = first + col;
            let same = steps.at("s", step) == ON && steps.at("n", step) as i32 == degree(row);
            *brush = match same {
                _ if ui.input(|i| i.modifiers.shift) => Brush::Tie,
                true => Brush::Erase,
                false => Brush::Note,
            };
            (row, step)
        }
        GridEvent::Paint { row, col } => (row, first + col),
        GridEvent::Scroll { col, delta, .. } => {
            let step = first + col;
            changes.push(steps.with("n", step, steps.at("n", step) + delta as f32));
            return;
        }
        GridEvent::Reset { col, .. } => {
            changes.push(steps.with("s", first + col, OFF));
            return;
        }
        GridEvent::Typed { .. } => return,
    };
    match brush {
        Brush::Note => changes.extend([steps.with("s", step, ON), steps.with("n", step, degree(row) as f32)]),
        Brush::Tie => changes.push(steps.with("s", step, TIE)),
        Brush::Erase => changes.push(steps.with("s", step, OFF)),
    }
}

/// The names of some notes beside the grid.
fn keys(ui: &Ui, cx: &Cx, scale: &Scale, at: Rect, degree: &impl Fn(usize) -> i32) {
    let height = at.height() / ROWS as f32;
    for row in 0..ROWS {
        let (degree, count) = (degree(row), scale.len() as i32);
        let root = degree.rem_euclid(count) == 0;
        if root || degree.rem_euclid(count) == count / 2 + 1 {
            let key = scale.key(degree);
            let name = format!("{}{}", KEYS[key.rem_euclid(12) as usize], key.div_euclid(12) - 1);
            let y = at.top() + height * (row as f32 + 0.5);
            let ink = if root { cx.skin.ink } else { cx.skin.ink_2() };
            draw::right(ui, pos2(at.left() - 8.0, y), &name, Type::SUBLABEL, ink);
        }
    }
}

/// Two arrows that move the view by an octave.
fn octaves(ui: &mut Ui, cx: &Cx, octave: &mut i32, at: Rect) {
    use zerosize_ui::Icon;
    for (i, (icon, by)) in [(Icon::Up, 1), (Icon::Down, -1)].into_iter().enumerate() {
        let place = Rect::from_min_size(pos2(L, at.bottom() - 52.0 + 24.0 * i as f32), egui::vec2(24.0, 22.0));
        let response = ui.interact(place, ui.scope_id().with(("octave", i)), egui::Sense::click());
        let can = (-3..=2).contains(&(*octave + by));
        let ink = if !can {
            cx.skin.ink_off()
        } else if response.hovered() {
            cx.skin.ink
        } else {
            cx.skin.ink_2()
        };
        icon.paint(ui.painter(), place.center(), ink);
        if response.clicked() && can {
            *octave += by;
        }
    }
}
