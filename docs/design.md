# zerosize-mod: overall design

Status: proposal, 2026-12-29. Per-synth detail is in [synths.md](synths.md).

## 1. Summary

- **A synth implements one trait, `Modulate`.** It lists its sources and destinations and renders a
  block with modulation offsets supplied. It knows nothing about other plugins.
- **The receiver owns every connection.** A route lives in the destination plugin, is saved in its
  state, and pulls from a source. Nobody writes into another plugin.
- **Shared memory carries the signals**, in one versioned layout. Statics cannot do it: each synth is
  its own library with its own copy of every static, and some hosts isolate plugins in processes.
- **Every sample is stamped with its song position**, and the receiver reads at a fixed delay. That
  makes the result independent of the order in which the host runs the plugins.
- **Modulation is an offset added after the firmware**, at the emulated chip or analog stage. The
  patch never changes, and with no routes the output must be bit-identical to today's.

The one cost you will notice: an audio-rate route arrives **about one host buffer late**, unless the
receiver reports extra latency to cancel it (section 5).

## 2. Scope

| Stage | What works |
|---|---|
| Start | Cross-modulation between instances at control rate; global parameters shared by all instances |
| Next | Audio-rate routes between any two synths that have an audio-rate destination |
| Later | Per-voice routes, aligned mode, host-bus transport, third-party plugins |

Not in scope: SpaceLab (not Rust), changing another plugin's patch or its host parameters, and
modulation between computers.

## 3. What the research says

| Finding | Consequence |
|---|---|
| Bitwig can host plugins in one process, by manufacturer, by plugin, or each on its own ([manual][bitwig]) | Must work across processes |
| Different plugin binaries do not share statics even in one process ([JUCE forum][juce]) | One mechanism, shared memory, for both cases |
| Apple: sandboxed processes can share `shm_open` memory through an App Group ([DTS][apple]). A plugin cannot add an entitlement to its host | Sandboxed macOS hosts need a fallback; must be tested |
| One developer observed Logic and GarageBand running all AUs of a project in one process ([issue][logic]). Not confirmed by Apple | A file in that process's own temp directory would then be enough |
| REAPER's anticipative FX renders some tracks ahead of others ([vendor note][reaper]) | "Latest value" is wrong; signals need song positions |
| CLAP `steady_time` "may be specific to this plugin instance" ([process.h][clap-process]) | It cannot be the shared clock |
| CLAP has non-destructive modulation: heard value is `param_value + param_mod` ([events.h][clap-events]) | Same semantics here, so host and SDK modulation add up |
| Max for Live does not support `send~`/`receive~` between devices ([docs][m4l]) | Nobody offers this reliably for free; the delay has to be explicit |
| iceoryx2 is a mature Rust shared-memory pub/sub ([repo][iox]) | Considered, not chosen: section 6 |

I found no VST3 equivalent of CLAP modulation in the titles of the VST3 change history; the individual
pages were not read. The synths all ship as VST3, so host modulation is not a base to build on.

What the synths' code adds:

- **Five of the eight public synths render on a worker thread ahead of the output**: Bluebox, Heliosyn,
  K5000RS, Gizmo and VXT. Their latency is 512 to about 1600 frames. Modulation belongs on the
  worker's timeline, not in `process()`.
- **Host parameters are mostly the wrong entry point.** They become MIDI CC or SysEx for emulated
  firmware: 7-bit, and as slow as about 3 ms (Bluebox) to 10 ms (K5000RS) per change.
- **The synths use different vendored copies of nih-plug.** The SDK therefore must not depend on `nih_plug`.

## 4. The trait

A sketch of this compiled (edition 2024, on Rust 1.100) and ran against a toy synth.

