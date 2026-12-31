# Symptom, cause, fix

| Symptom | Cause | Fix |
|---|---|---|
| `zerosize-ui` items not found while building `zerosize-xmod-ui` | The plugin's lock file has an older kit | `cargo update -p zerosize-ui` |
| The page has the wrong colours | Two copies of `zerosize-ui` in the build, one by `rev` | Use `branch = "main"` everywhere; `cargo tree -d` shows the copies |
| Build fails in `bindgen` | No libclang | `libclang-dev` on Debian and Ubuntu, LLVM on Windows; also in CI |
| Conformance: "is declared as a destination, but moving it changes nothing" | Usually the test patch: the level of that oscillator is 0, the slot is not connected, or its source is silent | Make the patch use it. If it does, the hook is in the wrong place, or behind a shortcut |
| Conformance: "publishes nothing" | The signal is computed only on demand | Compute it when `block.wanted(source)` |
| Conformance: "listening to the sources changes the output" | The on-demand switch also changes the sound path | Separate "someone listens" from "the patch uses it" |
| Conformance: "does not render the same twice" | A generator without a fixed seed, or state shared between instances | Seed it in the test |
| Without routes, a few samples differ in the last bit | An offset was added in another order, or a multiplication by 1 became `mul_add` | Keep the old expression, and add the offset last. Take the old path if the offset is 0 |
| Conformance: "a feedback loop that starts at …" or "after a feedback loop, the synth stays silent" | A state in the synth became infinite or NaN at full depth | See "Loops" in `timing.md` |
| An envelope or LFO source jumps between voices | `tap` with `None` for each voice adds them up | Name the voice, or send one voice only |
| The synth appears twice in the studio | A `Panel` clone is left over: in the editor, or the old seat was not dropped before the new `join` | See `templates/seat.rs` and `page.md` |
| A project opens without its routes | The host gave the state after audio was set up, and nobody called `prepare` again | Call it after `load` |
| Undo in the host makes the synth a new one | `join` was called again for the same id while it was still in use | `Panel::restore` first; it returns `false` only for another synth's state |
| An old project or preset, saved without XMOD, is loaded | It says nothing about routes | Do not call `Seat::load`: the synth keeps its place and its routes |
| A plugin scan starts threads or makes folders | `join` in the constructor | Join when the host sets up audio |
| Routes wobble or drop out after a loop | `song` is the time of the output, not of the input | See `timing.md` |
| Firmware: an offset works once, or only while a knob moves | The firmware computes that value only when a controller changes | Send a controller that no patch can hear, see `firmware.md` |
| Firmware: a hook is skipped now and then, or never runs | The code was compiled without a stop there, or a second user of the emulator's stop list replaced yours | Merge the lists, and compile again after you change them |
| Firmware: two runs differ without any route | Background compilation, or another thing that depends on the host's time | Compare in exact timing |
| Firmware: Ext In stays silent | A voice keeps the type of oscillator that it started with | Play a new note after the patch has changed |
| XMOD stops after the plugin has restarted its engine | The new engine looked for the patchbay before the old one had given it back | Take it later, see `firmware.md` |
| A test for allocations fails by one call, only on macOS | There, the first lock of each `Mutex` allocates, also a `try_lock` | Lock it once where it is made |
| A test for allocations fails now and then | The test counts all threads, and the test runner allocates too | Count per thread |
| In a test, a route that was just connected does nothing | A route belongs to the synth that receives, and the others see its request at its next tick | Call `tick` on the panels of all synths before each block |
| Conformance: "others see its name or group cut to 40 plain letters" | The page has no room for more, and cuts it at the reader | A shorter name. The id stays |
| Conformance: "an id has at most 64 letters" | A route with two longer ids does not fit into an edit | A shorter id, before the first release |
| Conformance: "the ports and 256 routes take … bytes" | The list of ports does not fit into shared memory, and nobody would see the synth | Fewer or shorter ports: more than about 1,500 is too many |
| Conformance takes minutes | Hundreds of ports, or many sources in the feedback loops | A shorter `length`, or several tests with a `share` each |
| Conformance: a port works only with another effect, mode or patch | One patch cannot use every port | `also`, with a patch that uses it |
