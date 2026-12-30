# Synths that run original firmware

The oscillators, envelopes and LFOs are values in an emulated machine's memory. No Rust function has them. This is how they were
found in the V-Synth XT's OS for VXT; [`examples/firmware`](https://github.com/zerosize-audio/mod/tree/main/examples/firmware)
shows the finished pattern on a small machine.

**Ask first.** Some repositories forbid hooks into the firmware. Never commit the firmware, dumps of its memory, or snapshots.
Addresses are enough, with a checksum of what must be there to recognise the version: a list of instructions is a piece of the
firmware too.

## Three ways in, best first

| Way | Rate | When |
|---|---|---|
| **The render loop:** change a value just before the firmware's own voice loop reads it, put it back when the loop ends | Once per block of that loop (VXT: 1378 times a second), with a ramp inside it often every sample | Pitch, level, cutoff, pan, sends |
| **The firmware's own modulation:** add the offset where it sums its matrix or its controllers, before its own limit | As often as it does that (VXT: 50 to 90 times a second) | Envelope times, LFO rates, all that has no place in the loop |
| **MIDI:** a controller | 7 bits, a few milliseconds each | Only if nothing else works |

The second way gives you a list of destinations that the makers meant to be moved. **Take all of it as ports,** then make those fast
that have a place in the render loop.

**A repository that forbids changes to the firmware or its memory** rules out the first two ways. Add the offset inside the
emulated chip instead, after it has read its register, and share nothing that only the firmware can compute.

A chip that the plugin emulates in Rust, behind the firmware, is easier than all of these: see [native.md](native.md).

## Get a machine that repeats

Everything below compares two runs. They must be equal to the last byte first:

1. Start both from one snapshot, or `fork` the machine.
2. Switch off what depends on the host's time: background compilation, idle skipping by the clock, a watchdog.
3. Send the same MIDI at the same emulated cycle, not after the same `sleep`.

**Check:** two runs give equal output **and** equal memory. Keep this as a test; it later proves that your hook does nothing at rest.

## Find the sources

**Give each one a value that nothing else has.** Set every LFO to its own rate and every envelope to its own sustain level, on one
patch, by SysEx. Hold a note, copy the memory every few milliseconds, and look for those rates and levels:

```rust
/// Which words of `memory` (one copy per moment, all of the same length) rest at `level` at the end, and moved before.
fn envelopes_at(memory: &[Vec<f32>], level: f32) -> Vec<usize> {
    let [first, .., before, last] = memory else { return Vec::new() };
    let rests = |i: &usize| (last[*i] - level).abs() < 1e-3 && (before[*i] - level).abs() < 1e-3;
    (0..last.len()).filter(rests).filter(|i| (first[*i] - level).abs() > 0.01).collect()
}

/// How often the word `at` crosses its middle upwards, per copy. An LFO's rate, if it is one.
fn rate(memory: &[Vec<f32>], at: usize) -> f32 {
    let values = memory.iter().map(|m| m[at]);
    let (low, high) = values.clone().fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)));
    let middle = low.midpoint(high);
    let up: Vec<bool> = values.map(|x| x > middle).collect();
    up.windows(2).filter(|w| !w[0] && w[1]).count() as f32 / memory.len() as f32
}

// Word 0 is an envelope that decays to 0.36, word 1 an LFO of one turn per 20 copies, word 2 something else.
let memory: Vec<Vec<f32>> = (0..200)
    .map(|t| vec![0.36 + 0.6 * (-t as f32 / 10.0).exp(), (t as f32 * std::f32::consts::TAU / 20.0).sin(), 0.36])
    .collect();
assert_eq!(envelopes_at(&memory, 0.36), [0]);
assert!((rate(&memory, 1) - 0.05).abs() < 0.006);
```

- **A level is rarely stored as set.** VXT keeps (sustain / 127)². Try the square, the logarithm, and the raw number.
- Search all plausible types: float, 16 and 32 bits, both signs.
- Each hit appears once per sounding voice. The distance between them is the size of a voice, and the same offset in each voice
  is the proof. Find the list of the voices that sound, too: a linked list or a state byte. **Read the key there as well.**
- LFOs and envelopes need no stop in the code. Read them between blocks. State their step as `glide_ms`.
- **A part that is switched off keeps its last values.** Publish zero for it. The same goes for an LFO or an envelope that
  nothing in the patch listens to: firmware may not run it at all. Look for the bits that say so, and tell the user in the docs.
- An oscillator's audio is usually in a buffer that all voices share, so it must be read at the exit of the routine that fills it.

## Find the destinations

1. Fork the snapshot twice. Change **one** parameter in one of them, hold the same note in both, and compare the memory.
2. Take the differences that are inside a voice. For each, ask the emulator which instruction reads it while the voice renders. The
   one in the render loop is your point. If nothing reads it, it is a copy.
3. Write a sine there, once per block of the loop. If its side-bands appear in the output, you have it. If only the first block
   changes, the firmware holds a cached copy: find who computes that.
4. Note the unit and the limits by trying: does +0.1 of it act like an octave, a factor, a level? Where does it stop?

**One value may have several places,** by the type of the oscillator or filter that the patch uses. Try every type that the synth
has. A dispatch table of function pointers in the voice is the list of them.

## Hook without a trace

- **Check the code before you use it.** Compare the instruction at every address with the one that you know, whenever the
  machine starts or loads another program. If one differs, switch the hooks off. The output and an audio input still work then.
- **Put everything back in the same call.** The offset is in memory from the entry of the render routine to its exit, and nowhere
  else. If a snapshot can be taken in between, put it back for the snapshot.
- Do nothing at all without a route: not even write back the same value.
- If the emulator has a compiler, its blocks must end at your addresses. Code that was compiled without them does not: drop it, and
  switch the hook on before the machine plays. If compiled code is saved between runs, measure the time to the first sound with the
  hook on, twice in a row.
- Another part of the plugin may use stops already, such as an editor. Merge the lists.
- **The firmware may compute only when something moves.** If it takes your offset only after a controller, send it one that no
  patch can hear. VXT sends key pressure of 0 for a key that is not held.
- Firmware assigns the voices, so "voice 3" means nothing outside. Shared LFOs and envelopes are those of the newest voice.

## Time

The machine renders ahead of the host, in chunks of its own. Give the SDK the chunk's frames, not the host's: see
[timing.md](timing.md). Exchange signals **once per chunk, before it runs**, and take the offsets out by the emulated frame that the
hook is at. What the others hear of a chunk is what this one played before it, so each hop costs one chunk.

If the engine is replaced while the plugin runs, for a new program or a restart, the old one often stops on another thread. **The new one
must be able to start without the SDK's `Engine`, and take it when the old one lets go.** Test that: switch, then check
that the panel's clock moves on.

## Prove

Conformance needs a render that waits for nobody: a machine on the test's own thread, in exact timing, with the same hooks and the same
`exchange` as the worker. Use a patch in which all parts are on; what it cannot reach is `exempt`, with a test of its own. Compare
with a machine without hooks as the `baseline`.

These tests need the firmware. Let them skip without it, say so on stderr, and run what needs none always: ports, ids, inventory,
seat, page. **Say in the report whether they ran with the firmware.**

**Check:** conformance passes; memory is equal with hooks and without a route; a saved state made during a route has no offset in
it; CPU without routes is the same.
