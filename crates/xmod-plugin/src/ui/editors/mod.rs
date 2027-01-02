//! The displays of the modules, and what several of them are made of.

mod arp;
mod cells;
mod chaos;
mod chords;
pub mod curve;
mod divide;
mod drift;
mod echo;
mod euclid;
mod follow;
mod formula;
mod keys;
mod learn;
mod math;
mod melody;
mod steps;
mod to;
mod turing;

use egui::{Color32, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use zerosize_ui::{Button, Type};
use zerosize_xmod_modules::{
    DIVISIONS, KEYS, Kind, OUTPUTS, Patch, RouteFrom, RouteTo, Scale, Slot, Span, Stretch, Trace, TraceNote,
};

use super::{Cx, L, MODULE, State, draw, names, scopes};

pub use learn::Learn;
pub use steps::pages;

/// Where the display of a module is.
pub const DISPLAY: Rect = Rect { min: pos2(40.0, 196.0), max: pos2(900.0, 544.0) };
/// Where a display begins that has names at its left.
const INDENT: f32 = L + 84.0;

/// What the editors remember between frames.
#[derive(Default)]
pub struct Look {
    pub steps: steps::Look,
    curve: curve::Look,
    /// The chord that is open.
    chord: usize,
    /// The formula that words go to.
    formula: usize,
    /// What a changed module would play, and when. For ARP with keys that only the window knows.
    trial: Vec<(Slot, Stretch, Vec<TraceNote>)>,
    /// What keys or controllers are awaited for.
    pub learn: Option<Learn>,
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    match module.kind {
        Kind::Lfo | Kind::Env | Kind::Hold => {}
        Kind::Curve => curve::show(ui, cx, st, module),
        Kind::Follow => follow::show(ui, cx, st, module),
        Kind::Drift => drift::show(ui, cx, st, module),
        Kind::Steps => steps::show(ui, cx, st, module, DISPLAY),
        Kind::Euclid => euclid::show(ui, cx, st, module),
        Kind::Arp => arp::show(ui, cx, st, module),
        Kind::Melody => melody::show(ui, cx, st, module),
        Kind::Keys => keys::show(ui, cx, st, module),
        Kind::Math => math::show(ui, cx, st, module),
        Kind::Chaos => chaos::show(ui, cx, st, module),
        Kind::Turing => turing::show(ui, cx, st, module),
        Kind::Cells => cells::show(ui, cx, st, module),
        Kind::Chords => chords::show(ui, cx, st, module),
        Kind::Echo => echo::show(ui, cx, st, module),
        Kind::Divide => divide::show(ui, cx, st, module),
        Kind::Formula => formula::show(ui, cx, st, module),
    }
}

/// The buttons that only some modules have.
pub fn tools(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let slot = st.slot;
    match module.kind {
        Kind::Curve => curve::tools(ui, cx, st, module),
        Kind::Follow => follow::tools(ui, cx, st, module),
        Kind::Steps => steps::tools(ui, cx, st),
        Kind::Arp => arp::tools(ui, cx, st, module),
        Kind::Melody => melody::tools(ui, cx, st, module),
        Kind::Keys => keys::tools(ui, cx, st),
        Kind::Math => math::tools(ui, cx, st),
        Kind::Turing => turing::tools(ui, cx, st, module),
        Kind::Cells => cells::tools(ui, cx, st, module),
        Kind::Chords => chords::tools(ui, cx, st, module),
        Kind::Formula => formula::tools(ui, cx, st),
        Kind::Divide if tool(ui, "RESTART", false) => cx.params.shared.restart(slot),
        Kind::Echo if tool(ui, "CLEAR", false) => cx.params.shared.restart(slot),
        _ => {}
    }
    let makes_notes =
        matches!(module.kind, Kind::Euclid | Kind::Arp | Kind::Melody | Kind::Turing | Kind::Cells | Kind::Chords);
    if makes_notes && tool(ui, "TO STEPS", false) {
        to::steps(ui, cx, st, module);
    }
    if matches!(module.kind, Kind::Drift | Kind::Chaos) && tool(ui, "TO CURVE", false) {
        to::curve(ui, cx, st, module);
    }
}

fn tool(ui: &mut Ui, text: &str, active: bool) -> bool {
    ui.add(Button::new(text).active(active)).clicked()
}

/// The settings of a module by their ids, in the numbers that the page shows.
#[derive(Clone, Copy)]
pub struct Values<'a>(pub &'a Slot);