```rust
pub trait Modulate {
    const SOURCES: &'static [Source];
    const DESTS: &'static [Dest];

    /// Render `block.frames()` engine frames: read offsets from `block`, write taps to it.
    fn render(&mut self, block: &mut ModBlock<'_>, out: [&mut [f32]; 2]);
}

pub struct Source { pub id: PortId, pub name: &'static str, pub rate: Rate, pub scope: Scope, pub bipolar: bool }
pub struct Dest   { pub id: PortId, pub name: &'static str, pub rate: Rate, pub scope: Scope,
                    pub unit: Unit, pub max_depth: f32 }

pub enum Rate  { Control, Audio }
pub enum Scope { Global, Voice }
pub enum Unit  { Normalized, Semitones, Octaves, Cycles, LinearFm, Gain, Sample }

impl ModBlock<'_> {
    pub fn audio(&self, id: PortId) -> Option<&[f32]>;       // None: nothing routed, keep the fast path
    pub fn control(&self, id: PortId, frame: usize) -> f32;  // for engines that poll once per tick
    pub fn wanted(&self, id: PortId) -> bool;                // is anyone listening to this source?
    pub fn tap(&mut self, id: PortId, offset: usize, samples: &[f32]);
}

/// How samples get between instances. Synths never see this.
pub trait Link: Send {
    fn publish(&mut self, lane: LaneKey, at: FrameTime, samples: &[f32]);
    fn fetch(&mut self, lane: LaneKey, at: FrameTime, out: &mut [f32]) -> Fetch; // Ready | Late | Gone
}
```

Why this shape:

- **The synth receives one summed signal per destination**, already scaled to `unit`. Depth, curves,
  mixing and resampling to the engine's rate happen in the SDK, once.
- **`None` when unrouted** lets each engine keep its current optimised path.
- **`wanted`** means publishing costs nothing until somebody listens.
- **Port ids are permanent**, like parameter ids. Projects store them.
- **`Link` is separate**, so shared memory, a host bus and a test loopback are interchangeable.

### Values

`heard = clamp(base + host_mod + Σ depth × curve(source))`

Destinations use musical units: octaves for cutoff, semitones for pitch, a ratio for thru-zero FM. A
route then means the same thing on every synth. Switches and lists are not destinations in v1. Non-finite
samples read from another plugin become 0.

### Which kinds of destination

| Tier | Path | Typical rate | Use |
|---|---|---|---|
| 0 | Through the firmware (CC, SysEx) | 7-bit, one change per 3–10 ms | Fallback only; the SDK limits its rate |
| 1 | Offset at a chip register or voice field | 1–3 kHz | LFO, envelope and global routes |
| 2 | Offset inside the sample loop | Every sample | FM, filter FM, AM |

## 5. Time

This is the hard part, and it decides whether audio-rate routes sound right.

**Stamping.** Each sample carries the song position of the input that caused it, not when it is heard. A
worker synth stamps from its worker, so its 33 ms of look-ahead does not become 33 ms of modulation
delay.

**Fixed delay.** The host may run A before B in one cycle and B before A in the next. The receiver
therefore always reads at `position − D`, with

`D ≥ longest host buffer + how far the source's published data trails its input`

I simulated 20,000 cycles with random order, buffer sizes up to 512 and uneven splits:

| Delay | Source trails by | Missed reads |
|---|---|---|
| 0 | 0 | 59,320 |
| 511 | 0 | 3,280 |
| **512** | 0 | **0** |
| 512 | 100 | 10,806 |
| **612** | 100 | **0** |

This assumes both plugins run in the same host cycle. REAPER's anticipative FX breaks that assumption.

**What it means musically.** At 48 kHz, 512 frames is 10.7 ms and 128 is 2.7 ms. A steady FM modulator
is only phase-shifted. Attacks and one-shot envelopes are audibly late, so there are two modes:

| Mode | Behaviour | For |
|---|---|---|
| **Live** (default) | Source is D late; no added latency | Playing, LFOs, drones |
| **Aligned** | Receiver delays its own notes and audio by D, reads the source exactly, and reports D as extra latency for the host to compensate | Mixing, tight envelopes |

Worker synths could reach alignment without extra latency: their look-ahead leaves time to wait briefly
for the source. That needs a spike, and must never happen inside a feedback loop.

**Feedback** (A modulates B modulates A) is allowed. Every route has a delay, so it is always computable.

