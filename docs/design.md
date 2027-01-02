# zerosize-xmod: overall design

Status: design complete, 2026-12-29. Per-synth detail is in
[synths.md](synths.md), the work in [plan.md](plan.md).

## 1. Summary

The goal: every running synth behaves like part of one studio. Any source of any synth can move any destination of any other,
and the synths can influence each other in loops.

- **Every synth gets the same new page, XMOD.** It shows the sources and destinations of every active synth and
  edits any connection, including one between two other synths (section 3).
- **A route goes from one source to one destination.** To move several synths with one source, make a route to each.
- **A synth implements one trait, `Modulate`.** It lists its ports and renders a block with offsets supplied. It
  knows nothing about other plugins.
- **Every synth shares everything,** from oscillators to envelopes, and every parameter can be a destination. The trait
  requires each one to be declared, so a new one cannot be forgotten (section 5).
- **Shared memory carries the signals**, through the iceoryx2 crate, in one versioned layout. Statics cannot do it: each synth is its own
  library with its own copy of every static, and some hosts isolate plugins in processes.
- **Every sample is stamped with its song position**, and receivers read at a fixed delay. That makes the result
  independent of the order in which the host runs the plugins.
- **Modulation is an offset added after the firmware**, at the emulated chip or analog stage. The patch never
  changes, and with no routes the output must be bit-identical to today's.

The one cost you will notice: a synth that is modulated answers **about one host buffer later** when it is played live. It
reports that as latency, so a song that plays is on time (section 6).

## 2. Scope

| Stage | What works |
|---|---|
| Start | XMOD page; routes between any two synths at control rate; macros that other synths can follow |
| Next | Audio-rate routes between any two synths that have an audio-rate destination |
| Later | Per-voice routes, scenes, host-bus transport, third-party plugins |

Synths: VXT, Heliosyn, Gizmo, Bluebox, digicore, eight-rs and K5000RS.

Not in scope: SpaceLab (not Rust), ZS-16, changing another plugin's patch or its host parameters, and modulation
between computers.

## 3. The XMOD page

![XMOD page of VXT 1, drawn by the SDK](xmod.png)

*Drawn by `zerosize-xmod-ui` with six invented synths; the frame around it and its tabs are part of the test.* All seven synths already use that kit, and its canvas is
1280 × 960 by default, so the page is written once and each synth adds a tab. (Gizmo
already has 13 pages, so its tab bar needs a second look.)

**The grid** has a row for each synth as a source and a column for each as a destination. A cell shows the routes
between that pair, with a live level. The diagonal is a synth modulating itself. More than six synths scroll.

**Below the grid** are the routes in the selected cell: source, destination, depth, curve, invert, state, mute. **+ ROUTE**
connects the first slow source to the first destination, so a synth lists first what people should get first. A double click
on a name in the grid renames that synth.

**It wears the synth's own theme.** The page takes every colour from the skin the synth installed
(`zerosize_ui::Skin::current`) and defines none of its own, so it follows a skin change too. Other synths are told apart
by name, never by colour. Here is the same page in the Blueprint skin:

![The same XMOD page in the Blueprint skin](xmod-blueprint.png)

**It is the same page everywhere.** An edit made in VXT appears in Heliosyn's page, and works for a route between
Gizmo and Bluebox.

### Sources every synth has

The SDK makes these from the output and MIDI, so no engine work is needed: **AUDIO, LEVEL** (envelope follower),
**GATE, VELOCITY, NOTE**, and **MACRO 1–4**.