impl Values<'_> {
    pub fn index(self, id: &str) -> usize {
        self.0.kind.table().find(id).unwrap_or(0)
    }

    fn span(self, index: usize) -> Span {
        self.0.kind.span(index, &self.0.values).unwrap_or(Span::Bipolar)
    }

    pub fn at(self, id: &str) -> f32 {
        let index = self.index(id);
        self.span(index).at(self.0.values[index])
    }

    pub fn text(self, id: &str) -> String {
        let index = self.index(id);
        self.span(index).text(self.0.values[index])
    }

    /// A change, for [`write`].
    pub fn with(self, id: &str, value: f32) -> (usize, f32) {
        let index = self.index(id);
        (index, self.span(index).from(value))
    }

    /// What a step has. Steps count from 0 here.
    pub fn each(self, id: &str, step: usize) -> f32 {
        self.at(&format!("{id}{}", step + 1))
    }

    pub fn with_each(self, id: &str, step: usize, value: f32) -> (usize, f32) {
        self.with(&format!("{id}{}", step + 1), value)
    }

    /// The length that a setting stands for, in quarter notes.
    pub fn beats(self, id: &str, bar: f64) -> f64 {
        DIVISIONS[(self.at(id) as usize).min(DIVISIONS.len() - 1)].beats(bar)
    }

    /// How long it takes until the module starts again, if it does.
    pub fn phrase(self, bar: f64) -> Option<f64> {
        let bars = [0.0, 1.0, 2.0, 4.0, 8.0, 16.0];
        let index = self.0.kind.table().find("phrase")?;
        let bars = bars[(self.span(index).at(self.0.values[index]) as usize).min(5)];
        (bars > 0.0).then_some(bars * bar)
    }
}

/// Beats since the module started last, if it goes by the song.
pub fn since(cx: &Cx, module: &Slot) -> f64 {
    match Values(module).phrase(cx.now.bar.max(0.25)) {
        Some(phrase) => cx.now.beat.rem_euclid(phrase),
        None => cx.now.beat.max(0.0),
    }
}

/// Whether something else than the song moves the module from step to step, or starts it again. Then nobody knows where
/// it is.
pub fn has_clock(cx: &Cx, slot: usize) -> bool {
    ["clock", "reset"].into_iter().any(|id| {
        let to = RouteTo::Slot(slot as u8, id.to_owned());
        !names::movers(&cx.patch, &cx.links, &to).is_empty()
    })
}

/// Changes settings in one go.
pub fn write(cx: &Cx, slot: usize, changes: impl IntoIterator<Item = (usize, f32)>) {
    let mut changes = changes.into_iter().peekable();
    if changes.peek().is_none() {
        return;
    }
    cx.edit(|patch| {
        if let Some(module) = &mut patch.slots[slot] {
            for (index, x) in changes {
                module.values[index] = x;
            }
        }
    });
}

/// Turns a knob to where the pointer is: `x` is from 0 to 1.
fn pull(cx: &Cx, response: &Response, knob: usize, x: f32, slot: usize) {
    let param = &cx.params.slots[slot].knobs[knob].value;
    if response.drag_started() {
        cx.set.begin_set_parameter(param);
    }
    if response.dragged() {
        cx.set.set_parameter(param, x.clamp(0.0, 1.0));
    }
    if response.drag_stopped() {
        cx.set.end_set_parameter(param);
    }
}

/// Another seed than before. Time is as good a die as there is for a click.
pub fn chance() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_micros())
}

/// A value in a frame, which opens a list of everything that it can be.
pub fn pick(ui: &mut Ui, st: &mut State, module: &Slot, at: Rect, id: &str) {
    let (values, slot) = (Values(module), st.slot);
    let index = values.index(id);
    let span = values.span(index);
    let steps = span.steps().unwrap_or(21).max(2);
    let x = module.values[index];
    if draw::field(ui, at, &span.text(x), (slot, id)) {
        let last = (steps - 1) as f32;
        let items = (0..steps).map(|i| span.text(i as f32 / last)).collect();
        let current = (x * last).round() as usize;
        let pick = move |cx: &Cx, _: &mut State, i: usize| write(cx, slot, [(index, i as f32 / last)]);
        st.open(at, items, Some(current), Box::new(pick));
    }
    st.targets.push((at, RouteTo::Slot(slot as u8, id.to_owned())));
}

/// Where a place from 0 to 1 is, up and down.
fn height(at: Rect, y: f32) -> f32 {
    at.bottom() - y.clamp(0.0, 1.0) * at.height()
}

