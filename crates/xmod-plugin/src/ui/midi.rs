//! MIDI: where notes go, which controllers the matrix can use, and the scale.

use egui::{Rect, Sense, Stroke, Ui, pos2, vec2};
use zerosize_ui::{Button, Segment, Slider, Type};
use zerosize_xmod::{Address, Panel, Route, RouteState, RouteStatus};
use zerosize_xmod_modules::{ALL, Controller, KEYS, MIDI_INS, MIDI_OUTS, NoteOut, SLOTS, Scale};

use super::{
    Cx, L, R, State, draw,
    editors::{Learn, key_text},
    past::keys_of,
};

/// What the notes of a slot are called among the ports, and what takes notes.
const NOTES_IN: &str = "xmod.notes";

fn port(slot: usize) -> String {
    format!("slot{}.notes", slot + 1)
}

/// A row of the list: an output to the host by its number, or a route to another plugin.
enum Out {
    Host(usize, NoteOut),
    Route(Route),
}

impl Out {
    fn slot(&self) -> usize {
        match self {
            Self::Host(_, out) => usize::from(out.slot),
            Self::Route(route) => (0..SLOTS).find(|slot| port(*slot) == route.from.port).unwrap_or(0),
        }
    }

    /// Changes one row: what the host gets is in the patch, what others get they keep.
    fn change(
        self,
        cx: &Cx,
        panel: Option<&Panel>,
        host: impl FnOnce(&mut NoteOut),
        route: impl FnOnce(Route) -> Route,
    ) {
        match self {
            Self::Host(i, _) => {
                cx.edit(|patch| patch.outs.get_mut(i).map(host));
            }
            Self::Route(old) => {
                if let Some(panel) = panel {
                    // If the other plugin has just gone, its route has gone with it.
                    panel.put(route(old)).ok();
                }
            }
        }
    }
}

/// Everything that notes of this plugin go to.
fn outs(cx: &Cx, panel: Option<&Panel>) -> Vec<Out> {
    let host = cx.patch.outs.iter().enumerate().map(|(i, out)| Out::Host(i, out.clone()));
    let routes = panel.map_or_else(Vec::new, |panel| {
        let me = panel.id();
        let is_ours = |r: &Route| r.from.instance == me && r.to.port == NOTES_IN;
        panel.routes().into_iter().filter(is_ours).collect()
    });
    host.chain(routes.into_iter().map(Out::Route)).collect()
}

/// The slots whose modules play, and what they are called.
fn players(cx: &Cx) -> Vec<(usize, String)> {
    let players = (0..SLOTS).filter_map(|slot| Some((slot, cx.slot(slot).filter(|m| m.kind.plays())?)));
    players.map(|(slot, module)| (slot, format!("{} {}", slot + 1, module.name.to_uppercase()))).collect()
}

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State) {
    notes_out(ui, cx, st);
    midi_in(ui, cx, st);
    scale(ui, cx);
}

fn notes_out(ui: &mut Ui, cx: &Cx, st: &mut State) {
    const ROW: f32 = 52.0;
    let skin = cx.skin;
    let panel = cx.params.xmod.panel();
    let panel = panel.as_ref();
    let status = panel.map_or_else(Vec::new, Panel::status);
    draw::left(ui, pos2(L, 92.0), "NOTES OUT", Type::TAB, skin.ink);
    let add = draw::rect(R - 120.0, 74.0, 120.0, 36.0);
    let players = players(cx);
    if draw::place(ui, add, |ui| ui.add(Button::new("+ OUTPUT").width(120.0))).clicked() {
        if players.is_empty() {
            st.say(ui, "NO MODULE PLAYS NOTES YET");
        } else {
            let items = players.iter().map(|(_, name)| name.clone()).collect();
            let slots: Vec<usize> = players.iter().map(|(slot, _)| *slot).collect();
            let pick = move |cx: &Cx, st: &mut State, i: usize| destinations(cx, st, add, None, slots[i]);
            st.open(add, items, None, Box::new(pick));
        }
    }
    let frame = draw::rect(L, 120.0, R - L, 318.0);
    draw::outline(ui, frame, skin.line());
    for (x, name) in X.into_iter().zip(["FROM", "TO", "CHANNEL", "OCTAVE", "VELOCITY", "HELD", "STATE"]) {
        draw::left(ui, pos2(x, frame.top() + 20.0), name, Type::SUBLABEL, skin.ink_2());
    }
    let rows = outs(cx, panel);
    if rows.is_empty() {
        let text = "NO NOTES LEAVE THIS PLUGIN. + OUTPUT SENDS THEM TO A SYNTH OR TO THE HOST";
        draw::middle(ui, frame.center(), text, Type::SUBLABEL, skin.ink_2());
    }
    let list = Rect::from_min_max(frame.min + vec2(1.0, 36.0), frame.max - vec2(1.0, 6.0));
    draw::place(ui, list, |ui| {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for out in rows {
                let (_, row) = ui.allocate_space(vec2(list.width(), ROW));
                show_row(ui, cx, st, out, row.center().y, panel, &status);
            }
        });
    });
}

