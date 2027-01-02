//! The routes in the selected cell.

use egui::{Align2, CornerRadius, CursorIcon, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use zerosize_ui::{Button, Icon, PopupList, Skin, Slider, Type, metrics, paint_tracked};
use zerosize_xmod::{Address, Curve, Rate, Route, Unit};

use crate::{Cell, Studio, Xmod, grid::write, words};

const ROW_H: f32 = 44.0;
const BOX_H: f32 = 32.0;
const PAD: f32 = 20.0;
const GAP: f32 = 10.0;
/// A slider moves in this many steps to each side.
const STEPS: f32 = 1000.0;
/// Widths of a row's parts: source, destination, depth, curve, polarity, state, mute, delete.
const PARTS: [f32; 8] = [225.0, 225.0, 216.0, 108.0, 52.0, 126.0, 68.0, 52.0];

impl Xmod {
    pub(crate) fn routes(&mut self, ui: &mut Ui, rect: Rect, studio: &Studio) {
        let skin = Skin::current(ui.ctx());
        let cell = self.selected.unwrap_or_else(|| studio.first_cell());
        let routes: Vec<Route> = studio.in_cell(cell).cloned().collect();
        let y = rect.top() + 34.0;
        let mut x = rect.left();
        for (i, (text, color)) in [
            (studio.name(cell.0).to_uppercase(), skin.ink),
            ("→".to_owned(), skin.ink_2()),
            (studio.name(cell.1).to_uppercase(), skin.accent),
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
        let new = new_route(studio, cell);
        let mut place = ui.new_child(UiBuilder::new().max_rect(add));
        let clicked = crate::button(&mut place, new.is_some(), Button::new("+ ROUTE").width(120.0));
        if let Some(route) = new.filter(|_| clicked) {
            self.put(route);
        }

        let top = y + 28.0;
        // As high as its content. If that is too much, the routes scroll.
        let height = if routes.is_empty() { 110.0 } else { 36.0 + ROW_H * routes.len() as f32 };
        let end = (top + height).min(rect.bottom() - 16.0);
        let list = Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), end));
        let frame = Stroke::new(1.0_f32, skin.line());
        ui.painter().rect_stroke(list, CornerRadius::same(metrics::RADIUS_LG), frame, StrokeKind::Inside);
        if routes.is_empty() {
            let text = if new_route(studio, cell).is_some() { "NO ROUTE HERE YET" } else { "NOTHING TO CONNECT" };
            paint_tracked(ui.painter(), list.center(), Align2::CENTER_CENTER, text, Type::CAPTION, skin.ink_3());
            return;
        }

        let captions_y = list.top() + 16.0;
        let mut x = list.left() + PAD;
        for (caption, w) in ["SOURCE", "DESTINATION", "DEPTH", "CURVE", "", "STATE"].into_iter().zip(PARTS) {
            write(ui, pos2(x, captions_y), Align2::LEFT_CENTER, caption, Type::SUBLABEL, w, skin.ink_2());
            x += w + GAP;
        }
        let end = list.bottom() - 6.0;
        let rows = Rect::from_min_max(pos2(list.left() + 1.0, captions_y + 14.0), pos2(list.right() - 1.0, end));
        let mut place = ui.new_child(UiBuilder::new().max_rect(rows));
        ScrollArea::vertical().id_salt("xmod-routes").auto_shrink(false).show(&mut place, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for route in &routes {
                let (row, _) = ui.allocate_exact_size(vec2(rows.width(), ROW_H), Sense::hover());
                self.route(ui, row, route, studio);
            }
        });
    }

    fn route(&mut self, ui: &mut Ui, row: Rect, route: &Route, studio: &Studio) {
        let skin = Skin::current(ui.ctx());
        let id = ui.scope_id().with(("xmod-route", route.id.0));
        let (from, to) = (studio.card(route.from.instance), studio.card(route.to.instance));
        let mut new = route.clone();
        let mut x = row.left() + PAD;
        let mut parts = PARTS.into_iter().map(|w| {
            let part = Rect::from_min_size(pos2(x, row.center().y - BOX_H / 2.0), vec2(w, BOX_H));
            x += w + GAP;
            part
        });
        let mut part = || parts.next().unwrap_or(row);

        // Notes only go to an input for notes, and signals to the others.
        let source = from.and_then(|c| c.sources.iter().find(|s| s.id == route.from.port)).map(|s| s.rate);
        let dest = to.and_then(|c| c.dests.iter().find(|d| d.id == route.to.port)).map(|d| d.rate);
        let of_notes = source.or(dest) == Some(Rate::Notes);
        let fits = |rate: Rate| (rate == Rate::Notes) == of_notes;
        let sources = from.map_or(&[][..], |c| &c.sources).iter().filter(|s| fits(s.rate));
        let sources: Vec<_> = sources.map(|s| Port { id: &s.id, group: &s.group, name: &s.name }).collect();
        let shown = words::source(route, from);
        if let Some(port) = choose_port(ui, part(), id.with("from"), &sources, &route.from.port, &shown) {
            new.from.port = port;
        }
        let dests = to.map_or(&[][..], |c| &c.dests).iter().filter(|d| fits(d.rate));
        let dests: Vec<_> = dests.map(|d| Port { id: &d.id, group: &d.group, name: &d.name }).collect();
        let shown = words::dest(route, to);
        if let Some(port) = choose_port(ui, part(), id.with("to"), &dests, &route.to.port, &shown) {
            // The same share of the new range: 12 semitones are not 12 octaves.
            let share = route.depth / range(studio, &route.to).0;
            new.to.port = port;
            new.depth = share * range(studio, &new.to).0;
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

        let shapes = words::SHAPES.map(|(s, text)| (s, text.to_owned()));
        let shown = words::of(&words::SHAPES, route.curve.shape);
        let shape = choose(ui, part(), id.with("curve"), &shapes, &route.curve.shape, shown);
        let inverted =
            ui.put(part(), Button::new("INV").width(52.0).height(BOX_H).active(route.curve.inverted)).clicked();
        new.curve = Curve { shape: shape.unwrap_or(route.curve.shape), inverted: route.curve.inverted != inverted };

        let place = part();
        let status = studio.status.iter().find(|s| s.route == route.id);
        let is_muted = route.muted || self.panel.is_muted();
        let (state, detail, is_bad) = words::state(is_muted, status);
        let color = if is_bad { skin.danger } else { skin.ink };
        let y = if detail.is_empty() { 0.0 } else { 8.0 };
        let at = place.left_center();
        write(ui, at - vec2(0.0, y), Align2::LEFT_CENTER, state, Type::SUBLABEL, place.width(), color);
        write(ui, at + vec2(0.0, y), Align2::LEFT_CENTER, &detail, Type::SUBLABEL, place.width(), skin.ink_3());

        if ui.put(part(), Button::new("MUTE").width(68.0).height(BOX_H).active(route.muted)).clicked() {
            new.muted = !route.muted;
        }
        if ui.put(part(), Button::new("DEL").width(52.0).height(BOX_H)).clicked() {
            self.panel.remove(route.id);
        } else if new != *route {
            self.put(new);
        }
    }
}

