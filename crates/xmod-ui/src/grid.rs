//! Who modulates whom.

use std::cell::RefCell;

use egui::{Align2, CornerRadius, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use zerosize_ui::{Icon, Skin, Type, entry, metrics, paint_tracked, text, tracked_width};
use zerosize_xmod::Route;

use crate::{Axis, Studio, Xmod, words};

/// Synths in view at once.
const VIEW: usize = 6;
const NAMES_W: f32 = 170.0;
const COLUMN_W: f32 = 220.0;
const HEAD_H: f32 = 74.0;
const ROW_H: f32 = 52.0;
const PAD: f32 = 12.0;

/// Text that is cut to fit.
pub(crate) fn write(ui: &Ui, at: Pos2, align: Align2, text: &str, style: Type, width: f32, color: egui::Color32) {
    let p = ui.painter();
    paint_tracked(p, at, align, &text::ellipsize(p, style, text, width), style, color);
}

const NAME: Type = Type::CAPTION;

impl Xmod {
    /// Draws the grid at the top of `rect`, and returns where it ends.
    pub(crate) fn grid(&mut self, ui: &mut Ui, rect: Rect, studio: &Studio) -> f32 {
        let skin = Skin::current(ui.ctx());
        let count = studio.cards.len();
        let shown = count.min(VIEW);
        // Start with this synth in view.
        let mine = studio.cards.iter().position(|c| c.id == studio.me).unwrap_or(0);
        let scroll = self.scroll.unwrap_or([(mine + 1).saturating_sub(VIEW); 2]).map(|first| first.min(count - shown));
        self.scroll = Some(scroll);
        let axes = |first: usize| studio.cards[first..first + shown].iter().map(|c| Axis::Synth(c.id));
        let rows: Vec<Axis> = axes(scroll[0]).chain([Axis::All]).collect();
        let columns: Vec<Axis> = [Axis::All].into_iter().chain(axes(scroll[1])).collect();
        let column_w = ((rect.width() - NAMES_W) / columns.len() as f32).min(COLUMN_W);
        let left = rect.left() + NAMES_W;
        let top = rect.top() + HEAD_H - 20.0;
        let right = left + column_w * columns.len() as f32;
        let bottom = top + ROW_H * rows.len() as f32;

        let (head_y, name_y) = (rect.top() - 14.0, top - 32.0);
        self.pager(ui, pos2(left, head_y), "DESTINATIONS", "→", 1, count);
        self.pager(ui, pos2(rect.left(), name_y), "SOURCES", "↓", 0, count);
        self.notices(ui, pos2(rect.right(), head_y), rect.right() - left - 330.0);

        for (i, axis) in columns.iter().enumerate() {
            let x = left + (i as f32 + 0.5) * column_w;
            let (name, below, is_me) = title(studio, *axis, "EVERY SYNTH");
            write(ui, pos2(x, name_y), Align2::CENTER_CENTER, &name, NAME, column_w - 12.0, skin.ink);
            let color = if is_me { skin.accent } else { skin.ink_2() };
            write(ui, pos2(x, name_y + 17.0), Align2::CENTER_CENTER, &below, Type::SUBLABEL, column_w - 12.0, color);
        }
        for (i, axis) in rows.iter().enumerate() {
            let row = Rect::from_min_size(pos2(rect.left(), top + i as f32 * ROW_H), vec2(NAMES_W, ROW_H));
            let (name, below, is_me) = title(studio, *axis, "SUM OF ALL OTHERS");
            if !self.rename(ui, row, *axis, &name) {
                let at = pos2(row.left(), row.center().y - if below.is_empty() { 0.0 } else { 9.0 });
                write(ui, at, Align2::LEFT_CENTER, &name, NAME, NAMES_W - 12.0, skin.ink);
            }
            let color = if is_me { skin.accent } else { skin.ink_2() };
            let at = pos2(row.left(), row.center().y + 10.0);
            write(ui, at, Align2::LEFT_CENTER, &below, Type::SUBLABEL, NAMES_W - 12.0, color);
        }

        let line = Stroke::new(1.0_f32, skin.line());
        for i in 0..=rows.len() {
            ui.painter().hline(rect.left()..=right, top + i as f32 * ROW_H, line);
        }
        for i in 0..=columns.len() {
            ui.painter().vline(left + i as f32 * column_w, top..=bottom, line);
        }
        for (y, from) in rows.iter().enumerate() {
            for (x, to) in columns.iter().enumerate() {
                let at = pos2(left + x as f32 * column_w, top + y as f32 * ROW_H);
                self.cell(ui, Rect::from_min_size(at, vec2(column_w, ROW_H)), (*from, *to), studio);
            }
        }
        self.wheel(ui, Rect::from_min_max(rect.min, pos2(right, bottom)), count);
        bottom
    }

    /// A caption, and which synths are in view if there are too many.
    fn pager(&mut self, ui: &mut Ui, at: Pos2, caption: &str, arrow: &str, axis: usize, count: usize) {
        let skin = Skin::current(ui.ctx());
        let caption = paint_tracked(ui.painter(), at, Align2::LEFT_CENTER, caption, Type::SUBLABEL, skin.ink_2());
        if count <= VIEW {
            let at = pos2(caption.right() + 10.0, at.y);
            paint_tracked(ui.painter(), at, Align2::LEFT_CENTER, arrow, Type::SUBLABEL, skin.ink_2());
            return;
        }
        let mut scroll = self.scroll.unwrap_or_default();
        let first = scroll[axis];
        // Rows have less room: their numbers stand under the caption.
        let x = if axis == 0 { at.x } else { caption.right() + 16.0 };
        let y = if axis == 0 { at.y + 17.0 } else { at.y };
        let (back, forward) = (Icon::Left, Icon::Right);
        let numbers = format!("{}–{} OF {count}", first + 1, first + VIEW);
        let width = tracked_width(ui.painter(), Type::SUBLABEL, &numbers);
        paint_tracked(ui.painter(), pos2(x + 20.0, y), Align2::LEFT_CENTER, &numbers, Type::SUBLABEL, skin.ink);
        for (icon, x, target) in [
            (back, x + 5.0, first.checked_sub(1)),
            (forward, x + width + 35.0, Some(first + 1).filter(|f| f + VIEW <= count)),
        ] {
            let hit = Rect::from_center_size(pos2(x, y), vec2(22.0, 20.0));
            let button = ui.interact(hit, ui.id().with(("xmod-page", axis, icon as usize)), Sense::click());
            let color = match target {
                None => skin.ink_off(),
                Some(_) if button.hovered() => skin.ink,
                Some(_) => skin.ink_2(),
            };
            icon.paint(ui.painter(), hit.center(), color);
            if let Some(target) = target.filter(|_| button.clicked()) {
                scroll[axis] = target;
                self.scroll = Some(scroll);
            }
        }
    }

    /// The wheel moves the rows, and with Shift the columns.
    fn wheel(&mut self, ui: &Ui, rect: Rect, count: usize) {
        if count <= VIEW || !ui.rect_contains_pointer(rect) {
            return;
        }
        let moved = ui.input(|i| {
            i.events.iter().fold(egui::Vec2::ZERO, |sum, e| match e {
                egui::Event::MouseWheel { delta, modifiers, .. } if modifiers.shift => sum + delta.yx(),
                egui::Event::MouseWheel { delta, .. } => sum + *delta,
                _ => sum,
            })
        });
        for (first, moved) in self.scroll.iter_mut().flatten().zip([moved.y, moved.x]) {
            if moved != 0.0 {
                *first = if moved > 0.0 { first.saturating_sub(1) } else { (*first + 1).min(count - VIEW) };
            }
        }
    }

    /// What keeps synths apart, at the right of the first line.
    fn notices(&self, ui: &Ui, at: Pos2, width: f32) {
        let skin = Skin::current(ui.ctx());
        let (text, color) = if let Some(problem) = self.panel.problem() {
            (format!("XMOD IS OFF: {problem}"), skin.danger)
        } else {
            let outdated = self.panel.outdated();
            let name = |is_older| {
                let names = outdated.iter().filter(|o| o.is_older == is_older);
                names.map(|o| format!("{} ({} {})", o.name, o.synth, o.version)).collect::<Vec<_>>().join(", ")
            };
            match (name(true), name(false)) {
                (older, _) if !older.is_empty() => (format!("NEEDS UPDATE: {older}"), skin.accent),
                (_, newer) if !newer.is_empty() => (format!("UPDATE THIS SYNTH TO REACH {newer}"), skin.accent),
                _ => return,
            }
        };
        write(ui, at, Align2::RIGHT_CENTER, &text.to_uppercase(), Type::SUBLABEL, width, color);
    }

    /// A double click on a synth's name renames it. `true` while it is typed.
    fn rename(&self, ui: &mut Ui, row: Rect, axis: Axis, name: &str) -> bool {
        let Axis::Synth(id) = axis else { return false };
        let place = Rect::from_min_size(row.min + vec2(0.0, 5.0), vec2(NAMES_W - 12.0, ROW_H - 10.0));
        let label = ui.interact(place, ui.id().with(("xmod-name", id.0)), Sense::click());
        let key: Id = label.id.with("typed");
        if label.double_clicked() {
            entry::open(ui.ctx(), key, name.to_owned());
        }
        let typed = RefCell::new(String::new());
        let read = |text: &str| {
            text.trim().clone_into(&mut typed.borrow_mut());
            (!text.trim().is_empty()).then_some(0)
        };
        if entry::show(ui, key, place, &read).is_some() {
            self.panel.rename(id, &typed.borrow());
        }
        entry::is_open(ui.ctx(), key)
    }

    fn cell(&mut self, ui: &mut Ui, rect: Rect, (from, to): (Axis, Axis), studio: &Studio) {
        let skin = Skin::current(ui.ctx());
        let routes: Vec<&Route> = studio.in_cell(from, to).collect();
        if (from, to) == (Axis::All, Axis::All) {
            paint_tracked(ui.painter(), rect.center(), Align2::CENTER_CENTER, "—", Type::VALUE_SM, skin.ink_off());
            return;
        }
        let id = ui.id().with(("xmod-cell", axis_key(from), axis_key(to)));
        let hit = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if hit.clicked() {
            (self.selected, self.open) = ((from, to), None);
        }
        let is_selected = self.selected == (from, to);
        let p = ui.painter();
        if is_selected || hit.hovered() {
            p.rect_filled(rect.shrink(1.0), CornerRadius::ZERO, if is_selected { skin.press() } else { skin.field() });
        }
        if let Some(first) = routes.first() {
            let card = |axis| if let Axis::Synth(id) = axis { studio.card(id) } else { None };
            let is_silent = routes.iter().all(|r| r.muted) || self.panel.is_muted();
            let (ink, ink_2) = if is_silent { (skin.ink_off(), skin.ink_off()) } else { (skin.ink, skin.ink_2()) };
            let (x, width) = (rect.left() + PAD, rect.width() - 2.0 * PAD);
            let more = if routes.len() > 1 { format!("+{}", routes.len() - 1) } else { String::new() };
            let more_w = tracked_width(p, Type::SUBLABEL, &more);
            let at = pos2(rect.right() - PAD, rect.top() + 14.0);
            paint_tracked(p, at, Align2::RIGHT_CENTER, &more, Type::SUBLABEL, ink_2);
            let source = words::source(first, card(from));
            write(ui, pos2(x, at.y), Align2::LEFT_CENTER, &source, Type::SUBLABEL, width - more_w - 6.0, ink);
            let mut dest = format!("→ {}", words::dest(first, card(to)));
            if tracked_width(p, Type::SUBLABEL, &dest) > width
                && let Some(short) = words::short(first, card(to))
            {
                dest = format!("→ {short}");
            }
            write(ui, pos2(x, at.y + 16.0), Align2::LEFT_CENTER, &dest, Type::SUBLABEL, width, ink_2);

            let bar = Rect::from_min_size(pos2(x, rect.bottom() - 8.0), vec2(width, 2.0));
            let p = ui.painter();
            p.rect_filled(bar, 0.0, skin.line());
            let level = routes.iter().map(|r| level(studio, r)).fold(0.0, f32::max);
            let filled = Rect::from_min_size(bar.min, vec2(width * level, 2.0));
            p.rect_filled(filled, 0.0, if is_selected { skin.accent } else { skin.ink });
        } else {
            p.circle_filled(rect.center(), 1.5, if is_selected { skin.accent } else { skin.grid() });
        }
        if is_selected {
            let stroke = Stroke::new(metrics::STROKE_NODE, skin.accent);
            p.rect_stroke(rect, CornerRadius::same(metrics::RADIUS_LG), stroke, StrokeKind::Inside);
        }
    }
}

/// How much a route moves its destination right now, from 0 to 1.
fn level(studio: &Studio, route: &Route) -> f32 {
    let of = studio.status.iter().filter(|s| s.route == route.id);
    let part = of.filter_map(|s| {
        let dest = studio.card(s.synth)?.dests.iter().find(|d| d.id == s.dest)?;
        Some((s.level / dest.max_depth).clamp(0.0, 1.0))
    });
    part.fold(0.0, f32::max)
}

fn axis_key(axis: Axis) -> u128 {
    if let Axis::Synth(id) = axis { id.0 } else { 0 }
}

/// Name, second line, and whether it is this synth.
fn title(studio: &Studio, axis: Axis, all: &str) -> (String, String, bool) {
    let Axis::Synth(id) = axis else { return ("ALL".into(), all.into(), false) };
    let name = studio.name(axis).to_uppercase();
    let synth = studio.card(id).map(|c| c.synth.to_uppercase()).unwrap_or_default();
    let is_me = id == studio.me;
    let below = match (is_me, name.starts_with(&synth)) {
        (true, _) => "THIS SYNTH".into(),
        (false, true) => String::new(),
        (false, false) => synth,
    };
    (name, below, is_me)
}