fn signed(x: i32) -> String {
    if x == 0 { "0".to_owned() } else { format!("{x:+}") }
}

/// A row of the list.
struct Row<'a> {
    out: &'a Out,
    /// Tells it from the others, also when one of them goes.
    key: String,
    slot: usize,
    y: f32,
    panel: Option<&'a Panel>,
}

/// The columns of the list.
const X: [f32; 7] = [60.0, 260.0, 480.0, 580.0, 720.0, 930.0, 1040.0];

impl Row<'_> {
    fn at(&self, x: f32, width: f32) -> Rect {
        draw::rect(x, self.y - 16.0, width, 32.0)
    }

    fn salt(&self, name: &'static str) -> (&'static str, &str) {
        (name, &self.key)
    }

    /// What is done to the notes on their way.
    fn way(&self) -> (Option<u8>, i8, f32, bool) {
        match self.out {
            Out::Host(_, out) => (Some(out.channel), out.octave, out.velocity, out.muted),
            Out::Route(route) => {
                let notes = route.notes();
                (notes.channel, notes.semitones / 12, route.depth, route.muted)
            }
        }
    }
}

/// Where the notes come from, and where they go.
fn ends(ui: &mut Ui, cx: &Cx, st: &mut State, row: &Row) {
    let (slot, panel) = (row.slot, row.panel);
    let name = cx.slot(slot).map_or_else(|| "EMPTY".to_owned(), |m| m.name.to_uppercase());
    if draw::field(ui, row.at(X[0], 186.0), &format!("{} {name}", slot + 1), row.salt("from")) {
        let players = players(cx);
        let items = players.iter().map(|(_, name)| name.clone()).collect();
        let current = players.iter().position(|(i, _)| *i == slot);
        let key = row.key.clone();
        let pick = move |cx: &Cx, _: &mut State, i: usize| {
            let to = players[i].0;
            let panel = cx.params.xmod.panel();
            if let Some(out) = find(cx, panel.as_ref(), &key) {
                out.change(
                    cx,
                    panel.as_ref(),
                    |o| o.slot = to as u8,
                    |mut r| {
                        r.from.port = port(to);
                        r
                    },
                );
            }
        };
        st.open(row.at(X[0], 186.0), items, current, Box::new(pick));
    }
    let to = match row.out {
        Out::Host(..) => "HOST MIDI".to_owned(),
        Out::Route(route) => {
            let cards = panel.map_or_else(Vec::new, Panel::instances);
            cards.iter().find(|c| c.id == route.to.instance).map_or_else(|| "?".to_owned(), |c| c.name.to_uppercase())
        }
    };
    if draw::field(ui, row.at(X[1], 206.0), &to, row.salt("to")) {
        destinations(cx, st, row.at(X[1], 206.0), Some(row.key.clone()), slot);
    }
}