/// The depth at the end of the slider, and its unit.
fn range(studio: &Studio, to: &Address) -> (f32, Unit) {
    let dest = studio.card(to.instance).and_then(|c| c.dests.iter().find(|d| d.id == to.port));
    dest.map_or((1.0, Unit::Normalized), |d| (d.max_depth, d.unit))
}

/// A gentle route between two synths: the first slow source to the first destination. `None` if there is none.
fn new_route(studio: &Studio, (from, to): Cell) -> Option<Route> {
    let sources = &studio.card(from)?.sources;
    let is_signal = |rate: Rate| rate != Rate::Notes;
    let source = sources.iter().find(|s| s.rate == Rate::Control).or(sources.iter().find(|s| is_signal(s.rate)))?;
    let dest = studio.card(to)?.dests.iter().find(|d| is_signal(d.rate))?;
    let address = |instance, port: &str| Address { instance, port: port.to_owned() };
    Some(Route::new(address(from, &source.id), address(to, &dest.id), 0.25 * dest.max_depth))
}

/// A source or destination in a list.
struct Port<'a> {
    id: &'a str,
    group: &'a str,
    name: &'a str,
}

/// More ports than this do not fit into one list.
const MAX_LIST: usize = 120;

/// A port that opens a list of all others. If there are too many for one list, there is one for each group, and a list
/// of the groups.
fn choose_port(
    ui: &mut Ui,
    rect: Rect,
    id: egui::Id,
    ports: &[Port<'_>],
    current: &str,
    shown: &str,
) -> Option<String> {
    let text = |port: &Port<'_>| words::port(port.group, port.name);
    if ports.len() <= MAX_LIST {
        let items: Vec<_> = ports.iter().map(|p| (p.id.to_owned(), text(p))).collect();
        return choose(ui, rect, id, &items, &current.to_owned(), shown);
    }
    // The group whose ports are shown. The list begins where the route is now.
    let slot = id.with("group");
    if !field(ui, rect, id, shown) {
        ui.data_mut(|d| d.remove::<Option<String>>(slot));
        return None;
    }
    let now = ports.iter().find(|p| p.id == current).map(|p| p.group.to_owned());
    let group = ui.data(|d| d.get_temp::<Option<String>>(slot)).unwrap_or_else(|| now.clone());
    let mut next = group.clone();
    let mut picked = None;
    let close = if let Some(group) = &group {
        let ports: Vec<_> = ports.iter().filter(|p| p.group == group).collect();
        let texts: Vec<String> =
            std::iter::once("← ALL GROUPS".to_owned()).chain(ports.iter().map(|p| text(p))).collect();
        let at = ports.iter().position(|p| p.id == current).map(|i| i + 1);
        let list = PopupList::new(id.with(group), &texts).current(at).show(ui, rect);
        match list.picked {
            Some(0) => next = None,
            Some(i) => picked = Some(ports[i - 1].id.to_owned()),
            None => {}
        }
        list.close && list.picked != Some(0)
    } else {
        let mut groups: Vec<&str> = Vec::new();
        for port in ports {
            if !groups.contains(&port.group) {
                groups.push(port.group);
            }
        }
        let texts: Vec<String> = groups.iter().map(|g| g.to_uppercase()).collect();
        let at = groups.iter().position(|g| Some(*g) == now.as_deref());
        let list = PopupList::new(id.with("groups"), &texts).current(at).show(ui, rect);
        if let Some(i) = list.picked {
            next = Some(groups[i].to_owned());
        }
        list.close && list.picked.is_none()
    };
    ui.data_mut(|d| d.insert_temp(slot, next));
    if close {
        PopupList::set_open(ui.ctx(), id, false);
    }
    picked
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
    if !field(ui, rect, id, shown) {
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

/// Draws a value that a click opens or closes the list of. Returns whether that is open.
fn field(ui: &mut Ui, rect: Rect, id: egui::Id, shown: &str) -> bool {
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
    is_open
}
