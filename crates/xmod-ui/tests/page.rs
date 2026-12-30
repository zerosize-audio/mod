//! Uses the page with a mouse and a keyboard, without a window.

mod support;

use std::sync::Arc;

use egui::{Color32, Event, Key, Modifiers, Pos2, vec2};
use support::{Rack, SIZE, Screen};
use zerosize_ui::Skin;
use zerosize_xmod::link::{ClaimError, LaneReader, LaneWriter, Link, LinkError, Outdated};
use zerosize_xmod::{
    Card, DestRole, Edit, From, InstanceId, Loopback, Rate, Route, RouteStatus, SourceRole, Spread, Studio, To,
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
    assert_eq!((&route.from, &route.to), (&rack.from(0, "lfo1"), &rack.to(1, "cutoff")));
    assert_eq!(route.depth, 1.25);
    screen.frame(vec![]);
    assert!(screen.has("+1.25 OCT"));

    // Another source and another destination, from the lists.
    screen.click(screen.find("LFO 1", 1));
    screen.frame(vec![]);
    screen.click(screen.find("OSC VOICE", 0));
    screen.click(screen.find("FILTER CUTOFF", 0));
    screen.frame(vec![]);
    screen.click(screen.find("OSC PITCH", 0));
    let route = only(&rack);
    assert_eq!((&route.from, &route.to), (&rack.from(0, "voice"), &rack.to(1, "pitch")));
    assert_eq!(route.depth, 12.0, "a quarter of the range, as before");

    // Drag the depth while the receiver has not even answered yet.
    let start = screen.find("+12.00 ST", 0) - vec2(130.0, 0.0);
    screen.press(start, true);
    let mut last = 100.0;
    for i in 1..8 {
        screen.frame(vec![Event::PointerMoved(start - vec2(i as f32 * 4.0, 0.0))]);
        screen.frame(vec![]);
        let shown = screen.texts().iter().find_map(|(t, _)| t.strip_suffix(" ST")?.parse::<f32>().ok()).unwrap();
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
fn a_route_to_all_and_its_amounts() {
    let mut rack = Rack::new(4);
    let mut screen = Screen::new(&rack.panels[1], Skin::STUDIO, 1.0);
    // VXT 1 → ALL is what the page starts with.
    screen.click(screen.find("+ ROUTE", 0));
    let route = only(&rack);
    assert_eq!((&route.from, &route.to), (&rack.from(1, "lfo1"), &To::All(DestRole::Cutoff)));
    rack.play(8);
    screen.frame(vec![]);
    assert!(screen.has("NO CUTOFF") && screen.has("LIVE 2/2"));

    // Turn one synth's knob down.
    let knob = screen.find("100%", 0);
    screen.press(knob, true);
    screen.frame(vec![Event::PointerMoved(knob + vec2(0.0, 60.0))]);
    screen.press(knob + vec2(0.0, 60.0), false);
    rack.tick();
    let amounts = |rack: &Rack| {
        rack.panels
            .iter()
            .filter_map(|p| {
                let cards = p.instances();
                cards.iter().find(|c| c.id == p.id())?.amounts.get(&route.id).copied()
            })
            .collect::<Vec<_>>()
    };
    let all = amounts(&rack);
    assert_eq!(all.len(), 2, "without the synth that has no filter: {all:?}");
    assert_eq!(all.iter().filter(|a| **a == 1.0).count(), 1, "{all:?}");

    screen.click(screen.find("OFF", 0));
    screen.frame(vec![]);
    screen.click(screen.find("1/8", 0));
    screen.click(screen.find("SENDER JOINS", 0));
    let route = only(&rack);
    assert_eq!((route.spread, route.include_self), (Spread::Beats(0.5), true));

    screen.click(screen.find("MUTE ALL ROUTES", 0));
    rack.tick();
    assert!(rack.panels[3].is_muted());
    screen.click(screen.find("MUTE ALL ROUTES", 0));
    rack.tick();
    assert!(!rack.panels[3].is_muted());
}

#[test]
fn depth_and_amount_can_be_typed() {
    let mut rack = Rack::new(2);
    let mut screen = Screen::new(&rack.panels[1], Skin::STUDIO, 1.0);
    screen.click(screen.find("+ ROUTE", 0));
    rack.play(8);
    screen.frame(vec![]);
    let at = screen.find("+1.25 OCT", 0);
    type_at(&mut screen, at, "-2.5 oct");
    assert!((only(&rack).depth + 2.5).abs() < 0.01, "{}", only(&rack).depth);
    let at = screen.find("100%", 0);
    type_at(&mut screen, at, "-40 %");
    rack.tick();
    let cards = rack.panels[0].instances();
    let amounts: Vec<f32> = cards.iter().flat_map(|c| c.amounts.values().copied()).collect();
    assert_eq!(amounts, [-0.4]);
    let at = screen.find("-40%", 0);
    type_at(&mut screen, at, "off");
    rack.tick();
    assert!(screen.has("OFF"));
}

#[test]
fn everyones_level_moves_one() {
    let rack = Rack::new(2);
    let mut screen = Screen::new(&rack.panels[0], Skin::STUDIO, 1.0);
    screen.click(screen.cell("ALL", "VXT 1"));
    screen.click(screen.find("+ ROUTE", 0));
    let route = only(&rack);
    assert_eq!((&route.from, &route.to), (&From::All(SourceRole::Level), &rack.to(1, "cutoff")));
    // From all to all is not offered.
    screen.click(screen.cell("ALL", "ALL"));
    assert!(screen.has("1 ROUTE"));
}

#[test]
fn a_double_click_renames_any_synth() {
    let rack = Rack::new(3);
    let mut screen = Screen::new(&rack.panels[0], Skin::STUDIO, 1.0);
    let at = Pos2::new(60.0, screen.cell("LEAD", "ALL").y);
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
    let modifiers = Modifiers::NONE;
    let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: vec2(0.0, 1.0), modifiers };
    screen.frame(vec![Event::PointerMoved(screen.cell("VXT 1", "ALL"))]);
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
    screen.click(screen.cell("HELIOSYN 1", "ALL"));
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
            screen.click(screen.cell("HELIOSYN 1", "ALL"));
            let content = Screen::content().expand(2.0);
            for (text, rect) in screen.texts() {
                let is_mine = rect.top() > 62.0 && rect.bottom() < SIZE.y - 80.0;
                assert!(
                    !is_mine || content.expand2(vec2(0.0, 24.0)).contains_rect(rect),
                    "{text} at {rect:?}, {count}"
                );
            }
            assert!(screen.has("EACH SYNTH, ITS OWN AMOUNT") && screen.has("SENDER JOINS"), "{count}");
        }
    }
}
