# zerosize-xmod: per-synth design

How each synth implements `Modulate`. Read [design.md](design.md) first for tiers, units and timing.

This comes from reading the source. Only VXT and eight-rs's FSVR engine were built and run. Hooks marked † were checked
twice. File names and lines refer to the commits in the last section and will drift.

## Overview

| Synth | Renders on | Engine rate | Latency | Best destination today | Audio-rate work | Order |
|---|---|---|---|---|---|---|
| Heliosyn | Worker | 44.1 kHz | ~1600 fr | 8 per voice, audio rate | Small | Pilot |
| VXT | Worker | 44.1 kHz | 1024 fr | 17 in the voice loop, 1378 Hz with ramps; the other matrix destinations at 90 Hz | Done | Pilot |
| Gizmo | Worker | 44.1 kHz | ≥512 fr | Chip registers per voice | Medium | After the Iron Rule decision |
| Bluebox | Worker | 48 kHz, analog 96–768 kHz | ~1600 fr | 8 control voltages per voice | Medium | 5 |
| digicore | Audio thread | 121 kHz | ~32 fr | Speed, filter, volume | Medium | 3 |
| eight-rs | Audio thread | 48 kHz | Not reported | 8 controllers, 7-bit | Small FSVR change, prototyped | 6 |
| K5000RS | Worker | 44.1 kHz | ≥512 fr | Pitch, cutoff, amp per voice, 1.4 kHz | Small to medium | 4 |

### The usual destinations

Where each synth's pitch, cutoff and so on are. "–" means it has none.

| Synth | PITCH | CUTOFF | RESONANCE | SHAPE | LEVEL | PAN | AUDIO IN |
|---|---|---|---|---|---|---|---|
| Heliosyn | VCO 1 + 2 | Cutoff | Resonance | Pulse width 1 + 2 | VCA | – | Filter input |
| VXT | OSC 1 + 2 pitch | COSM 1 + 2, if they hold a filter | COSM 1 + 2, the same | OSC time / PW | TVA level | TVA pan | Ext In |
| Gizmo | Step | K1 + K2 | Resonant modes only | – | LVOL + RVOL | LVOL, RVOL | ESP input |
| Bluebox | Needs work | Channel 4 | Channel 6 | Channel 0 | Channel 7 | `drain_mixed` | Filter input |
| digicore | Speed | Firmware filter | – | Fold | Output gain | – | – |
| eight-rs (after FSVR) | Channel pitch | Filter cutoff | Filter resonance | Formant frequency | Part level | Channel pan | – |
| K5000RS | `lfo_pitch_mul` | `lfo_cut_steps` | – | Formant bias | `lfo_dca_mul` | Pan | – |

Main output and MIDI gate, key and velocity can be published by every synth, so they are not repeated below.

## Heliosyn (pilot, done)

**Status.** On the branch `xmod` of its repository, not released. 13 sources and 39 destinations are shared. Conformance passes,
and without routes 40 random patches give the same output to the last bit as before.

**Hook.** The engine crate does not know the SDK. It has a trait, `Patchbay` (`heliosyn-core/src/patchbay.rs`), that is asked for
offsets before each sample and told what the voices did after it. The plugin implements it with `ModBlock`.

| Destinations | Where they are added | Rate |
|---|---|---|
| Pitch of VCO 1, 2 | With the SunSyn's own FM, before the exponential | Audio |
| Cutoff | In octaves, before the filter's exponential | Audio |
| Audio into the filter, VCA gain | At the filter's input, and before the VCA's clamp | Audio |
| 19 voltages: levels, pulse widths, resonance, poles, amounts | After the CV smoothing | Audio |
| 8 envelope times and levels | The envelope's coefficients, for one step | Audio |
| LFO speed, LFO delay | The LFO's step; the delay when a key triggers it | Audio, note |
| Ext In | The routing source that the hardware has for it. It was fixed at 0 | Audio |
| Pan, volume | Index of the pan table; output gain | Audio |

| Sources | Voices |
|---|---|
| LFO 1, 2, envelope 1, 2, key voltage 1, 2 | The voice that was triggered last. The OS assigns voices, so this counts envelope triggers |
| Saw and pulse of VCO 1, 2, RCO 1, 2, noise | All that sound, added up |

**Not shared, with the reasons in `xmod/ports.rs`:** switches; what the OS works out itself (morph, glide, tuning, pan LFO), since
every voltage that it moves is a port; the wavetable oscillators' wave and pitch, which exist only inside firmware; and the
saturator, which runs behind the synth on the host's thread.

**Known limits.** A silent voice rests, so a route to the VCA cannot open it. FM is exponential. Nothing was tried with the real
OS or in a real host: the tests work the voice cards directly.

## VXT (pilot, done)

**Status.** On the branch `xmod` of its repository, not released. 20 sources and 83 destinations are shared. Conformance passes on
Roland's OS 2.02, also in feedback loops, and without routes the output is the same to the last bit.

