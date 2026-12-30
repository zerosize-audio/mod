# zerosize-xmod: plan

Builds what [design.md](design.md) describes. Per-synth hooks are in [synths.md](synths.md).

**Two deliverables of equal weight:** the SDK (three crates), and the **`xmod-integrate` skill** that adds it to a plugin.
Neither is finished until the skill, used alone, has put the SDK into a synth it was not written from.

## Order

```
0 Link test (done) ─► 1 Core ─► 2 Link + page ─► 3 Heliosyn + skill draft ─► 4 VXT ─► 5 Roll-out by skill ─► 6 Joint release ─► 7 Depth
```

**All synths are released together, with XMOD.** Until then it may be on a synth's `main`, but nothing is released.

**There is no host test matrix.** Operating systems are tested in CI. In a host, each synth checks at run time what works and
shows it, so an untested host degrades visibly instead of failing silently.

## Step 0. Link test: done

iceoryx2 with file-backed lanes was tested between separate processes on macOS, Windows and Linux, and inside a macOS App
Sandbox ([design.md, section 7](design.md#7-shared-memory)). Its measurements are in the
design. The link crate has a sandbox test of its own now, so the spike's CI runs only when the spike changes.

## Step 1. Core: `zerosize-xmod`: done

| # | Task | Done when |
|---|---|---|
| 1.1 | Workspace, CI on macOS, Windows and Linux, Rust 1.89 | CI is green |
| 1.2 | `ports!`, `Modulate`, `Share`, infos, units | Forgetting a port or a voice field fails to compile (compile-fail tests) |
| 1.3 | Route maths: depth, curves, clamp, glides, soft limiter, MUTE ALL | Unit tests, including non-finite input |
| 1.4 | `Engine`: folding, `glide_ms`, resampling to the engine's rate, sources made from output and MIDI | No allocation or lock while rendering, checked by a test allocator |
| 1.5 | Loopback link with the fixed delay | Random host order and block sizes give identical output |
| 1.6 | **Conformance tests**, one function every plugin calls | Each deliberately broken toy synth is caught: silent source, dead destination, changed id, unlisted parameter, output changed when unrouted |
| 1.7 | Two example instruments without a plugin framework: a native one, and one with fake "firmware" that hides its values in memory | Both pass 1.6. They are also the skill's test subjects |

## Step 2. Link and page: `zerosize-xmod-link`, `zerosize-xmod-ui`: done

| # | Task | Done when |
|---|---|---|
| 2.1 | Instances on iceoryx2: unique ids, duplicate detection, crash recovery | Killing a process frees its id; a duplicated instance gets a new one |
| 2.2 | Lanes on demand, the 64-lane limit | Three processes: one source moves two receivers |
| 2.3 | Run-time self-check: folder usable, data in time, delay raised when late | Each failure forced in a test; the synth still plays and the page says why |
| 2.4 | Routes, edit requests, UNDO | The third process edits a route between the other two |
| 2.5 | Versions side by side | Builds with an older and a newer layout run together; the page says NEEDS UPDATE |
| 2.6 | Fuzz what is read from other instances | An hour of random contents: no crash, no out-of-range read |
| 2.7 | The page: grid, route list, meters, only colours from the active skin | Snapshot in every skin; usable at 1280 × 960 with one to ten synths |

## Step 3. Heliosyn, and the first draft of the skill

Done together on purpose: **every step taken in Heliosyn is written into the skill as it happens.**

| # | Task | Done when |
|---|---|---|
| 3.1 | Heliosyn: eight destinations, all sources, Ext In, XMOD tab, macros | Conformance passes; bit-identical unrouted; one Heliosyn's LFO moves another |
| 3.2 | Heliosyn: every remaining parameter is a port or `NotShared` | Conformance |
| 3.3 | Skill draft: `SKILL.md`, `native.md`, `timing.md`, `page.md`, templates, scripts | Its examples compile as doc tests |
| 3.4 | Marketplace and plugin files, install instructions in the README | `claude plugin validate` passes; installs from the repo |
| 3.5 | **Skill test A:** the native example with its XMOD code removed; a fresh agent has only the skill | Conformance passes in 3 of 3 runs; also run without the skill, to compare. **Done:** 3 of 3, and the run without it passed too, so a synth this small does not show what the skill is worth. The reports found four faults in the SDK, now fixed |

## Step 4. VXT

**Done on the branch `xmod` of its repository, except 4.8** and what needs other computers: Apple silicon, Windows, real hosts.
In 4.3 another OS has no hooks into its voices; the output and Ext In still work there, and the five controllers are not used.

| # | Task | Done when |
|---|---|---|
| 4.1 | Find the per-block hook for the COSM filter cutoff, as was done for pitch | Cutoff follows a route 1378 times a second, or this is shown to be impossible |
| 4.2 | Hooks in the emulator: matrix, pitch, oscillator taps; one shared stop list with the HD editor | Output unchanged unrouted, in exact-timing mode |
| 4.3 | Check the OS version at start-up | Another OS falls back to the five controllers |
| 4.4 | Settle what is unexplained: MFX1, and the change at zero depth | Fixed, or documented with its cause |
| 4.5 | All sources, with switched-off parts at zero; number of voice slots confirmed | Conformance |
| 4.6 | 78 matrix destinations, pitch and cutoff, Ext In at audio rate, XMOD tab, macros | Conformance on x86-64 and Apple silicon; CPU within 1 % of a core unrouted |
| 4.7 | Skill: `firmware.md` and `troubleshooting.md` from this work | Its examples compile; every problem met in step 4 is listed with its fix |
| 4.8 | **Skill test B:** the fake-firmware example; the agent must find hidden sources itself | Conformance passes in 3 of 3 runs |

## Step 5. Roll-out by skill

**The skill does these integrations.** A fresh agent gets the skill and the synth's repo, nothing else. Where it gets stuck,
the skill is corrected first, then the synth.

| Order | Synth | What it tests in the skill | Extra work |
|---|---|---|---|
| 1 | digicore | Audio-thread engine, odd rate, no envelopes or LFOs | Small audio-rate inputs |
| 2 | K5000RS | Partly firmware, per-block registers | Find the envelopes in the FR30 firmware |
| 3 | Bluebox | Tight CPU, analog volts | Find LFOs and envelopes in DSP memory; measure volt scales |
| Started | eight-rs | A C++ engine behind an interface, and 800 ports | A patch for FSVR, applied by the build. Done on its branch `xmod` |
| Started | Gizmo | A repo whose own rules forbid the obvious hook | Done on its branch `xmod` |

**Each is done when** conformance passes, unrouted output is bit-identical, and the synth's page in synths.md matches the code.

**The skill is done when** digicore or a later synth was integrated by the skill with no help beyond product decisions.

## Step 6. Joint release

| # | Task | Done when |
|---|---|---|
| 6.1 | Two synths together, in a small test host in CI that plays a song and varies order and block size | A Heliosyn LFO moves VXT; VXT modulates Heliosyn's filter at audio rate; the delay is constant |
| 6.2 | A manual check in whichever hosts you use | Connected, and saving a project keeps routes edited from another synth's page |
| 6.3 | Freeze layout version 1 | Written down, with a test that fails if it changes |
| 6.4 | Release crates and skill as 1.0 with one version number, then all synths | Tagged; every synth depend on the tag |

## Step 7. Depth

Voice-to-voice routes, Aligned mode, scenes, host-bus link. Then a guide for third-party plugins, tested with the skill on
a plugin that does not use `zerosize-ui`.

## Where the work lands

| Repo | What | When |
|---|---|---|
| `mod` | Crates, skill, examples, docs | Steps 1, 2 and 3.3 onwards |
| `ui` | Modulation ring on `Knob`. The page needed no change to the kit | Step 3 |
| Each synth's repo | Its `Modulate`, hooks, XMOD tab | Steps 3, 4 and 5; one branch per synth |
| `eight-rs` | A patch for FSVR: inputs, moved parameters and taps | Step 5 |

## Needed from you

| What | For | When |
|---|---|---|
| Ten minutes in the hosts you already have | Step 6.2 | Before the release |
| Write access to the synth repos, one at a time | Steps 3, 4 and 5 | Step 3 |
| Roland's OS 2.02 available to the tests, outside the repo | Step 4 | Step 4 |

## What could change the plan

- **A host isolates its plugins from each other** (Bitwig can be set to). They play normally but do not connect there, and the
  page says so. The host-bus link in step 7 is the way around it.
- **iceoryx2 breaks something we need.** The version is pinned, and only the link crate uses it.
- **VXT's cutoff has no fast hook:** VXT ships with cutoff at 50 to 90 updates a second, and the page shows that rate.
- **The skill fails a test twice for the same reason:** the SDK's API is probably at fault. Change it before layout 1 is frozen
  in step 6.
