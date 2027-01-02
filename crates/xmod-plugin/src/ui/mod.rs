//! The editor: one fixed design of 1280 × 960, drawn anew every frame from the patch, the host's parameters and what the
//! audio thread last reported.

mod draw;
mod editor;
mod editors;
mod history;
mod home;
mod matrix;
mod midi;
mod module;
mod names;
mod past;
mod scopes;
mod size;

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Instant,
};

use egui::{Rect, Stroke, Ui, UiBuilder, pos2};
use nice_plug::context::gui::{GuiContext, ParamSetter};
use nice_plug_egui::{Frame, NiceEguiApp, RepaintNotifier, baseview};
use zerosize_ui::{Button, Capsule, Header, PopupList, Readout, Skin, TabBar, Type, faceplate, metrics, window};
use zerosize_xmod_modules::{ALL, KNOBS, Patch, RouteFrom, RouteTo, Slot};

use crate::{params::XmodParams, shared::Telemetry};
use history::History;
use names::Link;
use past::Past;
use scopes::Scopes;
use size::Size;

pub use editor::Resizable;

/// The colours.
pub const SKIN: Skin = Skin::STUDIO;
/// The size that everything is laid out for.
pub const DESIGN: (u32, u32) = (1280, 960);
/// The pages.
pub const TABS: [&str; 5] = ["HOME", "MODULE", "MATRIX", "MIDI", "XMOD"];
const MODULE: usize = 1;
const MATRIX: usize = 2;
const MIDI: usize = 3;
const XMOD: usize = 4;

/// The left and the right edge of all pages.
const L: f32 = 40.0;
const R: f32 = 1240.0;

/// The frames drawn by all windows so far, for checks that they never stop.
pub static FRAMES: AtomicU32 = AtomicU32::new(0);

/// How long a message stays.
const NOTE_SECONDS: f64 = 3.0;

/// What a page needs to draw itself and to act.
struct Cx<'a> {
    params: &'a XmodParams,
    set: ParamSetter<'a>,
    now: Telemetry,
    /// As it was when the frame began.
    patch: Patch,
    skin: Skin,
    /// What connects this plugin with others.
    links: Vec<Link>,
}

impl Cx<'_> {
    fn edit<T>(&self, change: impl FnOnce(&mut Patch) -> T) -> T {
        self.params.edit(&self.set, change)
    }

    fn slot(&self, slot: usize) -> Option<&Slot> {
        self.patch.slots[slot].as_ref()
    }
}

/// What a menu does with the item that was picked.
type Pick = Box<dyn FnOnce(&Cx, &mut State, usize) + Send>;

/// An open list.
struct Menu {
    at: Rect,
    items: Vec<String>,
    current: Option<usize>,
    pick: Pick,
}

/// Something that has a name of the user's.
#[derive(Clone, Copy, PartialEq)]
enum Named {
    Slot(usize),
    Macro(usize),
    /// A knob of a FORMULA.
    Knob(usize, usize),
}

/// What the editor remembers between frames.
#[derive(Default)]
struct State {
    tab: usize,
    slot: usize,
    /// The cell of the matrix that is open.
    cell: matrix::Spot,
    history: History,
    scopes: Scopes,
    /// An output on its way to a control, with where it was picked up, and where it may land in this frame.
    carry: Option<(RouteFrom, egui::Pos2)>,
    targets: Vec<(Rect, RouteTo)>,
    menu: Option<Menu>,
    rename: Option<(Named, String)>,
    /// A module that was copied.
    copied: Option<Slot>,
    look: editors::Look,
    past: Past,
    /// Names of the knobs of a FORMULA can be changed.
    naming: bool,
    note: Option<(String, f64)>,
    loads: u32,
}

impl State {
    fn say(&mut self, ui: &Ui, text: &str) {
        self.note = Some((text.to_owned(), ui.input(|i| i.time) + NOTE_SECONDS));
    }

    fn open(&mut self, at: Rect, items: Vec<String>, current: Option<usize>, pick: Pick) {
        if !items.is_empty() {
            self.menu = Some(Menu { at, items, current, pick });
        }
    }
}

/// The page, apart from the window that it is in.
pub struct View {
    params: Arc<XmodParams>,
    state: State,
}

impl View {
    /// The first page of a plugin with these parameters.
    #[must_use]
    pub fn new(params: Arc<XmodParams>) -> Self {
        Self { params, state: State::default() }
    }

