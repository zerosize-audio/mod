//! The routes in the selected cell.

use egui::{Align2, CornerRadius, CursorIcon, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use zerosize_ui::{
    Button, Capsule, Icon, Knob, KnobSize, PopupList, Skin, Slider, Type, metrics, paint_empty_ring, paint_tracked,
};
use zerosize_xmod::{Curve, From, Route, RouteId, RouteStatus, To, Unit};

use crate::{Axis, Studio, Xmod, grid::write, words};

const ROW_H: f32 = 44.0;
const BOX_H: f32 = 32.0;
const PAD: f32 = 20.0;
const GAP: f32 = 10.0;
const AMOUNTS_H: f32 = 142.0;
const JOIN_W: f32 = 210.0;
/// A slider moves in this many steps to each side.
const STEPS: f32 = 1000.0;
/// Widths of a row's parts: source, destination, depth, spread, curve, polarity, state, mute, delete.
const PARTS: [f32; 9] = [172.0, 172.0, 216.0, 96.0, 108.0, 52.0, 126.0, 68.0, 52.0];

impl Xmod {
    pub(crate) fn routes(&mut self, ui: &mut Ui, rect: Rect, studio: &Studio) {
        let skin = Skin::current(ui.ctx());
        let (from, to) = self.selected;
        let routes: Vec<Route> = studio.in_cell(from, to).cloned().collect();
        let y = rect.top() + 34.0;
        let mut x = rect.left();
        for (i, (text, color)) in [
            (studio.name(from).to_uppercase(), skin.ink),
            ("→".to_owned(), skin.ink_2()),
            (studio.name(to).to_uppercase(), skin.accent),
            (words::count(routes.len(), "ROUTE"), skin.ink_2()),
        ]
        .into_iter()
        .enumerate()
        {
            let style = if i == 3 { Type::SUBLABEL } else { Type::TAB };
            let text = zerosize_ui::text::ellipsize(ui.painter(), style, &text, 380.0);
            let drawn = paint_tracked(ui.painter(), pos2(x, y), Align2::LEFT_CENTER, &text, style, color);
            x = drawn.right() + 16.0;
        }
        let add = Rect::from_min_size(pos2(rect.right() - 120.0, y - 18.0), vec2(120.0, metrics::BUTTON_H));
        let new = new_route(studio, from, to);
        let mut place = ui.new_child(UiBuilder::new().max_rect(add));
        let clicked = crate::button(&mut place, new.is_some(), Button::new("+ ROUTE").width(120.0));
        if let Some(route) = new.filter(|_| clicked) {
            self.open = Some(route.id);
            self.put(route);
        }

        let top = y + 28.0;
        let amounts_h = if to == Axis::All { AMOUNTS_H } else { 6.0 };
        // As high as its content. If that is too much, the routes scroll.
        let height = if routes.is_empty() { 110.0 } else { 30.0 + ROW_H * routes.len() as f32 + amounts_h };
        let end = (top + height).min(rect.bottom() - 16.0);
        let list = Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), end));
        let frame = Stroke::new(1.0_f32, skin.line());
        ui.painter().rect_stroke(list, CornerRadius::same(metrics::RADIUS_LG), frame, StrokeKind::Inside);
        if routes.is_empty() {
            let text = if new_route(studio, from, to).is_some() { "NO ROUTE HERE YET" } else { "NOTHING TO CONNECT" };
            paint_tracked(ui.painter(), list.center(), Align2::CENTER_CENTER, text, Type::CAPTION, skin.ink_3());
            return;
        }

        let is_open = |r: &&Route| Some(r.id) == self.open;
        let open = routes.iter().find(is_open).or(routes.first()).filter(|_| to == Axis::All).cloned();
        let captions_y = list.top() + 16.0;
        let mut x = list.left() + PAD;
        let dest = if to == Axis::All { "BY ROLE" } else { "DESTINATION" };
        let spread = if to == Axis::All { "SPREAD" } else { "" };
        for (caption, w) in ["SOURCE", dest, "DEPTH", spread, "CURVE", "", "STATE"].into_iter().zip(PARTS) {
            write(ui, pos2(x, captions_y), Align2::LEFT_CENTER, caption, Type::SUBLABEL, w, skin.ink_2());
            x += w + GAP;
        }
        let end = list.bottom() - amounts_h;
        let rows = Rect::from_min_max(pos2(list.left() + 1.0, captions_y + 14.0), pos2(list.right() - 1.0, end));
        let mut place = ui.new_child(UiBuilder::new().max_rect(rows));
        ScrollArea::vertical().id_salt("xmod-routes").auto_shrink(false).show(&mut place, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for route in &routes {
                let (row, _) = ui.allocate_exact_size(vec2(rows.width(), ROW_H), Sense::hover());
                let is_open = routes.len() > 1 && open.as_ref().is_some_and(|o| o.id == route.id);
                self.route(ui, row, route, studio, is_open);
            }
        });
        if let Some(route) = open {
            let below = Rect::from_min_max(pos2(list.left() + PAD, end), pos2(list.right() - PAD, list.bottom()));
            self.each_synth(ui, below, &route, studio);
        }
    }

    fn route(&mut self, ui: &mut Ui, row: Rect, route: &Route, studio: &Studio, is_open: bool) {
        let skin = Skin::current(ui.ctx());
        if is_open {
            let mark = Rect::from_min_size(row.min + vec2(6.0, 14.0), vec2(2.0, ROW_H - 28.0));
            ui.painter().rect_filled(mark, 0.0, skin.accent);
        }
        let id = ui.id().with(("xmod-route", route.id.0));
        let (from, to) = self.selected;
        let card = |axis| if let Axis::Synth(id) = axis { studio.card(id) } else { None };
        let mut new = route.clone();
        let mut x = row.left() + PAD;
        let mut parts = PARTS.into_iter().map(|w| {
            let part = Rect::from_min_size(pos2(x, row.center().y - BOX_H / 2.0), vec2(w, BOX_H));
            x += w + GAP;
            part
        });
        let mut part = || parts.next().unwrap_or(row);

        let sources: Vec<(From, String)> = match (from, card(from)) {
            (Axis::Synth(instance), Some(c)) => {
                let from = |port: &str| From::Port { instance, port: port.to_owned() };
                c.sources.iter().map(|s| (from(&s.id), words::port(&s.group, &s.name))).collect()
            }
            _ => words::SOURCE_ROLES.map(|(role, text)| (From::All(role), text.to_owned())).into(),
        };
        if let Some(from) =
            choose(ui, part(), id.with("from"), &sources, &route.from, &words::source(route, card(from)))
        {
            new.from = from;
        }
        let dests: Vec<(To, String)> = match (to, card(to)) {
            (Axis::Synth(instance), Some(c)) => {
                let to = |port: &str| To::Port { instance, port: port.to_owned() };
                c.dests.iter().map(|d| (to(&d.id), words::port(&d.group, &d.name))).collect()
            }
            _ => words::DEST_ROLES.map(|(role, text)| (To::All(role), text.to_owned())).into(),
        };
        if let Some(to) = choose(ui, part(), id.with("to"), &dests, &route.to, &words::dest(route, card(to))) {
            // The same share of the new range: 12 semitones are not 12 octaves.
            let share = route.depth / range(studio, &route.to).0;
            new.depth = share * range(studio, &to).0;
            new.to = to;
        }

        let (max, unit) = range(studio, &route.to);
        let step = |depth: f32| (depth / max * STEPS).round() as i32;
        let value = |step: i32| step as f32 / STEPS * max;
        let mut depth = step(route.depth);
        let format = |s: i32| words::depth(if s == step(route.depth) { route.depth } else { value(s) }, unit);
        let parse = |text: &str| words::read_depth(text, unit).map(step);
        let place = part();
        let slider = Slider::new(&mut depth, -(STEPS as i32)..=STEPS as i32).origin(0).id_salt(id);
        let slider = slider.track(place.width() - 86.0).readout(80.0).format(&format).parse(&parse);
        if ui.put(place, slider).changed() {
            new.depth = value(depth);
        }

        let place = part();
        if to == Axis::All {
            let spreads = words::SPREADS.map(|(s, text)| (s, text.to_owned()));
            let shown = words::of(&words::SPREADS, route.spread);
            new.spread = choose(ui, place, id.with("spread"), &spreads, &route.spread, shown).unwrap_or(route.spread);
        }
        let shapes = words::SHAPES.map(|(s, text)| (s, text.to_owned()));
        let shown = words::of(&words::SHAPES, route.curve.shape);
        let shape = choose(ui, part(), id.with("curve"), &shapes, &route.curve.shape, shown);
        let inverted =
            ui.put(part(), Button::new("INV").width(52.0).height(BOX_H).active(route.curve.inverted)).clicked();
        new.curve = Curve { shape: shape.unwrap_or(route.curve.shape), inverted: route.curve.inverted != inverted };

        let place = part();
        let status: Vec<&RouteStatus> = studio.status.iter().filter(|s| s.route == route.id).collect();
        let (state, detail, is_bad) = words::state(route, self.panel.is_muted(), &status);
        let color = if is_bad { skin.danger } else { skin.ink };
        let y = if detail.is_empty() { 0.0 } else { 8.0 };
        let at = place.left_center();
        write(ui, at - vec2(0.0, y), Align2::LEFT_CENTER, &state, Type::SUBLABEL, place.width(), color);
        write(ui, at + vec2(0.0, y), Align2::LEFT_CENTER, &detail, Type::SUBLABEL, place.width(), skin.ink_3());

        if ui.put(part(), Button::new("MUTE").width(68.0).height(BOX_H).active(route.muted)).clicked() {
            new.muted = !route.muted;
        }
        if ui.put(part(), Button::new("DEL").width(52.0).height(BOX_H)).clicked() {
            self.panel.remove(route.id);
        } else if new != *route {
            self.open = Some(route.id);
            self.put(new);
        } else if ui.rect_contains_pointer(row) && ui.input(|i| i.pointer.primary_pressed()) {
            self.open = Some(route.id);
        }
    }

    /// The amounts of a route to ALL.
    fn each_synth(&mut self, ui: &mut Ui, rect: Rect, route: &Route, studio: &Studio) {
        let skin = Skin::current(ui.ctx());
        ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0_f32, skin.line()));
        let at = pos2(rect.left(), rect.top() + 14.0);
        let (To::All(role), From::Port { instance: sender, .. }) = (&route.to, &route.from) else { return };
        paint_tracked(
            ui.painter(),
            at,
            Align2::LEFT_CENTER,
            "EACH SYNTH, ITS OWN AMOUNT",
            Type::SUBLABEL,
            skin.ink_2(),
        );

        let mut new = route.clone();
        for (y, on, text) in
            [(50.0, &mut new.new_synths_join, "NEW SYNTHS JOIN"), (94.0, &mut new.include_self, "SENDER JOINS")]
        {
            let place = Rect::from_min_size(pos2(rect.right() - JOIN_W, rect.top() + y - 18.0), vec2(JOIN_W, 36.0));
            ui.put(place, Capsule::new(on, text).width(JOIN_W));
        }
        if new != *route {
            self.put(new);
        }

        let cards: Vec<_> = studio.cards.iter().filter(|c| c.id != *sender || route.include_self).collect();
        let area = Rect::from_min_max(pos2(rect.left(), rect.top() + 26.0), rect.max - vec2(JOIN_W + 20.0, 4.0));
        let column_w = (area.width() / cards.len().max(1) as f32).clamp(96.0, 190.0);
        let mut place = ui.new_child(UiBuilder::new().max_rect(area));
        ScrollArea::horizontal().id_salt(("xmod-amounts", route.id.0)).auto_shrink(false).show(&mut place, |ui| {
            let width = column_w * cards.len() as f32;
            let (all, _) = ui.allocate_exact_size(vec2(width, area.height() - 2.0), Sense::hover());
            for (i, card) in cards.iter().enumerate() {
                let x = all.left() + (i as f32 + 0.5) * column_w;
                let ring = Rect::from_center_size(pos2(x, all.top() + 36.0), vec2(68.0, 68.0));
                let plays: Vec<_> = card.dests.iter().filter(|d| d.role == Some(*role)).collect();
                let amount = self.amount(card, route);
                let detail = match plays.len() {
                    0 => {
                        paint_empty_ring(ui.painter(), &skin, ring.center(), KnobSize::Small);
                        format!("NO {}", words::of(&words::DEST_ROLES, *role))
                    }
                    n => {
                        let more = if n > 1 { format!(" +{}", n - 1) } else { String::new() };
                        let long = words::port(&plays[0].group, &plays[0].name) + &more;
                        let fits = zerosize_ui::tracked_width(ui.painter(), Type::SUBLABEL, &long) <= column_w - 8.0;
                        if fits { long } else { plays[0].name.to_uppercase() + &more }
                    }
                };
                if !plays.is_empty() {
                    let mut percent = (amount * 100.0).round() as i32;
                    let format = |v: i32| if v == 0 { "OFF".into() } else { format!("{v}%") };
                    let parse = |t: &str| {
                        let t = t.trim().trim_end_matches('%');
                        if t.eq_ignore_ascii_case("off") { Some(0) } else { t.trim().parse().ok() }
                    };
                    let knob = Knob::new(&mut percent, -100..=100).size(KnobSize::Small).origin(0).default(100);
                    let knob = knob.format(&format).parse(&parse).id_salt((card.id.0, route.id.0));
                    if knob.show_at(ui, ring).changed() {
                        self.set_amount(card.id, route.id, percent as f32 / 100.0);
                    }
                }
                let ink = if plays.is_empty() || amount == 0.0 { skin.ink_off() } else { skin.ink };
                let (name, at) = (card.name.to_uppercase(), pos2(x, all.top() + 82.0));
                write(ui, at, Align2::CENTER_CENTER, &name, Type::SUBLABEL, column_w - 8.0, ink);
                let ink = if plays.is_empty() || amount == 0.0 { skin.ink_off() } else { skin.ink_3() };
                write(ui, at + vec2(0.0, 16.0), Align2::CENTER_CENTER, &detail, Type::SUBLABEL, column_w - 8.0, ink);
            }
        });
    }
}

