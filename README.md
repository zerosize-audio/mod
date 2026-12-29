# zerosize-xmod

A Rust SDK that makes Zerosize Audio synths play as one studio. Every synth gets an **XMOD** page that
shows the sources and destinations of every synth running, and connects any of them: one to one, or one to all.

![XMOD page mockup](docs/xmod.png)

**Status: the core crate works, within one process.** Synths in one test program can modulate each other. The link between
real plugins, the XMOD page and the skill do not exist yet, and no Zerosize synth uses the SDK. The project is
`zerosize-xmod`; the repository is `mod`.

It will ship as two things: the crates, and a **skill** that teaches a coding agent to add XMOD to any Rust plugin.

- [crates/xmod](crates/xmod): the core crate
- [examples/native](examples/native), [examples/firmware](examples/firmware): two small instruments that use it
- [spikes/link](spikes/link): the tested spike of the shared-memory link
- [docs/plan.md](docs/plan.md): the work, step by step, with a check for each
- [docs/design.md](docs/design.md): the overall design and the research behind it
- [docs/synths.md](docs/synths.md): what each synth can modulate and publish, and where it hooks in
