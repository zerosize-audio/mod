# XMOD, the plugin: design

Status: agreed, 2027-01-02. Steps 1 to 3 of section 10 are built: the plugin has HOME, MODULE, MATRIX and XMOD, with the modules LFO, ENV, S+H and STEPS. The SDK that it stands on is in [design.md](design.md).

**Two things have this name.** *XMOD* here is the plugin. *The XMOD page* is the tab that every synth has; the plugin has it too.

## 1. Summary

XMOD is the modulation centre of the studio: a plugin that makes no sound of its own, but moves and plays all the others.

- **16 slots, all alike. Any module goes into any slot, as often as you like:** LFOs, envelopes, drawn curves, random sources, step and Euclidean sequencers,
  melody generators, chaos, chords, echoes, arpeggiator, MIDI, maths and formulas.
- **Everything inside can be modulated** by anything inside, in its own matrix, without the delay that routes between
  plugins have.
- **The XMOD page** connects all of it to every other Zerosize plugin, in both directions.
- **Notes go out** as MIDI to the host, and straight into other Zerosize synths without any MIDI routing. The second needs an addition
  to the SDK.
- **The same bar always plays the same,** also when it is random. Chance comes from a seed and the song position.

![HOME](plugin-home.png)

*The pictures show the plugin as it is, except the one of the XMOD page, which is the SDK's own page with an invented patch. RANDOM, PATCHES and SETUP are
not built yet (step 6).*

## 2. Pages

| Page | What is on it |
|---|---|
| **HOME** | All 16 slots, live. Macros, RANDOM, seed, key, scale, swing |
| **MODULE** | One slot: its display, 8 knobs, what goes in, what goes out |
| **MATRIX** | Routes inside the plugin |
| **MIDI** | MIDI in, where notes go, the scale |
| **XMOD** | Routes between plugins, from the SDK |
| **PATCHES** | Banks, as in the synths |
| **SETUP** | Window, skin, MIDI channels |

### MODULE

![MODULE with a step sequencer](plugin-editor-steps.png)

**Every module has the same shape,** so learning one is learning all:

| Part | What |
|---|---|
| Display | Steps, curve, rings or scope, edited by drawing |
| 8 knobs | Everything that is an amount. Never more than 8: a module that needs more is two modules |
| Choices | Type, step length, direction and the like, beside the name |
| 3 inputs | Clock or gate, reset, notes. Each takes the song, another slot or another plugin |
| 4 value outputs | A, B, C, D. What they are depends on the module |
| Notes output | For modules that make notes |

**To connect, drag the ring of an output onto any control.** The accent arc beside a knob is how far it is moved, and the text
under it says by what.

### MATRIX

![MATRIX](plugin-matrix.png)

It looks and works like the XMOD page, one level further in: slots instead of synths. **DEPTH BY** lets a second source set the
depth of a route, so a macro can fade in an LFO. The row FROM XMOD shows what other plugins move; it is edited on the XMOD page.

### MIDI

![MIDI](plugin-midi.png)

- **NOTES OUT:** each row sends the notes of one module to the host or to another Zerosize plugin. A click on its state mutes it. Rows to the host are saved
  in the patch, rows to other plugins in the project.
- **MIDI IN:** up to eight controllers can move things. Click a tile and move something on the keyboard; it is then a source in MATRIX, in the row MIDI.
- **SCALE:** fixed, or as the keys or the CHORDS module say.

### The XMOD page

![The XMOD page inside XMOD](plugin-xmod.png)

The page from `zerosize-xmod-ui`. Slots appear with the names that the user gave them, which needs
a small addition to the SDK (section 6).

## 3. Modules

**No slot is meant for a certain module.** All 16 start empty, and + MODULE offers every type in each of them: 16 LFOs are as
good as one of each. A module can be replaced, copied, moved to another slot or removed at any time. What the pictures show is
one patch.

These are the 19 types of the first version. Each row lists the eight knobs, then the outputs.