    /// Opens the page `tab`, an index of [`TABS`], with `slot` in view.
    pub fn open(&mut self, tab: usize, slot: usize) {
        (self.state.tab, self.state.slot) = (tab, slot);
    }

    /// The page and the slot that are in view.
    #[must_use]
    pub const fn place(&self) -> (usize, usize) {
        (self.state.tab, self.state.slot)
    }

    /// Opens the cell of the matrix where one slot moves another.
    pub fn open_cell(&mut self, from: usize, to: usize) {
        self.state.cell = matrix::Spot { row: from, column: to };
    }

    /// Draws one frame on an area of the size of [`DESIGN`], and acts on its input.
    pub fn draw(&mut self, ui: &mut Ui, gui: &GuiContext) {
        let cx = Cx {
            params: &self.params,
            set: gui.param_setter(),
            now: self.params.shared.telemetry(),
            patch: self.params.patch(),
            skin: Skin::current(ui.ctx()),
            links: names::links(&self.params.xmod),
        };
        let st = &mut self.state;
        let loads = cx.params.shared.loads();
        if loads != st.loads {
            // Another project: what was open may be gone.
            st.loads = loads;
            (st.menu, st.rename, st.carry, st.look.learn) = (None, None, None, None);
        }
        history::keys(ui, &cx, st);
        st.scopes.follow(&cx);
        st.past.follow(&cx.now);
        editors::Learn::follow(ui, &cx, st);
        st.targets.clear();

        faceplate(ui);
        header(ui, &cx, st);
        match st.tab {
            MODULE => module::show(ui, &cx, st),
            MATRIX => matrix::show(ui, &cx, st),
            MIDI => midi::show(ui, &cx, st),
            XMOD => cx.params.xmod.show(ui, metrics::content_rect(ui.max_rect())),
            _ => home::show(ui, &cx, st),
        }
        let bar = metrics::tabbar_rect(ui.max_rect());
        ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| ui.add(TabBar::new(&mut st.tab, &TABS)));
        carry(ui, &cx, st);
        menu(ui, &cx, st);
        st.history.follow(ui, &cx);
        let time = ui.input(|i| i.time);
        st.note.take_if(|(_, until)| *until <= time);
        if let Some((text, _)) = &st.note {
            let at = pos2(ui.max_rect().center().x, 874.0);
            draw::middle(ui, at, text, Type::SUBLABEL, cx.skin.accent);
        }
    }
}

fn header(ui: &mut Ui, cx: &Cx, st: &mut State) {
    if st.tab == XMOD {
        Header::new("XMOD").show(ui, |ui| cx.params.xmod.readouts(ui), |ui| cx.params.xmod.tools(ui));
        return;
    }
    let all = |id: &str| {
        let i = ALL.find(id).unwrap_or(0);
        ALL.get(i).map_or_else(String::new, |(param, _)| param.span.text(cx.patch.all[i]))
    };
    let key = format!("{} {}", all("key"), all("scale"));
    let clock = format!("{:.0} · BAR {:.0}", cx.now.tempo, (cx.now.beat / cx.now.bar).floor() + 1.0);
    let can = st.history.can();
    let (mut step, mut run) = (None, cx.params.run.value());
    Header::new("XMOD").show(
        ui,
        |ui| {
            ui.add(Readout::new("KEY", &key));
            ui.add(Readout::new("CLOCK", &clock));
        },
        |ui| {
            if ui.add(Button::new("PANIC")).clicked() {
                cx.params.shared.panic();
            }
            for (name, forward) in [("REDO", true), ("UNDO", false)] {
                if ui.add_enabled(can[usize::from(forward)], Button::new(name)).clicked() {
                    step = Some(forward);
                }
            }
            if ui.add(Capsule::new(&mut run, "RUN")).changed() || run != cx.params.run.value() {
                cx.set.begin_set_parameter(&cx.params.run);
                cx.set.set_parameter(&cx.params.run, run);
                cx.set.end_set_parameter(&cx.params.run);
            }
        },
    );
    if let Some(forward) = step {
        history::step(cx, st, forward);
    }
}

