# Engines whose code you can change

For synths written in Rust, including emulations whose voice circuits are Rust. An emulated CPU or DSP needs more than this:
if a value exists only inside firmware, say so and stop there, unless the owner asks for a hook into it.

## The ports

```rust
use zerosize_xmod::{DestInfo, Fold, ModBlock, Modulate, PortId, Rate, Scope, Share, SourceInfo, Unit, ports};

ports! {
    /// What the synth sends. The page offers the first one first, so begin with LFO 1.
    pub enum Source { Lfo, Osc }
}

ports! {
    /// What it accepts. Begin with the cutoff.
    pub enum Dest { Cutoff, Pitch, Waveform }
}

/// A sine with a one-pole filter.
pub struct Tiny { phase: f32, lfo: f32, low: f32, cutoff: f32, waveform: u8 }

impl Modulate for Tiny {
    type Source = Source;
    type Dest = Dest;

    fn source(source: Source) -> Share<SourceInfo> {
        let lfo = SourceInfo {
            id: PortId("lfo"),
            group: "LFO",
            name: "LFO",
            rate: Rate::Control,
            scope: Scope::Voice,
            fold: Fold::Newest, // LFOs and envelopes: of the newest voice
            glide_ms: 0.0,      // more for a signal that moves in steps
            bipolar: true,
        };
        Share::Shared(match source {
            Source::Lfo => lfo,
            // Oscillators: at audio rate, all voices added up.
            Source::Osc => SourceInfo { id: PortId("osc"), group: "OSC", name: "OSC", rate: Rate::Audio, fold: Fold::Sum, ..lfo },
        })
    }

    fn dest(dest: Dest) -> Share<DestInfo> {
        let cutoff = DestInfo {
            id: PortId("cutoff"),
            group: "FILTER",
            name: "CUTOFF",
            rate: Rate::Audio,
            scope: Scope::Voice,
            unit: Unit::Octaves,
            max_depth: 10.0, // the deepest route, in the unit
        };
        match dest {
            Dest::Cutoff => Share::Shared(cutoff),
            Dest::Pitch => Share::Shared(DestInfo {
                id: PortId("pitch"), group: "OSC", name: "PITCH", unit: Unit::Semitones, max_depth: 60.0, ..cutoff
            }),
            Dest::Waveform => Share::NotShared { id: PortId("waveform"), why: "a switch between circuits, with nothing in between" },
        }
    }

    fn inventory(&self) -> Vec<String> {
        // From the plugin's own list of parameters, never typed by hand.
        ["cutoff", "waveform"].map(str::to_owned).to_vec()
    }

    fn render(&mut self, block: &mut ModBlock<'_, Self>, [left, right]: [&mut [f32]; 2]) {
        for i in 0..block.frames() {
            // `control` is 0 without a route, and adding 0 changes no bit.
            let cutoff = self.cutoff + block.control(Dest::Cutoff, None, i);
            let pitch = block.control(Dest::Pitch, None, i);
            self.lfo = (self.lfo + 1e-4).fract();
            self.phase = (self.phase + 0.01 * (pitch / 12.0).exp2()).fract();
            let osc = (self.phase * std::f32::consts::TAU).sin();
            self.low += (0.001 * cutoff.exp2()).min(1.0) * (osc - self.low);
            left[i] = self.low;
            right[i] = self.low;
            block.tap(Source::Lfo, None, i, &[2.0 * self.lfo - 1.0]);
            block.tap(Source::Osc, None, i, &[osc]);
        }
    }
}
# let play = |_: &mut Tiny, _, _| {};
# let new = || Tiny { phase: 0.0, lfo: 0.0, low: 0.0, cutoff: 5.0, waveform: 0 };
# assert_eq!(new().waveform, 0);
# zerosize_xmod::conformance::Conformance::new(new, play).check().unwrap();
```

`examples/native` in the SDK's repository is a complete synth with voices.

## Speed

The example is written to be short, not fast. In a small synth, code like it took 30 to 80 % longer, also for people who use no
routes. What helps:

- Look up `block.audio(dest, None)` once per block, not per sample. It is `None` without a route.
- `tap` whole slices, and ask `block.wanted` before you prepare a signal.
- Offsets inside the sample loop stop the compiler from computing a coefficient (`tan`, `exp`, `powf`) once per block. Compute it
  before the loop, and again per sample only if its destination has a route.

## When the engine is a crate of its own

Do not make the engine depend on the SDK. Give it a trait with two calls per sample, and implement that in the plugin:

```rust
/// Added for one sample. All zero at rest.
#[derive(Clone, Copy, Default)]
pub struct Offsets { pub cutoff: f64, pub pitch: [f64; 2] }

/// What can be heard of a voice after that sample.
#[derive(Clone, Copy, Default)]
pub struct Signals { pub sounds: bool, pub triggers: u32, pub osc: [f64; 2], pub env: [f64; 2], pub lfo: [f64; 2] }

pub trait Patchbay {
    fn offsets(&mut self, _frame: usize) -> Offsets { Offsets::default() }
    fn hear(&mut self, _frame: usize, _voices: impl Fn(usize) -> Signals) {}
}

/// Nothing is plugged in: the old `render` calls the new one with this, and the compiler removes both calls.
impl Patchbay for () {}
```

In `Modulate::render`, look up `block.audio(dest, None)` once per block, not per sample. Copy what the voices send into
buffers of the synth, and `tap` them after the engine has returned: the block is borrowed while offsets are read.

## Where to add

| Value | How |
|---|---|
| Level, resonance, pulse width | After smoothing: `(smoothed + offset).clamp(0.0, 1.0)`. The clamp must be the one that was there, or harmless to values in range |
| Cutoff, pitch | In octaves or semitones, before the exponential |
| Pitch with a shortcut such as `if fm == 0.0` | Add the offset to `fm`, so that the shortcut sees it |
| Envelope times | Coefficients are cached. If the offset is not 0, compute them for this step from knob plus offset, and put the cached ones back |
| Something read only at a trigger, such as LFO delay | Keep the newest offset, and use it at the trigger |
| LFO speed | Multiply the step by `2^octaves`, and by exactly 1 without a route |
| Audio into the filter | `Unit::Sample`, scaled so that 1 is as loud as one oscillator |
| Gain | `Unit::Gain`, before the clamp that protects the output |
| A stepped table, such as pan | Move the index |

**Look for shortcuts that skip work**: a routing matrix that is off, a pulse that is computed only when someone uses it, a
voice that sleeps. A route has to open the first, a listener the second (`block.wanted`). The third may stay: a route to
the VCA then cannot wake a silent voice. Say so in the report.

## The newest voice

If this code assigns voices, name the voice in each `tap`, and `Fold` does the rest. If firmware or an arpeggiator assigns
them, the notes that the plugin receives do not say who plays. Count each voice's envelope triggers in the engine, follow the
voice whose count changed last, go back to the last one that still sounds when it falls silent, and `tap` with `None`.
`None` always adds, so `tap` one signal only.

## What may be `NotShared`

- A switch or a choice from a list.
- A value that is used only inside firmware, if everything that it moves is a port already.
- A setting of something on another thread, where no route arrives, such as an effect behind the engine. Consider moving the
  effect first.
- The macros themselves: they are sources of every synth. Name them in `inventory` too, even if only the plugin knows them.
- A name, a preset number or a window size is no parameter at all. Leave it out of `inventory`.

## Inventory

Host parameters alone are not enough: patches often have settings that the host never sees. With `serde`, the saved state
lists itself:

```rust
# use serde::Serialize;
# #[derive(Default, Serialize)] struct SavedPatch { octave: u8, sync: bool }
fn settings() -> Vec<String> {
    let json = serde_json::to_value(SavedPatch::default()).expect("the plugin saves this all the time");
    json.as_object().expect("a struct").keys().map(|name| format!("patch.{name}")).collect()
}
# assert_eq!(settings(), ["patch.octave", "patch.sync"]);
```

## A baseline

Write one program that builds in both the untouched clone and the changed tree, and hash with something that sees order:

```rust
/// FNV-1a over the bits of all samples.
fn hash(samples: impl IntoIterator<Item = f32>) -> u64 {
    samples.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, x| (h ^ u64::from(x.to_bits())).wrapping_mul(0x100_0000_01b3))
}
# assert_ne!(hash([1.0, 2.0]), hash([2.0, 1.0]));
```

Set every parameter and switch at random from a fixed seed, play and release overlapping notes, and count how many patches
sound. For a difference, write both outputs to files and run `scripts/compare_renders.py`: the first wrong sample says a lot.

**An engine that needs firmware** cannot make a sound in CI. Give it a way to start without, with the CPU in an endless loop,
and let the test write to the voice circuits as the firmware would. All voice code then runs in CI. State in the report
that nothing was tried with the real firmware, if you did not have it.