**Transport stopped.** There is no shared song position, so the receiver locks to the source's stream and
holds that offset. The delay is constant but may change after a relock.

**Data not there.** Control routes hold the last value. Audio routes fade to zero in 5 ms, and the UI
shows LATE. The audio thread never waits.

**Offline render.** Repeatable only if the host still runs tracks in step. If a source is itself not
repeatable, neither is the result (VXT documents that its output varies from run to run).

## 6. Shared memory

```
registry (one per user)              instance segment (one per plugin instance)
  magic, layout version                magic, layout version, instance id
  128 slots: id, group, name,          port table (names, units, rates)
    process, heartbeat, wanted         clock: song position, rate, playing
  32 global parameters                 lane pool: ring buffers of f32
```

- **One writer per segment.** Only the owner writes its lanes. The exceptions are in the registry: claiming
  a slot, `wanted` flags and global values, all single atomics.
- **Rings hold history**, 32,768 frames per lane (0.68 s at 48 kHz, 128 KiB), read by absolute position.
  The reader checks after copying that the writer did not lap it.
- **Lanes run at the host's sample rate.** Control lanes store one value per 32 frames. The publisher
  band-limits; the receiver converts to its engine's rate. If two rates differ (two DAWs), audio routes
  are refused and control routes still work.
- **A background thread per instance** maps memory, sends the heartbeat and finds sources. The audio and
  worker threads only touch memory that is already mapped and faulted in.
- **Crashes:** a slot whose heartbeat stops for 5 s is free. Its routes go to "source missing" and come
  back when the source does.
- **Data from other processes is untrusted:** indices are masked, lengths are checked, access is limited to
  the same user.

**Where the memory lives**, first that works: `shm_open` or a named Windows mapping; then a mapped file in
the process's temp directory. The second reaches only plugins in the same sandbox. The UI says which one is
active.

**Measured** (x86-64 Linux cloud VM, 4 cores, scratch prototype): writing or reading a block takes 36 ns
for 64 frames and about 140 ns for 512 (median). Two processes racing at full speed gave 29 million good
reads, 12 million correctly detected laps and **no torn blocks**. ARM has weaker memory ordering and has
not been tested.

**Why not iceoryx2:** it delivers messages, and we need random access to history by song position. We would
still write the ring, clock and discovery, and take on a larger dependency in every plugin. Its README also
lists macOS and Windows as tier 2.

## 7. Global parameters

32 named values shared by every instance in a group, for example `Brightness` or `Macro 1`.

- Any instance can **follow** a global: it becomes an ordinary control-rate source with a depth.
- Any instance's panel can **set** one; the last write wins.
- One instance can **drive** a global from a source, such as an LFO. The panel shows who drives it.
- Each instance saves the name and value of the globals it uses. On load, a value already live wins;
  otherwise the first instance restores it.

"System-wide" needs one limit: two open projects would otherwise fight over the same values. So each
instance belongs to a **group**, `Default` unless changed, and sees only that group.

Setting another plugin's real host parameter is left out. nih-plug sets parameters through the editor's
context, so it would not work with the target's window closed.

## 8. Identity and saved state

- Each instance has a random 128-bit id, saved in its state. Routes refer to `(instance id, port id)`.
- **Duplicated tracks** produce two instances with one id. The second to register takes a new id and
  remembers its origin. Routes to the old id keep pointing at the first.
- Routes are one versioned JSON string in one persisted field. Older plugin versions ignore it.
- Routes belong to the project, not to the patch, so changing presets keeps them. (Open question 2.)

## 9. Voices (later)

Most of these synths let firmware allocate voices, so "voice 3" means nothing outside one instance. Voice
lanes are therefore tagged with the MIDI key and channel. A per-voice route matches the same key on the
receiver; if there is none, it uses the source's newest voice. Up to 8 voice lanes are published per source.

## 10. Crates

| Crate | Contents | Depends on |
|---|---|---|
| `zerosize-mod` | Trait, ports, units, route maths, resampling, test loopback | std |
| `zerosize-mod-link` | Shared memory, registry, clock, globals | `libc`, `windows-sys` |
| `zerosize-mod-ui` | Routing popover, source list, knob ring | `zerosize-ui` |

