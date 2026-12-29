# zerosize-mod: per-synth design

How each synth implements `Modulate`. Read [design.md](design.md) first for tiers, units and timing.

This comes from reading the source, not from building or running the synths. Hooks marked † were checked
twice. File names and lines refer to the commits in the last section and will drift.

## Overview

| Synth | Renders on | Engine rate | Latency | Best destination today | Audio-rate work | Order |
|---|---|---|---|---|---|---|
| Heliosyn | Worker | 44.1 kHz | ~1600 fr | 8 per voice, audio rate | Small | Pilot |
| K5000RS | Worker | 44.1 kHz | ≥512 fr | Pitch, cutoff, amp per voice, 1.4 kHz | Small to medium | Pilot |
| Gizmo | Worker | 44.1 kHz | ≥512 fr | Chip registers per voice | Medium | 3 |
| Bluebox | Worker | 48 kHz, analog 96–768 kHz | ~1600 fr | 8 control voltages per voice | Medium | 4 |
| digicore | Audio thread | 121 kHz | ~32 fr | Speed, filter, volume | Medium | 5 |
| ZS-16 | Audio thread | 44.1 kHz | 32 fr | Track parameters, 1.4 kHz | Needs C++ | 6 |
| VXT | Worker | 44.1 kHz | 1024 fr | 5 controllers, 7-bit | Audio input only | 7 |
| eight-rs | Audio thread | 48 kHz | Not reported | 8 controllers, 7-bit | Needs an FSVR fork | 8 |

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

## K5000RS (pilot)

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
- The project's "Iron Rule" needs an approved exception (design.md, section 11).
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

## ZS-16

**Hook, control rate.** `queue_cc14` † (`tbd16-dsp/src/lib.rs:984`) sends 14-bit values to a track's machine without
changing the pattern, before each 32-frame block (1378 Hz): pitch, cutoff, resonance, FM and more, per track.

**Hook, CV.** The engine's C interface accepts four CVs and two triggers per block, but the plugin passes zeros †. Passing
routes there is a one-line change for modules that read CV. Whether the main groovebox does is unknown.

**Audio rate.** Only output gain and pan, and the existing audio input. Per-sample parameters need C++ changes in CTAG TBD.

**Sources.** Stereo output, step gates and notes with sample offsets, and the per-step LFO values. The sequencer makes it a
useful **trigger source**. There are no separate track outputs.

**Watch for**
- Do not go through `apply_midi_target` (it edits the pattern) or `set_param` (it locks and allocates).
- Resampling is linear, so audio-rate use will be dull at the top.
- It does not use `zerosize-ui`, so the routing panel has to be drawn separately.
- It has no `rust-version` and is on edition 2021. The SDK needs Rust 1.88.

## VXT

**No per-voice hook.** Oscillators, filters, envelopes and LFOs appear to be SH-4 software, with nothing to hook between
firmware and sound.

| Destination | Point | Rate |
|---|---|---|
| C1, C2, Pad X, Pad Y, Beam | Stamped CC 20–24 † into the V-Synth's own matrix (79 destinations) | 7-bit, tens of Hz to be measured |
| External audio | `push_ext_audio` † | 44.1 kHz |
| Effects input, output level | 8 pre-effect words, output | 44.1 kHz |

The five controllers are better than they look: the V-Synth's matrix fans each one out to any of its destinations. For
audio rate, a route into **Ext In** lets the synth's own oscillators and COSM process another plugin's signal.

**Sources.** Output and the eight pre-effect channels. No LFOs or envelopes found.

**Watch for**
- Today controllers are sent once per host block at offset 0. They must be stamped within the block.
- The external input drops old frames when it runs behind, so it needs song-position reads first.
- Background compilation makes output differ between runs.

## eight-rs

**Hook.** FSVR's C interface accepts only MIDI and returns stereo †. Today that leaves tier 0: cutoff, resonance, formant,
FM depth and four knobs as 7-bit CC, plus 14-bit pitch bend. Cutoff also glides over 10 ms.

**Real support needs an FSVR change:** a call beside `fsvr_process` taking per-block offsets for pitch, cutoff, formant and
operator level, applied at the voice and not in the patch. That is also the only way to audio rate. The FSVR source was not
available for this study, so its size is unknown. The FS1R's formant frequencies would be a remarkable destination, so it is
worth scoping after the pilots.

**Sources.** Output, operator levels (every 1024 samples or slower), Fseq position.

**Watch for**
- Controllers also write into part data, so tier 0 modulation can leak into the saved patch.
- Loading a patch resets the knob offsets; the SDK must send them again.
- The resampler's delay is not reported to the host. Fix that first, or alignment is off.

## The DSP libraries

They need no SDK support. They set what audio-rate modulation can do inside a synth:

- **exco:** cutoff per pole, resonance and gain, ramped per tick. Ready for audio-rate filter FM.
- **cb-spmp:** thru-zero frequency per 2× sample, or a continuous-time law. `SampledInput` accepts another plugin's audio.
- **polysat:** its parameters glide and are costly to change. Modulate the level going in instead.

## Work outside the synths

- **zerosize-ui:** a modulation ring on `Knob`, and a source-and-depth popover built from the existing parts.
- **manager:** probably nothing. This repo ships no plugin, though adding `mod` to the catalog's `exclude` list is safer.

## Revisions studied

bluebox `9c0d600`, digicore `604e538`, eight-rs `c24cfff`, gizmo `80c2bea`, heliosyn `e2f643a`, k5000rs `744d1a0`,
vxt `07bff4d`, zs-16 `92e93ea`, exco `866b1b9`, cb-spmp `68793f2`, polysat `c558aa4`, ui `280d948`, manager `036b8bc`.
The FSVR and CTAG TBD submodules were not checked out.