These are the minimum, not the goal. **Every oscillator, envelope and LFO of every synth must be a source too**, and
those come from the engine. Where original firmware computes them, they have to be found in its memory first.
[synths.md](synths.md#sources-still-to-find) lists what is missing.

### Who stores what

There is one matrix on screen, but no central file, because a plugin has no project to write to. Each part is saved
by a synth that must exist for it to work:

| Item | Saved in | If that synth is deleted |
|---|---|---|
| Route | The destination | The route goes with it |
| Name and macros | That synth | They go with it |

**Editing another synth.** The page never writes into another plugin. It posts a request in its own shared segment;
the synth that stores the route applies it on its background thread and publishes its new table. If two pages edit
the same route, the last request wins. UNDO sends the reverse request.

**Safety.** Loops are allowed (section 6). Each destination clamps the sum of everything it receives, audio sums pass
a soft limiter, and MUTE ALL ROUTES silences the whole matrix from any synth.

**To check:** a synth edited from another synth's page has changed state its host was not told about. Hosts normally
collect state from every plugin on save, but one might not offer to save on close.

## 4. What the research says

| Finding | Consequence |
|---|---|
| Bitwig can host plugins in one process, by manufacturer, by plugin, or each on its own ([manual][bitwig]) | Must work across processes |
| Different plugin binaries do not share statics even in one process ([JUCE forum][juce]) | One mechanism, shared memory, for both cases |
| Apple: sandboxed processes can share `shm_open` memory through an App Group ([DTS][apple]). A plugin cannot add an entitlement to its host | Use mapped files in the host's own folder instead: section 7 |
| One developer observed Logic and GarageBand running all AUs of a project in one process ([issue][logic]). Not confirmed by Apple | A file in that process's own folder is then enough |
| REAPER's anticipative FX renders some tracks ahead of others ([vendor note][reaper]) | "Latest value" is wrong; signals need song positions |
| CLAP `steady_time` "may be specific to this plugin instance" ([process.h][clap-process]) | It cannot be the shared clock |
| CLAP has non-destructive modulation: heard value is `param_value + param_mod` ([events.h][clap-events]) | Same semantics here, so host and SDK modulation add up |
| Max for Live does not support `send~`/`receive~` between devices ([docs][m4l]) | Nobody offers this reliably for free; the delay has to be explicit |
| iceoryx2 is a maintained Rust shared-memory library ([repo][iox]) | Chosen as the link: section 7 |

I found no VST3 equivalent of CLAP modulation in the titles of the VST3 change history; the individual
pages were not read. The synths all ship as VST3, so host modulation is not a base to build on.

What the synths' code adds:

- **Five of the seven synths render on a worker thread ahead of the output**: Bluebox, Heliosyn,
  K5000RS, Gizmo and VXT. Their latency is 512 to about 1600 frames. Modulation belongs on the
  worker's timeline, not in `process()`.
- **Host parameters are mostly the wrong entry point.** They become MIDI CC or SysEx for emulated
  firmware: 7-bit, and as slow as about 3 ms (Bluebox) to 10 ms (K5000RS) per change.
- **The synths use different vendored copies of nih-plug.** The SDK therefore must not depend on `nih_plug`.

## 5. The trait

This is the API as built in [crates/xmod](../crates/xmod), shortened. Two example synths use it:
[a native one](../examples/native) and [one that runs firmware](../examples/firmware).

```rust
pub trait Modulate: Sized + 'static {
    type Source: Ports;                                      // an enum: every oscillator, envelope, LFO…
    type Dest: Ports;                                        // an enum: every parameter

    fn source(s: Self::Source) -> Share<SourceInfo>;         // a `match` with no `_` arm
    fn dest(d: Self::Dest) -> Share<DestInfo>;
    fn inventory(&self) -> Vec<String>;                      // ids of all parameters that exist at run time

    /// Render `block.frames()` engine frames: read offsets from `block`, write taps to it.
    fn render(&mut self, block: &mut ModBlock<'_, Self>, out: [&mut [f32]; 2]);
}

/// Implemented only by the `ports!` macro, which writes the enum and `ALL` from one list.
pub trait Ports: Copy + Eq + 'static { const ALL: &'static [Self]; fn index(self) -> usize; }

pub enum Share<T> { Shared(T), NotShared { id: PortId, why: &'static str } }

pub struct SourceInfo { pub id: PortId, pub group: &'static str, pub name: &'static str, pub rate: Rate, pub scope: Scope,
                        pub fold: Fold, pub glide_ms: f32, pub bipolar: bool }
pub struct DestInfo   { pub id: PortId, pub group: &'static str, pub name: &'static str, pub rate: Rate, pub scope: Scope,
                        pub unit: Unit, pub max_depth: f32 }

pub enum Rate  { Control, Audio, Notes }
pub enum Scope { Global, Voice }
pub enum Fold  { Newest, Sum }                               // how voices become one signal
pub enum Unit  { Normalized, Semitones, Octaves, Cycles, LinearFm, Gain, Sample }
pub struct Voice { pub slot: u8, pub key: u8, pub channel: u8 }

impl<M: Modulate> ModBlock<'_, M> {
    pub fn frames(&self) -> usize;
    pub fn audio(&self, d: M::Dest, v: Option<Voice>) -> Option<&[f32]>;       // None: not routed, keep the fast path
    pub fn control(&self, d: M::Dest, v: Option<Voice>, frame: usize) -> f32;  // for engines that poll once per tick
    pub fn wanted(&self, s: M::Source) -> bool;                                // is anyone listening to this source?
    pub fn tap(&mut self, s: M::Source, v: Option<Voice>, offset: usize, samples: &[f32]);
    pub fn hold(&mut self, s: M::Source, v: Option<Voice>, value: f32);        // one control value for this block
    pub fn note(&mut self, s: M::Source, note: Note);                          // for a source of `Rate::Notes`
}
```

### Using it in a plugin

An instance has two halves, so the audio path never touches the page or saved state:

```rust
let (mut engine, panel) = studio.join::<MySynth>(&info, saved_state);

// Engine: moves to whichever thread renders, audio or worker. Never waits, never allocates after `prepare`.
engine.prepare(Format { host_rate, engine_rate, host_buffer, engine_buffer });
engine.render(&mut synth, Clock { song, playing, tempo }, &notes, macros, [left, right]);

// Panel: stays with the plugin and its editor. Edits routes, draws the page, saves.
panel.connect(Address { instance: vxt, port: "lfo1".into() }, Address { instance: gizmo, port: "cutoff".into() }, 1.5)?;
let state = panel.save();
```

`song` is the song position of the block's **input**, in host frames. A plugin that renders on a worker sends that position
along with the block. `notes` are plain MIDI key, channel, velocity and frame. Edits work the same wherever a route is
stored: the panel passes them on to the synth that keeps it.

**Several voices, one signal.** Firmware picks the voices, so a synth passes the slot and key with each tap. The SDK folds
them: **Newest** follows the last note played (LFOs, envelopes); **Sum** adds all voices (oscillators). If one key sounds
several voices, Newest takes the first one tapped. Until the voice of a new note starts,
the one before it goes on. In v1 every voice of a receiver gets the same offset. Section 10 adds
voice-to-voice routes, and the `Voice` argument is already in the trait so that synths will not change for it.

**Stepped values.** Some firmware updates slowly; VXT's envelopes step every 11 ms. The source states that as `glide_ms`
and the SDK ramps between steps, which delays that source by the same time.

**Notes.** A source of `Rate::Notes` sends notes instead of a signal. A plugin that wants to be played by others calls
`panel.accept_notes()` once, which adds the input `xmod.notes` to its card, and asks for the notes before it renders:

```rust
engine.notes(clock, frames, |note| synth.play(note));    // like notes of the host, but never delayed by the wait
```

- They arrive at the exact frame, and wait like modulation does. Where rates differ, they are at most two frames off.
- Events travel in the lanes that exist. A chunk stands for 128 host frames and holds up to 32 events of four numbers: frame within the chunk, kind
  (0 off, 1 on, 2 all off), channel × 128 + key, velocity. More events come a chunk later. Unknown kinds are skipped.
- The receiver remembers what each route holds, and releases it when the route is muted, changed or removed, and when the source closes or
  stops for 0.1 s.
- `Route::notes()` holds a route's channel and transposition, in a field that older builds keep. The depth is the velocity.
- Notes go only to `xmod.notes`, and signals never do. A plugin that does not call `accept_notes` has the same card as before, and
  builds from before notes do not see these ports.

**Names that change.** `panel.describe(port, group, name, bipolar)` says what a port is at the moment, and `panel.hide(port)` takes it
off everybody's lists until it is described again. Ids never change, and routes to a hidden port stay.

**Under the trait** is `Link`: publish a lane at a position, fetch one at a position, and get ready, late or gone. Shared
memory, the test loopback and a later host bus are three versions of it. Synths never see it.

### Nothing can be left out

A synth must account for every parameter going in and every signal going out. Forgetting one fails the build where the
compiler can see it, and a shared test where it cannot:

| What someone adds | What stops them | Tried |
|---|---|---|
| A port, but no description of it | Compile error: `match` is not exhaustive | Yes |
| An oscillator, envelope or LFO to the voice struct | Compile error: `render` takes the struct apart field by field, with no `..` | Yes |
| A host parameter | Test: `inventory()` returns it and no port has its id | Yes |
| A value inside original firmware | Test: `inventory()` includes the firmware's own table, such as VXT's 78 matrix destinations and 20 sources per voice | Yes, on fake firmware |
| A source that is declared but never published | Test: listens to every source and expects a signal | Yes |
| A destination that is declared but does nothing | Test: moves every destination and expects the output to change | Yes |
| A renamed or deleted port id | Test: compares with a list of ids kept in the repo | Yes |

- **Leaving something out is allowed, but only in writing:** `NotShared { why }`. XMOD can show the reason.
- **The limits.** The compiler cannot stop someone writing `_ =>` or `..`. Clippy's `wildcard_enum_match_arm` denies the
  first; the second needs review. A firmware value that nobody has found is invisible to all of this.
- The tests ship with the SDK as one function, and every synth calls it in CI.

Why this shape:

- **The synth receives one summed signal per destination**, already scaled to `unit`. Depth, curves,
  mixing and resampling to the engine's rate happen in the SDK, once.
- **`None` when unrouted** lets each engine keep its current optimised path.
- **`wanted`** means publishing costs nothing until somebody listens.
- **Port ids are permanent**, like parameter ids. Projects store them.

### Values

`heard = clamp(base + host_mod + Σ depth × curve(source))`. Curves in v1: linear, squared, S, and each one inverted. Depth changes glide over 10 ms; a new or removed route fades over 5 ms.

Destinations use musical units: octaves for cutoff, semitones for pitch, a ratio for thru-zero FM. A
route then means the same thing on every synth. Switches and lists are not destinations in v1. Non-finite
samples read from another plugin become 0.

### Which kinds of destination

| Tier | Path | Typical rate | Use |
|---|---|---|---|
| 0 | Through the firmware (CC, SysEx) | 7-bit, one change per 3–10 ms | Fallback only; the SDK limits its rate |
| 1 | Offset at a chip register or voice field | 1–3 kHz | LFO, envelope and global routes |
| 2 | Offset inside the sample loop | Every sample | FM, filter FM, AM |

## 6. Time

This is the hard part, and it decides whether audio-rate routes sound right.

**Stamping.** Every source counts the host frames it has rendered. That count, its **stream**, never jumps, so lanes are
addressed by it. With each block the source also publishes the song position of the input it rendered, not of the moment it
is heard. A worker synth stamps from its worker, so its 33 ms of look-ahead does not become 33 ms of modulation delay.

**Lining up.** Two synths of one song differ by a constant number of frames. The receiver works out that constant from the
song positions, and keeps it when the song loops or jumps. It looks for a new one only if the song has disagreed for 0.1 s.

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

This assumes both plugins run in the same host cycle. REAPER's anticipative FX breaks that assumption, and other hosts may
too. **So the delay is measured, not assumed:** a route starts at this D. If its data arrives late, it raises D to cover
what it saw, rounded up to 64 frames, and the page shows the new delay. It never changes D back while playing.

**On time.** At 48 kHz, 512 frames is 10.7 ms and 128 is 2.7 ms. LFOs and drones do not care, but gates and sharp
envelopes are audibly late. The host cannot make up for that by itself: the delay is between two plugins, and it only
knows what each one reports. So a synth that is modulated **waits**: it delays its own input by one host buffer and a
reserve of 192 frames, reports that as extra latency, and reads its sources at the exact moment. The host starts the
track that much earlier, and notes and modulation are both on time.

- **Only who receives waits.** Without incoming routes, or with all of them muted, a synth behaves and reports as it
  would without XMOD.
- **A route counts as soon as it exists,** also while its source is not open. A project that loads its synths one by one has
  the right latency from the start.
- **Chains add up.** In A to B to C, B waits once and C twice. The longest way to a synth counts.
- **Loops stay late.** Nobody in a loop can be last, so its routes keep their delay, and the page shows it. All synths of
  a loop wait equally long for what comes from outside it.
- **Nothing changes while the song plays**, except when somebody changes the routes. Then a wait may get longer at once,
  but shorter only when the song stands.
- **A source that is still late** whenever the song plays, because of a host that renders ahead or a slow computer, is
  waited for from the next stop on, up to 2048 frames more. It counts if it is late in the first second and stays so for 3.
  A synth that is late while it boots, or stumbles once, changes nothing: each start of the song measures anew.
- **The limit** is 12,288 frames, about 17 synths in a row at 512 frames.

The price is that a synth with incoming routes answers later when it is played live.

Every card shows how long its synth waits and what its own routes ask for. Each synth finds its own wait from the cards of
all: nobody is in charge, and a synth that is built without this simply does not wait.

**Feedback** is allowed: a synth to itself, A to B to A, and rings of any size. Inside a loop every route has a delay, so a
loop is an echo whose period is the sum of its delays, at least one host buffer for each route. Tested:

- A click in rings of 1 to 4 synths comes back at the exact frame, for random orders and block sizes. Three synths in nine
  loops at once, with a gain that reaches the limit, give the same output to the last bit in 10 random orders.
- If one synth renders ahead on a worker, its delay rises once and then stays: lateness does not travel around the loop.
- A loop with too much gain stays within the destination's `max_depth`. It ends when one of its routes is muted or removed,
  or with MUTE ALL ROUTES.
- Conformance puts **every synth** into loops from every source to every destination at full depth. Its output has to stay
  finite and limited, and it has to play normally afterwards.

**Transport stopped.** There is no shared song position, so the receiver locks to the source's stream as it finds it and
holds that offset. When the song starts, it lines up by the song.

**Data not there.** Control routes hold the last value. Audio routes fade to zero in 5 ms, and the UI
shows LATE. After 0.1 s it shows STOPPED, and the receiver lines up again when the source returns. The audio thread never waits.

**Tested** with the loopback link in one process: three synths that modulate each other gave the same output to the last bit
for 20 random orders and block sizes, and for 10 more with a looping song. Engines at 44.1, 48 and 121.2 kHz were connected in
all nine combinations; a sine arrived at the expected moment. Separate processes are tested with the real link, for routing
and for exact audio between two links. Real hosts are not part of this yet.

**Offline render.** Repeatable only if the host still runs tracks in step. If a source is itself not
repeatable, neither is the result (VXT documents that its output varies from run to run).

## 7. Shared memory

**The link is [iceoryx2](https://crates.io/crates/iceoryx2), a maintained Rust shared-memory library.** It supplies the
mapping, discovery, exclusive ownership, crash detection and cleanup. We changed one part: it closes each file once it is mapped.

### Why this crate

I searched crates.io with 13 queries (170 related crates) and looked closer at the ones that could fit:

| Crate | Version | Verdict |
|---|---|---|
| **iceoryx2** | 0.11.0, Dec 2026 | **Chosen.** macOS, Windows, Linux; one writer with many readers; cleans up after crashes; its back ends can be swapped |
| `shared_memory`, `raw_sync` | 2022, 2020 | Unmaintained; mapping and locks only, so we would still write everything else |
| `memmap2` | Oct 2026 | Healthy, but only maps files. Ring, discovery and crash handling would be ours |
| `shmem-ipc` | 2022 | Linux only |
| `ipc-channel`, `interprocess` | Current | Message channels: no access to history by song position |

### How it is used

- **A lane is an iceoryx2 "blackboard":** one writer, many readers, and slots that can be read in any order. 256 slots of
  128 frames make a ring of 32,768 frames (0.68 s at 48 kHz). Slot number = position / 128 mod 256, and each slot states its
  position, so a reader knows whether it has the right one. A listener that joins late gets the whole history at once.
- **Control lanes** store one value per 32 frames, so theirs reach back 21 s.
- **Ports, routes, clock, name and edit requests** are further entries on a blackboard per instance.
- **More receivers cost the source nothing extra.** It writes one lane, and all of them read it.
- **Lanes run at the host's sample rate.** The publisher band-limits; the receiver converts to its engine's rate. If two
  rates differ (two DAWs), audio routes are refused and control routes still work.
- **Fixed limits per instance:** 64 lanes and 256 routes. Lanes are created when somebody listens, so an unused synth uses
  none; at 64 the page shows NO LANE on the new route. A lane takes about 0.4 MB.
- **Few open files.** iceoryx2 keeps three files open for every board and lane, in every plugin library that reads it: 50 synths from
  five libraries had 820, and some systems allow a program only 256. Ours are closed once they are mapped, so what stays open is
  one lock per synth and four files per library: 65 for the same 50 synths.
- **On Windows, iceoryx2 maps at most 1,024 files for each plugin library.** A board or lane takes up to four, so all
  instances of one plugin in a host can use about 250 of them together, for example 40 synths and 200 routes. Beyond that, a
  route waits.
- **Many edits at once arrive.** A synth sends at most 32 at a time, and a board keeps the last 128. Only a receiver whose host
  hangs meanwhile can miss some, and then the page shows that nothing has changed.
- **A background thread per instance** creates, finds and opens lanes. The audio and worker threads only read and write
  slots of lanes that are already open.
- **Data from other processes is untrusted:** indices are masked, lengths checked, non-finite samples become 0.

### No dependence on the host

iceoryx2's standard setup needs `/tmp`, which a macOS sandbox denies. Its parts can be exchanged, so XMOD
uses its **file-backed** ones: every lane is an ordinary memory-mapped file in one folder that we choose. A plugin that
cannot write files there could not save presets either.

**The folder** is the per-user data folder, as the process sees it. macOS gives a sandboxed host its own copy of that
folder without the plugin doing anything. iceoryx2 accepts only plain ASCII paths of limited length. If the user's
folder has another kind of name, a shared system folder is used, with a subfolder per user. So there are no cases to tell apart and no host list to maintain:

| Situation | Result |
|---|---|
| All synths in one host, in one process or in several that share the host's sandbox | Connected |
| Two hosts, neither sandboxed | Connected |
| A sandboxed host and any other host | Separate studios; macOS does not let them share |

If the folder cannot be used at all, XMOD turns itself off and the page says why. The synth plays as before.

### Tested

A spike ([spikes/link](../spikes/link)) runs writer and readers as separate processes in CI. Every sample carries its own
position, so a lost, late or torn read is detected.

| System | Racing reads, torn | Paced blocks lost or wrong | Read 512 frames, median / 99.9 % | Write, median / 99.9 % |
|---|---|---|---|---|
| macOS, Apple silicon | 45 million, 0 | 0 | 0.7 / 34–182 µs | 2.2 / 50 µs |
| **macOS, inside an App Sandbox** | 14.5 million, 0 | 0 | 0.8 / 43 µs | 1.8 / 30 µs |
| Windows, x86-64 | 73 million, 0 | 0 | 0.4 / 3–12 µs | 1.0 / 26 µs |
| Linux, ARM | 40 million, 0 | 0 | 0.6 / 1–8 µs | 1.3 / 9 µs |
| Linux, x86-64 | 106 million, 0 | 0 | 0.1 / 0.9 µs | 0.4 / 1.6 µs |

- **No memory was allocated** while reading or writing on any system.
- A killed writer was replaced by a new one with the same name, on every system outside the sandbox. A second writer with a name in use
  is refused, which is how duplicate ids are caught (tried on Linux).
- Inside the sandbox, `/tmp` and `/Users/Shared` were refused and the per-user folder worked. Two different sandboxed apps
  could not see each other, as expected.
- Stock iceoryx2 ran everywhere except in the sandbox, where it hung until CI stopped it.
- These are shared CI machines, so the slowest times say little about a real computer. 182 µs is 7 % of a 128-frame block.

**Not tested:** any real host. The sandbox test used our own small apps. One case could still differ: a host that puts
plugins into helper processes with a separate sandbox each. Those synths would not see each other.

### What it costs us

- **iceoryx2 only talks to its own exact version,** down to the patch number. The SDK pins it, and changing it counts as a
  new layout version (below).
- **The file-backed service uses a part of its interface that is hidden from the documentation.** It changed between 0.10 and
  0.11. With the version pinned this matters only when we upgrade.
- Rust 1.89 or later (the page needs 1.95), and about 50 crates in the build.
- Its publish/subscribe mode allocates memory in the writer whenever a reader connects, so it must not run on an audio
  thread. The blackboard does not.
- Its signal handling is switched off, and it is never given the global configuration: a plugin must not change its host.

**Different versions together.** Synths are released separately, so two of them will often carry different SDK versions:

- The folder name contains the layout version, so synths that cannot understand each other never open each other's lanes.
- Each instance also leaves a small file whose format never changes: name, synth, version, and in its file name the id and
  layout version. Its lock is held while the synth runs, so a crash frees the id. With it, the page lists such a
  synth as **NEEDS UPDATE** instead of hiding it.
- A synth with the same layout that still cannot be read for three seconds is listed there too. Nothing goes missing silently.
- Additions keep the layout version. Readers skip units, curves and fields they do not know, and hand on or save again what they
  did not understand of a route. New entries on a board or lane are additions too.
- Breaking changes wait for a major release. A synth may then serve the old and the new layout at once, so that synths can
  be updated one by one. Every version with XMOD is ready for that.
- What must stay is written down in tests ([develop.md](develop.md)), and CI runs older builds and other compilers' builds next
  to every change.

## 8. Global parameters

A global parameter is a **macro with a route to each synth that should follow it**. Each synth has four macros, and they are sources like any other:

- Route `MACRO 1` to several synths and turn it: each follows by the depth of its own route. A synth opened later needs a
  route of its own.
- Macros are host parameters of their synth, so one automation lane can move several synths. The synth shows them where it
  shows its other parameters; the XMOD page does not have knobs for them yet.
- Another source can drive a macro, so an LFO can play it.
- A macro lives in its synth's saved state and disappears with that synth.

By default there is **one studio for the whole system**, across tracks and hosts. A separately
named studio, for two open projects that should not touch each other, is not built yet.

Setting another plugin's own host parameters is left out. nih-plug sets parameters through the editor's context, so
it would not work with the target's window closed.

## 9. Identity and saved state

- **Every instance must have its own unique id, and it takes no part in XMOD without one.** The id is 128 random bits,
  made when the plugin is first added and saved in its state. Routes refer to `(instance id, port id)`.
- Names, track positions and process ids are never used as identity: they repeat or change.
- **Duplicated tracks** produce two instances with one id. Only one instance can hold the lock of an id, so the second
  takes a new id and a new name, and its own routes come with it. Routes at other synths keep pointing at the first.
- What an instance stores (section 3) is one JSON string in one persisted field. Plugin versions without XMOD
  ignore it. An older version with XMOD keeps whatever it does not know, and saves it again.
- Names default to `VXT 1`, `VXT 2` and can be edited on the page. If two synths start at the same moment and take the same
  number, one of them moves on to the next.
- Routes belong to the project, not to the patch, so changing presets keeps them. A patch cannot
  name another instance in someone else's project, so saving routes there would break them.

## 10. Voices (later)

Most of these synths let firmware allocate voices, so "voice 3" means nothing outside one instance. Voice
lanes are therefore tagged with the MIDI key and channel. A per-voice route matches the same key on the
receiver; if there is none, it uses the source's newest voice. Up to 8 voice lanes are published per source, out of the 64.

## 11. Crates

| Crate | Contents | Depends on |
|---|---|---|
| `zerosize-xmod` | Trait, ports, routes, engine, panel, resampling, test loopback, conformance tests | `serde`, `serde_json` (saved state), `getrandom` (ids) |
| `zerosize-xmod-link` | Lanes, discovery, clock, edit requests | `iceoryx2`, exact version |
| `zerosize-xmod-ui` | The XMOD page, drawn in the host synth's skin | `egui` 0.37, `zerosize-ui` branch `main` |

The fourth deliverable is the integration skill (section 13).

- Minimum Rust 1.95, set by egui 0.37 (iceoryx2 needs 1.89). Synths that state an older one must raise it.
- **A synth must name `zerosize-ui` by `branch = "main"`, as the page does.** VXT, Bluebox and digicore pin a `rev` today;
  cargo would then build the kit twice and the page could not see the synth's skin. Their lockfiles still pin the commit.
- Building `iceoryx2` needs libclang on the build machine.
- MIT OR Apache-2.0, so it can go into the GPL synths (VXT, eight-rs, digicore) and the permissive ones.
- Each plugin passes in plain numbers (position, playing, rate, maximum buffer) instead of nih-plug types.
- A C interface to the same layout can come later for other languages. The layout is versioned from day one.

UI: `zerosize-ui` has the lists, sliders, meters and small knobs that XMOD needs, but no grid of routes. Its knob has no modulation
ring yet, though the public `paint_ring` can draw one.

## 12. Rules for every synth

1. **No routes, no change.** Output is bit-identical to the version without the SDK, checked in CI.
2. **Offsets never stay in a register or field.** Add them after it is read, or put the old value back right after the
   firmware has looked. Firmware rewrites registers, and saved patches must not pick up modulation.
3. **Only `ModBlock` in the render path:** no allocation, locks or system calls.
4. **Emulation stays pure.** Gizmo's AGENTS.md forbids bypassing the firmware. Modulation there is an extra
   input to the chip, like a wire soldered to a pin. That exception stands in its AGENTS.md on the branch `xmod`.
5. **Everything is declared:** every source and every destination, or a written reason why not (section 5).
6. **One unique id per instance** (section 9).
7. **The XMOD page uses the synth's active skin.** No fixed colours; checked with a snapshot in each skin.

## 13. The integration skill

**The SDK ships with a skill that adds it to another plugin.** It is as much a product as the crates: most of the work in
each synth is finding hooks and proving that nothing changed, and that is knowledge, not code.

**Who it is for:** a coding agent, or a person, adding XMOD to any Rust instrument or effect: first the synths here, later
other people's. It must work for a plugin that does not use `zerosize-ui`, which then has no page of its own but is
fully usable from every other synth's page.

**What it does, in order.** Each step ends in a check that a script or test decides, not the agent's own opinion:

| Step | Work | Ends when |
|---|---|---|
| 1. Survey | Find render thread, engine rate, block size, latency, voices, theme, saved state | The survey form is filled in, with file and line for each answer |
| 2. Baseline | Record the plugin's output before any change | Reference renders exist and repeat exactly |
| 3. Inventory | List every parameter, oscillator, envelope and LFO | Every one is a port, or `NotShared` with a reason |
| 4. Hooks | Choose the point for each port, highest tier first (section 5) | Each port has a hook, a unit and a scale |
| 5. Wire | `ports!`, `Modulate`, `join`, clock, saved state, four macros | It builds, and output still equals the baseline |
| 6. Prove | Run the conformance tests | All pass |
| 7. Page | Add the XMOD tab | A snapshot in each of the plugin's skins |
| 8. Report | What is shared, what is not and why, cost, what was not checked | Written into the plugin's docs |

**What is in it**

```
.claude-plugin/marketplace.json         makes this repo installable as a plugin source
plugins/zerosize-xmod/
  .claude-plugin/plugin.json            same version number as the crates
  skills/xmod-integrate/
    SKILL.md                            the eight steps and the hard rules; short
    references/
      native.md                         engines written in Rust or C++
      firmware.md                       emulated synths: finding destinations and sources in original code
      timing.md                         workers, latency, resamplers, song position
      page.md                           the XMOD tab, themes, plugins without zerosize-ui
      troubleshooting.md                symptom, cause, fix
    templates/                          survey form, port enums, conformance test, CI job
    scripts/                            compare renders; list parameters that have no port
  evals/                                tasks that measure whether the skill works
```

`firmware.md` holds the method that found VXT's hooks: distinct rates and levels, memory comparison between copies of one
snapshot, then tracing the instruction that wrote the difference.

**How it stays true**

- Every Rust example in the skill is compiled as a doc test of the SDK, so an API change breaks CI.
- Skill and crates share a version, and the skill checks which version the plugin depends on.
- **It is tested by use.** An agent that has only the skill integrates plugins it has not seen; the conformance tests decide
  whether it worked. The same task without the skill is the comparison.
- Hard rules it must repeat: never write modulation into registers or patches, never commit firmware or ROMs, follow the
  target repo's own agent instructions, and stop and ask when those forbid a hook (as Gizmo's do).

It is written, except the CI template and the evals. Its examples and `seat.rs` are compiled and tested
with the SDK.

## 14. Risks

| Risk | Plan |
|---|---|
| Sandboxed macOS hosts block shared memory | File-backed iceoryx2 in the host's own folder; tested in a real sandbox in CI |
| iceoryx2 is still 0.x and changes between releases | Exact version pinned; everything behind `Link`, so it can be replaced |
| Hosts that render tracks ahead (REAPER, possibly others) | The route measures how late its data is and raises its own delay; the page shows it, and the synth waits longer from the next stop on (section 6) |
| VXT's hooks are addresses in Roland's OS 2.02 | Check the code there at start-up; if it differs, leave the voices alone; output and Ext In still work ([synths.md](synths.md#vxt-pilot-done)) |
| Envelopes and LFOs inside other original firmware are not located yet | Search for them as was done for VXT ([synths.md](synths.md#sources-still-to-find)) |
| Feedback between synths can get loud | Clamps, limiter, MUTE ALL ROUTES; a new route starts at a quarter of the range |
| CPU: Bluebox runs at only about 1.7× real time, per its README | Offsets only where routed; no extra oversampling |
| Mapped files on macOS may stall on disk writes | Watched in CI (section 7); the audio thread never waits for another process |
| Upstream nih-plug is unmaintained | No dependency on it |

## 15. Decisions

Settled here so that work can start. Say so if you want any of them otherwise.

| Question | Decision | Why |
|---|---|---|
| Do routes live in the project or in patches? | The project | A patch cannot name instances in another project |
| FSVR fork or upstream? | Neither for now: eight-rs carries a patch that its build applies | eight-rs does not have to wait for someone else, and the submodule stays as it is |
| How do voices become one signal? | Newest or Sum, chosen per source | Firmware voice numbers mean nothing to other synths |
| Which synths go first? | Heliosyn proves the SDK, then VXT. All synths are released together | Heliosyn needs the least work, VXT has the most users |
| Own shared-memory code or a crate? | iceoryx2, with file-backed parts | Maintained, tested, and works inside a sandbox |
| Is third-party use in scope? | The trait, link and skill allow it; support starts after the seven synths | The layout must be stable first |

**Yours to approve by merging: the exception to Gizmo's Iron Rule.** Its AGENTS.md forbids bypassing the firmware. The first
commit of its branch `xmod` allows modulation as an extra input of the emulated chip, while firmware and registers stay untouched.

**No host matrix.** We cannot test every host, so nothing may depend on knowing one. The link is tested per operating system
in CI, and each instance checks at run time what it can do and shows it on the page.

[bitwig]: https://bitwig.com/userguide/latest/vst_plug-in_handling_and_options
[juce]: https://forum.juce.com/t/singleton-instance-shared-between-plugin-instances/39867
[apple]: https://developer.apple.com/forums/thread/719897
[logic]: https://github.com/orizonaudio/Sineless/issues/172
[reaper]: https://synchroarts.zendesk.com/hc/en-us/articles/37327215247255-Reaper-s-playhead-and-my-plugin-s-playhead-are-offset
[clap-process]: https://github.com/free-audio/clap/blob/main/include/clap/process.h
[clap-events]: https://github.com/free-audio/clap/blob/main/include/clap/events.h
[m4l]: https://docs.cycling74.com/userguide/m4l/live_audiodevices/
[iox]: https://github.com/eclipse-iceoryx/iceoryx2
