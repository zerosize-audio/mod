//! Uses the page with a mouse and a keyboard, without a window.

mod support;

use std::sync::Arc;

use egui::{Color32, Event, Key, Modifiers, Pos2, vec2};
use support::{Rack, SIZE, Screen};
use zerosize_ui::Skin;
use zerosize_xmod::link::{ClaimError, LaneReader, LaneWriter, Link, LinkError, Outdated};
use zerosize_xmod::{
    Card, DestInfo, Edit, InstanceId, Loopback, ModBlock, Modulate, Panel, PortId, Ports, Rate, Route, RouteStatus,
    Scope, Share, SourceInfo, Studio, SynthInfo, Unit,
};

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

#[track_caller]
fn only(rack: &Rack) -> Route {
    rack.tick();
    let routes = rack.panels[0].routes();
    assert_eq!(routes.len(), 1);
    routes[0].clone()
}

/// Double-clicks, replaces the text there, and presses Enter.
fn type_at(screen: &mut Screen, at: Pos2, text: &str) {
    // Long enough after the last click, or this counts as a triple click.
    for _ in 0..15 {
        screen.frame(vec![Event::PointerMoved(at)]);
    }
    for _ in 0..2 {
        screen.press(at, true);
        screen.press(at, false);
    }
    screen.frame(vec![]);
    screen.frame(vec![
        Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND },
        Event::Text(text.into()),
    ]);
    screen.frame(vec![key(Key::Enter)]);
    screen.frame(vec![]);
}

#[test]
fn a_route_between_two_others_from_start_to_end() {
    let mut rack = Rack::new(3);
    // The page of the third synth connects the first two.
    let mut screen = Screen::new(&rack.panels[2], Skin::STUDIO, 1.0);
    screen.click(screen.cell("HELIOSYN 1", "VXT 1"));
    assert!(screen.has("NO ROUTE HERE YET"));
    screen.click(screen.find("+ ROUTE", 0));
    let route = only(&rack);
    assert_eq!((&route.from, &route.to), (&rack.port(0, "lfo1"), &rack.port(1, "pitch")));
    assert_eq!(route.depth, 12.0);
    screen.frame(vec![]);
    assert!(screen.has("+12.00 ST"));

    // Another source and another destination, from the lists.
    screen.click(screen.find("LFO 1", 1));
    screen.frame(vec![]);
    screen.click(screen.find("OSC VOICE", 0));
    screen.click(screen.find("OSC PITCH", 0));
    screen.frame(vec![]);
    screen.click(screen.find("FILTER CUTOFF", 0));
    let route = only(&rack);
    assert_eq!((&route.from, &route.to), (&rack.port(0, "voice"), &rack.port(1, "cutoff")));
    assert_eq!(route.depth, 1.25, "a quarter of the range, as before");

    // Drag the depth while the receiver has not even answered yet.
    let start = screen.find("+1.25 OCT", 0) - vec2(130.0, 0.0);
    screen.press(start, true);
    let mut last = 100.0;
    for i in 1..8 {
        screen.frame(vec![Event::PointerMoved(start - vec2(i as f32 * 4.0, 0.0))]);
        screen.frame(vec![]);
        let shown = screen.texts().iter().find_map(|(t, _)| t.strip_suffix(" OCT")?.parse::<f32>().ok()).unwrap();
        assert!(shown < last, "{shown} after {last}");
        last = shown;
    }
    screen.press(start - vec2(28.0, 0.0), false);
    assert!((only(&rack).depth - last).abs() < 0.01);

    screen.click(screen.find("INV", 0));
    screen.click(screen.find("MUTE", 0));
    let route = only(&rack);
    assert!(route.curve.inverted && route.muted);
    screen.frame(vec![]);
    assert!(screen.has("MUTED"));

    rack.play(4);
    screen.click(screen.find("DEL", 0));
    rack.tick();
    assert_eq!(rack.panels[1].routes().len(), 0);
    // Everything comes back, step by step, and in the end nothing is left.
    screen.click(screen.find("UNDO", 0));
    assert!(only(&rack).muted);
    let mut steps = 0;
    while rack.panels[2].can_undo() && steps < 20 {
        screen.click(screen.find("UNDO", 0));
        rack.tick();
        steps += 1;
    }
    assert_eq!(rack.panels[0].routes().len(), 0);
}

