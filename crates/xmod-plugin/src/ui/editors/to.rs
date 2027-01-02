//! TO STEPS and TO CURVE: what a module makes by itself, written down in another one where it can be changed.

use egui::Ui;
use zerosize_xmod_modules::{DIVISIONS, Kind, POINTS, Patch, SLOTS, Slot, Stretch, Trace};

use super::{super::scopes, Cx, State, Values, learn::folded};

/// The most that a STEPS holds.
const STEPS: usize = 64;

/// Puts a new module into the first free slot and opens it.
fn put(ui: &Ui, cx: &Cx, st: &mut State, made: Slot) {
    let Some(free) = (0..SLOTS).find(|i| cx.slot(*i).is_none()) else {
        st.say(ui, "ALL SLOTS ARE TAKEN");
        return;
    };
    cx.edit(|patch| patch.slots[free] = Some(made));
    st.slot = free;
    st.say(ui, &format!("WRITTEN INTO SLOT {}", free + 1));
}

pub fn steps(ui: &Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let (slot, bar) = (st.slot, cx.now.bar.max(0.25));
    let step = Values(module).beats("step", bar);
    let Some(scope) = st.scopes.get(cx, slot, super::MODULE) else { return };
    let stretch = Stretch { beats: scope.stretch.beats.min(step * STEPS as f64), ..scope.stretch };
    let trace = Trace::new(&cx.patch, stretch, 2048);
    let mut notes: Vec<(f64, f64, u8)> = trace
        .notes(slot)
        .map(|note| {
            let [from, to] = note.at.map(|x| f64::from(x) * stretch.beats / step);
            (from, to, note.key)
        })
        .collect();
    if notes.is_empty() {
        // It goes by keys, so there is only what has been played.
        let start = cx.now.beat - stretch.beats;
        let played = st.past.notes(stretch.beats, |m| m.held[slot]);
        notes = played.iter().map(|n| ((n.at[0] - start) / step, (n.at[1] - start) / step, n.key)).collect();
    }
    if notes.is_empty() {
        st.say(ui, "IT HAS PLAYED NOTHING YET");
        return;
    }
    let length = ((stretch.beats / step).round() as usize).clamp(1, STEPS);
    put(ui, cx, st, written(&cx.patch, module, &notes, length));
}

/// A STEPS with these notes, whose places are in steps. Of several at a time it takes the lowest.
fn written(patch: &Patch, module: &Slot, notes: &[(f64, f64, u8)], length: usize) -> Slot {
    let scale = patch.scale();
    let mut made = Slot { name: format!("{} 2", module.name).chars().take(12).collect(), ..Slot::new(Kind::Steps) };
    let same = |id: &str| made.kind.table().find(id).zip(module.kind.table().find(id));
    for (to, from) in ["step", "phrase"].into_iter().filter_map(same).collect::<Vec<_>>() {
        made.values[to] = module.values[from];
    }
    made.set("k1", length as f32);
    for step in 1..=STEPS {
        made.set(&format!("s{step}"), 0.0);
    }
    for step in 0..length {
        // Swing and looseness move notes by less than half a step.
        let here = |x: f64| (x + 0.35).floor() as usize == step;
        let Some((_, to, key)) = notes.iter().filter(|n| here(n.0)).min_by_key(|n| n.2) else { continue };
        made.set(&format!("s{}", step + 1), 1.0);
        let degree = folded(scale.degree((*key).into()), scale.len() as i32);
        made.set(&format!("n{}", step + 1), degree as f32);
        let free = |tie: &usize| !notes.iter().any(|n| (n.0 + 0.35).floor() as usize == *tie);
        for tie in (step + 1..length).take_while(free).take_while(|tie| *to > *tie as f64 + 0.25) {
            made.set(&format!("s{}", tie + 1), 2.0);
        }
    }
    made
}

pub fn curve(ui: &Ui, cx: &Cx, st: &mut State, module: &Slot) {
    let slot = st.slot;
    let Some(scope) = st.scopes.get(cx, slot, super::MODULE) else { return };
    let values: Vec<f32> = scopes::upright(module, &scope.trace, slot, 0).collect();
    let (beats, bar) = (scope.stretch.beats, cx.now.bar.max(0.25));
    let mut made = Slot { name: format!("{} 2", module.name).chars().take(12).collect(), ..Slot::new(Kind::Curve) };
    for i in 0..POINTS {
        let x = i as f32 / (POINTS - 1) as f32;
        let y = values.get((x * (values.len() - 1) as f32) as usize).copied().unwrap_or(0.0);
        for (id, value) in [("s", 1.0), ("x", x), ("y", y), ("b", 0.0)] {
            made.set(&format!("{id}{}", i + 1), value);
        }
    }
    let far = |i: &usize| (DIVISIONS[*i].beats(bar) / beats).ln().abs();
    let nearest = (0..DIVISIONS.len()).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0);
    made.set("length", nearest as f32);
    put(ui, cx, st, made);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_written_into_steps() {
        let patch = Patch::default();
        let module = Slot::new(Kind::Euclid);
        // A late note, two at a time, and one over three steps.
        let notes = [(0.2, 0.6, 48), (1.0, 1.5, 60), (1.0, 1.5, 55), (4.0, 6.9, 50)];
        let made = written(&patch, &module, &notes, 8);
        let steps = Values(&made);
        let states: Vec<f32> = (0..8).map(|i| steps.each("s", i)).collect();
        assert_eq!(states, [1.0, 1.0, 0.0, 0.0, 1.0, 2.0, 2.0, 0.0]);
        let scale = patch.scale();
        let key = |i: usize| scale.key(steps.each("n", i) as i32);
        assert_eq!([key(0), key(1), key(4)], [48, 55, 50].map(|k| scale.nearest(k)));
        assert_eq!(steps.at("k1"), 8.0);
    }

    #[test]
    fn far_degrees_come_back_by_octaves() {
        assert_eq!([folded(30, 7), folded(-25, 7), folded(21, 7)], [16, -18, 21]);
    }
}
