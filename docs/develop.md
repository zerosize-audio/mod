# Working on the SDK

For adding XMOD to a synth, see the [README](../README.md).

## Checks

CI runs all of these on every push: Linux, macOS and Windows with stable Rust, and Linux with Rust 1.89.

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
| `xmod/tests/voices.rs` | How voices become one signal |
| `xmod/tests/no_alloc.rs` | Rendering allocates nothing |
| `xmod/tests/broken.rs` | The conformance tests find every mistake they claim to find |
| `xmod-link/tests/links.rs` | Lanes, versions side by side, folders that cannot be used, nothing left behind |
| `xmod-link/tests/processes.rs` | Synths in separate processes: routing, a crash, a copy, the real folder |
| `xmod-link/tests/sandbox-macos.sh` | The same in macOS App Sandboxes. CI only |
| `xmod-link/src/fuzz.rs` | A neighbour that writes nonsense into its memory does no harm |
| `xmod-ui/tests/page.rs` | The page used with a mouse and a keyboard; its colours; one to ten synths |

**The fuzz test** runs for 4 seconds, and for 20 in CI, each time with another seed. After a change to `xmod-link`, or to how
a card or edit is read, let it run for an hour:

```sh
XMOD_FUZZ_SEED=1 XMOD_FUZZ_SECONDS=3600 cargo test -p zerosize-xmod-link --lib -- --nocapture
```

**The page as pictures,** in every skin and for one, two and ten synths. The two in this folder come from here:

```sh
cargo run -p zerosize-xmod-ui --example snapshot -- target/snapshots
```

## Changing what is in shared memory

Synths are released at different times, so an old one and a new one often run together.

- **Adding a field** to a card, route or edit: give it `#[serde(default)]`. Older synths ignore it. `LAYOUT` stays.
- **A new unit, curve or kind of edit:** `LAYOUT` stays too. Older synths skip the port, route or edit that uses it.
- **Anything else** in `memory.rs`, a new meaning of a field, or **another version of iceoryx2**: raise `LAYOUT` in
  `xmod-link/src/lib.rs`. The two kinds of synth then no longer connect, and the page says which one needs an update.
- **The register** (`register.rs`: file names, locks and the JSON in them) never changes. It is how versions find each other.
- Read everything from another synth as if it were random: check lengths, limits and that numbers are finite.

## Rules

- `Engine::render` never waits, allocates or calls the system. All of that belongs to the panel's thread.
- `zerosize-xmod` depends on no plugin framework and no shared memory. Only `zerosize-xmod-link` knows iceoryx2.
- `zerosize-xmod-ui` names no colour of its own.
- No firmware, ROMs or data made from them in this repository.
