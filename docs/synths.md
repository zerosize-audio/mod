# zerosize-xmod: per-synth design

How each synth implements `Modulate`. Read [design.md](design.md) first for tiers, units and timing.

This comes from reading the source. The synths were not built or run, except for the FSVR engine in eight-rs. Hooks marked † were checked
twice. File names and lines refer to the commits in the last section and will drift.

## Overview

| Synth | Renders on | Engine rate | Latency | Best destination today | Audio-rate work | Order |
|---|---|---|---|---|---|---|
| Heliosyn | Worker | 44.1 kHz | ~1600 fr | 8 per voice, audio rate | Small | Pilot |
| VXT | Worker | 44.1 kHz | 1024 fr | 5 controllers, 7-bit, into 79 destinations | Audio input now; more needs mapping | Pilot |
| Gizmo | Worker | 44.1 kHz | ≥512 fr | Chip registers per voice | Medium | 3 |
| Bluebox | Worker | 48 kHz, analog 96–768 kHz | ~1600 fr | 8 control voltages per voice | Medium | 4 |
| digicore | Audio thread | 121 kHz | ~32 fr | Speed, filter, volume | Medium | 5 |
| eight-rs | Audio thread | 48 kHz | Not reported | 8 controllers, 7-bit | Small FSVR change, prototyped | 6 |
| K5000RS | Worker | 44.1 kHz | ≥512 fr | Pitch, cutoff, amp per voice, 1.4 kHz | Small to medium | 7 |

### Roles, for routes to ALL

Which port each synth moves when one source is routed to every synth. "–" means the synth is skipped.

| Synth | PITCH | CUTOFF | RESONANCE | SHAPE | LEVEL | PAN | AUDIO IN |
|---|---|---|---|---|---|---|---|
| Heliosyn | VCO 1 + 2 | Cutoff | Resonance | Pulse width 1 + 2 | VCA | – | Filter input |
| VXT (if mapped) | OSC 1 + 2 pitch | COSM 1 + 2, if they hold a filter | – | OSC time / PW | TVA level | TVA pan | Ext In |
| Gizmo | Step | K1 + K2 | Resonant modes only | – | LVOL + RVOL | LVOL, RVOL | ESP input |
| Bluebox | Needs work | Channel 4 | Channel 6 | Channel 0 | Channel 7 | `drain_mixed` | Filter input |
| digicore | Speed | Firmware filter | – | Fold | Output gain | – | – |
| eight-rs (after FSVR) | Channel pitch | Filter cutoff | Filter resonance | Formant frequency | Part level | Channel pan | – |
| K5000RS | `lfo_pitch_mul` | `lfo_cut_steps` | – | Formant bias | `lfo_dca_mul` | Pan | – |

Main output and MIDI gate, key and velocity can be published by every synth, so they are not repeated below.

## Heliosyn (pilot)

**Hook.** `Voice::eval_routing` † (`heliosyn-core/src/voice.rs:891`) returns `dest_mod: [f64; 8]`, the sum of the
SunSyn's own four routings, once per sample per voice. The SDK adds its offsets to that array. This is the best
fit in the family.

| Destination | Slot | Unit | Rate |
|---|---|---|---|
| VCO 1, VCO 2 pitch | 0, 1 | Octaves (3 per unit) | Audio |
| VCO 1, VCO 2 pulse width | 2, 3 | Normalized | Audio |
| Cutoff | 4 | Octaves | Audio |
| Resonance | 5 | Normalized | Audio |
| Filter audio input | 6 | Sample | Audio |
| VCA | 7 | Gain | Audio |

| Source | From | Scope |
|---|---|---|
| LFO 1, 2 | `bus.lfo.voice_outputs` | Voice |
| Envelope 1, 2 | `last_env1`, `last_env2` | Voice |
| VCO 1, 2 | `raw_out`, `raw_pulse` | Voice |
| RCO 1, 2 | `dac_out`, 35.4 kHz | Voice |

**Bonus.** The hardware's **Ext In** routing source exists but is fixed at `0.0` † ("the plugin has no audio input").
Feeding it from a route gives the original panel a real external modulator, as on the hardware.

