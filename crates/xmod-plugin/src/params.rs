//! The host's parameters: four macros and the knobs of all slots, whatever is in them. Everything else is the patch.

use std::sync::Arc;

use nice_plug::{context::gui::ParamSetter, params::persist::PersistentField, prelude::*};
use zerosize_xmod_modules::{KNOBS, MACROS, Patch, Rack, SLOTS};

use crate::{seat::Seat, shared::Shared};

/// A knob.
#[derive(Params)]
pub struct KnobParam {
    /// From 0 to 1.
    #[id = "knob"]
    pub value: FloatParam,
}

/// The knobs of a slot.
#[derive(Params)]
pub struct SlotParams {
    /// In the order of the page.
    #[nested(array)]
    pub knobs: [KnobParam; KNOBS],
}

/// A macro.
#[derive(Params)]
pub struct MacroParam {
    /// From 0 to 1.
    #[id = "macro"]
    pub value: FloatParam,
}

/// The patch as the host saves it.
struct Saved {
    shared: Arc<Shared>,
    seat: Seat,
}

impl PersistentField<'_, Patch> for Saved {
    fn set(&self, patch: Patch) {
        // The host may not start the plugin anew, so the others learn of it here.
        self.seat.describe(&patch);
        self.shared.load(patch);
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&Patch) -> R,
    {
        f(&self.shared.patch())
    }
}

/// Everything that the project holds.
#[derive(Params)]
pub struct XmodParams {
    /// The patch. Its knobs and macros are only as they were at the last edit: see [`patch`](Self::patch).
    #[persist = "patch"]
    saved: Saved,
    /// What the window and the audio thread share, the patch among it.
    pub shared: Arc<Shared>,
    /// The place among the other plugins, with the routes to this one. No patch holds it.
    #[persist = "xmod"]
    pub xmod: Seat,
    /// Whether everything goes on while the song stands.
    #[id = "run"]
    pub run: BoolParam,
    /// The macros.
    #[nested(array, group = "Macro")]
    pub macros: [MacroParam; MACROS],
    /// The slots.
    #[nested(array, group = "Slot")]
    pub slots: [SlotParams; SLOTS],
}

/// The values of all macros and knobs.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Controls {
    /// From 0 to 1.
    pub macros: [f32; MACROS],
    /// The same, for each slot.
    pub knobs: [[f32; KNOBS]; SLOTS],
}

impl Controls {
    /// Tells `rack` what differs from `before`.
    pub fn changes(&self, before: &Self, rack: &mut Rack) {
        for (i, (now, before)) in self.macros.iter().zip(before.macros).enumerate() {
            if *now != before {
                rack.set_macro(i, *now);
            }
        }
        for (slot, (now, before)) in self.knobs.iter().zip(before.knobs).enumerate() {
            for (k, (now, before)) in now.iter().zip(before).enumerate() {
                if *now != before {
                    rack.set(slot, k, *now);
                }
            }
        }
    }
}

fn percent(name: String) -> FloatParam {
    FloatParam::new(name, 0.0, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_value_to_string(Arc::new(|x| format!("{:.0} %", x * 100.0)))
        .with_string_to_value(Arc::new(|text| {
            let x: f32 = text.trim().trim_end_matches('%').trim_end().parse().ok()?;
            x.is_finite().then(|| (x / 100.0).clamp(0.0, 1.0))
        }))
}

impl XmodParams {
    /// Those of a new plugin.
    #[must_use]
    pub fn new(shared: Arc<Shared>) -> Self {
        let knob = |slot: usize, k: usize| {
            let (shown, typed) = (shared.clone(), shared.clone());
            let value = FloatParam::new(
                format!("Slot {} Knob {}", slot + 1, k + 1),
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_value_to_string(Arc::new(move |x| shown.text(slot, k, x)))
            .with_string_to_value(Arc::new(move |text| typed.typed(slot, k, text)));
            KnobParam { value }
        };
        let seat = Seat::default();
        Self {
            run: BoolParam::new("Run", false),
            macros: std::array::from_fn(|i| MacroParam { value: percent(format!("Macro {}", i + 1)) }),
            slots: std::array::from_fn(|slot| SlotParams { knobs: std::array::from_fn(|k| knob(slot, k)) }),
            saved: Saved { shared: shared.clone(), seat: seat.clone() },
            xmod: seat,
            shared,
        }
    }

    /// The values of now. Never waits or allocates.
    #[must_use]
    pub fn controls(&self) -> Controls {
        Controls {
            macros: self.macros.each_ref().map(|m| m.value.value()),
            knobs: self.slots.each_ref().map(|s| s.knobs.each_ref().map(|k| k.value.value())),
        }
    }

    /// The whole patch, with the knobs as they are now. Not for the audio thread.
    #[must_use]
    pub fn patch(&self) -> Patch {
        let mut patch = self.shared.patch();
        let controls = self.controls();
        patch.macros = controls.macros;
        for (slot, knobs) in patch.slots.iter_mut().zip(controls.knobs) {
            if let Some(slot) = slot {
                slot.values[..KNOBS].copy_from_slice(&knobs);
            }
        }
        patch
    }

    /// Changes the patch, and the host's parameters with it. Not for the audio thread.
    pub fn edit<R>(&self, set: &ParamSetter, change: impl FnOnce(&mut Patch) -> R) -> R {
        let mut patch = self.patch();
        let result = change(&mut patch);
        let seen = self.controls();
        let wanted = Controls {
            macros: patch.macros,
            knobs: std::array::from_fn(|i| {
                let slot = patch.slots[i].as_ref();
                slot.map_or([0.0; KNOBS], |slot| std::array::from_fn(|k| slot.values[k]))
            }),
        };
        self.shared.store(patch, &seen);
        self.xmod.describe(&self.shared.patch());
        for (param, to) in self.macros.iter().zip(wanted.macros) {
            turn(set, &param.value, to);
        }
        for (slot, to) in self.slots.iter().zip(wanted.knobs) {
            for (param, to) in slot.knobs.iter().zip(to) {
                turn(set, &param.value, to);
            }
        }
        result
    }
}

/// Sets a parameter in one go, if it is not there yet.
fn turn(set: &ParamSetter, param: &FloatParam, to: f32) {
    if param.value() != to {
        set.begin_set_parameter(param);
        set.set_parameter(param, to);
        set.end_set_parameter(param);
    }
}
