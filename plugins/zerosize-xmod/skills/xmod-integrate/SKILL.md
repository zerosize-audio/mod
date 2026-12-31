---
name: xmod-integrate
description: Adds XMOD (the zerosize-xmod SDK) to a Rust audio plugin, so that the plugin can modulate every other running synth and be modulated by them at up to audio rate. Use it when someone wants XMOD, cross-modulation between plugins or instances, the `Modulate` trait, or an XMOD page in a synth or effect, or when a synth that has XMOD gets a new parameter, oscillator or envelope.
---

# Add XMOD to a plugin

XMOD makes all running synths one studio: each one lists what it sends (*sources*) and accepts (*destinations*), and any
source can be routed to any destination. Your job is to find where each signal enters and leaves this synth, and to
prove that nothing changed for people who use no routes.

Do the eight steps in order. **Each ends with a check. Do not go on until it passes.**

## Rules without exception

1. **Without routes, the output is the same to the last bit.** Not "sounds the same".
2. **Add offsets after a value is read. Never write them into a parameter, patch, register or memory.** They would get
   into saved presets, and firmware would overwrite them. If code can only be reached through a stored value, put the old
   one back in the same call.
3. **Every parameter, oscillator, envelope and LFO is a port, or `NotShared` with a true reason.** "Too much work" is not
   a reason: ask.
4. **No allocation, lock or system call on the audio thread.** Everything that the SDK offers there obeys this.
5. **Follow the target repository's own instructions** (AGENTS.md, CLAUDE.md, CONTRIBUTING). If they forbid a hook, stop
   and ask its owner. Do not look for a way around.
6. **Never commit firmware, ROMs, presets or samples**, and do not put them into tests or logs.
7. Ids are permanent, because projects store them. Take the host's parameter id where there is one.

## 1. Survey

Copy [templates/survey.md](templates/survey.md) to a scratch file and fill it in, with file and line for every answer. Work on a
new branch.

**Check:** no answer is empty or a guess. Read the code that the answer is about.

## 2. Baseline

Keep an untouched clone of the plugin. Write a small program that renders at least 20 seeded random patches with notes, and
prints a hash of all output bits. Count the patches that can be heard: random ones are often silent. Run it twice in the clone.
Give the clone its own `CARGO_TARGET_DIR`: with a shared one you may compare a program with itself. See "A baseline" in [references/native.md](references/native.md).

**Check:** both runs print the same hash, and most patches make sound. If two runs differ, find the source of chance
(an unseeded generator, uninitialised state, time) first: nothing can be proven without this.

## 3. Inventory

List every parameter that the host sees **and every setting that only the saved state has**, then every oscillator, noise,
envelope, LFO and performance signal. This becomes `inventory()`, made by code from the plugin's own lists, so that a
parameter somebody adds next year fails the test.

**Check:** the number of ids equals what you count in the code by hand.

## 4. Hooks

For each destination find the last place where the value is used, once per sample if you can. For each source, the variable
that holds the finished signal. Read [references/native.md](references/native.md) for the patterns. If the plugin
emulates a machine that runs original firmware, read [references/firmware.md](references/firmware.md) first: it says how to
find signals that exist only in the machine's memory.

**Check:** a table with id, file and line, unit, and range for every port, and a reason for everything else.

## 5. Wire

1. Dependencies, by branch and not by `rev`, or the page may not find the synth's skin:

   ```toml
   zerosize-xmod = { git = "https://github.com/zerosize-audio/mod.git", branch = "main" }
   zerosize-xmod-link = { git = "https://github.com/zerosize-audio/mod.git", branch = "main" }
   zerosize-xmod-ui = { git = "https://github.com/zerosize-audio/mod.git", branch = "main" }  # only with zerosize-ui
   ```

   The build needs Rust 1.95 and **libclang** (`libclang-dev` on Debian; add it to CI). If `zerosize-ui` is locked at an
   older commit, run `cargo update -p zerosize-ui`.
   Do not build with `panic = "abort"`: the SDK catches a panic of its shared memory library, which would end the host then.
2. `ports!` and `Modulate`, as in [references/native.md](references/native.md).
3. The synth's place in the studio: copy [templates/seat.rs](templates/seat.rs). It covers projects that load late, undo in the
   host, and copies of a track.
4. The clock, the thread that renders, and the wait that puts routes on time: [references/timing.md](references/timing.md).
5. Four macros as host parameters `macro1` to `macro4`, 0 to 1, given to `Engine::render`. If the host's notes have no velocity,
   send 1.
6. A way to give the plugin another studio in tests. The plugin's **existing** tests may set up audio too, and would then join
   the real studio of whoever runs them, next to their music. Use `Studio::loopback()`, or `zerosize_xmod_link::studio_in` with
   a temporary folder.

**Check:** it builds without warnings, and the program from step 2 prints the same hash as in the clone. Time it too, against
the clone and without routes. If it is clearly slower, see "Speed" in [references/native.md](references/native.md).

## 6. Prove

Copy [templates/conformance.rs](templates/conformance.rs). It runs `zerosize_xmod::conformance` on a patch in which every port
matters, also in feedback loops. Then test what it cannot know: that one instance moves another, that two that modulate
each other stay within limits and go on playing once their routes are muted, that the plugin reports a longer latency only
while a route moves it and plays its notes exactly that much later, that a project comes back with its routes, and
that the plugin's own render thread uses the engine.

One patch cannot always use every port: there is one effect in a slot, and an oscillator has one mode. Add more patches with
`also`; a port has to work in one of them. `exempt` is for a port that no **test patch** can reach, and needs a test of its own
elsewhere. It is not for a port that does not work.

A synth with hundreds of ports takes minutes. Then write several tests with a `share` each: they run at the same time.

**Check:** conformance passes, and all of the plugin's earlier tests and lints still do.

## 7. Page

With `zerosize-ui`: an XMOD tab, see [references/page.md](references/page.md). Without it there is no page: the synth shows up
on every other synth's page. Still give access to the seat's `Panel`, since tests need it to connect routes.

**Check:** a headless test draws the page in each skin that the plugin has. Look at a picture if you can render one.

## 8. Report

Tell the user, and write into the plugin's docs: what is shared; what is not, and why; the cost in CPU without routes,
measured; and **what you could not check** (real hosts, firmware you do not have, systems you did not run). Add the
page to the README.

If something behaves strangely, look into [references/troubleshooting.md](references/troubleshooting.md) before you debug.
