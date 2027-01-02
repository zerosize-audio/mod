# Working on the SDK

For adding XMOD to a synth, see the [README](../README.md).

## Checks

CI runs all of these on every push: Linux, macOS and Windows with stable Rust, and Linux with Rust 1.95.

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

| Tests | What they show |
|---|---|
| `xmod/tests/timing.rs` | The same output for any host order and block size; rates; loops; late and missing data |
| `xmod/tests/waits.rs` | Synths that wait for their sources: chains, loops, late sources, and no wait without routes |
| `xmod/tests/panel.rs` | Routes, UNDO, names, saved projects, copied tracks |
| `xmod/tests/notes.rs` | Notes from one plugin to another: exact frames, rates, loops, floods, and none that hangs. Ports that change their names |
| `xmod/tests/voices.rs` | How voices become one signal |
| `xmod/tests/no_alloc.rs` | Rendering allocates nothing |
| `xmod/tests/broken.rs` | The conformance tests find every mistake they claim to find |
| `xmod-link/tests/links.rs` | Lanes, versions side by side, folders that cannot be used, nothing left behind |
| `xmod-link/tests/processes.rs` | Synths in separate processes: exact audio and notes, waits, a crash, a frozen host, a deleted folder, a copy, the real folder. One starts, crashes, freezes and connects them at random, and all is in order afterwards |
| `xmod-link/src/frozen.rs` | The memory's layout, type names, words and texts, and the version of iceoryx2, are what installed synths expect. Fails if they change under the same `LAYOUT` |
| `xmod-link/src/later.rs` | What a later version may do without a new `LAYOUT`, and how one with a new `LAYOUT` looks to this one. Also the limits: 256 readers, 128 libraries, 256 edits at once, 48 synths, a card of 512 KiB |
| `xmod-link/tests/versions.sh` | Builds of older commits, listed in `older-builds.txt`, next to this one. Also this commit built by the oldest Rust we support, and with the fields of its structs in random order. Needs the whole Git history |
| `xmod-link/tests/full-disk.sh` | A full disk costs the connection, not the host. Linux only, needs the right to mount |
| `xmod-link/tests/sandbox-macos.sh` | The same in macOS App Sandboxes. CI only |
| `xmod-link/src/fuzz.rs` | A neighbour that writes nonsense into its memory does no harm |
| `xmod-modules/src/tests.rs` | What each module of the plugin plays. The same to the last bit for random patches, blocks and jumps; notes that always end; saving. Two more, which are ignored, look at many more patches and measure the speed |
| `xmod-modules/tests/engine.rs` | Racks in the SDK's engine move and play each other, and allocate nothing |
| `xmod-modules/tests/conformance.rs` | The plugin conforms like any synth |
| `xmod-ui/tests/page.rs` | The page used with a mouse and a keyboard; its colours; one to ten synths |

**The fuzz test and the random one in `processes.rs`** run for 4 seconds, and for 20 in CI, each time with another seed. After a
change to `xmod-link`, or to how a card or edit is read, let them run for an hour:

```sh
XMOD_FUZZ_SEED=1 XMOD_FUZZ_SECONDS=3600 cargo test -p zerosize-xmod-link --lib -- --nocapture
XMOD_FUZZ_SEED=1 XMOD_CHAOS_SECONDS=3600 cargo test -p zerosize-xmod-link --test processes -- --nocapture a_wild
```

**The page as pictures,** in every skin and for one, two and ten synths. The two in this folder come from here:

```sh
cargo run -p zerosize-xmod-ui --example snapshot -- target/snapshots
```

**Real plugins,** two in one song: `tools/measure.py` shows how late a route arrives, and whether a synth without routes still
sounds as before. It needs CLAP builds and the synths' own system files.

## The plugin

`crates/xmod-plugin` is a workspace of its own, so these run inside that folder. Linux needs the packages that CI installs.

```sh
cargo test
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask bundle xmod --release
cargo run --example snapshot -- target/snapshots 2
cargo run --example window
```

| Tests | What they show |
|---|---|
| `tests/host.rs` | Loaded as a CLAP plugin: ports, keys, patterns, notes to the host, controllers, the sidechain, saved and broken projects |
| `tests/xmod.rs` | It moves and plays another synth, and a project brings the routes back |
| `tests/outputs.rs` | The MIDI page sends notes to another plugin, changes them on their way and takes them back |
| `tests/editor.rs` | Every page and every module used with mouse and keyboard; random clicks; the arc of a knob lies on its ring |
| `tests/realtime.rs` | Playing allocates nothing while the patch changes |

The last two commands draw the pages to files, and open the editor in a window of its own.

## Changing what is in shared memory

Synths are released at different times, so an old one and a new one often run together.

- **Adding a field** to a card, route or edit: give it `#[serde(default)]`. Older synths ignore it. `LAYOUT` stays.
- **A new unit, curve or kind of edit:** `LAYOUT` stays too. Older synths skip the port, route or edit that uses it.
- **More data in shared memory:** add entries with new keys to a board or lane, and do without them if they are missing.
  `LAYOUT` stays: older synths do not look for them. The same goes for higher limits of readers and nodes.
- **A saved project** has `"format": 1` for ever. Older plugins refuse any other, and would start with a new id, which cuts all
  routes from and to them. Add fields and kinds of routes instead: an older plugin keeps what it does not know, and saves it again.
- **When a synth is released,** add the SDK commit it was built with to `older-builds.txt`. CI runs it next to every change.
- **Anything else** in `memory.rs`, a new meaning of a field, or **another version of iceoryx2**: raise `LAYOUT` in
  `xmod-link/src/lib.rs`. The two kinds of synth then no longer connect, and the page says which one needs an update.
- **If that would part synths that are in use,** a new version can serve both layouts for a while: one lock, one entry in the register for
  each layout, and one board and set of lanes in each folder, with both versions of iceoryx2 linked in. Every version with
  XMOD takes such a synth for one of its own, and does not call it outdated. This is not built, but tested from the older side.
- **`storage.rs`** is a copy of a part of iceoryx2 that closes its files. Compare it with the original when iceoryx2 is updated.
- **The register** (`register.rs`: file names, locks and the JSON in them) never changes. It is how versions find each other.
- Read everything from another synth as if it were random: check lengths, limits and that numbers are finite.

## Rules

- `Engine::render` never allocates, and waits only in a bounce (`set_offline`). Everything else that takes time belongs
  to the panel's thread.
- `zerosize-xmod` depends on no plugin framework and no shared memory. Only `zerosize-xmod-link` knows iceoryx2.
- `zerosize-xmod-ui` names no colour of its own.
- No firmware, ROMs or data made from them in this repository.