| Module | Knobs | Outputs |
|---|---|---|
| **LFO** | Rate, shape, skew, phase, spread, smooth, depth, offset | Four copies, `spread` apart in phase |
| **ENV** | Delay, attack, hold, decay, sustain, release, curve, velocity | Envelope, inverted, end of attack, end |
| **CURVE** | Rate, phase, warp, smooth, tension, steps, depth, offset | Drawn curve, mirrored, start, end |
| **FOLLOW** | Gain, attack, release, low cut, high cut, threshold, depth, offset | Level, gate, onset, brightness |
| **S+H** | Rate, chance, spread, bias, slew, steps, depth, offset | Four independent random values |
| **DRIFT** | Rate, roughness, pull, jumps, likeness, smooth, depth, offset | Four wandering values, more or less alike |
| **STEPS** | Length, rotate, gate, swing, chance, ratchet, transpose, range | Pitch, velocity, gate, accent, **notes** |
| **EUCLID** | Hits 1–4, rotate 1–4 | Four gates, **notes** |
| **ARP** | Octaves, gate, swing, chance, ratchet, rotate, skip, strum | Pitch, velocity, gate, cycle, **notes** |
| **MELODY** | Density, range, centre, leaps, repeats, rests, evolve, accent | Pitch, velocity, gate, phrase, **notes** |
| **KEYS** | Low key, high key, bend range, velocity curve, glide, CC smooth, depth, offset | Pitch, velocity, gate, pressure or a CC, **notes** |
| **MATH** | Level 1–4, threshold, slew, steps, offset | Sum, product, highest, comparison |
| **CHAOS** | Rate, chaos, balance, spin, pull, smooth, depth, offset | The three bodies, and a trigger when two come close |
| **TURING** | Length, change, range, centre, density, gate, slew, accent | Pitch, velocity, gate, bits, **notes** |
| **CELLS** | Rule, width, fill, mutate, voices, range, gate, accent | Share alive, share born, gate, middle cell, **notes** |
| **CHORDS** | Size, spread, inversion, colour, bass, strum, gate, loose | Root, top, gate, change, **notes** |
| **ECHO** | Time, repeats, fade, transpose, chance, swing, smooth, speed up | The value once, twice and three times later, all together, **notes** |
| **DIVIDE** | Divide 1–4, shift 1–4 | Four gates |
| **FORMULA** | K1–K8, with names of your own | One formula each |

- **STEPS** has up to 64 steps, each with note, velocity, chance and ratchet. RECORD takes them from the keys.
- **MELODY** is the generator: it walks through the scale in phrases that return and change slowly. EVOLVE says how much of a phrase
  is new each time. Its best bars can be **captured into STEPS** and edited there.
- **FOLLOW** listens to the plugin's sidechain, or to the audio of any synth through XMOD.
- **CHAOS** computes a system that never repeats: THREE BODY (three stars that attract each other), DOUBLE PENDULUM, LORENZ or RÖSSLER.
  The knobs mean the same in all of them: CHAOS goes from nearly regular to wild, PULL keeps everything near the centre, so that no body ever
  flies away.
- **TURING** is a loop of bits that changes a little each time round. CHANGE at 0 repeats it for ever, at 100 nothing stays.
- **CELLS** lets a row of cells grow into the next by a simple rule. A row is a step, a live cell a note of the scale.
- **CHORDS** plays a progression, or turns each note that comes in into a chord. Each voice goes to the nearest note of the next chord.
- **ECHO** repeats values and notes, each time quieter and transposed within the scale.
- **DIVIDE** makes slower and faster clocks. Two of them can be joined (AND, OR, XOR).
- **FORMULA** is for what no other module does. A formula with a mistake says so, and the last good one goes on. Array has an interpreter like this; here
  it also gets comparisons and time.
- **LFO** reaches audio rate. Each slot also offers its output A to other plugins as audio, for FM and AM.

### The editors

The frame is the same for all: slots, name, choices, inputs, outputs, eight knobs, RANDOM. Only the display and a few buttons differ. Three rules
hold in each of them:

- **The accent colour is now:** the position, the value that is being sent, the notes that are held.
- **What is drawn can be dragged.** A dragged handle turns the knob that belongs to it, so there is one value, not two.
- **What comes next is shown** in grey wherever the seed decides it.

