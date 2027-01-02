//! Undo: the patch before every gesture that was made in the editor.

use egui::{Event, Key, Modifiers, Ui};
use zerosize_xmod_modules::Patch;

use super::{Cx, State, XMOD};

const KEPT: usize = 100;
/// A host may take a moment to carry out what a gesture asked for.
const SETTLE: f64 = 0.3;
/// Notches of the wheel closer together than this are one gesture.
const PAUSE: f64 = 0.6;

#[derive(Default)]
pub struct History {
    past: Vec<Patch>,
    future: Vec<Patch>,
    /// The patch when nothing was being done to it.
    last: Option<Patch>,
    /// Counts gestures, and the one that `past` has an entry for.
    gesture: u32,
    kept: u32,
    until: f64,
    wheel: f64,
}

impl History {
    pub fn can(&self) -> [bool; 2] {
        [!self.past.is_empty(), !self.future.is_empty()]
    }

    /// Looks at what happened in this frame. Changes by the host's automation are no gestures: they are taken as they
    /// come.
    pub fn follow(&mut self, ui: &Ui, cx: &Cx) {
        let (time, down) = ui.input(|i| (i.time, i.pointer.any_down()));
        let (pressed, turned) = ui.input(|i| {
            let pressed =
                |e: &Event| matches!(e, Event::PointerButton { pressed: true, .. } | Event::Key { pressed: true, .. });
            let turned = |e: &Event| matches!(e, Event::MouseWheel { .. });
            (i.events.iter().any(pressed), i.events.iter().any(turned))
        });
        if pressed || turned && time - self.wheel > PAUSE {
            self.gesture += 1;
        }
        if turned {
            self.wheel = time;
        }
        if pressed || turned || down {
            self.until = time + SETTLE;
        }
        // What is typed into a field is one change too, until the field is left.
        if down || ui.ctx().text_edit_focused() {
            return;
        }
        let now = cx.params.patch();
        if self.last.as_ref() == Some(&now) {
            return;
        }
        let before = self.last.replace(now);
        if time < self.until && self.kept != self.gesture {
            self.kept = self.gesture;
            self.future.clear();
            self.past.extend(before);
            let extra = self.past.len().saturating_sub(KEPT);
            self.past.drain(..extra);
        }
    }

    /// Goes one step back, or forward again.
    fn step(&mut self, cx: &Cx, forward: bool) {
        let (from, to) = if forward { (&mut self.future, &mut self.past) } else { (&mut self.past, &mut self.future) };
        let Some(patch) = from.pop() else { return };
        to.push(cx.params.patch());
        cx.edit(|now| now.clone_from(&patch));
        self.last = Some(patch);
        // What follows from this is no gesture of its own.
        self.kept = self.gesture;
    }
}

pub fn step(cx: &Cx, st: &mut State, forward: bool) {
    (st.menu, st.rename) = (None, None);
    st.history.step(cx, forward);
}

/// Ctrl or Command with Z, and with Shift too for the way forward.
pub fn keys(ui: &Ui, cx: &Cx, st: &mut State) {
    if st.rename.is_some() || ui.ctx().text_edit_focused() {
        return;
    }
    let (back, forward) = ui.input_mut(|i| {
        let forward = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        (i.consume_key(Modifiers::COMMAND, Key::Z), forward)
    });
    if st.tab == XMOD {
        // That page has steps of its own, and only the way back.
        if back {
            cx.params.xmod.undo();
        }
    } else if back || forward {
        step(cx, st, forward);
    }
}