#[test]
fn the_page_opens_between_this_synth_and_another() {
    let mut rack = Rack::new(4);
    let mut screen = Screen::new(&rack.panels[1], Skin::STUDIO, 1.0);
    for expected in 1..=2 {
        screen.click(screen.find("+ ROUTE", 0));
        rack.tick();
        let routes = rack.panels[0].routes();
        assert_eq!(routes.len(), expected);
        // LEAD comes just before VXT 1 in the grid.
        assert!(routes.iter().all(|r| (r.from.instance, r.to.instance) == (rack.panels[1].id(), rack.panels[2].id())));
    }
    rack.play(8);
    screen.frame(vec![]);
    assert!(screen.has("2 ROUTES") && screen.has("LIVE") && screen.has("SAMPLES"));

    screen.click(screen.find("MUTE ALL ROUTES", 0));
    rack.tick();
    assert!(rack.panels[3].is_muted());
    screen.click(screen.find("MUTE ALL ROUTES", 0));
    rack.tick();
    assert!(!rack.panels[3].is_muted());
}

#[test]
fn a_synth_alone_can_modulate_itself_until_another_comes() {
    let studio = Studio::loopback();
    let one = Rack::on(&studio, 1);
    let mut screen = Screen::new(&one.panels[0], Skin::STUDIO, 1.0);
    screen.click(screen.find("+ ROUTE", 0));
    let route = only(&one);
    assert_eq!(route.from.instance, route.to.instance);
    screen.frame(vec![]);
    assert!(screen.has("1 ROUTE"));
    let _other = Rack::on(&studio, 2);
    one.tick();
    screen.frame(vec![]);
    screen.frame(vec![]);
    assert!(screen.has("0 ROUTES"), "the new neighbour is selected");
}

#[test]
fn a_depth_can_be_typed() {
    let rack = Rack::new(2);
    let mut screen = Screen::new(&rack.panels[1], Skin::STUDIO, 1.0);
    screen.click(screen.find("+ ROUTE", 0));
    rack.tick();
    screen.frame(vec![]);
    let at = screen.find("+12.00 ST", 0);
    type_at(&mut screen, at, "-2.5 st");
    assert!((only(&rack).depth + 2.5).abs() < 0.1, "{}", only(&rack).depth);
}

#[test]
fn a_double_click_renames_any_synth() {
    let rack = Rack::new(3);
    let mut screen = Screen::new(&rack.panels[0], Skin::STUDIO, 1.0);
    let at = Pos2::new(60.0, screen.cell("LEAD", "LEAD").y);
    type_at(&mut screen, at, "Bass");
    rack.tick();
    assert_eq!(rack.panels[2].name(), "Bass");
}

#[test]
fn more_than_six_synths_scroll() {
    let rack = Rack::new(10);
    let mut screen = Screen::new(&rack.panels[1], Skin::STUDIO, 1.0);
    // It opens with this synth in view, which is the last one by name.
    assert!(screen.has("5–10 OF 10") && screen.has("THIS SYNTH") && !screen.has("BLUEBOX 1"));
    // What is selected is in view as well: its name stands in the grid twice and above the routes.
    assert_eq!(screen.texts().iter().filter(|(t, _)| t == "STRINGS").count(), 3);
    let modifiers = Modifiers::NONE;
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers,
    };
    screen.frame(vec![Event::PointerMoved(screen.cell("VXT 1", "VXT 1"))]);
    for _ in 0..6 {
        screen.frame(vec![wheel.clone()]);
    }
    screen.frame(vec![]);
    assert!(screen.has("1–6 OF 10") && screen.has("5–10 OF 10") && screen.has("BLUEBOX 1"));
}

#[test]
fn a_closed_synth_leaves_the_page() {
    let mut rack = Rack::new(2);
    rack.connect_some();
    let mut screen = Screen::new(&rack.panels[0], Skin::STUDIO, 1.0);
    screen.click(screen.cell("VXT 1", "HELIOSYN 1"));
    drop(rack.panels.pop());
    rack.tick();
    screen.frame(vec![]);
    assert!(!screen.has("VXT 1") && screen.has("1 SYNTH"));
}