VXT runs that OS on an emulated SH-4. Oscillators, COSM filters, envelopes and LFOs are the OS's code, so the hooks are inside it
(`machine/src/voice_mod.rs`). The engine has a trait, `Patchbay` (`engine/src/patchbay.rs`), that is asked once per chunk of the
worker, and the plugin implements it with the SDK.

### Destinations

**In the voice loop.** `894f7860` renders a voice, 32 frames at a time, 1378 times a second: OSC 2, OSC 1, MOD, COSM 1, COSM 2,
TVA. Offsets are in the voice's memory from its entry to its exit only.

| Destination | From the start of the voice (OSC 2: `+0x9b4`; COSM 2: `+0x164`) |
|---|---|
| Pitch | Ratio at `+0x164`; for LA oscillators also `+0x214` and `+0x244` |
| Level, pulse width, fat | `+0x174`, `+0x1e8`, `+0x1e0` |
| Time, formant (PCM) | `+0x170`, `+0x244` |
| Cutoff, resonance of a TVF | `+0x1488`, `+0x1484` |
| Amp and pan | `+0x16b0`, `+0x16b4` |
| Sends to MFX, chorus, reverb | `+0x1678`, `+0x1684`, `+0x1680`. The OS itself takes 23 ms for the last two |

**In the OS's own matrix.** All 78 destinations of the panel's matrix are ports. Those without a place above, such as envelope times
and LFO rates, get their offset where the OS sums its eight slots, before its limit. It sums only when a controller moves, so
the engine sends key pressure of 0 for a key that is not held, about 90 times a second. The result equals a real matrix slot for
all 78. The OS bends pitch by a curve there: 0.05 gives 0.03 semitones, and 0.5 almost ten.

**Ext In** takes audio for an oscillator that is set to it. This works with any OS.

If one instruction at these addresses is not that of OS 2.02, as in another version or with a VC-1 or VC-2 card, all hooks into
the voices are off.

### Sources

**2 oscillators, 5 LFOs and 13 envelopes.** Every voice is one object of `0x2264` bytes,
the first at `89fb1500`. Voices that are sounding form a linked list: its head is at `89fa9078`, and each voice's first
word points to the next.

| Source | Where, from the start of the voice | Values | Rate |
|---|---|---|---|
| Key | `+0x24`, one byte | MIDI note | At note-on |
| LFOs: OSC 1, OSC 2, COSM 1, COSM 2, TVA | `+0x1e70`, then every `0x98` | Float, −1 to 1, plus the patch's LFO offset | ~91 Hz |
| Envelopes, in the order below | `+0x183c`, then every `0x70` | Float, 0 to 1 | ~91 Hz |
| OSC 1 audio | Buffer `89d2c810`, object `+0x20` | 32 stereo float frames, about ±2³¹ | 44.1 kHz |
| OSC 2 audio | Buffer `89d2c910`, object `+0x9d4` | The same | 44.1 kHz |

Envelope order: pitch, time/PW, formant/fat and amp for OSC 1; the same four for OSC 2; two for COSM 1; two for COSM 2; TVA.

- **LFOs and envelopes need no stop.** The engine reads them between blocks. They step every 11 ms, so their `glide_ms` is 11.
- **A part that is switched off keeps its last values.** Its sources are published as zero.
- LFOs and envelopes are those of the voice that was played last; oscillators are all voices added up.

**Not shared, with the reasons in `xmod/ports.rs`:** switches and choices; the outputs of MOD and COSM, which are between two steps of
the same loop; and settings of the whole patch that the OS's matrix does not reach, such as the effects' own.

**Known limits.** The oscillator type is fixed when a voice starts, so Ext In needs a new note. Resonance and cutoff do nothing if
COSM holds something else than a filter. Without routes it costs about 1 % of a core more (eight voices, Linux x86-64), most of it for the stops in the
voice loop. The start takes as long as before. Tried on Linux, x86-64: with the real OS, and between two processes. Not tried: Apple
silicon, Windows, real hosts.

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
1. Fork FSVR into zerosize-audio and offer the change upstream. The submodule points to `musicastudio/FSVR`.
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

## Sources still to find

Every synth must publish its oscillators, envelopes and LFOs. These are not reachable yet:

| Synth | Missing | Where they are |
|---|---|---|
| Gizmo | LFOs, envelopes other than the K1, K2 and volume ramps | Firmware memory |
| Bluebox | Separate LFOs and envelopes (today only mixed into the control voltages) | DSP memory |
| K5000RS | Envelopes themselves (today only their effect on registers) | FR30 firmware |
| Heliosyn | Wavetable position | TMS320C25 firmware |
| eight-rs | All of them, until FSVR has taps | Already computed in FSVR |

digicore has no envelopes or LFOs; it publishes its level, slice, trigger and beat instead.

**VXT was on this list and is now complete.** What worked there is in the skill's
[firmware.md](../plugins/zerosize-xmod/skills/xmod-integrate/references/firmware.md).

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