/// The depth at the end of the slider, and its unit.
fn range(studio: &Studio, to: &To) -> (f32, Unit) {
    let all = studio.cards.iter().flat_map(|c| c.dests.iter().map(move |d| (c.id, d)));
    match to {
        To::Port { instance, port } => all
            .into_iter()
            .find(|(id, d)| id == instance && d.id == *port)
            .map_or((1.0, Unit::Normalized), |(_, d)| (d.max_depth, d.unit)),
        To::All(role) => {
            let deepest = all.filter(|(_, d)| d.role == Some(*role)).map(|(_, d)| d.max_depth).fold(0.0, f32::max);
            (if deepest > 0.0 { deepest } else { 1.0 }, role.unit())
        }
    }
}

/// A gentle route between two synths. `None` if one of them has nothing to offer.
fn new_route(studio: &Studio, from: Axis, to: Axis) -> Option<Route> {
    use zerosize_xmod::{DestRole, Rate, SourceRole};
    let from = match from {
        Axis::Synth(instance) => {
            let sources = &studio.card(instance)?.sources;
            // Something slow is a better start than audio.
            let is_lfo = |s: &&zerosize_xmod::SourceCard| s.role == Some(SourceRole::Lfo);
            let slow = |s: &&zerosize_xmod::SourceCard| s.rate == Rate::Control;
            let source = sources.iter().find(is_lfo).or_else(|| sources.iter().find(slow)).or(sources.first())?;
            From::Port { instance, port: source.id.clone() }
        }
        Axis::All => From::All(SourceRole::Level),
    };
    let to = match to {
        Axis::Synth(instance) => {
            let dests = &studio.card(instance)?.dests;
            let cutoff = dests.iter().find(|d| d.role == Some(DestRole::Cutoff));
            To::Port { instance, port: cutoff.or(dests.first())?.id.clone() }
        }
        Axis::All => To::All(DestRole::Cutoff),
    };
    let mut route = Route::new(from, to, 0.0);
    route.id = RouteId::random();
    route.depth = 0.25 * range(studio, &route.to).0;
    Some(route)
}

