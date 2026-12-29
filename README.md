# zerosize-xmod

A Rust SDK that makes Zerosize Audio synths play as one studio. Every synth gets an **XMOD** page that
shows the sources and destinations of every synth running, and connects any of them: one to one, or one to all.

![XMOD page mockup](docs/xmod.png)

**Status: design complete, nothing built.** There is no crate or skill yet, only a tested spike of the link (`spikes/link`). The project is `zerosize-xmod`; the repository is `mod`.

It will ship as two things: the crates, and a **skill** that teaches a coding agent to add XMOD to any Rust plugin.

- [docs/plan.md](docs/plan.md): the work, step by step, with a check for each
- [docs/design.md](docs/design.md): the overall design and the research behind it
- [docs/synths.md](docs/synths.md): what each synth can modulate and publish, and where it hooks in