/// On which channel, and how high.
fn pitch(ui: &mut Ui, st: &mut State, row: &Row) {
    let (channel, octave, ..) = row.way();
    let text = channel.map_or_else(|| "ALL".to_owned(), |c| (c + 1).to_string());
    if draw::field(ui, row.at(X[2], 84.0), &text, row.salt("channel")) {
        // The host always gets one. Another synth can take them for all that it has.
        let all = usize::from(matches!(row.out, Out::Route(_)));
        let items = (0..all).map(|_| "ALL".to_owned()).chain((1..=16).map(|c| c.to_string())).collect();
        let current = channel.map_or(0, |c| usize::from(c) + all);
        let key = row.key.clone();
        let pick = move |cx: &Cx, _: &mut State, i: usize| {
            let channel = i.checked_sub(all).map(|c| c as u8);
            let panel = cx.params.xmod.panel();
            if let Some(out) = find(cx, panel.as_ref(), &key) {
                out.change(
                    cx,
                    panel.as_ref(),
                    |o| o.channel = channel.unwrap_or(0),
                    |r| {
                        let notes = r.notes();
                        r.with_notes(zerosize_xmod::NoteRoute { channel, ..notes })
                    },
                );
            }
        };
        st.open(row.at(X[2], 84.0), items, Some(current), Box::new(pick));
    }
    if draw::field(ui, row.at(X[3], 84.0), &signed(octave.into()), row.salt("octave")) {
        let items = (-4..=4).map(signed).collect();
        let current = usize::try_from(octave + 4).ok().filter(|i| *i < 9);
        let key = row.key.clone();
        let pick = move |cx: &Cx, _: &mut State, i: usize| {
            let octave = i as i8 - 4;
            let panel = cx.params.xmod.panel();
            if let Some(out) = find(cx, panel.as_ref(), &key) {
                out.change(
                    cx,
                    panel.as_ref(),
                    |o| o.octave = octave,
                    |r| {
                        let notes = r.notes();
                        r.with_notes(zerosize_xmod::NoteRoute { semitones: 12 * octave, ..notes })
                    },
                );
            }
        };
        st.open(row.at(X[3], 84.0), items, current, Box::new(pick));
    }
}

/// Which keys it holds, and how it is.
fn state(ui: &Ui, cx: &Cx, row: &Row, status: &[RouteStatus]) {
    let (skin, slot, y) = (cx.skin, row.slot, row.y);
    let (_, octave, _, muted) = row.way();
    let held: Vec<String> = keys_of(cx.now.held[slot])
        .filter_map(|key| u8::try_from(i32::from(key) + 12 * i32::from(octave)).ok().filter(|k| *k < 128))
        .map(|key| key_text(key.into()))
        .collect();
    let held = draw::clip(ui, &held.join(" "), Type::SUBLABEL, 100.0);
    draw::left(ui, pos2(X[5], y), &held, Type::SUBLABEL, if muted { skin.ink_3() } else { skin.accent });
    let (state, more, bad) = match row.out {
        _ if muted => ("MUTED", "", false),
        Out::Host(..) => ("LIVE", "TO THE HOST", false),
        Out::Route(route) => match status.iter().find(|s| s.route == route.id).map(|s| s.state) {
            Some(RouteState::Live) => ("LIVE", "ON TIME", false),
            Some(RouteState::Late) => ("LATE", "COMES TOO LATE", true),
            Some(RouteState::Waiting) | None => ("WAITING", "", false),
            Some(RouteState::Stopped) => ("STOPPED", "ITS AUDIO IS OFF", true),
            Some(RouteState::OtherRate) => ("NO SOUND", "ANOTHER SAMPLE RATE", true),
            Some(RouteState::NoLane) => ("NO SOUND", "TOO MANY ROUTES", true),
        },
    };
    let ink = if bad {
        skin.danger
    } else if muted {
        skin.ink_3()
    } else {
        skin.ink
    };
    draw::left(ui, pos2(X[6], if more.is_empty() { y } else { y - 8.0 }), state, Type::SUBLABEL, ink);
    draw::left(ui, pos2(X[6], y + 8.0), more, Type::SUBLABEL.sized(9.0), skin.ink_3());
}

fn show_row(ui: &mut Ui, cx: &Cx, st: &mut State, out: Out, y: f32, panel: Option<&Panel>, status: &[RouteStatus]) {
    let key = match &out {
        Out::Host(i, _) => i.to_string(),
        Out::Route(route) => route.id.to_string(),
    };
    let row = Row { slot: out.slot(), out: &out, key, y, panel };
    ends(ui, cx, st, &row);
    pitch(ui, st, &row);
    state(ui, cx, &row, status);
    let (.., velocity, _) = row.way();
    let mute = ui.interact(row.at(X[6] - 8.0, 124.0), ui.scope_id().with(row.salt("mute")), Sense::click());
    if mute.hovered() {
        draw::outline(ui, row.at(X[6] - 8.0, 124.0), cx.skin.line_hi());
    }

    let before = (velocity * 100.0).round() as i32;
    let mut percent = before;
    draw::place(ui, row.at(X[4], 200.0), |ui| {
        let slider = Slider::new(&mut percent, 0..=100).origin(0).default(100).id_salt(row.salt("velocity"));
        ui.add(slider.track(110.0).readout(60.0).format(&|v| format!("{v} %")));
    });
    let delete = draw::place(ui, row.at(1176.0, 60.0), |ui| {
        ui.push_id(&row.key, |ui| ui.add(Button::new("DEL").height(32.0).width(52.0))).inner
    });
    if delete.clicked() {
        match out {
            Out::Host(i, _) => {
                cx.edit(|patch| patch.outs.remove(i));
            }
            Out::Route(route) => {
                if let Some(panel) = panel {
                    panel.remove(route.id);
                }
            }
        }
    } else if mute.clicked() {
        out.change(
            cx,
            panel,
            |o| o.muted = !o.muted,
            |mut r| {
                r.muted = !r.muted;
                r
            },
        );
    } else if percent != before {
        let velocity = percent as f32 / 100.0;
        out.change(
            cx,
            panel,
            |o| o.velocity = velocity,
            |mut r| {
                r.depth = velocity;
                r
            },
        );
    }
}

