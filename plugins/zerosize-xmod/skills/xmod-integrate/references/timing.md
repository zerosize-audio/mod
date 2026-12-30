# Clock, threads and rates

The SDK lines synths up by **song position**. Give `Engine::render` the position of the *input* that the block renders, in
host frames, and the SDK does the rest: other sample rates, other buffer sizes, lost blocks.

`Format` has both rates and both block lengths. `host_buffer` decides how late a route is, so give the host's real maximum.
Every route is one host buffer late, or
a little more after a conversion of rates, also when a synth modulates itself.

## The synth renders on the host's audio thread

```rust
use zerosize_xmod::{Clock, Engine, Modulate};

/// `position` is `None` if the host does not say.
fn process<S: Modulate>(
    engine: &mut Engine<S>, synth: &mut S, position: Option<i64>, tempo: Option<f64>, playing: bool,
    macros: [f32; 4], [left, right]: [&mut [f32]; 2],
) {
    let clock = Clock {
        song: position.unwrap_or(0) as f64,
        playing: playing && position.is_some(),
        tempo: tempo.unwrap_or(120.0),
    };
    engine.render(synth, clock, &[], macros, [left, right]);
}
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

- **Audio thread**, once per buffer: `frame` = frames taken from the ring so far + the frames that the ring keeps full.
- **Worker**, once per chunk: count the frames it has rendered, and give `at(that count)` to the engine.
- Send the macros the same way.
- A resampler makes the count jump by a frame or two. That is harmless: the SDK ignores differences up to 16 frames.
- The queue must be long enough for one more message per host buffer.

`Engine::prepare` allocates, so call it on the worker, or before audio starts, never in `process`.

## Loops

A synth can modulate itself, two can modulate each other, and rings can be of any size. **There is nothing to detect,
forbid or sort.** Every route has a fixed delay and no synth waits for another, so a loop is an echo of known length and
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