pub fn now(ui: &Ui, cx: &Cx, at: Rect, x: f32) {
    let x = at.left() + x * at.width();
    ui.painter().vline(x, at.top()..=at.bottom(), Stroke::new(1.5_f32, cx.skin.accent));
}

/// Lines from top to bottom that divide a display into `parts`. Every `strong`th is brighter.
fn columns(ui: &Ui, cx: &Cx, at: Rect, parts: usize, strong: usize) {
    for i in 1..parts {
        let x = at.left() + at.width() * i as f32 / parts as f32;
        let ink = if i % strong.max(1) == 0 { cx.skin.line_hi() } else { cx.skin.line() };
        ui.painter().vline(x, at.top()..=at.bottom(), Stroke::new(1.0_f32, ink));
    }
}

fn dashes(ui: &Ui, at: Rect, y: f32, color: Color32) {
    let line = [pos2(at.left(), y), pos2(at.right(), y)];
    ui.painter().extend(egui::Shape::dashed_line(&line, Stroke::new(1.0_f32, color), 4.0, 5.0));
}

/// Values over a stretch. What has been is bright, what comes is dim.
pub fn line(ui: &Ui, cx: &Cx, at: Rect, values: &[f32], here: Option<f32>, width: f32) {
    let split = (here.unwrap_or(1.0) * values.len() as f32) as usize;
    draw::curve(ui, at, values.iter().copied(), width * 0.65, cx.skin.ink_3());
    if split > 1 {
        let part = at.width() * (split - 1) as f32 / (values.len() - 1) as f32;
        let past = Rect::from_min_size(at.min, vec2(part, at.height()));
        draw::curve(ui, past, values[..split].iter().copied(), width, cx.skin.ink);
    }
    if let (Some(x), Some(y)) = (here, values.get(split)) {
        ui.painter().circle_filled(pos2(at.left() + x * at.width(), height(at, *y)), 3.8, cx.skin.accent);
    }
}

/// The same with its ground, and a line where the song is.
fn lane(ui: &Ui, cx: &Cx, at: Rect, values: &[f32], here: Option<f32>) {
    draw::well(ui, at, 16, 2);
    if let Some(x) = here {
        now(ui, cx, at, x);
    }
    line(ui, cx, at.shrink2(vec2(0.0, 7.0)), values, here, 1.8);
}

/// What a module plays over its stretch.
struct Played {
    stretch: Stretch,
    /// Where the song is, from 0 to 1.
    here: Option<f32>,
    lanes: [Vec<f32>; OUTPUTS],
    notes: Vec<TraceNote>,
}

fn played(cx: &Cx, st: &mut State, module: &Slot) -> Played {
    let slot = st.slot;
    let Some(scope) = st.scopes.get(cx, slot, MODULE) else {
        let stretch = Stretch { from: 0.0, beats: 1.0, tempo: 120.0, bar: 4.0 };
        return Played { stretch, here: None, lanes: Default::default(), notes: Vec::new() };
    };
    Played {
        stretch: scope.stretch,
        here: scope.now(cx.now.beat),
        lanes: std::array::from_fn(|output| scopes::upright(module, &scope.trace, slot, output).collect()),
        notes: scope.trace.notes(slot).copied().collect(),
    }
}

pub fn key_text(key: i32) -> String {
    format!("{}{}", KEYS[key.rem_euclid(12) as usize], key.div_euclid(12) - 1)
}

/// Notes as bars, with their names at the left.
struct Roll {
    at: Rect,
    low: i32,
    rows: i32,
    /// With a scale, each row is one of its notes. Without one, each is a key.
    scale: Option<Scale>,
}

impl Roll {
    /// One that shows all `keys`, and at least `rows` rows.
    fn new(at: Rect, scale: Option<Scale>, keys: impl Iterator<Item = u8>, rows: i32) -> Self {
        let row = |key: u8| scale.map_or(i32::from(key), |scale| scale.degree(key.into()));
        let (low, high) = keys.map(row).fold((i32::MAX, i32::MIN), |(a, b), row| (a.min(row), b.max(row)));
        let middle = scale.map_or(60, |scale| scale.degree(60));
        let (low, high) = if low > high { (middle, middle) } else { (low, high) };
        let count = (high - low + 1).max(rows);
        Self { at, low: low - (count - (high - low + 1)) / 2, rows: count, scale }
    }

    fn row(&self, key: u8) -> i32 {
        self.scale.map_or(i32::from(key), |scale| scale.degree(key.into()))
    }