/// The row with this key, if it is still there.
fn find(cx: &Cx, panel: Option<&Panel>, key: &str) -> Option<Out> {
    outs(cx, panel).into_iter().find(|out| match out {
        Out::Host(i, _) => i.to_string() == key,
        Out::Route(route) => route.id.to_string() == key,
    })
}

/// Opens the list of everything that takes notes: for a new output of a slot, or for the one with this key.
fn destinations(cx: &Cx, st: &mut State, at: Rect, key: Option<String>, slot: usize) {
    let panel = cx.params.xmod.panel();
    let me = panel.as_ref().map(Panel::id);
    let cards = panel.as_ref().map_or_else(Vec::new, Panel::instances);
    let takes = cards.iter().filter(|c| Some(c.id) != me && c.dests.iter().any(|d| d.id == NOTES_IN));
    let synths: Vec<_> = takes.map(|c| (c.id, c.name.to_uppercase())).collect();
    let items = std::iter::once("HOST MIDI".to_owned()).chain(synths.iter().map(|(_, name)| name.clone())).collect();
    let pick = move |cx: &Cx, st: &mut State, i: usize| {
        let panel = cx.params.xmod.panel();
        let old = key.as_ref().and_then(|key| find(cx, panel.as_ref(), key));
        let to_host = i == 0;
        if to_host && cx.patch.outs.len() >= MIDI_OUTS && !matches!(old, Some(Out::Host(..))) {
            st.note = Some(("THERE ARE SIXTEEN OUTPUTS TO THE HOST".to_owned(), f64::INFINITY));
            return;
        }
        match old {
            Some(Out::Host(..)) if to_host => return,
            Some(Out::Host(i, _)) => {
                cx.edit(|patch| patch.outs.remove(i));
            }
            Some(Out::Route(route)) => {
                if let Some(panel) = &panel {
                    panel.remove(route.id);
                }
            }
            None => {}
        }
        if to_host {
            cx.edit(|patch| patch.outs.push(NoteOut { slot: slot as u8, ..NoteOut::default() }));
        } else if let Some(panel) = panel {
            let from = Address { instance: panel.id(), port: port(slot) };
            let to = Address { instance: synths[i - 1].0, port: NOTES_IN.to_owned() };
            panel.connect(from, to, 1.0).ok();
        }
    };
    st.open(at, items, None, Box::new(pick));
}