#[test]
fn the_page_says_why_it_is_alone() {
    let rack = Rack::on(&Studio::offline("the folder cannot be written"), 1);
    let screen = Screen::new(&rack.panels[0], Skin::STUDIO, 1.0);
    assert!(screen.has("XMOD IS OFF: THE FOLDER CANNOT BE WRITTEN"));
}

/// A studio with a synth of another SDK version in it.
struct WithStranger(Loopback, bool);

impl Link for WithStranger {
    fn outdated(&self) -> Vec<Outdated> {
        vec![Outdated { name: "Pad".into(), synth: "GIZMO".into(), version: "0.9".into(), is_older: self.1 }]
    }
    fn claim(&self, id: InstanceId) -> Result<(), ClaimError> {
        self.0.claim(id)
    }
    fn leave(&self, id: InstanceId) {
        self.0.leave(id);
    }
    fn publish(&self, card: Arc<Card>) {
        self.0.publish(card);
    }
    fn cards(&self) -> Vec<Arc<Card>> {
        self.0.cards()
    }
    fn post(&self, from: InstanceId, to: InstanceId, edit: Edit) {
        self.0.post(from, to, edit);
    }
    fn inbox(&self, id: InstanceId) -> Vec<Edit> {
        self.0.inbox(id)
    }
    fn publish_status(&self, id: InstanceId, status: &[RouteStatus]) {
        self.0.publish_status(id, status);
    }
    fn status(&self) -> Vec<RouteStatus> {
        self.0.status()
    }
    fn create_lane(&self, id: InstanceId, serial: u64, rate: Rate) -> Result<Box<dyn LaneWriter>, LinkError> {
        self.0.create_lane(id, serial, rate)
    }
    fn open_lane(&self, id: InstanceId, serial: u64) -> Option<Box<dyn LaneReader>> {
        self.0.open_lane(id, serial)
    }
}

#[test]
fn the_page_names_synths_of_another_version() {
    for (is_older, text) in
        [(true, "NEEDS UPDATE: PAD (GIZMO 0.9)"), (false, "UPDATE THIS SYNTH TO REACH PAD (GIZMO 0.9)")]
    {
        let rack = Rack::on(&Studio::manual(WithStranger(Loopback::default(), is_older)), 1);
        let screen = Screen::new(&rack.panels[0], Skin::STUDIO, 1.0);
        assert!(screen.has(text), "{:?}", screen.texts());
    }
}

/// A skin made only of red shows every colour that does not come from it.
#[test]
fn every_colour_comes_from_the_skin() {
    let red = |x| Color32::from_rgb(x, 0, 0);
    let skin = Skin { ground: red(0), ink: red(255), accent: red(180), danger: red(120), ..Skin::STUDIO };
    let mut rack = Rack::new(4);
    rack.connect_some();
    let mut screen = Screen::new(&rack.panels[1], skin, 1.0);
    screen.click(screen.cell("HELIOSYN 1", "VXT 1"));
    screen.click(screen.find("LFO 1", 1));
    screen.frame(vec![]);
    let image = screen.draw();
    assert!(image.rgb.chunks(3).any(|p| p[0] == 255));
    for (i, p) in image.rgb.chunks(3).enumerate() {
        assert!(p[1] == 0 && p[2] == 0, "{p:?} at {}, {}", i % image.w, i / image.w);
    }
}

#[test]
fn everything_stays_in_its_place_for_one_to_ten_synths() {
    for skin in [Skin::STUDIO, Skin::BLUEPRINT, Skin::SILVER] {
        for count in 1..=10 {
            let mut rack = Rack::new(count);
            rack.connect_some();
            let mut screen = Screen::new(&rack.panels[0], skin, 1.0);
            // The cell with the most routes, if both are in view.
            if (2..=6).contains(&count) {
                screen.click(screen.cell("HELIOSYN 1", "VXT 1"));
            }
            let content = Screen::content().expand(2.0);
            for (text, rect) in screen.texts() {
                let is_mine = rect.top() > 62.0 && rect.bottom() < SIZE.y - 80.0;
                assert!(
                    !is_mine || content.expand2(vec2(0.0, 24.0)).contains_rect(rect),
                    "{text} at {rect:?}, {count}"
                );
            }
            assert!(screen.has("+ ROUTE"), "{count}");
            assert!(screen.has("3 ROUTES") || !(2..=6).contains(&count), "{count}");
        }
    }
}

