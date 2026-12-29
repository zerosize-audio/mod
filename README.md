# zerosize-mod

A Rust SDK that lets Zerosize Audio plugins modulate each other. One plugin publishes signals
(LFOs, envelopes, oscillators, its output); any other running plugin can route them to its own
parameters, up to audio rate.

**Status: design only.** There is no crate yet.

- [docs/design.md](docs/design.md): the overall design, the research behind it and the build order
- [docs/synths.md](docs/synths.md): what each synth can modulate and publish, and where it hooks in