**Watch for**
- Routing is skipped when all four panel routings are off. External routes must also open that gate.
- Idle voices return early, so an external VCA route cannot open a silent voice. Keep that in v1.
- Pitch FM is exponential. Thru-zero FM would need a new input at `SpmpVco::step_host`.
- The wavetable oscillators' pitch and position belong to the TMS320C25 firmware. No hook found.

## VXT (pilot)

VXT runs Roland's own OS on an emulated SH-4. Oscillators, COSM filters, envelopes and LFOs are that OS's code, so there
is no Rust function to add an offset to. There are three ways in, in the order to build them.

**1. The synth's own matrix. Works with today's code.** C1, C2, Pad X, Pad Y and Beam reach the OS as CC 20–24 †, and a
patch's eight matrix slots send each to any of 79 destinations. The engine already delivers MIDI at an exact cycle; only
the plugin sends these at the start of the block. Limits: 7 bits, and only what the current patch routes. XMOD shows where
each controller goes in this patch.

**2. External audio. Works with today's code.** `push_ext_audio` † takes 44.1 kHz audio, and an oscillator set to **Ext In**
runs it through COSM. This is the audio-rate route. The input drops old frames when it runs behind, so it needs
song-position reads first.

**3. The matrix result inside the OS. The real goal.** The OS must work out each destination's modulation somewhere before it
sets up a voice. If the emulator stops there and adds the SDK's offset to the result, all 79 destinations open up at full
resolution, without using a matrix slot or changing the patch.

- **The mechanism exists.** The HD editor stops the CPU at 11 addresses in OS 2.02 (`Jit::set_extra_stops` †) and compiled
  code runs at full speed everywhere else. It only reads today; writing at a stop has not been tried.
- **The address is not known.** To find it: load one snapshot twice, send a different controller value to each copy, run a
  few milliseconds and compare memory. Repeat per destination. The tools are in the repo (`poc --watch`, `--dump-bin`,
  `--trace-pc`, `Machine::fork`).
- **The rate is the OS's own control rate**, which this will also measure. Audio-rate cutoff stays out of reach.
- It depends on OS 2.02, as the HD editor already does. If the code at the address does not match, fall back to way 1.

**This search is VXT's first task**, because it decides how far VXT can follow a route to ALL. Until it succeeds, VXT only
follows where its patch already uses one of the five controllers.

**Sources.** Output and the eight pre-effect channels at 44.1 kHz. LFOs and envelopes should turn up in the same search.

**Watch for**
- Snapshots and saved projects must not contain an offset. Add it to a copy the OS recomputes, never to the patch.
- The matrix has only eight slots and patches use them. Do not borrow one: that edits the patch.
- Background compilation makes output differ between runs, so "bit-identical" must be tested with exact timing.

## Gizmo

**Hook.** `Otto48::sample` † (`gizmo-core/src/otto48.rs:515`) runs once per sample over 48 voices, so everything here can
be audio rate. The fields are private; the hook goes inside the crate.

| Destination | Point | Unit |
|---|---|---|
| Pitch, FM | `v.acc + v.step` † | Semitones, LinearFm |
| Cutoff | K1, K2 filter levels | Octaves |
| Resonance | `damp`, `res_gain` (resonant modes only) | Normalized |
| Volume, pan | LVOL, RVOL | Gain |
| External audio | `esp.ser_in[0]`, already fed by the plugin's audio input | Sample |

**Sources.** Each voice after its filter, 16 stereo buses, and the K1, K2 and volume ramps, all at 44.1 kHz. LFOs and
envelopes live in firmware memory at addresses nobody has mapped.

**Watch for**
- `quiet_periods()` † predicts when voices loop so that the CPU can be batched. It assumes a constant step; pitch
  modulation must shorten that prediction or interrupts arrive late.
- Transwave position is moved by firmware. Tier 0 only.
- The project's "Iron Rule" needs an approved exception (design.md, section 12).
- Headroom is a median 12.4× real time in its docs. The SIMD path must keep an unrouted version.

## Bluebox

