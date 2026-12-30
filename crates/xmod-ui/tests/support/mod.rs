//! A studio of invented synths, and a screen to look at their pages.
#![allow(dead_code, clippy::missing_panics_doc)]

pub mod raster;

use egui::{Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2, pos2, vec2};
use zerosize_ui::{Header, Skin, TabBar, metrics};
use zerosize_xmod::{
    Clock, DestInfo, DestRole, Engine, Fold, Format, From, ModBlock, Modulate, Panel, PortId, Rate, Route, Scope,
    Share, SourceInfo, SourceRole, Spread, Studio, SynthInfo, To, Unit, ports,
};
use zerosize_xmod_ui::Xmod;

ports! { pub enum Source { Lfo1, Lfo2, Env2, Osc1, Voice } }
ports! { pub enum Dest { Pitch, Time, Cutoff, Level, AudioIn } }

/// `FILTER` is false for a synth without a filter.
#[derive(Default)]
pub struct Demo<const FILTER: bool> {
    frame: u64,
}

impl<const FILTER: bool> Modulate for Demo<FILTER> {
    type Source = Source;
    type Dest = Dest;

    fn source(source: Source) -> Share<SourceInfo> {
        let (id, group, name, rate, role) = match source {
            Source::Lfo1 => ("lfo1", "LFO", "LFO 1", Rate::Control, Some(SourceRole::Lfo)),
            Source::Lfo2 => ("lfo2", "LFO", "LFO 2", Rate::Control, None),
            Source::Env2 => ("env2", "ENV", "ENV 2", Rate::Control, Some(SourceRole::Env)),
            Source::Osc1 => ("osc1", "OSC", "OSC 1", Rate::Audio, None),
            Source::Voice => ("voice", "OSC", "VOICE", Rate::Audio, None),
        };
        let (scope, fold, glide_ms, bipolar) = (Scope::Global, Fold::Sum, 0.0, true);
        Share::Shared(SourceInfo { id: PortId(id), group, name, rate, scope, fold, glide_ms, bipolar, role })
    }

    fn dest(dest: Dest) -> Share<DestInfo> {
        let (id, group, name, unit, max_depth, role) = match dest {
            Dest::Pitch => ("pitch", "OSC", "PITCH", Unit::Semitones, 48.0, Some(DestRole::Pitch)),
            Dest::Time => ("osc1.time", "OSC 1", "TIME", Unit::Normalized, 1.0, None),
            Dest::Cutoff => ("cutoff", "FILTER", "CUTOFF", Unit::Octaves, 5.0, Some(DestRole::Cutoff)),
            Dest::Level => ("level", "AMP", "LEVEL", Unit::Gain, 1.0, Some(DestRole::Level)),
            Dest::AudioIn => ("audio_in", "EXT", "EXT IN", Unit::Sample, 1.0, Some(DestRole::AudioIn)),
        };
        if !FILTER && matches!(dest, Dest::Cutoff) {
            return Share::NotShared { id: PortId(id), why: "it has no filter" };
        }
        let (rate, scope) = (Rate::Audio, Scope::Global);
        Share::Shared(DestInfo { id: PortId(id), group, name, rate, scope, unit, max_depth, role })
    }

    fn inventory(&self) -> Vec<String> {
        Vec::new()
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, [left, right]: [&mut [f32]; 2]) {
        for i in 0..block.frames() {
            let wave = (self.frame as f32 * 0.000_025).sin();
            for source in [Source::Lfo1, Source::Lfo2, Source::Env2, Source::Osc1, Source::Voice] {
                block.tap(source, None, i, &[wave]);
            }
            left[i] = 0.5 * wave;
            right[i] = left[i];
            self.frame += 1;
        }
    }
}

enum Player {
    Filter(Engine<Demo<true>>, Demo<true>),
    None(Engine<Demo<false>>, Demo<false>),
}

/// All synths of a studio.
pub struct Rack {
    pub panels: Vec<Panel>,
    players: Vec<Player>,
    song: f64,
}

pub const FORMAT: Format = Format { host_rate: 48_000.0, engine_rate: 48_000.0, host_buffer: 512, engine_buffer: 512 };

