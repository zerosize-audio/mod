# zerosize-xmod

A Rust SDK that makes Zerosize Audio synths play as one studio. Every synth gets an **XMOD** page that
shows the sources and destinations of every synth running, and connects any of them: one to one, or one to all.

![The XMOD page](docs/xmod.png)

**Status: the SDK works between processes, and the XMOD page is drawn.** Both are tested with invented synths only: no
Zerosize synth uses the SDK yet, it has not run in a real host, and the skill does not exist. The project is
`zerosize-xmod`; the repository is `mod`.

It will ship as two things: the crates, and a **skill** that teaches a coding agent to add XMOD to any Rust plugin.

## Try it

Two synths without sound or window, each in a process of its own. Run this in two terminals: they find each other, and
the LFO of each one moves the other's filter.

```sh
cargo run -p zerosize-xmod-link --example studio
```

## Add it to a synth

```toml
[dependencies]
zerosize-xmod = { git = "https://github.com/zerosize-audio/mod.git", branch = "main" }
zerosize-xmod-link = { git = "https://github.com/zerosize-audio/mod.git", branch = "main" }
zerosize-xmod-ui = { git = "https://github.com/zerosize-audio/mod.git", branch = "main" }
# By branch, not by `rev`: the page has to use the same copy of the kit, or it does not find the synth's skin.
zerosize-ui = { git = "https://github.com/zerosize-audio/ui.git", branch = "main" }
```

1. **List the ports** with `ports!`, one enum for everything the synth sends and one for everything it accepts, and
   implement `Modulate`. [examples/native](examples/native/src/lib.rs) is a complete synth to copy from;
   [examples/firmware](examples/firmware/src/lib.rs) is one that emulates hardware.
2. **Connect it to the plugin:**

```rust
use zerosize_xmod::{Clock, Engine, Format, Modulate, Panel, SynthInfo};
use zerosize_xmod_ui::Xmod;

/// When the host creates the plugin. `saved` is what `Panel::save` returned for this project.
fn create<S: Modulate>(saved: Option<&str>) -> (Engine<S>, Panel) {
    zerosize_xmod_link::studio().join(&SynthInfo { name: "VXT", version: "1.0" }, saved)
}

/// When the host sets the sample rate and buffer size.
fn prepare<S: Modulate>(engine: &mut Engine<S>, host_rate: f64, host_buffer: usize) {
    engine.prepare(Format { host_rate, engine_rate: host_rate, host_buffer, engine_buffer: host_buffer });
}

/// On the thread that renders, instead of calling the synth. `song` is the position in host frames.
fn render<S: Modulate>(engine: &mut Engine<S>, synth: &mut S, song: f64, left: &mut [f32], right: &mut [f32]) {
    let clock = Clock { song, playing: true, tempo: 120.0 };
    engine.render(synth, clock, &[], [0.0; 4], [left, right]);
}

/// The XMOD tab: keep one `Xmod` for as long as the editor is open.
fn tab(xmod: &mut Xmod, ui: &mut egui::Ui, content: egui::Rect) {
    xmod.show(ui, content);
}
```

3. **Call the conformance tests** in the synth's CI, as
   [examples/native](examples/native/tests/conformance.rs) does. They find a parameter without a port, a source that sends
   nothing, a destination that does nothing, a changed id, and output that changed although nothing is connected.

A build needs Rust 1.89 and libclang. The interface is documented in the code: `cargo doc --open --no-deps`.

## Contents

- [crates/xmod](crates/xmod): the core crate, with the trait `Modulate`
- [crates/xmod-link](crates/xmod-link): the shared memory between running synths
- [crates/xmod-ui](crates/xmod-ui): the XMOD page
- [examples/native](examples/native), [examples/firmware](examples/firmware): two small instruments that use it
- [spikes/link](spikes/link): the tested spike of the shared-memory link
- [docs/develop.md](docs/develop.md): how to build, test and change the SDK
- [docs/plan.md](docs/plan.md): the work, step by step, with a check for each
- [docs/design.md](docs/design.md): the overall design and the research behind it
- [docs/synths.md](docs/synths.md): what each synth can modulate and publish, and where it hooks in

## Licence

MIT or Apache 2.0, as you prefer: [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE).