**Hook.** The eight control voltages of each analog half: `cv_buf` † and `cv_const` † in `Half::prepare`
(`bluebox-board/src/voices.rs`). Add offsets right after `sample_chunk`. The firmware is untouched, as if a cable were
patched into the analog board.

| Destination | Channel † | Rate |
|---|---|---|
| Wave shape, pulse width, wave select | 0, 1, 2 | Audio |
| Oscillator balance | 3 | Audio |
| Cutoff | 4 | Audio |
| Filter FM | 5 | Audio |
| Resonance | 6 | Audio |
| VCA | 7 | Audio |
| Filter audio input | `dac2_buf` | Audio |
| Osc 1, 2 thru-zero FM | `Half::set_tz` | Audio |
| Osc 3, 4 FM | `mathosc.rs`, only with the non-stock digital oscillators | 48 kHz |
| Pan, level | `drain_mixed` | 48 kHz |

**Sources.** Oscillators 1 to 4, the eight control voltages (which contain envelopes and LFOs already mixed), and each
voice. Separate LFO and envelope values have no known address in the DSP.

**Watch for**
- **CPU is the limit:** about 1.7× real time for one instance, and every voice is a whole emulated board. A routed channel
  loses its `cv_const` shortcut and becomes per-sample.
- Channels are in volts. Each needs a measured volts-per-octave or volts-per-unit scale.
- Thru-zero FM must be engaged for the pitch route. Plain pitch routes need separate work.
- Output is deterministic whatever the thread timing. Reading by song position keeps that; reading "latest" would not.
- Host parameters take about 3 ms each through the emulated MIDI port. Never use them for modulation.

## digicore

**Hook.** All Rust, mono, 121 kHz machine clock. There is no audio-rate entry yet; each needs a small addition in
`digicore-fw/src/firmware.rs`, and must be an exact no-op at zero because the port is tested against the original C++.

| Destination | Point | Unit | Rate |
|---|---|---|---|
| Speed, pitch | `playback_effective_increment_q32` † | Semitones, LinearFm | Audio |
| Scratch position | `phase_sample[2]` | Cycles | Audio |
| Firmware filter | the `fc` sum † | Steps, 46-entry table | Audio, stepped |
| Volume, fold | `volume_reduce`, `distortion` | Normalized | Audio |
| Analog filter | `Dac::set_filter_vol` | Normalized | Per block |
| Output level | output gain in `plugin/src/lib.rs` | Gain | Audio, easiest |

**Sources.** Output, raw 121 kHz level, trigger and beat pulses with sample offsets, slice number. A break machine is a good
**gate and trigger source** for the other synths. There are no LFOs or envelopes.

**Watch for**
- Do not modulate the knobs: they are read at about 1 kHz, have a deadband, and write to the saved settings.
- Scratch offsets are re-anchored on each beat, which keeps them bounded.
- The same bar always renders identically. An external source breaks that unless it repeats too.

## eight-rs

FSVR, the C++ engine inside, accepts only MIDI and returns stereo †. Today that leaves cutoff, resonance, formant, FM depth
and four knobs as 7-bit CC, plus 14-bit pitch bend. **Real support needs a change to FSVR, and I prototyped the hardest
part of it** in a scratch copy: audio-rate phase modulation of every operator, and audio-rate filter cutoff, per part.

| Check on the prototype (x86-64, AVX2) | Result |
|---|---|
| No routes, against the original engine | Bit-identical (8 renders, with and without the filter) |
| Routed at zero depth | Bit-identical |
| FSVR's own self-test | Passes |
| Block of 64 against 480 frames, modulated | Bit-identical |
| 100 Hz phase modulation of a 220 Hz note, depth 0.2 turn | Sideband at 320 Hz rises from −124 to −27 dB |
| 100 Hz cutoff modulation of the same note, deep | Sideband at 320 Hz rises from −124 to −34 dB |
| Cost, 8 notes with the filter on | 7.0 % of a core to 7.8 % with both |

The change is about 30 lines in 10 files. Modulated output was not compared between instruction sets, and ARM was not tried.

