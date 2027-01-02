//! Pieces that several pages are made of.

use egui::{
    Align2, Color32, CornerRadius, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use nice_plug::prelude::FloatParam;
use zerosize_ui::{
    Field, Icon, Knob, KnobSize, Skin, Stepper, Type, metrics, paint_tracked, text::sans, tracked_width,
};
use zerosize_xmod_modules::{RouteTo, Span};

use super::{Cx, Named, State};

/// Runs `add` in a place of the page.
pub fn place<T>(ui: &mut Ui, at: Rect, add: impl FnOnce(&mut Ui) -> T) -> T {
    ui.scope_builder(UiBuilder::new().max_rect(at), add).inner
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// Text from the left. Returns where it ends.
pub fn left(ui: &Ui, at: Pos2, text: &str, style: Type, color: Color32) -> f32 {
    paint_tracked(ui.painter(), at, Align2::LEFT_CENTER, text, style, color).right()
}

pub fn right(ui: &Ui, at: Pos2, text: &str, style: Type, color: Color32) {
    paint_tracked(ui.painter(), at, Align2::RIGHT_CENTER, text, style, color);
}

pub fn middle(ui: &Ui, at: Pos2, text: &str, style: Type, color: Color32) {
    paint_tracked(ui.painter(), at, Align2::CENTER_CENTER, text, style, color);
}

/// `text`, shorter if it is wider than `width`.
pub fn clip(ui: &Ui, text: &str, style: Type, width: f32) -> String {
    let fits = |text: &str| tracked_width(ui.painter(), style, text) <= width;
    if fits(text) {
        return text.to_owned();
    }
    let mut short: String = text.to_owned();
    while short.pop().is_some() {
        let dotted = format!("{}…", short.trim_end());
        if fits(&dotted) {
            return dotted;
        }
    }
    short
}

pub fn outline(ui: &Ui, at: Rect, color: Color32) {
    ui.painter().rect_stroke(
        at,
        CornerRadius::same(metrics::RADIUS_LG),
        Stroke::new(1.0_f32, color),
        StrokeKind::Inside,
    );
}

pub fn rule(ui: &Ui, x: [f32; 2], y: f32, color: Color32) {
    ui.painter().hline(x[0]..=x[1], y, Stroke::new(1.0_f32, color));
}

/// The ground of a display, with its dots.
pub fn well(ui: &Ui, at: Rect, columns: usize, rows: usize) {
    let skin = Skin::current(ui.ctx());
    let p = ui.painter();
    p.rect_filled(at, metrics::RADIUS_LG, skin.well());
    for i in 1..columns {
        for j in 1..rows {
            let part = vec2(i as f32 / columns as f32, j as f32 / rows as f32);
            p.circle_filled(at.min + part * at.size(), 1.1, skin.grid());
        }
    }
}

/// A line through values from 0 to 1, evenly spread over `at`.
pub fn curve(ui: &Ui, at: Rect, values: impl ExactSizeIterator<Item = f32>, width: f32, color: Color32) {
    let last = (values.len().max(2) - 1) as f32;
    let points = values.enumerate().map(|(i, y)| at.lerp_inside(vec2(i as f32 / last, 1.0 - y.clamp(0.0, 1.0))));
    ui.painter().add(Shape::line(points.collect(), Stroke::new(width, color)));
}

/// A point that can be dragged.
pub fn node(ui: &mut Ui, at: Pos2, id: impl egui::AsIdSalt) -> Response {
    let id = ui.scope_id().with(egui::IdSalt::new(id));
    let response = ui.interact(Rect::from_center_size(at, vec2(22.0, 22.0)), id, Sense::drag());
    let skin = Skin::current(ui.ctx());
    let active = response.hovered() || response.dragged();
    ui.painter().circle_filled(at, 5.0, if active { skin.accent } else { skin.ink });
    if active {
        ui.painter().circle_stroke(at, 10.0, Stroke::new(1.0_f32, skin.accent));
    }
    response
}

/// A value in a frame, which opens a list.
pub fn field(ui: &mut Ui, at: Rect, text: &str, id: impl egui::AsIdSalt) -> bool {
    let id = ui.scope_id().with(("field", egui::IdSalt::new(id)));
    let response = ui.interact(at, id, Sense::click());
    let skin = Skin::current(ui.ctx());
    outline(ui, at, if response.hovered() { skin.ink_2() } else { skin.line_hi() });
    let text = clip(ui, text, Type::SUBLABEL, at.width() - 34.0);
    left(ui, pos2(at.left() + 12.0, at.center().y), &text, Type::SUBLABEL, skin.ink);
    Icon::Down.paint_sized(ui.painter(), at.right_center() - vec2(13.0, 0.0), skin.ink_2(), 7.0);
    response.clicked()
}

/// A name that a click opens for editing.
pub fn name(ui: &mut Ui, cx: &Cx, st: &mut State, at: Rect, what: Named, text: &str, style: Type) -> Response {
    if let Some((named, typed)) = st.rename.as_mut().filter(|(named, _)| *named == what) {
        let field = Field::editable(typed).font(if style.mono {
            zerosize_ui::text::mono(style.size)
        } else {
            sans(style.size)
        });
        let response = place(ui, at, |ui| ui.add(field.width(at.width()).height(at.height()).char_limit(12)));
        let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if response.lost_focus() || cancel {
            let (named, typed) = (*named, typed.trim().to_owned());
            st.rename = None;
            if !cancel && !typed.is_empty() {
                cx.edit(|patch| match named {
                    Named::Macro(i) => patch.macro_names[i] = typed.to_uppercase(),
                    Named::Slot(i) => {
                        if let Some(slot) = &mut patch.slots[i] {
                            slot.name = typed;
                        }
                    }
                    Named::Knob(i, knob) => {
                        if let Some(slot) = &mut patch.slots[i] {
                            slot.knob_names[knob] = typed.to_uppercase();
                        }
                    }
                });
            }
        } else if !response.has_focus() {
            response.request_focus();
        }
        return response;
    }
    let id = ui.scope_id().with(("name", at.min.x as i32, at.min.y as i32));
    let response = ui.interact(at, id, Sense::click());
    if response.clicked() {
        st.rename = Some((what, text.to_owned()));
    }
    response
}

/// A stepper for a setting that moves in steps. Returns the new value, from 0 to 1.
pub fn stepper(ui: &mut Ui, caption: &str, span: Span, value: f32, id: impl egui::AsIdSalt) -> Option<f32> {
    stepper_with(ui, caption, span, value, id, true)
}

/// The same. `lists` is whether it can open a list of everything that there is, which needs more room.
pub fn stepper_with(
    ui: &mut Ui,
    caption: &str,
    span: Span,
    value: f32,
    id: impl egui::AsIdSalt,
    lists: bool,
) -> Option<f32> {
    let last = span.steps()?.max(2) - 1;
    let before = (value * last as f32).round() as i32;
    let mut i = before;
    let text = |i: i32| span.text(i as f32 / last as f32);
    let read = |text: &str| Some((span.read(text)? * last as f32).round() as i32);
    let mut stepper =
        Stepper::new(&mut i, 0..=last as i32).caption(caption).format(&text).parse(&read).id_salt(id).fit_value(true);
    if last <= 24 {
        stepper = stepper.wrap(matches!(span, Span::Choice(_)));
        if lists {
            stepper = stepper.list(12);
        }
    }
    ui.add(stepper);
    (i != before).then(|| i as f32 / last as f32)
}

/// What moves a knob, for drawing.
#[derive(Default)]
pub struct Moved {
    /// How far everything together can take it, from 0 to 1.
    pub reach: Option<[f32; 2]>,
    /// Where it is now.
    pub heard: Option<f32>,
}

/// What a knob is for.
pub struct Dial<'a> {
    pub number: &'a str,
    pub label: &'a str,
    pub span: Span,
    /// Where a double click takes it, from 0 to 1.
    pub start: f32,
    pub moved: Moved,
    /// What a route to it ends at.
    pub target: RouteTo,
}

/// The position on a knob's ring for a value from 0 to 1. The kit's knobs turn from 135° over 270°.
fn on_ring(center: Pos2, radius: f32, x: f32) -> Pos2 {
    center + egui::Vec2::angled((135.0 + 270.0 * x).to_radians()) * radius
}

/// A knob of the host's, with its number above it and its name below. What moves it is drawn on the very ring of the
/// knob. Returns where the ring is.
pub fn knob(ui: &mut Ui, cx: &Cx, st: &mut State, top: Pos2, param: &FloatParam, dial: Dial) -> Rect {
    let Dial { number, label, span, start, moved, target } = dial;
    let size = KnobSize::Medium;
    let diameter = size.diameter();
    middle(ui, top + vec2(0.0, 6.0), number, Type::SUBLABEL, cx.skin.ink_3());
    let at = Rect::from_center_size(top + vec2(0.0, 28.0 + diameter / 2.0), vec2(diameter, diameter));
    let steps = span.steps().map_or(1000, |n| n.max(2) as i32 - 1);
    let value = param.value();
    let before = (value * steps as f32).round() as i32;
    let mut i = before;
    // The host may hold a value between two of ours.
    let text = |i: i32| span.text(if i == before { value } else { i as f32 / steps as f32 });
    let typed = std::cell::Cell::new(None);
    let read = |text: &str| {
        typed.set(span.read(text));
        typed.get().map(|x| (x * steps as f32).round() as i32)
    };
    let origin = if span.at(0.0) < 0.0 { steps / 2 } else { 0 };
    let knob = Knob::new(&mut i, 0..=steps).size(size).id_salt(("knob", param_id(param)));
    let knob = knob.format(&text).parse(&read).origin(origin).default((start * steps as f32).round() as i32);
    let knob = knob.wheel_step(if steps == 1000 { 10 } else { 1 });
    let response = knob.show_at(ui, at);
    if response.drag_started() {
        cx.set.begin_set_parameter(param);
    }
    if i != before {
        let to = typed.take().unwrap_or(i as f32 / steps as f32);
        let alone = !response.dragged();
        if alone {
            cx.set.begin_set_parameter(param);
        }
        cx.set.set_parameter(param, to);
        if alone {
            cx.set.end_set_parameter(param);
        }
    }
    if response.drag_stopped() {
        cx.set.end_set_parameter(param);
    }

    // With nothing above or below it, the widget is the ring.
    let (center, radius) = (response.rect.center(), response.rect.height() / 2.0);
    let (p, accent) = (ui.painter(), cx.skin.accent);
    if let Some([from, to]) = moved.reach.filter(|[from, to]| to - from > 0.002) {
        let n = ((to - from) * 64.0).ceil() as usize + 1;
        let points = (0..=n).map(|i| on_ring(center, radius, from + (to - from) * i as f32 / n as f32));
        p.add(Shape::line(points.collect(), Stroke::new(metrics::STROKE_ARC, accent)));
        p.circle_filled(on_ring(center, radius, i as f32 / steps as f32), 3.6, cx.skin.ink);
    }
    if let Some(heard) = moved.heard {
        p.circle_filled(on_ring(center, radius, heard.clamp(0.0, 1.0)), 3.0, accent);
    }
    let low = at.bottom() + 20.0;
    middle(ui, pos2(top.x, low), &clip(ui, label, Type::CAPTION, 142.0), Type::CAPTION, cx.skin.ink_2());
    st.targets.push((at.expand(14.0), target));
    at
}

/// Something that stays the same for a parameter.
fn param_id(param: &FloatParam) -> usize {
    std::ptr::from_ref(param).addr()
}
