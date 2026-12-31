# Clock, threads and rates

The SDK lines synths up by **song position**. Give `Engine::render` the position of the *input* that the block renders, in
host frames, and the SDK does the rest: other sample rates, other buffer sizes, lost blocks.

`Format` has both rates and both block lengths. `host_buffer` decides how late a route is, so give the host's real maximum.

## Waiting for the sources

A source is only known after it was rendered, so a synth that is modulated has to run a little behind. It **waits**: it
delays its input by `Wait::frames()` host frames and adds them to the latency it reports. The host starts the track earlier,
and notes and modulation are both on time. Without incoming routes the wait is 0 and nothing may change, to the last bit.

`Seat::prepare` returns the `Wait` each time the host prepares the plugin. Keep it for the audio thread: it is no `Panel`, so
the synth can still leave the studio. Then, there and at the start of every buffer:

1. `let frames = wait.frames();` It neither locks nor allocates. Use this one value for the whole buffer.
2. Report `own latency + wait`. Most frameworks tell the host only if the number has changed. Check yours.
3. Make **everything** from the host that late: notes, controllers, clock ticks, parameters that become messages, and audio
   inputs. What the user does in the editor needs no wait.
4. Give `Clock` the position of the *delayed* input. With a worker that happens by itself, see below.

A plugin that never calls `Panel::wait`, which `Seat::prepare` does, still works, but its routes are a buffer late. One that
calls it and does not wait hears them too early.

A route counts from the moment it exists, also while its source is not open. So a project that loads its synths one by one
has the right latency from the start.

`wait` only gets shorter while the song stands, but then an event can become due before an older one. Keep their order.

## The synth renders on the host's audio thread

```rust
use zerosize_xmod::{Clock, Engine, Modulate};

/// `position` is `None` if the host does not say.
fn process<S: Modulate>(
    engine: &mut Engine<S>, synth: &mut S, position: Option<i64>, tempo: Option<f64>, playing: bool,
    macros: [f32; 4], wait: u32, [left, right]: [&mut [f32]; 2],
) {
    let clock = Clock {
        song: position.unwrap_or(0) as f64 - f64::from(wait),
        playing: playing && position.is_some(),
        tempo: tempo.unwrap_or(120.0),
    };
    engine.render(synth, clock, &[], macros, [left, right]);
}
```

`Later` holds events back until they are due, `LateValue` does it for the macros, and `LateInput` for an audio input:

```rust
use zerosize_xmod::{LateInput, LateValue, Later};

// Made once, before audio starts.
let (mut events, mut macros, mut input) = (Later::new(1024), LateValue::new(), LateInput::new());
# let (wait, buffer, now) = (704, 512, 0u64);
// `now` counts the host's frames. Take all events of the buffer first ...
events.push(now + 100 + u64::from(wait), [0x90, 60, 100]).ok();
// ... then play those that are due in it, each at its frame.
while let Some((due, message)) = events.pop_before(now + buffer) {
    let offset = due.saturating_sub(now);
#   let _ = (offset, message);
}
let macros = macros.next(now, [0.0f32; 4], wait);
// For every frame:
let late = input.next([0.5, 0.5], wait);
```

If the plugin splits a buffer at events, add the frames that are done to `song`, and give each piece only the notes that
it begins with. Pass empty pieces on too, as when two notes share a frame: the notes count, and the synth is called with 0
frames, as before.

## The synth renders on a worker behind a ring buffer

The worker is ahead of the host, so "now" is wrong. Send the position with the frame for which it is true, through the
queue that already carries timed MIDI:

```rust
use zerosize_xmod::Clock;

/// The song at one frame of the worker's output.
#[derive(Clone, Copy)]
struct Moment { frame: u64, clock: Clock }

impl Moment {
    /// The clock at another frame, before or after. `ratio` is host rate / engine rate.
    fn at(&self, frame: u64, ratio: f64) -> Clock {
        let passed = (frame as f64 - self.frame as f64) * ratio;
        Clock { song: self.clock.song + if self.clock.playing { passed } else { 0.0 }, ..self.clock }
    }
}
# let moment = Moment { frame: 100, clock: Clock { song: 1000.0, playing: true, tempo: 120.0 } };
# assert_eq!((moment.at(110, 2.0).song, moment.at(90, 2.0).song), (1020.0, 980.0));
```

- **Audio thread**, once per buffer: `frame` = frames taken from the ring so far + the frames that the ring keeps full +
  `wait` × engine rate / host rate. Use the same `frame` as the start of the buffer for all events.
- **Worker**, once per chunk: count the frames it has rendered, and give `at(that count)` to the engine.
- Send the macros the same way.
- A resampler makes the count jump by a frame or two. That is harmless: the SDK ignores differences up to 16 frames.
- The queue must be long enough for one more message per host buffer, during `MAX_WAIT` frames: the worker sees each one
  only when it is due. Audio inputs still need `LateInput`.

`Engine::prepare` allocates, so call it on the worker, or before audio starts, never in `process`.

## Bounces

An offline bounce runs as fast as it can, so a source's worker can fall behind the receiver. Tell the engine with
`Engine::set_offline(true)` when the host's render mode is offline, and with `false` when it is not. `render` then waits for a
source that is not ready. The plugin itself has to wait for its own worker too, or the bounce has gaps without XMOD already.

## Loops

A synth can modulate itself, two can modulate each other, and rings can be of any size. **There is nothing to detect,
forbid or sort.** Inside a loop every route keeps a fixed delay, so it is an echo of known length and
comes out the same every time. Its shortest period is one host buffer.

The SDK keeps what arrives within `max_depth`: it clamps, and `Unit::Sample` saturates softly. The rest is up to the synth:

- **It must stay finite with every destination at full depth in any combination**, changing at audio rate. Look at filters
  whose cutoff jumps, divisions by a time, `powf` and `ln` of something that an offset can make negative, and FM that turns
  a phase step around.
- **It must recover.** A filter or envelope that has become infinite or NaN stays so for good, and the voice is silent until
  the plugin is loaded again. Clamp the inputs. If that is not possible, reset a state that is not finite.
- **A loop with more gain than 1 grows until the limit and stays there**, like a microphone in front of its loudspeaker.
  That is wanted. MUTE ALL ROUTES ends it.
- **Never wait for another synth** to have its data in time. In a loop, everybody would wait for everybody.

Conformance closes loops from every source to every destination, and checks that the output stays finite and limited, and
that the synth plays again afterwards. If you change an engine to pass, step 2's hash must still be the same.

## Notes

`Engine::render` wants the notes for the built-in sources (gate, velocity, note). Pass what the synth receives, after its own
channel filter, also from an on-screen keyboard. "All notes off" and panic must release every key.

## Threads that must not wait

`Panel` locks and allocates. Use it from the host's main thread and the editor only. `Engine` never does either in `render`.