| Destination | Point in FSVR | Unit | Rate | State |
|---|---|---|---|---|
| Phase modulation, all operators | `render_chan`, `render_group` | Cycles | Audio | Prototyped |
| Filter cutoff | `filter_bank`, beside its EG and LFO | Octaves, scale to be measured | Audio | Prototyped |
| Pitch, formant frequency, operator level | `refresh_op` | Semitones, Gain | 3 kHz | To write |
| Resonance | `reso_a`, `reso_b` | Normalized | Control | To write |
| Pan, part level | `mix_sample` | Gain | Audio | To write |

The FS1R's **formant frequencies** are the prize: no other synth here can let another one move a vowel.

**Sources to add.** LFO 1 per channel, LFO 2 and filter envelope per sample, operator envelopes and outputs, Fseq position. The
engine already computes all of them.

**Work list**
1. Fork FSVR, or contribute the change upstream. The submodule points to `musicastudio/FSVR`.
2. A new `Device` call and C function that take the offset buffers and return taps. FSVR keeps its internals private.
3. Report the resampler's delay to the host. It is missing today, and alignment would be off without it.

**Watch for**
- `refresh_op` is skipped while nothing changes. Offsets must defeat that, which costs CPU while routed.
- A lane that goes silent is rendered again by the scalar loop, so offsets must be read by frame number, never consumed.
- Sleeping engines and silent channels compute nothing, so their sources stop.
- The host's block is resampled to 48 kHz in chunks of 256 frames. Offsets must follow the same chunks.
- CC-based modulation writes into the part's data and can leak into a saved patch. Do not use it once the FSVR call exists.

## K5000RS

**Hook.** `K5000Synth::render_block` † (`src/synth.rs`). Each `AdditiveVoice` has LFO results that are applied beside
the firmware's registers, which is exactly where offsets belong. Blocks are 32 frames.

| Destination | Point | Unit | Rate |
|---|---|---|---|
| Pitch | `lfo_pitch_mul` † | Semitones | 1378 Hz |
| Cutoff | `lfo_cut_steps` † (32 per octave) | Octaves | 1378 Hz |
| Amp | `lfo_dca_mul` † | Gain | 1378 Hz |
| FM | `phase += phase_inc` † and the PCM `pos` step | LinearFm | Audio |
| AM | `raw_sample *= 1.0 + am_mod_buf[i]` † | Gain | Audio |
| Pan | `pan_l`, `pan_r` | Normalized | Audio |
| Formant bias, harmonic levels | `ff_bias_base`, harmonic levels | Normalized | ~86 Hz |

**Sources.** Three LFO outputs, amp level, cutoff and formant envelope per voice (1378 Hz or slower); each voice before
and after its amplifier (44.1 kHz).

**Watch for**
- Audio-rate cutoff costs a `tan` per sample per voice. Leave it at 1378 Hz first, then interpolate coefficients.
- Formant modulation must defeat the `env_settled` shortcut.
- Envelopes run in the FR30 firmware; only their effect on registers can be published.
- Notes are quantised to 32 frames, so routes cannot be tighter than that against note starts.
- The additive waveform comes from a 256-point table, so deep FM will alias.

## The DSP libraries

They need no SDK support. They set what audio-rate modulation can do inside a synth:

- **exco:** cutoff per pole, resonance and gain, ramped per tick. Ready for audio-rate filter FM.
- **cb-spmp:** thru-zero frequency per 2× sample, or a continuous-time law. `SampledInput` accepts another plugin's audio.
- **polysat:** its parameters glide and are costly to change. Modulate the level going in instead.

## Work outside the synths

- **zerosize-ui:** a modulation ring on `Knob`, and the route grid for the XMOD page.
- **Every synth:** an XMOD tab, and four macro parameters added at the end of its list.
- **manager:** probably nothing. This repo ships no plugin, though adding `mod` to the catalog's `exclude` list is safer.

## Revisions studied

bluebox `9c0d600`, digicore `604e538`, eight-rs `c24cfff`, gizmo `80c2bea`, heliosyn `e2f643a`, k5000rs `744d1a0`,
vxt `07bff4d`, exco `866b1b9`, cb-spmp `68793f2`, polysat `c558aa4`, ui `280d948`, manager `036b8bc`.
FSVR `e5bbfe8`, the commit eight-rs pins.