/// An output that is carried to a control: a line to the pointer, and the route once it is dropped.
fn carry(ui: &Ui, cx: &Cx, st: &mut State) {
    let Some((from, start)) = st.carry else { return };
    let (at, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
    let Some(at) = at else {
        st.carry = None;
        return;
    };
    let target = st.targets.iter().find(|(place, _)| place.contains(at)).cloned();
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("xmod carry")));
    let accent = cx.skin.accent;
    painter.line_segment([start, at], Stroke::new(1.5_f32, accent));
    painter.circle_filled(at, 5.0, accent);
    if let Some((place, _)) = &target {
        painter.rect_stroke(*place, 4, Stroke::new(1.2_f32, accent), egui::StrokeKind::Inside);
    }
    if !down {
        st.carry = None;
        if let Some((_, to)) = target {
            connect(ui, cx, st, from, to);
        }
    }
}

/// Adds a route, unless there is one already.
fn connect(ui: &Ui, cx: &Cx, st: &mut State, from: RouteFrom, to: RouteTo) {
    use zerosize_xmod_modules::{ROUTES, Route};
    st.cell = matrix::Spot::of(from, &to);
    if cx.patch.routes.iter().any(|r| r.from == from && r.to == to) {
        st.say(ui, "THIS ROUTE IS THERE ALREADY");
    } else if cx.patch.routes.len() >= ROUTES {
        st.say(ui, "A PATCH CAN HAVE 128 ROUTES");
    } else {
        let depth = if names::is_input(&to) { 1.0 } else { 0.25 };
        cx.edit(|patch| patch.routes.push(Route::new(from, to, depth)));
    }
}

fn menu(ui: &mut Ui, cx: &Cx, st: &mut State) {
    let Some(menu) = st.menu.take() else { return };
    let id = egui::Id::unique("xmod menu");
    let list = PopupList::new(id, &menu.items).current(menu.current).rows(20).row_height(26.0);
    let seen = list.show(ui, menu.at);
    match seen.picked {
        Some(i) => (menu.pick)(cx, st, i),
        None if !seen.close => st.menu = Some(menu),
        None => {}
    }
}

/// The page in the host's window.
pub struct App {
    view: View,
    gui: Option<GuiContext>,
    repaint: RepaintNotifier,
    /// The first frame of a window asks for the size that the user chose last.
    opening: bool,
    size: Size,
}

impl NiceEguiApp for App {
    fn build(&mut self, ctx: egui::Context, gui: GuiContext, _frame: &mut Frame) -> Result<(), baseview::HandlerError> {
        zerosize_ui::install(&ctx, SKIN);
        self.gui = Some(gui);
        self.opening = true;
        self.size.open(Instant::now());
        Ok(())
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut Frame) {
        let Some(gui) = &self.gui else { return };
        FRAMES.fetch_add(1, Ordering::Relaxed);
        let now = Instant::now();
        let real = frame.baseview_window().size();
        let size = (real.logical.width.round() as u32, real.logical.height.round() as u32);
        window::apply_zoom(ui.ctx(), size, DESIGN);
        self.size.follow(now, size, real.scale_factor);
        let wanted = self.size.wanted();
        if std::mem::take(&mut self.opening) && size != wanted {
            window::request_size(ui.ctx(), wanted);
        }
        // Not through egui: on macOS a request made while a frame is drawn is lost when the frame ends, and egui makes no
        // second one. This one waits for the window's timer.
        self.repaint.request_repaint();
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            self.view.draw(ui, gui);
            let grip = window::resize_grip(ui, size, DESIGN, 1.0);
            if let Some(size) = grip.request {
                window::request_size(ui.ctx(), size);
                self.size.asked(now);
            }
            if let Some(scale) = grip.settled {
                self.size.choose(now, scale);
            }
        });
    }

    fn editor_closed(&mut self) {
        self.size.close();
        self.gui = None;
        // What is half done belongs to the window.
        let st = &mut self.view.state;
        (st.menu, st.rename, st.carry) = (None, None, None);
    }
}

/// The editor of a plugin with these parameters.
#[must_use]
pub fn editor(params: Arc<XmodParams>) -> Resizable {
    let repaint = RepaintNotifier::new();
    let app = App { view: View::new(params), gui: None, repaint: repaint.clone(), opening: true, size: Size::load() };
    Resizable::new(app, repaint)
}

/// The value of a knob as the host has it.
fn base(cx: &Cx, slot: usize, knob: usize) -> f32 {
    debug_assert!(knob < KNOBS);
    cx.params.slots[slot].knobs[knob].value.value()
}