const NAMES: [(&str, &str); 10] = [
    ("HELIOSYN", "HELIOSYN 1"),
    ("VXT", "VXT 1"),
    ("VXT", "LEAD"),
    ("GIZMO", "GIZMO 1"),
    ("BLUEBOX", "BLUEBOX 1"),
    ("DIGICORE", "DIGICORE 1"),
    ("VXT", "A VERY LONG NAME FOR A PAD"),
    ("HELIOSYN", "STRINGS"),
    ("EIGHT-RS", "EIGHT-RS 1"),
    ("K5000RS", "K5000RS 1"),
];

impl Rack {
    pub fn new(count: usize) -> Self {
        Self::on(&Studio::loopback(), count)
    }

    pub fn on(studio: &Studio, count: usize) -> Self {
        let (mut panels, mut players) = (Vec::new(), Vec::new());
        for (i, (synth, name)) in NAMES.into_iter().take(count).enumerate() {
            let info = SynthInfo { name: synth, version: "1.0" };
            let panel = if i == 2 {
                let (mut engine, panel) = studio.join::<Demo<false>>(&info, None);
                engine.prepare(FORMAT);
                players.push(Player::None(engine, Demo::default()));
                panel
            } else {
                let (mut engine, panel) = studio.join::<Demo<true>>(&info, None);
                engine.prepare(FORMAT);
                players.push(Player::Filter(engine, Demo::default()));
                panel
            };
            panel.rename(panel.id(), name);
            panels.push(panel);
        }
        let mut rack = Self { panels, players, song: 0.0 };
        rack.play(4);
        rack
    }

    pub fn tick(&self) {
        for _ in 0..4 {
            self.panels.iter().for_each(Panel::tick);
        }
    }

    pub fn play(&mut self, blocks: usize) {
        self.tick();
        let (mut left, mut right) = ([0.0; 512], [0.0; 512]);
        for _ in 0..blocks {
            let clock = Clock { song: self.song, playing: true, tempo: 120.0 };
            for player in &mut self.players {
                let out = [&mut left[..], &mut right[..]];
                match player {
                    Player::Filter(engine, synth) => engine.render(synth, clock, &[], [0.0; 4], out),
                    Player::None(engine, synth) => engine.render(synth, clock, &[], [0.0; 4], out),
                }
            }
            self.song += 512.0;
        }
        self.tick();
    }

    pub fn from(&self, synth: usize, port: &str) -> From {
        From::Port { instance: self.panels[synth].id(), port: port.into() }
    }

    pub fn to(&self, synth: usize, port: &str) -> To {
        To::Port { instance: self.panels[synth].id(), port: port.into() }
    }

    /// Routes like those in the mockup, as far as there are synths for them.
    pub fn connect_some(&mut self) {
        let n = self.panels.len();
        let panel = self.panels[0].clone();
        let mut all = Route::new(self.from(0, "lfo1"), To::All(DestRole::Cutoff), 1.4);
        all.spread = Spread::Beats(0.5);
        panel.put(all.clone()).unwrap();
        panel.connect(self.from(0, "lfo2"), To::All(DestRole::Pitch), -7.0).unwrap();
        for (from, source, to, dest, depth) in [
            (0, "env2", 1, "osc1.time", 0.4),
            (1, "xmod.audio", 2, "audio_in", 0.6),
            (1, "xmod.level", 4, "cutoff", 1.0),
            (2, "lfo1", 0, "pitch", 12.0),
            (3, "voice", 3, "audio_in", 0.7),
            (3, "osc1", 0, "pitch", 2.0),
            (4, "xmod.level", 1, "cutoff", -2.0),
            (5, "xmod.gate", 3, "level", 0.7),
            (5, "xmod.gate", 3, "cutoff", 0.7),
        ] {
            if from < n && to < n {
                panel.connect(self.from(from, source), self.to(to, dest), depth).unwrap();
            }
        }
        if n > 1 {
            panel.connect(From::All(SourceRole::Audio), self.to(1, "audio_in"), 0.5).unwrap();
        }
        self.tick();
        for (synth, amount) in [(3, -0.6), (5, 0.0)] {
            if synth < n {
                panel.set_amount(self.panels[synth].id(), all.id, amount);
            }
        }
        self.play(120);
    }
}

pub const SIZE: Vec2 = vec2(metrics::CANVAS_W, metrics::CANVAS_H);

/// The editor of one synth.
pub struct Screen {
    pub ctx: Context,
    pub skin: Skin,
    pub page: Xmod,
    pub out: FullOutput,
    textures: raster::Textures,
    time: f64,
    scale: f32,
}

