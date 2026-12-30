# zerosize-xmod

A Rust SDK that makes Zerosize Audio synths play as one studio. Every synth gets an **XMOD** page that
shows the sources and destinations of every synth running, and connects any of them: one to one, or one to all.

![The XMOD page](docs/xmod.png)

**Status: the SDK works between processes, and the XMOD page is drawn.** Both are tested with invented synths only: no
Zerosize synth uses the SDK yet, it has not run in a real host, and the skill does not exist. The project is
`zerosize-xmod`; the repository is `mod`.

It will ship as two things: the crates, and a **skill** that teaches a coding agent to add XMOD to any Rust plugin.

- [crates/xmod](crates/xmod): the core crate, with the trait `Modulate`
- [crates/xmod-link](crates/xmod-link): the shared memory between running synths
- [crates/xmod-ui](crates/xmod-ui): the XMOD page
- [examples/native](examples/native), [examples/firmware](examples/firmware): two small instruments that use it
- [spikes/link](spikes/link): the tested spike of the shared-memory link
- [docs/plan.md](docs/plan.md): the work, step by step, with a check for each
- [docs/design.md](docs/design.md): the overall design and the research behind it
- [docs/synths.md](docs/synths.md): what each synth can modulate and publish, and where it hooks in