- Minimum Rust 1.88, the lowest of the synths that state one.
- MIT OR Apache-2.0, so it can go into the GPL synths (eight-rs, digicore, ZS-16) and the permissive ones.
- Each plugin passes in plain numbers (position, playing, rate, maximum buffer) instead of nih-plug types.
- A C interface to the same layout can come later for other languages. The layout is versioned from day one.

UI: `zerosize-ui` has popovers, lists, sliders and LEDs for a routing editor. Its knob has no modulation
ring yet, though the public `paint_ring` can draw one.

## 11. Rules for every synth

1. **No routes, no change.** Output is bit-identical to the version without the SDK, checked in CI.
2. **Offsets are added after the register or field, never written into it.** Firmware rewrites registers, and
   saved patches must not pick up modulation.
3. **Only `ModBlock` in the render path:** no allocation, locks or system calls.
4. **Emulation stays pure.** Gizmo's AGENTS.md forbids bypassing the firmware. Modulation there is an extra
   input to the chip, like a wire soldered to a pin. That exception needs your approval in its AGENTS.md.

## 12. Build order

| Step | Work | Done when |
|---|---|---|
| **0. Spikes** | Shared memory inside Logic, Live, Bitwig (each hosting mode) and REAPER; ring on Apple silicon; song position under latency compensation | Table of host × transport filled in |
| **1. Core** | `zerosize-mod`, loopback, `zerosize-mod-link`, globals | Two test plugins exchange control signals across processes |
| **2. Pilots** | K5000RS and Heliosyn, control rate, minimal UI | An LFO in one moves the cutoff of the other; bit-identical without routes |
| **3. Audio rate** | Audio lanes and resampling in both pilots | Measured delay is constant in every supported host |
| **4. Roll-out** | Gizmo, Bluebox, digicore, then ZS-16, VXT and eight-rs | Each passes the shared conformance tests |
| **5. Depth** | Voices, Aligned mode, host-bus link | |

**Why those pilots:** both are permissively licensed, both have per-voice hooks after the firmware, and K5000RS
exposes real LFOs. Heliosyn already sums audio-rate modulation into eight destinations per voice, so the SDK
adds to an existing sum.

## 13. Risks

| Risk | Plan |
|---|---|
| Sandboxed macOS hosts block shared memory | Step 0; temp-file fallback; host bus as a last resort |
| Hosts that render tracks ahead (REAPER, possibly others) | Show LATE; document the setting; host-bus link |
| CPU: Bluebox runs at only about 1.7× real time, per its README | Offsets only where routed; no extra oversampling |
| Mapped files on macOS may stall on disk writes | Measure in step 0; prefer `shm_open` |
| Upstream nih-plug is unmaintained | No dependency on it |

## 14. Open questions

1. **Groups:** is one `Default` group right, or should each project get its own? Hosts give plugins no reliable
   project id, so automatic separation would be a guess.
2. **Routes and presets:** should routes stay with the project, as proposed, or be saved in patches?
3. **Gizmo's rule:** do you accept chip-level modulation as an exception?

[bitwig]: https://bitwig.com/userguide/latest/vst_plug-in_handling_and_options
[juce]: https://forum.juce.com/t/singleton-instance-shared-between-plugin-instances/39867
[apple]: https://developer.apple.com/forums/thread/719897
[logic]: https://github.com/orizonaudio/Sineless/issues/172
[reaper]: https://synchroarts.zendesk.com/hc/en-us/articles/37327215247255-Reaper-s-playhead-and-my-plugin-s-playhead-are-offset
[clap-process]: https://github.com/free-audio/clap/blob/main/include/clap/process.h
[clap-events]: https://github.com/free-audio/clap/blob/main/include/clap/events.h
[m4l]: https://docs.cycling74.com/userguide/m4l/live_audiodevices/
[iox]: https://github.com/eclipse-iceoryx/iceoryx2