| Module | The display | Only here |
|---|---|---|
| [LFO](plugin-editor-lfo.png) | All four outputs over two cycles. A handle for skew and depth | SHAPE slides through five shapes |
| [ENV](plugin-editor-env.png) | Stages with handles, rings that bend them, and the same envelope for soft notes | TRIGGER, LOOP |
| [CURVE](plugin-editor-curve.png) | Points on a grid of beats, rings that bend, the mirrored output | POINTS, DRAW, STEPS, LINE |
| [FOLLOW](plugin-editor-follow.png) | Input and level, the threshold, gates and onsets, and the band that is listened to | LEARN LEVEL |
| [S+H](plugin-editor-sh.png) | A lane for each output, marks where chance kept the old value, and how likely each value is | TO STEPS |
| [DRIFT](plugin-editor-drift.png) | Four paths over the phrase; A against B and C against D as fields | TO CURVE |
| [STEPS](plugin-editor-steps.png) | Notes of the scale, velocity, chance and ratchet for each step | RECORD, four pages of 16 |
| [EUCLID](plugin-editor-euclid.png) | Four rings, and the same as lanes | Each ring has its own length, note and velocity |
| [ARP](plugin-editor-arp.png) | The pattern over a bar, what SKIP leaves out, the chord that is held | Six orders, HOLD CHORD |
| [MELODY](plugin-editor-melody.png) | Four phrases and their form; frames mark the notes that EVOLVE has changed | Which notes and lengths it prefers. KEEP, TO STEPS |
| [KEYS](plugin-editor-keys.png) | The last beats above the keys they were played on, the range, the velocity curve, the controllers | LEARN RANGE |
| [MATH](plugin-editor-math.png) | Four sources on the left, four results on the right | The sources are chosen here |
| [CHAOS](plugin-editor-chaos.png) | The orbits with what comes next, and the four outputs over the phrase | The bodies can be dragged to another start. TO CURVE |
| [TURING](plugin-editor-turing.png) | The tape, its last laps, and the melody it makes | Click a bit to turn it. HOLD, TO STEPS |
| [CELLS](plugin-editor-cells.png) | The rows of the phrase, those to come in grey, and the notes that sound | The first row is drawn. The rule is clicked together. TO STEPS |
| [CHORDS](plugin-editor-chords.png) | The progression and how its voices move | Chords of the scale to put in, or any that is played with RECORD |
| [ECHO](plugin-editor-echo.png) | Notes with their repeats, the value with its copies | CLEAR |
| [DIVIDE](plugin-editor-divide.png) | The clock and four lanes under it | Width of each gate, JOINED WITH, RESTART |
| [FORMULA](plugin-editor-formula.png) | Four formulas, each with its curve | EXAMPLES, RENAME KNOBS |

What an editor has beyond the knobs (steps, points, ring lengths, preferences, bits, chords) is saved in the patch and is a destination of the matrix, like
everything else.

## 4. Everything can be modulated

`heard = clamp(knob + Σ depth × curve(source) × depth by)`, as in the SDK.

| What | How it moves |
|---|---|
| Knobs, macros, swing, density of everything | Smoothly |
| Choices, such as step length, direction, scale, key | The offset is rounded to the next choice |
| Each step's note, velocity, chance, ratchet | Each is a destination of the matrix |
| Depth of a route | By DEPTH BY |
| RESET, NEW SEED, RUN | Trigger when the value rises past a half |

**The exceptions:** the type of a slot, where a route starts and ends, the text of a formula, and names. They are not amounts, and changing them while
the song plays would rebuild the patch.

**From other plugins** the eight knobs, clock/gate and reset of every slot can be reached directly, 160 destinations. There are four more, **IN 1–4**,
which are sources in the matrix. Through them another plugin reaches everything else, such as a single step.

### Why a matrix of its own

XMOD could route to itself through the SDK already, and that stays possible. It is not enough:

| | Through the SDK | MATRIX |
|---|---|---|
| Delay | At least one host buffer, as for every loop | None; in a loop 16 frames (0.3 ms at 48 kHz) |
| Limits | 256 routes and 64 lanes, shared with the other plugins | 128 routes of its own, no lanes |
| Saved in | The project | The patch |

## 5. Engine

**Ticks.** Modules are computed every 16 host frames, counted from the song position, and lines are drawn between the values. Notes
and gates keep their exact frame. Blocks of any length therefore give the same result.

**Order.** The matrix is sorted whenever it changes, so that each module runs after those that move it. Where there is a loop, one route
in it takes the value of the tick before, and MATRIX says which loop it is. The sorting happens in the background; the audio thread gets a
finished plan, as in the SDK.

**Position decides, not history.** This is the rule that everything random follows:

- A random value is a hash of seed, slot, output and step number. Nothing is drawn from a running generator.
- Jumping into bar 33 gives what bar 33 always gives. Bounces are like the song, and loops repeat.
- **NEW SEED EVERY 8 BARS** puts the number of the section into the hash: endless variation, still repeatable.
- Modules with a memory (DRIFT, MELODY, CHAOS, CELLS) start from a hash at the beginning of each phrase and are computed from there, at most
  one phrase, when the song jumps. TURING needs none of this: the lap in which a bit last changed follows from the hash.
- CHAOS uses only additions, multiplications, divisions and roots, in fixed steps, and a sine of its own. The smallest difference in rounding would grow until
  a Mac and a PC play something else.
- **Envelopes hear their gate again.** After a jump, the song is played silently from a little earlier, with only those modules that matter for it.
  This may take about a millisecond, since it has to fit into one block. In tests with up to 16 modules that all move each other, half
  of all jumps took 0.8 ms or less. When it is not enough, the values are a little off until the next step or gate.
- **The limit:** a free LFO whose rate is modulated depends on its past. So do an envelope in a loop, a pattern whose clock or reset comes from another
  slot, chance that is itself modulated, everything in a loop of the matrix, FOLLOW, what is played live, `slew` and `delay` in a formula,
  and CHAOS, MELODY or DRIFT while something moves their knobs. ECHO knows nothing from before a jump. Synced LFOs always lie on the beat.
- **What comes from outside** counts from the next tick on, at most 0.3 ms later. Keys are exactly one tick late, each by the same time.

**When the song stands,** RUN lets everything go on with a clock of its own, for playing live.

**No latency by itself.** It renders on the audio thread and is a pure source. Only when another plugin moves it does it wait one buffer,
like every synth. What XMOD moves then waits twice.

**Notes never hang.** A stop, a jump, a mute, a deleted route, a changed module and PANIC all send the missing note-offs.

**The output** is silent. A slot can be switched to be heard (MONITOR), which turns an audio-rate LFO into a plain oscillator and lets the
conformance tests listen. Because some hosts put silent plugins to sleep, the plugin always answers that it must be kept alive.

### How notes reach a synth

| Way | For | Needs |
|---|---|---|
| MIDI to the host | Any instrument, also hardware | A host that routes MIDI from plugins. Each does it its own way, and we cannot count on it in Logic |
| Through XMOD | Zerosize synths | An addition to the SDK, and a few lines in every synth. Then it is one click in any host |

Either way the notes and the modulation arrive together, because a synth that is modulated delays both by the same time.

## 6. What the SDK needs

