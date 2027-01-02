//! What waits for keys, controllers or sound: RECORD, LEARN RANGE, LEARN LEVEL and the learning of controllers.

use egui::Ui;
use zerosize_xmod_modules::{Chord, KEYS, QUALITIES, Scale, Slot, chord_of};

use super::{super::past::keys_of, Cx, State, Values, write};

/// For how long LEARN LEVEL listens.
const LISTENS: f64 = 4.0;

pub enum Learn {
    /// Keys fill the steps of a STEPS. `before` are the keys that were down already.
    Steps { slot: usize, step: usize, before: u128 },
    /// The lowest and the highest key of a KEYS.
    Range { slot: usize, low: Option<u8>, before: u128 },
    /// Chords for a CHORDS, each once its keys are let go.
    Chords { slot: usize, chord: usize, keys: u128 },
    /// How loud it gets, for the THRESHOLD of a FOLLOW.
    Level { slot: usize, until: f64, loudest: f32 },
    /// The controller for an input of the MIDI page. `seen` is the number of the last one that moved before.
    Controller { input: usize, seen: Option<u32> },
}

impl Learn {
    fn slot(&self) -> Option<usize> {
        match *self {
            Self::Steps { slot, .. }
            | Self::Range { slot, .. }
            | Self::Chords { slot, .. }
            | Self::Level { slot, .. } => Some(slot),
            Self::Controller { .. } => None,
        }
    }

    pub fn follow(ui: &Ui, cx: &Cx, st: &mut State) {
        let Some(learn) = st.look.learn.take() else { return };
        // It ends when its page is left.
        let module = match learn.slot() {
            Some(slot) if st.tab == super::MODULE && st.slot == slot => cx.slot(slot),
            None if st.tab == super::super::MIDI => None,
            _ => return,
        };
        st.look.learn = learn.next(ui, cx, st, module);
    }

    /// Takes what has come. Returns what it waits for now.
    fn next(self, ui: &Ui, cx: &Cx, st: &mut State, module: Option<&Slot>) -> Option<Self> {
        let now = &cx.now;
        match (self, module) {
            (Self::Steps { slot, mut step, before }, Some(module)) => {
                let values = Values(module);
                let length = values.at("k1") as usize;
                let mut changes = Vec::new();
                for key in keys_of(now.keys & !before).take(length.saturating_sub(step)) {
                    let degree = folded(now.scale.degree(key.into()), now.scale.len() as i32);
                    changes.extend([values.with_each("s", step, 1.0), values.with_each("n", step, degree as f32)]);
                    step += 1;
                }
                write(cx, slot, changes);
                (step < length).then_some(Self::Steps { slot, step, before: now.keys })
            }
            (Self::Range { slot, low, before }, Some(module)) => {
                let Some(key) = keys_of(now.keys & !before).next() else {
                    return Some(Self::Range { slot, low, before: now.keys });
                };
                let Some(low) = low else {
                    st.say(ui, "AND NOW THE HIGHEST KEY");
                    return Some(Self::Range { slot, low: Some(key), before: now.keys });
                };
                let values = Values(module);
                let (low, high) = (low.min(key), low.max(key));
                write(cx, slot, [values.with("k1", low.into()), values.with("k2", high.into())]);
                None
            }
            (Self::Chords { slot, chord, keys }, Some(module)) => {
                if now.keys != 0 || keys == 0 {
                    return Some(Self::Chords { slot, chord, keys: keys | now.keys });
                }
                let all: Vec<u8> = keys_of(keys).collect();
                let Some(found) = chord_of(now.scale, &all) else {
                    st.say(ui, "THESE KEYS ARE NO CHORD");
                    return Some(Self::Chords { slot, chord, keys: 0 });
                };
                let values = Values(module);
                let mut changes = vec![
                    values.with_each("d", chord, found.degree as f32),
                    values.with_each("q", chord, found.quality as f32),
                    values.with_each("t", chord, found.shift as f32),
                ];
                if values.each("l", chord) < 1.0 {
                    let like = if chord == 0 { 2.0 } else { values.each("l", chord - 1) };
                    changes.push(values.with_each("l", chord, like));
                }
                write(cx, slot, changes);
                st.look.chord = chord;
                (chord < 15).then_some(Self::Chords { slot, chord: chord + 1, keys: 0 })
            }
            (Self::Level { slot, until, loudest }, Some(module)) => {
                let loudest = now.sounds[slot].map_or(loudest, |sound| loudest.max(sound.level));
                if ui.input(|i| i.time) < until {
                    return Some(Self::Level { slot, until, loudest });
                }
                if loudest < -59.0 {
                    st.say(ui, "NOTHING WAS HEARD");
                } else {
                    // Far enough below the loudest to catch the softer ones too.
                    write(cx, slot, [Values(module).with("k6", loudest - 9.0)]);
                }
                None
            }
            (Self::Controller { input, seen }, _) => match now.moved {
                Some((count, controller)) if Some(count) != seen => {
                    cx.edit(|patch| {
                        // One controller at two inputs would only be there twice.
                        patch.midi.iter_mut().for_each(|c| {
                            c.take_if(|c| *c == controller);
                        });
                        patch.midi[input] = Some(controller);
                    });
                    None
                }
                _ => Some(Self::Controller { input, seen }),
            },
            _ => None,
        }
    }

    pub fn level(ui: &Ui, slot: usize) -> Self {
        Self::Level { slot, until: ui.input(|i| i.time) + LISTENS, loudest: -100.0 }
    }
}

/// A degree within what STEPS can write, in another octave if need be.
pub fn folded(degree: i32, octave: i32) -> i32 {
    let mut degree = degree;
    while degree > 21 {
        degree -= octave;
    }
    while degree < -21 {
        degree += octave;
    }
    degree
}

/// What a chord is called: its root, and how it is built.
pub fn chord_text(scale: Scale, chord: Chord) -> String {
    let root = scale.key(chord.degree) + chord.shift;
    let quality = match chord.quality {
        0 => {
            let [third, fifth] = [2, 4].map(|up| scale.key(chord.degree + up) - scale.key(chord.degree));
            let known = [("MAJ", 4, 7), ("MIN", 3, 7), ("DIM", 3, 6), ("AUG", 4, 8)];
            known.iter().find(|(_, a, b)| (*a, *b) == (third, fifth)).map_or("", |(name, ..)| name)
        }
        quality => QUALITIES.get(quality).copied().unwrap_or(""),
    };
    format!("{} {quality}", KEYS[root.rem_euclid(12) as usize]).trim_end().to_owned()
}

/// What keys are called together: the chord, or else the notes.
pub fn keys_text(scale: Scale, keys: u128) -> String {
    let all: Vec<u8> = keys_of(keys).collect();
    match chord_of(scale, &all) {
        Some(chord) if chord.quality > 0 => chord_text(scale, chord),
        _ => all.iter().map(|key| KEYS[usize::from(key % 12)]).collect::<Vec<_>>().join(" "),
    }
}