/// A synth with 800 destinations in 20 groups.
struct Big;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Many(usize);

impl Ports for Many {
    const ALL: &'static [Self] = &{
        let mut all = [Self(0); 800];
        let mut i = 0;
        while i < all.len() {
            all[i] = Self(i);
            i += 1;
        }
        all
    };

    fn index(self) -> usize {
        self.0
    }
}

impl Modulate for Big {
    type Source = support::Source;
    type Dest = Many;

    fn source(source: Self::Source) -> Share<SourceInfo> {
        support::Demo::<true>::source(source)
    }

    fn dest(Many(i): Many) -> Share<DestInfo> {
        Share::Shared(DestInfo {
            id: PortId(format!("part{}.p{}", i / 40, i % 40).leak()),
            group: format!("Part {}", i / 40).leak(),
            name: format!("P{}", i % 40).leak(),
            rate: Rate::Control,
            scope: Scope::Global,
            unit: Unit::Normalized,
            max_depth: 1.0,
        })
    }

    fn inventory(&self) -> Vec<String> {
        Vec::new()
    }

    fn render(&mut self, _: &mut ModBlock<'_, Self>, _: [&mut [f32]; 2]) {}
}

#[test]
fn a_synth_with_too_many_ports_for_one_list_shows_a_group_at_a_time() {
    let (_engine, panel) = Studio::loopback().join::<Big>(&SynthInfo { name: "BIG", version: "1.0" }, None);
    let mut screen = Screen::new(&panel, Skin::STUDIO, 1.0);
    let to = |panel: &Panel| {
        panel.tick();
        panel.routes()[0].to.port.clone()
    };
    screen.click(screen.find("+ ROUTE", 0));
    screen.frame(vec![]);
    assert_eq!(to(&panel), "part0.p0");

    // It opens where the route is now.
    screen.click(screen.find("PART 0 P0", 0));
    screen.frame(vec![]);
    screen.click(screen.find("PART 0 P7", 0));
    screen.frame(vec![]);
    assert_eq!(to(&panel), "part0.p7");
    assert!(!screen.has("ALL GROUPS"), "it closes");

    // Another group, two clicks away.
    screen.click(screen.find("PART 0 P7", 0));
    screen.frame(vec![]);
    screen.click(screen.find("← ALL GROUPS", 0));
    screen.frame(vec![]);
    screen.click(screen.find("PART 19", 0));
    screen.frame(vec![]);
    assert_eq!(to(&panel), "part0.p7", "a group is not a port");
    screen.click(screen.find("PART 19 P39", 0));
    screen.frame(vec![]);
    assert_eq!(to(&panel), "part19.p39");

    // The next time it opens there, and a click beside it closes it.
    screen.click(screen.find("PART 19 P39", 0));
    screen.frame(vec![]);
    assert!(screen.has("PART 19 P0") && !screen.has("PART 0 P0"));
    screen.click(egui::pos2(5.0, 5.0));
    screen.frame(vec![]);
    assert!(!screen.has("ALL GROUPS"));
}

/// The XMOD page is for signals. A synth that takes notes looks on it as it did before.
#[test]
fn an_input_for_notes_does_not_show() {
    let pages = [false, true].map(|notes| {
        let rack = Rack::new(2);
        if notes {
            rack.panels.iter().for_each(Panel::accept_notes);
        }
        rack.tick();
        let mut screen = Screen::new(&rack.panels[0], Skin::STUDIO, 1.0);
        screen.click(screen.cell("HELIOSYN 1", "VXT 1"));
        screen.click(screen.find("+ ROUTE", 0));
        assert_eq!(only(&rack).to, rack.port(1, "pitch"));
        screen.frame(vec![]);
        screen.click(screen.find("OSC PITCH", 0));
        screen.frame(vec![]);
        assert!(screen.has("CUTOFF"));
        format!("{:?}", screen.texts())
    });
    assert_eq!(pages[0], pages[1]);
}