    /// The middle of the row of a key.
    fn y(&self, key: u8) -> f32 {
        self.row_y(self.row(key))
    }

    fn row_y(&self, row: i32) -> f32 {
        self.at.bottom() - self.at.height() * ((row - self.low) as f32 + 0.5) / self.rows as f32
    }

    /// The ground with its lines and names.
    fn ground(&self, ui: &Ui, cx: &Cx) {
        let (at, skin) = (self.at, cx.skin);
        draw::well(ui, at, 1, 1);
        let height = at.height() / self.rows as f32;
        for row in self.low..self.low + self.rows {
            let (root, key) = match self.scale {
                Some(scale) => (row.rem_euclid(scale.len() as i32) == 0, scale.key(row)),
                None => (row.rem_euclid(12) == 0, row),
            };
            let y = self.row_y(row);
            if row > self.low && (self.scale.is_some() || root) {
                draw::rule(ui, [at.left(), at.right()], y + height / 2.0, skin.line().gamma_multiply(0.6));
            }
            let fifth = self.scale.is_some_and(|s| row.rem_euclid(s.len() as i32) == s.len() as i32 / 2 + 1);
            if root || fifth && height > 7.0 {
                let ink = if root { skin.ink } else { skin.ink_2() };
                draw::right(ui, pos2(at.left() - 8.0, y), &key_text(key), Type::SUBLABEL, ink);
            }
        }
    }

    /// Where a note is, from one place to another.
    fn bar(&self, at: [f32; 2], key: u8) -> Rect {
        let half = (self.at.height() / self.rows as f32 * 0.5 - 1.0).clamp(1.5, 6.0);
        let x = at.map(|x| self.at.left() + x.clamp(0.0, 1.0) * self.at.width());
        let y = self.y(key);
        Rect::from_min_max(pos2(x[0] + 1.0, y - half), pos2((x[1] - 1.0).max(x[0] + 3.0), y + half))
    }

    /// Notes with the one that sounds in the accent colour.
    fn notes<'a>(&self, ui: &Ui, cx: &Cx, notes: impl IntoIterator<Item = &'a TraceNote>, here: Option<f32>) {
        for note in notes {
            let ink = match here {
                Some(x) if (note.at[0]..note.at[1]).contains(&x) => cx.skin.accent,
                Some(x) if note.at[0] > x => cx.skin.ink_3(),
                _ => cx.skin.ink,
            };
            ui.painter().rect_filled(self.bar(note.at, note.key), 1, ink);
        }
    }
}

/// A piano from the C `first` on. Keys in `lit` are down, those that are not `inside` are dim. Returns the one that is
/// clicked.
fn piano(ui: &mut Ui, cx: &Cx, at: Rect, first: u8, octaves: u8, lit: u128, inside: impl Fn(u8) -> bool) -> Option<u8> {
    let skin = cx.skin;
    let response = ui.interact(at, ui.scope_id().with("piano"), Sense::click());
    let width = at.width() / f32::from(octaves * 7);
    let pointer = response.interact_pointer_pos().filter(|_| response.clicked());
    let mut clicked = None;
    let octave = |key: u8| (f32::from((key - first) / 12) * 7.0, (key - first) % 12);
    let keys = || first..first + octaves * 12;
    let white = |up: u8| [0, 2, 4, 5, 7, 9, 11].iter().position(|w| *w == up);
    for key in keys() {
        let (start, up) = octave(key);
        let Some(i) = white(up) else { continue };
        let x = at.left() + width * (start + i as f32);
        let place = draw::rect(x, at.top(), width - 1.5, at.height());
        let ink = match (lit >> key & 1 == 1, inside(key)) {
            (true, _) => skin.accent,
            (_, true) => skin.ink,
            _ => skin.ink_off(),
        };
        ui.painter().rect_filled(place, 2, ink);
        if up == 0 {
            let name = pos2(place.center().x, place.bottom() - 10.0);
            draw::middle(ui, name, &key_text(key.into()), Type::SUBLABEL.sized(9.0), skin.ground);
        }
        clicked = clicked.or(pointer.filter(|p| place.contains(*p)).map(|_| key));
    }
    for key in keys() {
        let (start, up) = octave(key);
        let Some(i) = [1, 3, 99, 6, 8, 10].iter().position(|b| *b == up) else { continue };
        let x = at.left() + width * (start + i as f32 + 1.0) - width * 0.3;
        let place = draw::rect(x, at.top(), width * 0.58, at.height() * 0.6);
        ui.painter().rect_filled(place, 2, if lit >> key & 1 == 1 { skin.accent } else { skin.ground });
        ui.painter().rect_stroke(place, 2, Stroke::new(1.0_f32, skin.line()), egui::StrokeKind::Inside);
        clicked = pointer.filter(|p| place.contains(*p)).map(|_| key).or(clicked);
    }
    clicked
}