/// A value that opens a list of all others.
fn choose<T: Clone + PartialEq>(
    ui: &mut Ui,
    rect: Rect,
    id: egui::Id,
    items: &[(T, String)],
    current: &T,
    shown: &str,
) -> Option<T> {
    let skin = Skin::current(ui.ctx());
    let field = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let is_open = PopupList::is_open(ui.ctx(), id);
    if field.clicked() {
        PopupList::set_open(ui.ctx(), id, !is_open);
    }
    let line = if is_open || field.hovered() { skin.ink_3() } else { skin.line_hi() };
    let stroke = Stroke::new(1.0_f32, line);
    ui.painter().rect_stroke(rect, CornerRadius::same(metrics::RADIUS_MD), stroke, StrokeKind::Inside);
    write(
        ui,
        rect.left_center() + vec2(12.0, 0.0),
        Align2::LEFT_CENTER,
        shown,
        Type::SUBLABEL,
        rect.width() - 34.0,
        skin.ink,
    );
    Icon::Down.paint_sized(ui.painter(), rect.right_center() - vec2(13.0, 0.0), skin.ink_2(), 7.0);
    if !is_open {
        return None;
    }
    let texts: Vec<&str> = items.iter().map(|(_, text)| text.as_str()).collect();
    let current = items.iter().position(|(value, _)| value == current);
    let rows = if items.len() > 80 { 30 } else { PopupList::ROWS };
    let list = PopupList::new(id, &texts).current(current).rows(rows).show(ui, rect);
    if list.close {
        PopupList::set_open(ui.ctx(), id, false);
    }
    list.picked.map(|i| items[i].0.clone())
}
