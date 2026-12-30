//! The XMOD page: every source, destination and route of the studio.
//!
//! The page draws in the skin that the synth has installed with `zerosize-ui`, and has no colour of its own.
//!
//! ```no_run
//! # use zerosize_ui::Header;
//! # use zerosize_xmod_ui::Xmod;
//! // Once, when the editor opens:
//! # fn open(panel: zerosize_xmod::Panel) -> Xmod {
//! let xmod = Xmod::new(panel);
//! # xmod }
//! // Every frame, while the XMOD tab is selected:
//! # fn frame(ui: &mut egui::Ui, content: egui::Rect, xmod: &Xmod, page: &mut Xmod) {
//! Header::new("VXT").show(ui, |ui| xmod.readouts(ui), |ui| xmod.tools(ui));
//! page.show(ui, content);
//! # }
//! ```

#![forbid(unsafe_code)]

/// Compiles the example in the README.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct Readme;

mod grid;
mod routes;
mod words;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use egui::{Rect, Ui, UiBuilder};
use zerosize_ui::{Button, Capsule, Readout};
use zerosize_xmod::{Card, From, InstanceId, Panel, Route, RouteId, RouteStatus, To};

/// How long the page shows a change that it asked another synth to make, before it believes that synth again.
const PATIENCE: Duration = Duration::from_millis(500);
/// Meters move this often.
const FRAME: Duration = Duration::from_millis(33);

/// A row or a column of the grid.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Axis {
    Synth(InstanceId),
    All,
}

/// Everything the page shows in this frame.
struct Studio {
    cards: Vec<Arc<Card>>,
    routes: Vec<Route>,
    status: Vec<RouteStatus>,
    me: InstanceId,
}

impl Studio {
    fn card(&self, id: InstanceId) -> Option<&Card> {
        self.cards.iter().find(|c| c.id == id).map(|c| &**c)
    }

    fn name(&self, axis: Axis) -> &str {
        match axis {
            Axis::Synth(id) => self.card(id).map_or("?", |c| &c.name),
            Axis::All => "ALL",
        }
    }

    fn in_cell(&self, from: Axis, to: Axis) -> impl Iterator<Item = &Route> {
        self.routes.iter().filter(move |r| cell_of(r) == (from, to))
    }
}

fn cell_of(route: &Route) -> (Axis, Axis) {
    let from = match &route.from {
        From::Port { instance, .. } => Axis::Synth(*instance),
        From::All(_) => Axis::All,
    };
    let to = match &route.to {
        To::Port { instance, .. } => Axis::Synth(*instance),
        To::All(_) => Axis::All,
    };
    (from, to)
}

/// A button that may be off. The kit has no look for that, so it fades.
fn button(ui: &mut Ui, is_on: bool, button: Button<'_>) -> bool {
    let add = |ui: &mut Ui| {
        ui.set_opacity(if is_on { 1.0 } else { 0.35 });
        ui.add(button).clicked()
    };
    ui.add_enabled_ui(is_on, add).inner
}

/// The page, and what is selected on it. Belongs to the editor.
pub struct Xmod {
    panel: Panel,
    selected: (Axis, Axis),
    /// The route to ALL whose amounts are shown.
    open: Option<RouteId>,
    /// First synth in view, in rows and columns. `None` until the page is shown.
    scroll: Option<[usize; 2]>,
    /// Changes on their way to other synths.
    drafts: Vec<(Instant, Route)>,
    amounts: Vec<(Instant, InstanceId, RouteId, f32)>,
}

impl Xmod {
    /// A page for this synth.
    #[must_use]
    pub fn new(panel: Panel) -> Self {
        let me = Axis::Synth(panel.id());
        let (drafts, amounts) = (Vec::new(), Vec::new());
        Self { panel, selected: (me, Axis::All), open: None, scroll: None, drafts, amounts }
    }

    /// Readouts for the synth's header: how many synths and routes there are, and the clock.
    pub fn readouts(&self, ui: &mut Ui) {
        let cards = self.panel.instances();
        let synths = words::count(cards.len(), "SYNTH");
        ui.add(Readout::new("STUDIO", &synths));
        let routes: usize = cards.iter().map(|c| c.routes.len()).sum();
        ui.add(Readout::new("ROUTES", &routes.to_string()));
        if let Some((tempo, playing)) = self.panel.clock() {
            let clock = format!("{} · {:.0} BPM", if playing { "PLAYING" } else { "STOPPED" }, tempo);
            ui.add(Readout::new("CLOCK", &clock));
        }
    }

    /// UNDO and MUTE ALL ROUTES for the right side of the synth's header.
    pub fn tools(&self, ui: &mut Ui) {
        let mut muted = self.panel.is_muted();
        if ui.add(Capsule::new(&mut muted, "MUTE ALL ROUTES")).clicked() {
            self.panel.mute_all(muted);
        }
        if button(ui, self.panel.can_undo(), Button::new("UNDO")) {
            self.panel.undo();
        }
    }

    /// The page itself, in `zerosize_ui::metrics::content_rect` or a place of about that size.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect) {
        let studio = self.studio();
        let exists = |axis| matches!(axis, Axis::Synth(id) if studio.card(id).is_none());
        if exists(self.selected.0) || exists(self.selected.1) {
            self.selected = (Axis::Synth(studio.me), Axis::All);
        }
        let mut page = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("xmod-page"));
        let bottom = self.grid(&mut page, rect, &studio);
        let below = Rect::from_min_max(egui::pos2(rect.left(), bottom), rect.max);
        self.routes(&mut page, below, &studio);
        ui.ctx().request_repaint_after(FRAME);
    }

    /// The studio as it will be once every synth has done what this page asked for.
    fn studio(&mut self) -> Studio {
        let cards = self.panel.instances();
        let mut routes: Vec<Route> = cards.iter().flat_map(|c| c.routes.iter().cloned()).collect();
        self.drafts.retain(|(since, draft)| {
            since.elapsed() < PATIENCE && routes.iter().any(|r| r.id == draft.id && r != draft)
        });
        for route in &mut routes {
            if let Some((_, draft)) = self.drafts.iter().find(|(_, d)| d.id == route.id) {
                route.clone_from(draft);
            }
        }
        self.amounts.retain(|(since, ..)| since.elapsed() < PATIENCE);
        Studio { cards, routes, status: self.panel.status(), me: self.panel.id() }
    }

    fn put(&mut self, route: Route) {
        self.drafts.retain(|(_, d)| d.id != route.id);
        // A synth may close at any moment. Then its routes are gone as well, and there is nothing to report.
        if self.panel.put(route.clone()).is_ok() {
            self.drafts.push((Instant::now(), route));
        }
    }

    fn amount(&self, card: &Card, route: &Route) -> f32 {
        let draft = self.amounts.iter().find(|(_, synth, id, _)| (*synth, *id) == (card.id, route.id));
        let stored = card.amounts.get(&route.id).copied();
        draft.map(|d| d.3).or(stored).unwrap_or(if route.new_synths_join { 1.0 } else { 0.0 })
    }

    fn set_amount(&mut self, synth: InstanceId, route: RouteId, amount: f32) {
        self.amounts.retain(|(_, s, r, _)| (*s, *r) != (synth, route));
        self.amounts.push((Instant::now(), synth, route, amount));
        self.panel.set_amount(synth, route, amount);
    }
}