fn midi_in(ui: &mut Ui, cx: &Cx, st: &mut State) {
    let skin = cx.skin;
    draw::left(ui, pos2(L, 484.0), "MIDI IN", Type::TAB, skin.ink);
    let text = "FROM THE HOST, ALL CHANNELS · CLICK ONE AND MOVE SOMETHING TO LEARN IT";
    draw::left(ui, pos2(L + 130.0, 484.0), text, Type::SUBLABEL, skin.ink_2());
    for input in 0..MIDI_INS {
        let at = draw::rect(L + 151.5 * input as f32, 508.0, 139.5, 62.0);
        let response = ui.interact(at, ui.scope_id().with(("midi in", input)), Sense::click());
        let waits = matches!(st.look.learn, Some(Learn::Controller { input: i, .. }) if i == input);
        let controller = cx.patch.midi[input];
        let edge = match controller {
            _ if waits => skin.accent,
            _ if response.hovered() => skin.ink_2(),
            Some(_) => skin.line_hi(),
            None => skin.line(),
        };
        draw::outline(ui, at, edge);
        let name = match controller {
            _ if waits => "MOVE IT NOW".to_owned(),
            Some(controller) => controller.name(),
            None => "LEARN".to_owned(),
        };
        let ink = if controller.is_some() { skin.ink } else { skin.ink_3() };
        draw::left(ui, at.min + vec2(12.0, 20.0), &name, Type::SUBLABEL, if waits { skin.accent } else { ink });
        if let Some(controller) = controller {
            let (x0, x1, y) = (at.left() + 12.0, at.right() - 12.0, at.bottom() - 16.0);
            draw::rule(ui, [x0, x1], y, skin.line());
            let value = cx.now.controller(controller);
            let (zero, part) =
                if controller == Controller::Bend { (0.5, f32::midpoint(value, 1.0)) } else { (0.0, value) };
            let [from, to] = [zero, part].map(|x| x0 + x.clamp(0.0, 1.0) * (x1 - x0));
            ui.painter().hline(from.min(to)..=from.max(to), y, Stroke::new(2.0_f32, skin.ink));
            let close = Rect::from_center_size(pos2(at.right() - 14.0, at.top() + 16.0), vec2(22.0, 22.0));
            let gone = ui.interact(close, ui.scope_id().with(("forget", input)), Sense::click());
            if response.hovered() || gone.hovered() {
                let ink = if gone.hovered() { skin.accent } else { skin.ink_2() };
                draw::middle(ui, close.center(), "×", Type::CAPTION, ink);
            }
            if gone.clicked() {
                cx.edit(|patch| patch.midi[input] = None);
                continue;
            }
        }
        if response.clicked() {
            let seen = cx.now.moved.map(|(count, _)| count);
            st.look.learn = (!waits).then_some(Learn::Controller { input, seen });
        }
    }
}

fn scale(ui: &mut Ui, cx: &Cx) {
    let skin = cx.skin;
    let of = |id: &str| {
        let index = ALL.find(id).unwrap_or(0);
        (index, ALL.get(index).map_or(zerosize_xmod_modules::Span::Bipolar, |(param, _)| param.span))
    };
    let text = |id: &str| of(id).1.text(cx.patch.all[of(id).0]);
    let set = |id: &str, value: f32| cx.edit(|patch| patch.all[of(id).0] = of(id).1.from(value));
    draw::left(ui, pos2(L, 620.0), "SCALE", Type::TAB, skin.ink);
    let follows = of("follow").1.at(cx.patch.all[of("follow").0]) as usize;
    let root = (cx.now.scale.key(0)).rem_euclid(12);
    let name = match follows {
        0 => format!("{} {}", text("key"), text("scale")),
        _ => format!("FOLLOWS, NOW FROM {}", KEYS[root as usize]),
    };
    let words = format!("{name} · EVERY NOTE THAT A MODULE MAKES STAYS IN IT");
    draw::left(ui, pos2(L + 110.0, 620.0), &words, Type::SUBLABEL, skin.ink_2());
    for key in 0..12 {
        let at = draw::rect(L + 62.0 * key as f32, 644.0, 54.0, 64.0);
        let inside = is_in(cx.now.scale, key);
        let response = ui.interact(at, ui.scope_id().with(("key", key)), Sense::click());
        let edge = match key == root {
            true => skin.accent,
            _ if inside => skin.ink,
            _ if response.hovered() => skin.line_hi(),
            _ => skin.line(),
        };
        draw::outline(ui, at, edge);
        let ink = if inside { skin.ink } else { skin.ink_off() };
        draw::middle(ui, at.center(), KEYS[key as usize], Type::CAPTION, ink);
        if response.clicked() && follows == 0 {
            set("key", key as f32);
        }
    }
    draw::place(ui, draw::rect(830.0, 644.0, 410.0, 120.0), |ui| {
        ui.spacing_mut().item_spacing.y = 20.0;
        let mut now = follows;
        ui.add(Segment::new(&mut now, &["FIXED", "FOLLOW KEYS", "FOLLOW CHORD"]));
        if now != follows {
            set("follow", now as f32);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            for id in ["scale", "swing"] {
                let (index, span) = of(id);
                let caption = ALL.get(index).map_or("", |(param, _)| param.name);
                if let Some(x) = draw::stepper(ui, caption, span, cx.patch.all[index], ("all", id)) {
                    cx.edit(|patch| patch.all[index] = x);
                }
            }
        });
    });
}

/// Whether a scale has a key, in any octave.
fn is_in(scale: Scale, key: i32) -> bool {
    scale.nearest(60 + key) == 60 + key
}
