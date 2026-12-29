# zerosize-xmod

A Rust SDK that makes Zerosize Audio synths play as one studio. Every synth gets an **XMOD** page that
shows the sources and destinations of every synth running, and connects any of them: one to one, or one to all.

![XMOD page mockup](docs/xmod.png)

**Status: design only.** There is no crate yet. The project is `zerosize-xmod`; the repository is `mod`.

- [docs/design.md](docs/design.md): the overall design, the research behind it and the build order
- [docs/synths.md](docs/synths.md): what each synth can modulate and publish, and where it hooks in