impl Screen {
    pub fn new(panel: &Panel, skin: Skin, scale: f32) -> Self {
        let ctx = Context::default();
        zerosize_ui::install(&ctx, skin);
        let (out, textures) = (FullOutput::default(), raster::Textures::default());
        let mut screen = Self { ctx, skin, page: Xmod::new(panel.clone()), out, textures, time: 0.0, scale };
        screen.frame(vec![]);
        screen.frame(vec![]);
        screen
    }

    pub fn content() -> Rect {
        metrics::content_rect(Rect::from_min_size(Pos2::ZERO, SIZE))
    }

    pub fn frame(&mut self, events: Vec<Event>) {
        let info = egui::ViewportInfo { native_pixels_per_point: Some(self.scale), ..Default::default() };
        let modifiers = events.iter().find_map(|e| match e {
            Event::PointerButton { modifiers, .. } | Event::MouseWheel { modifiers, .. } => Some(*modifiers),
            _ => None,
        });
        let input = RawInput {
            time: Some(self.time),
            events,
            modifiers: modifiers.unwrap_or_default(),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            viewports: std::iter::once((egui::ViewportId::ROOT, info)).collect(),
            ..Default::default()
        };
        self.time += 0.05;
        let page = &mut self.page;
        self.out = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                let screen = ui.max_rect();
                zerosize_ui::faceplate(ui);
                Header::new("VXT").show(ui, |ui| page.readouts(ui), |ui| page.tools(ui));
                page.show(ui, metrics::content_rect(screen));
                let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(metrics::tabbar_rect(screen)));
                bar.add(TabBar::new(&mut 3, &["HOME", "PATCHES", "MATRIX", "XMOD", "FX", "ARP", "ANALYZER"]));
            });
        });
        self.textures.update(&self.out.textures_delta);
    }

    pub fn draw(&self) -> raster::Image {
        self.textures.draw(&self.ctx, self.skin, &self.out, SIZE)
    }

    /// Every line of text, with its place. The kit draws letter by letter.
    pub fn texts(&self) -> Vec<(String, Rect)> {
        fn walk(shape: &Shape, lines: &mut Vec<(String, Rect)>) {
            match shape {
                Shape::Vec(all) => all.iter().for_each(|s| walk(s, lines)),
                Shape::Text(t) => {
                    let rect = t.visual_bounding_rect();
                    let rect = if rect.is_positive() { rect } else { Rect::from_min_size(t.pos, vec2(8.0, 1.0)) };
                    let text = t.galley.text();
                    match lines.last_mut() {
                        Some((line, r))
                            if text.chars().count() == 1
                                && (t.pos.y - r.top()).abs() < 24.0
                                && rect.left() - r.right() < 14.0
                                && rect.left() > r.right() - 4.0 =>
                        {
                            line.push_str(text);
                            *r = r.union(rect);
                        }
                        _ => lines.push((text.to_owned(), rect)),
                    }
                }
                _ => {}
            }
        }
        let mut lines = Vec::new();
        self.out.shapes.iter().for_each(|s| walk(&s.shape, &mut lines));
        lines
    }

    #[track_caller]
    pub fn find(&self, text: &str, nth: usize) -> Pos2 {
        let texts = self.texts();
        let mut found = texts.iter().filter(|(t, _)| t.trim() == text);
        found.nth(nth).unwrap_or_else(|| panic!("no {text:?} number {nth} in {texts:?}")).1.center()
    }

    /// The middle of a cell: beside the row's title and below the column's.
    #[track_caller]
    pub fn cell(&self, row: &str, column: &str) -> Pos2 {
        let texts = self.texts();
        let mut titles = texts.iter().filter(|(t, r)| t == row && r.left() < 60.0 && r.top() > 150.0);
        let y = titles.next().unwrap_or_else(|| panic!("no row {row}")).1.center().y;
        let mut titles = texts.iter().filter(|(t, r)| t == column && r.left() > 190.0 && r.top() < 135.0);
        pos2(titles.next().unwrap_or_else(|| panic!("no column {column}")).1.center().x, y)
    }

    pub fn has(&self, text: &str) -> bool {
        self.texts().iter().any(|(t, _)| t.contains(text))
    }

    pub fn press(&mut self, at: Pos2, pressed: bool) {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        self.frame(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button, pressed, modifiers }]);
    }

    pub fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.press(at, true);
        self.press(at, false);
        // Far enough apart that two clicks are not a double click.
        self.time += 1.0;
        self.frame(vec![]);
    }
}