The first two are built and described in [design.md](design.md#5-the-trait). `LAYOUT` is still 1.

1. **Names that change while the plugin runs.** Ports are fixed at compile time and that is right: `slot3.k5` must mean the same for ever.
   But the page should say `3 BASS LINE CHANCE`. `Panel::describe` changes the card, and `Panel::hide` leaves out a port without a module.
2. **Notes as a kind of source.** `Rate::Notes`, `ModBlock::note` to send them and `Engine::notes` to receive them. Tested: two
   processes with blocks of any size play each other at the exact frame, and if one is killed, nothing hangs at the other.
   - Each synth has to call `Panel::accept_notes` and `Engine::notes`. One that does not has no input for notes and shows NEEDS UPDATE on
     the MIDI page.
3. **Words.** THIS SYNTH on the page should be THIS PLUGIN. Array is not a synth either. Not done: it changes what users see
   in every synth.

What fits as it is: a control lane has a value every 32 frames (0.7 ms at 48 kHz), and triggers are held for at least 5 ms, so none is
lost. 64 lanes is how many different outputs others can listen to at once, of the 80 that there are.

**Nothing that exists may change.** This comes before every addition:

- Additions only. No existing function, port id, word in a card or rule of timing changes, and `LAYOUT` stays 1.
- The tests that exist stay as they are and pass, those for frozen formats and old builds included.
- New fields are left out of a card or a saved project while they are not used, so that both stay the same byte for byte.
- A synth without routes, and one with the routes of today, renders the same samples before and after. This is compared.
- Old and new builds run side by side, and a current synth builds and passes its tests against the change, before anything is merged.

## 7. Randomness, in three places

| Where | What | Undone by |
|---|---|---|
| **RANDOM** | New settings, as far as AMOUNT says, in ALL, PATTERNS, MOTION, ROUTES or one slot. LOCKS keeps controls out of it | UNDO, 100 steps |
| **SEED** | Another performance of the same patch | The old number |
| **Modules** | Chance, S+H, DRIFT, MELODY: always there, and modulated like anything else | – |

RANDOM knows rules for each module type, such as scales and sensible rates, and leaves routes to other plugins alone. It does not use the
networks of `zerosize-randomize`: those learn from sound, and XMOD has none. It uses the same controls, so it looks the same.

## 8. What is saved where

| What | Where |
|---|---|
| Modules, steps, matrix, macros' names, MIDI notes to the host | The patch |
| Routes and notes to other plugins | The project, as the SDK does it |

**A route holds on to the slot, not to the module.** If another patch is loaded, `slot1.a` goes on moving VXT's cutoff with whatever
is in slot 1 then. That makes patches exchangeable, if slot 1 is always the slow one. Moving a module to another slot takes its routes along.

**Host parameters:** four macros, as in every synth, and the 128 knobs as `Slot 3 Knob 5`. Their names cannot follow the module,
because hosts read them only once. The value shown has the module's own unit.

## 9. Where it goes in this repository

| Crate | Contents | Depends on |
|---|---|---|
| `crates/xmod-modules` | Modules, matrix, clock, patches. `Modulate` for all of it | `zerosize-xmod` |
| `crates/xmod-plugin` | Host, MIDI, pages, VST3, CLAP and Audio Unit | The above, `nice-plug`, `zerosize-ui`, link and page |

- It is an **instrument** with MIDI in and out, a sidechain and a stereo output, so that every host gives it notes.
- Port ids: `slot1.a`–`.d`, `slot1.audio`, `slot1.k1`–`.k8`, `slot1.clock`, `slot1.reset`, `in1`–`in4`, `audio_in`. The prefix `xmod.` stays the SDK's.
- **This repository was not meant to ship a plugin.** It now needs bundles and a release in CI, and an entry in the manager's catalog.
  The plugin has its own version, so that a release of it is not one of the SDK.
- **The synths build from this repository's `main`.** A test builds one of them against each change, to be sure that the plugin's
  dependencies do not get in their way. For the same reason `crates/xmod-plugin` is a workspace of its own, and needs Rust 1.97.

## 10. Steps

| # | Work | Done when |
|---|---|---|
| 1 | SDK: names and notes. Done | Two processes: one plays the other's notes at the exact frame, for random blocks. Killing the source leaves no note hanging |
| 2 | Clock, slots, matrix; LFO, ENV, S+H, STEPS. Done | The same output to the last bit for any block size and after any jump. No allocation. Conformance passes |
| 3 | Plugin with HOME, MODULE, MATRIX, XMOD. Done | It moves and plays a Heliosyn in a test host |
| 4 | The other 15 modules, MIDI page, MIDI learn. Done | Each has a test of its own and a display |
| 5 | `Engine::notes` in every synth | The synth's tests play a note that came through XMOD |
| 6 | RANDOM, seeds, patches, SETUP, guide | 32 patches worth keeping |
| 7 | Scenes to morph between, voices | After the first release |

## 11. Risks

| Risk | Plan |
|---|---|
| A host stops a silent plugin | Always ask to be kept alive. If it happens all the same, the page shows STOPPED, as for any source |
| Loops through other plugins (a VXT LFO moves XMOD, which moves VXT) are a buffer late | As for every loop. The page shows it, and the matrix avoids it for everything inside |
| Live playing through XMOD into a synth is a buffer and 4 ms late | Shown in the guide. The song is on time, and so are notes that do not go through XMOD |
| 16 slots and 8 knobs look like a lot | Empty slots stay quiet on the page, and PATCHES has small patches to start from |
| CPU | Measured with the first four modules at 48 kHz: 16 of them take about 1 % of a core, or 2 % when they all move each other. 16 LFOs at audio rate take 22 % |

## 12. Decided

Settled on 2027-01-02.

| Question | Decision |
|---|---|
| Do notes through XMOD go into the joint release? | **Yes.** Every synth is being touched for it anyway; afterwards it would be another round of updates for all |
| Does the plugin itself go into the joint release? | **No.** It follows when it is ready |
| Slots, or a free canvas with cables? | **Slots, freely filled:** any module in any slot |
| Which modules are in the first version? | **All 19.** MARKOV, which would have learned from what is played, is dropped |