/// A row of bars that are drawn with the pointer: one for each of `ids`, with its name. `lit` is in the accent colour.
fn bars(ui: &mut Ui, cx: &Cx, slot: usize, module: &Slot, at: Rect, ids: &[(String, String)], lit: Option<usize>) {
    let values = Values(module);
    let width = at.width() / ids.len().max(1) as f32;
    let response = ui.interact(at, ui.scope_id().with(("bars", &ids[0].0)), Sense::click_and_drag());
    let down = response.is_pointer_button_down_on();
    for (i, (id, name)) in ids.iter().enumerate() {
        let column = draw::rect(at.left() + width * i as f32, at.top(), width - 7.0, at.height());
        let index = values.index(id);
        let y = module.values[index];
        ui.painter().rect_filled(column, 2, cx.skin.well());
        let bar = column.with_min_y(height(column, y.max(0.02)));
        ui.painter().rect_filled(bar, 1, if lit == Some(i) { cx.skin.accent } else { cx.skin.ink });
        draw::middle(ui, pos2(column.center().x, at.bottom() + 13.0), name, Type::SUBLABEL, cx.skin.ink_2());
        if let Some(p) = response.interact_pointer_pos().filter(|p| down && column.x_range().contains(p.x)) {
            let to = ((at.bottom() - p.y) / at.height()).clamp(0.0, 1.0);
            if (to - y).abs() > 0.004 {
                write(cx, slot, [(index, to)]);
            }
        }
    }
}

/// The last `beats` of something that the window has seen, as a line. Now is at the right.
fn history(
    ui: &Ui,
    st: &State,
    at: Rect,
    beats: f64,
    of: impl Fn(&super::past::Moment) -> f32,
    width: f32,
    ink: Color32,
) {
    let place = |(x, moment)| pos2(at.left() + x * at.width(), height(at, of(moment)));
    let points: Vec<_> = st.past.last(beats).map(place).collect();
    ui.painter().add(egui::Shape::line(points, Stroke::new(width, ink)));
}

/// A module with its knobs as they are heard, with everything that moves them.
fn heard(cx: &Cx, module: &Slot, slot: usize) -> Slot {
    let mut module = module.clone();
    let knobs = cx.now.heard[slot];
    module.values[..knobs.len()].copy_from_slice(&knobs);
    module
}

/// The patch with a module as [`heard`] has it.
fn heard_patch(cx: &Cx, module: &Slot, slot: usize) -> Patch {
    let mut patch = cx.patch.clone();
    patch.slots[slot] = Some(heard(cx, module, slot));
    patch
}

/// What an input hears of other modules over the stretch of the display, as far as that is known ahead.
fn incoming(cx: &Cx, st: &mut State, to: &RouteTo) -> Option<Vec<f32>> {
    let scope = st.scopes.get(cx, st.slot, MODULE)?;
    let mut all: Option<Vec<f32>> = None;
    for route in cx.patch.routes.iter().filter(|r| r.to == *to && !r.muted) {
        let RouteFrom::Slot(from, output) = route.from else { continue };
        let Some(module) = cx.slot(from.into()) else { continue };
        let bipolar = module.kind.is_bipolar(output.into(), &module.values);
        let lane = scope.trace.output(from.into(), output.into());
        let all = all.get_or_insert_with(|| vec![0.0; lane.len()]);
        all.iter_mut().zip(lane).for_each(|(sum, y)| *sum += route.depth * route.curve.apply(*y, bipolar));
    }
    all
}

/// What a module would play alone, without routes. The last few are kept.
fn trial(cx: &Cx, st: &mut State, module: Slot, stretch: Stretch) -> Vec<TraceNote> {
    let kept = &mut st.look.trial;
    if let Some((.., notes)) = kept.iter().find(|(m, s, _)| *m == module && *s == stretch) {
        return notes.clone();
    }
    let mut patch = Patch { all: cx.patch.all.clone(), ..Patch::default() };
    patch.slots[0] = Some(module.clone());
    let notes: Vec<TraceNote> = Trace::new(&patch, stretch, 512).notes(0).copied().collect();
    kept.truncate(3);
    kept.insert(0, (module, stretch, notes.clone()));
    notes
}
