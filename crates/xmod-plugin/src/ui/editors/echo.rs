//! ECHO: notes and a value that come again.

use egui::{Ui, pos2};
use zerosize_ui::Type;
use zerosize_xmod_modules::{NotesFrom, RouteTo, Slot, TraceNote};

use super::{Cx, INDENT, L, MODULE, Roll, State, columns, draw, history, incoming, lane, now, played};

pub fn show(ui: &mut Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, skin) = (st.slot, cx.skin);
    let seen = played(cx, st, module);
    let beats = seen.stretch.beats;
    let source = match module.notes {
        NotesFrom::Slot(i) => Some(usize::from(i)),
        _ => None,
    };
    let scope = st.scopes.get(cx, slot, MODULE);
    let mut first: Vec<TraceNote> =
        source.zip(scope).map_or_else(Vec::new, |(i, scope)| scope.trace.notes(i).copied().collect());
    let (mut repeats, mut here) = (seen.notes.clone(), seen.here);
    let live = first.is_empty() && repeats.is_empty() && module.notes != NotesFrom::Off;
    if live {
        // It goes by keys, so there is only what has been.
        let start = cx.now.beat - beats;
        let part = |beat: f64| ((beat - start) / beats) as f32;
        let note = |n: super::super::past::Held| TraceNote { slot, key: n.key, at: n.at.map(part) };
        let keys = st.past.notes(beats, |m| source.map_or(m.keys, |i| m.held[i]));
        first = keys.into_iter().map(note).collect();
        repeats = st.past.notes(beats, |m| m.held[slot]).into_iter().map(note).collect();
        here = Some(1.0);
    }
    // Those that come with the played ones are no repeats.
    let is_first = |n: &TraceNote| first.iter().any(|f| f.key == n.key && (f.at[0] - n.at[0]).abs() < 0.004);
    repeats.retain(|n| !is_first(n));

    let at = draw::rect(INDENT, 196.0, 776.0, 180.0);
    draw::left(ui, pos2(L, 206.0), "NOTES", Type::SUBLABEL, skin.ink_2());
    let roll = Roll::new(at, Some(cx.now.scale), first.iter().chain(&repeats).map(|n| n.key), 14);
    roll.ground(ui, cx);
    columns(ui, cx, at, 8, 4);
    for note in &repeats {
        let sounds = here.is_some_and(|x| (note.at[0]..note.at[1]).contains(&x));
        // The later, the quieter: how many of the same first note it is away is seen by how far it is.
        let near = first.iter().map(|f| note.at[0] - f.at[0]).filter(|by| *by > 0.0).fold(1.0, f32::min);
        let ink = if sounds { skin.accent } else { skin.mix((0.6 - near).max(0.22)) };
        ui.painter().rect_filled(roll.bar(note.at, note.key), 1, ink);
    }
    roll.notes(ui, cx, &first, here);
    if let Some(x) = here.filter(|_| !live) {
        now(ui, cx, at, x);
    }
    let text = match module.notes {
        NotesFrom::Off => "CHOOSE WHOSE NOTES TO REPEAT, AT THE RIGHT",
        _ => "WHITE: PLAYED · GREY: REPEATS",
    };
    draw::left(ui, pos2(at.left() + 10.0, at.top() + 14.0), text, Type::SUBLABEL, skin.ink_3());

    let value = incoming(cx, st, &RouteTo::Slot(slot as u8, "sample".to_owned()));
    let value = value.map(|lane| lane.into_iter().map(|y| f32::midpoint(y, 1.0)).collect::<Vec<_>>());
    for (row, name) in ["VALUE IN", "A", "B", "C"].into_iter().enumerate() {
        let at = draw::rect(INDENT, 384.0 + 41.0 * row as f32, 776.0, 36.0);
        let ink = if row == 0 { skin.ink_2() } else { skin.ink };
        draw::left(ui, pos2(L, at.center().y), name, Type::SUBLABEL, ink);
        match (row.checked_sub(1), &value) {
            (None, Some(value)) => lane(ui, cx, at, value, seen.here),
            (Some(output), Some(_)) => lane(ui, cx, at, &seen.lanes[output], seen.here),
            (output, None) => {
                draw::well(ui, at, 16, 2);
                if let Some(output) = output {
                    history(
                        ui,
                        st,
                        at.shrink2(egui::vec2(0.0, 7.0)),
                        beats,
                        |m| m.outputs[slot][output],
                        1.6,
                        skin.ink,
                    );
                }
            }
        }
    }
}
